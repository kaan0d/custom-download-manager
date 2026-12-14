//! Connections: the supervisor, workers, range requests and copies of the file on other servers.

#[allow(unused_imports)]
use super::*;

/// Run connections until the planner is complete. Respawns a connection when work is left
/// and none is running (e.g. the others retired).
pub(super) async fn supervise(ctx: Arc<Ctx>, first: Option<Body>) -> Result<(), Error> {
    let mut set = JoinSet::new();
    let probing = first.is_some();
    ctx.shared.with_planner(|p| p.set_stall_after(STALL_AFTER));
    if let Some(body) = first {
        // The probe's body is byte 0 onward: reserve that segment for connection 0 before any
        // other connection can split or take it.
        ctx.shared.with_planner(|p| p.assign(0, None));
        open_connection(&ctx, &mut set, 0, Some(body));
    }
    // No more connections than the host is known to allow.
    let host = ctx.target().url.host_str().unwrap_or("").to_owned();
    ctx.shared.wanted.start(ctx.opts.connections());
    let max = allowed(&ctx, &host, true);
    // A small file starts with fewer connections (one per INITIAL_PIECE): opened all at once
    // they would cut it into slivers and fetch some twice (benchmark 2026-10-30: 256 KiB took
    // 13-19 requests; IDM, which ramps up in waves, took 4). Later splits still go down to
    // `min_split` as connections free up.
    let size = ctx.shared.with_planner(|p| p.size());
    let by_size = u32::try_from(size.div_ceil(INITIAL_PIECE)).unwrap_or(u32::MAX);
    let max = max.min(by_size.max(1)).max(1);
    // A POST the server hasn't shown to take ranges: one connection, until a 206 says the
    // others may follow (a second POST may do the form's work twice). The browser-like
    // connection's (#668): while the first answer streams the whole file, a second connection
    // asks for a part of it, and the others follow its 206 (a site that refuses it leaves the
    // download on the first: `request`).
    let mut held = ctx.wait_for_ranges;
    let scouts = if probing && ctx.browser.is_some() {
        2
    } else {
        1
    };
    if !held {
        // Each connection's first request asks for its own share and no more (a resume on more
        // connections than it had shares what is left).
        ctx.shared.with_planner(|p| p.spread(max));
    }
    open_up_to(&ctx, &mut set, if held { scouts.min(max) } else { max }, 0);
    let mut last_err = None;
    loop {
        let joined = tokio::select! {
            joined = set.join_next() => match joined {
                Some(joined) => joined,
                None => break,
            },
            () = ctx.range_answered.notified(), if held => {
                held = false;
                // As many as wanted now (the number may have changed meanwhile).
                let max = allowed(&ctx, &host, false).min(by_size.max(1)).max(1);
                if ctx.browser.is_some() && ctx.shared.wanted.staying() < max as usize {
                    ctx.shared.event(format!(
                        "{host} takes ranges on the browser-like connection: {max} connections"
                    ));
                }
                open_up_to(&ctx, &mut set, max, 1);
                continue;
            }
            // The number changed while it runs: more open now; fewer close by themselves. A
            // server that ignores ranges keeps its one connection.
            () = ctx.shared.wanted.changed() => {
                if !held
                    && ctx.ranges.load(Ordering::SeqCst) != RANGES_NO
                    && !ctx.shared.with_planner(|p| p.is_complete())
                {
                    let max = allowed(&ctx, &host, true);
                    open_up_to(&ctx, &mut set, max, 1);
                }
                continue;
            }
        };
        match joined.expect("worker panicked") {
            Err(e) if e.is_fatal() => {
                stop_connections(&ctx, &mut set).await;
                return Err(e);
            }
            // A connection only gives up with an error when no other one was working: the
            // others wait with nothing to take (`worker`), and would only repeat its tries.
            Err(e)
                if ctx
                    .shared
                    .with_planner(|p| p.active_workers() == 0 && !p.is_complete()) =>
            {
                stop_connections(&ctx, &mut set).await;
                return Err(e);
            }
            Err(e) => last_err = Some(e),
            Ok(()) => {}
        }
        let complete = ctx.shared.with_planner(|p| p.is_complete());
        // Every byte is in: the connections still asking (a retry under way, an answer late on
        // a busy machine) have nothing left to fetch. Stopped now, a late answer can't start
        // the download over (#136: a server without ranges sent the whole file twice).
        if complete {
            stop_connections(&ctx, &mut set).await;
            break;
        }
        if set.is_empty() {
            if let Some(e) = last_err.take() {
                return Err(e); // the last connection exhausted its retries
            }
            let id = ctx.shared.wanted.free_id(1);
            open_connection(&ctx, &mut set, id, None);
        }
    }
    Ok(())
}

/// The connections this download may have now: the number wanted, no more than `host` is known
/// to allow (`say`: said in the event log).
fn allowed(ctx: &Ctx, host: &str, say: bool) -> u32 {
    let wanted = ctx
        .shared
        .wanted
        .get()
        .unwrap_or_else(|| ctx.opts.connections());
    let learned = ctx.opts.host_limits.as_ref().and_then(|h| h.cap(host));
    if let Some(cap) = learned.filter(|c| say && *c < wanted) {
        ctx.shared
            .event(format!("{host} allows {cap} connection(s) (learned)"));
    }
    learned.map_or(wanted, |c| c.min(wanted)).max(1)
}

/// Open connections, numbered from `from` on (the lowest free numbers), until `max` are open and
/// not closing.
fn open_up_to(ctx: &Arc<Ctx>, set: &mut JoinSet<Result<(), Error>>, max: u32, from: WorkerId) {
    while ctx.shared.wanted.staying() < max as usize {
        let id = ctx.shared.wanted.free_id(from);
        open_connection(ctx, set, id, None);
    }
}

/// Connection `id`'s task, counted open until it ends, however it ends.
fn open_connection(
    ctx: &Arc<Ctx>,
    set: &mut JoinSet<Result<(), Error>>,
    id: WorkerId,
    first: Option<Body>,
) {
    struct Ended(Arc<Shared>, WorkerId);
    impl Drop for Ended {
        fn drop(&mut self) {
            self.0.wanted.ended(self.1);
        }
    }
    ctx.shared.wanted.opened(id);
    let ended = Ended(ctx.shared.clone(), id);
    let ctx = ctx.clone();
    set.spawn(async move {
        let _ended = ended;
        worker(ctx, id, first).await
    });
}

/// Stop the connections still running, and wait until each has. They are told to stop, not
/// aborted: a connection aborted in a blocking read or write of the part file (the check of
/// its overlap, a write) leaves that call running, with the file open, after the download has
/// ended. A finished download then failed with "part file still in use", the rename's handle
/// still taken (#201: a connection taken over in its overlap check, on a busy machine), and a
/// stopped one went on writing after it had returned. Every wait of a connection ends on its
/// token, and a blocking call only takes as long as one read or write.
pub(super) async fn stop_connections(ctx: &Ctx, set: &mut JoinSet<Result<(), Error>>) {
    ctx.cancel.cancel();
    while set.join_next().await.is_some() {}
    // None of them is connecting or receiving any more: a stopped download's list said
    // "Connecting..." on every connection that was asking when it stopped (#1577).
    for c in &mut ctx.shared.view.lock().unwrap().connections {
        c.finish();
    }
}

/// One connection: take an assignment, fetch it, repeat until there is nothing left to do.
pub(super) async fn worker(
    ctx: Arc<Ctx>,
    id: WorkerId,
    mut first: Option<Body>,
) -> Result<(), Error> {
    let mut after = None;
    let mut failures = 0u32;
    let mut busy = Busy::default();
    let mut since = None;
    // Bytes this connection had received at its last failure: progress since resets the budget.
    let mut at_last_failure = 0u64;
    loop {
        // Fewer connections wanted now: this one closes between two pieces of work (what it
        // received is written), its part goes to the others.
        if ctx.shared.wanted.close(id) {
            ctx.shared.with_planner(|p| p.release(id));
            ctx.shared
                .event(format!("Connection {}: closed, fewer wanted", id + 1));
            ctx.shared.conn(id, ConnView::finish);
            return Ok(());
        }
        if ctx.cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        // Nothing worth splitting: a stalled connection's last piece (`receive` tells it to
        // reconnect), unless connections are quiet on purpose (`minds_slowness`).
        let stalls = minds_slowness(&ctx);
        let next = ctx.shared.with_planner(|p| {
            let a = p
                .assign(id, after.take())
                .or_else(|| stalls.then(|| p.take_stalled(id)).flatten());
            (a, p.is_complete())
        });
        let a = match next {
            (Some(a), _) => a,
            (None, true) => {
                ctx.shared.conn(id, ConnView::finish);
                return Ok(());
            }
            // Others are still at work: stay ready (no socket held) to take over from one that
            // stalls or fails, instead of leaving the end to it alone.
            (None, false) => {
                ctx.shared.conn(id, ConnView::finish);
                cancellable(&ctx.cancel, async {
                    tokio::time::sleep(IDLE_LOOK).await;
                    Ok(())
                })
                .await?;
                continue;
            }
        };
        ctx.shared.conn(id, |c| {
            c.status = ConnStatus::Connecting;
            c.speed = 0;
        });
        let target = ctx.target();

        // The server ignores ranges: only the probe's plain GET can bring data. While it
        // still streams it takes this segment over as it gets there; once it has stopped,
        // the download starts over on one connection.
        if first.is_none() && ctx.ranges.load(Ordering::SeqCst) == RANGES_NO {
            ctx.shared.with_planner(|p| p.release(id));
            return if ctx.shared.with_planner(|p| p.holds(0)) {
                ctx.shared.conn(id, ConnView::finish);
                Ok(())
            } else {
                Err(Error::NoRanges)
            };
        }
        let whole = first.is_some();
        // Re-fetch the last few bytes already on disk and compare them before going on.
        let overlap = if first.is_some() {
            0
        } else {
            a.written.min(ctx.opts.verify_overlap)
        };
        let result = match first.take() {
            Some(body) if a.from == 0 => {
                let to = request_end(&ctx, id, 0).unwrap_or(a.to);
                receive_all(&ctx, id, &target, Some(body), 0, to, 0, whole).await
            }
            Some(_) => Err(Error::BadRange(
                "probe segment no longer starts at 0".into(),
            )),
            None => {
                let to = request_end(&ctx, id, a.from).unwrap_or(a.to);
                receive_all(&ctx, id, &target, None, a.from, to, overlap, false).await
            }
        };
        match result {
            Ok(Some(end)) => {
                failures = 0;
                since = None;
                busy.reset();
                after = Some(end);
            }
            Ok(None) => {
                // Preempted (another connection took the segment over): ask again.
                busy.reset();
                ctx.shared.with_planner(|p| p.release(id));
            }
            Err(Error::NoRanges) => {
                // The server ignores ranges: connection 0 (the probe) keeps the whole file if it
                // can, every other connection stops. If it can't have it all at once (it was
                // split), it still takes each segment over as it reaches it, while it streams.
                ctx.shared.with_planner(|p| p.release(id));
                return if ctx.shared.with_planner(|p| p.make_single(0) || p.holds(0)) {
                    ctx.shared.conn(id, ConnView::finish);
                    Ok(())
                } else {
                    Err(Error::NoRanges)
                };
            }
            Err(e) => {
                ctx.shared.with_planner(|p| p.release(id));
                if e.is_fatal() {
                    // What stopped the download shows on the connection that met it, not
                    // "Connecting..." (#1577).
                    if !matches!(e, Error::Cancelled) {
                        ctx.shared
                            .conn(id, |c| c.status = ConnStatus::Failed(e.clone()));
                    }
                    return Err(e);
                }
                // Shed: reconnect at once for the rest of the segment (not a failure).
                if matches!(e, Error::SlowConnection) {
                    ctx.shared.event(format!("Connection {}: {e}", id + 1));
                    continue;
                }
                let (working, receiving) = ctx
                    .shared
                    .with_planner(|p| (p.active_workers(), p.receiving_workers()));
                let others = working > 0;
                let server = crate::hosts::server_of(&target.url);
                // An extra connection refused while others work: the host's connection limit.
                // Once learned (twice seen), this connection retires instead of retrying — if the
                // others fill the cap. Below it the server most likely still counts a connection
                // of ours that just closed (a shed or a split reconnects at once): retry as usual
                // (benchmark 2026-10-29: retiring here left 50 MiB on one connection for 12 s).
                if e.refused()
                    && others
                    && let Some(limits) = &ctx.opts.host_limits
                {
                    let host = ctx.target().url.host_str().unwrap_or("").to_owned();
                    // Counted with our other downloads' connections to it: busy with theirs
                    // too, the server allows more than this download's alone.
                    let ours = (receiving as u32).max(crate::hosts::own_open(&server));
                    if let Some(cap) = limits.refused(&host, ours)
                        && working as u32 >= cap
                    {
                        ctx.shared.event(format!(
                            "Connection {}: {host} allows {cap} connection(s) (learned)",
                            id + 1
                        ));
                        ctx.shared
                            .conn(id, |c| c.status = ConnStatus::Retired { host, cap });
                        return Ok(());
                    }
                }
                // A dead or forbidden link is not retried. While other connections work it
                // means this extra one is refused (a per-client connection limit): retire it.
                if e.link_dead() {
                    // A redirected address that expired (signed CDN links): go where the
                    // original address leads now, if that is still this file.
                    if !matches!(e, Error::LinkExpired)
                        && ctx.refresh_target(target.generation).await
                    {
                        ctx.shared.conn(id, |c| c.status = ConnStatus::Connecting);
                        continue;
                    }
                    // A site's signed link (`sites::expiring`) is expired by its dead answer too,
                    // when no page is known to ask for a fresh one: a fresh address helps.
                    let e = match e {
                        Error::Status(_)
                            if ctx.origin.is_some() || sites::expiring(&target.url) =>
                        {
                            Error::LinkExpired
                        }
                        e => e,
                    };
                    ctx.shared
                        .conn(id, |c| c.status = ConnStatus::Failed(e.clone()));
                    return if others { Ok(()) } else { Err(e) };
                }
                let mut received = 0;
                ctx.shared.conn(id, |c| received = c.downloaded);
                if received > at_last_failure {
                    failures = 0;
                    since = None;
                    busy.reset();
                }
                at_last_failure = received;
                // A busy server is waited for; this connection's part went back to the others.
                if let Error::Throttled(_, after_wait) = e {
                    let Some(wait) = busy.next(&ctx.opts, &server, after_wait) else {
                        let others = ctx.shared.with_planner(|p| p.active_workers()) > 0;
                        ctx.shared
                            .conn(id, |c| c.status = ConnStatus::Failed(e.clone()));
                        return if others { Ok(()) } else { Err(e) };
                    };
                    ctx.shared.event(busy_event(id, &e, &wait));
                    ctx.shared
                        .conn(id, |c| c.status = ConnStatus::Retrying(e.clone()));
                    busy_wait(&ctx.opts, &ctx.cancel, &server, wait).await?;
                    continue;
                }
                failures += 1;
                since.get_or_insert_with(std::time::Instant::now);
                if !keep_trying(&ctx.opts, failures, &e, since) {
                    let others = ctx.shared.with_planner(|p| p.active_workers()) > 0;
                    ctx.shared
                        .conn(id, |c| c.status = ConnStatus::Failed(e.clone()));
                    return if others { Ok(()) } else { Err(e) };
                }
                ctx.shared
                    .event(format!("Connection {}: {e}; retrying", id + 1));
                ctx.shared
                    .conn(id, |c| c.status = ConnStatus::Retrying(e.clone()));
                if let Some(delay) = retry_wait(&ctx.opts, failures, &e) {
                    cancellable(&ctx.cancel, async {
                        tokio::time::sleep(delay).await;
                        Ok(())
                    })
                    .await?;
                }
            }
        }
    }
}

/// `Range: bytes=<from>-<from + len - 1>`.
pub(super) fn range_value(from: u64, len: u64) -> HeaderValue {
    HeaderValue::from_str(&format!("bytes={from}-{}", from + len - 1)).expect("ascii")
}

/// `Range: bytes=FROM-`: from `from` to the file's end, however long it is.
pub(super) fn range_value_open(from: u64) -> HeaderValue {
    HeaderValue::from_str(&format!("bytes={from}-")).expect("ascii")
}

/// Where connection `id`'s next request starting at `from` ends: its segment's end, or sooner
/// under `request_cap` (HTTP). None: the segment is no longer its own.
pub(super) fn request_end(ctx: &Ctx, id: WorkerId, from: u64) -> Option<u64> {
    let end = from + ctx.shared.with_planner(|p| p.room(id, from))?;
    Some(match ctx.opts.cap().filter(|_| ctx.ftp.is_none()) {
        Some(cap) => end.min(from.saturating_add(cap)),
        None => end,
    })
}

/// Connection `id`'s part from `from`: `body` (the first answer) or a request for `[from, to)`;
/// then, under `request_cap`, one request after another on the same connection until its
/// segment is complete. As [`receive`]: the segment's end, or None when it was taken over.
#[allow(clippy::too_many_arguments)]
pub(super) async fn receive_all(
    ctx: &Ctx,
    id: WorkerId,
    target: &Target,
    body: Option<Body>,
    from: u64,
    to: u64,
    overlap: u64,
    whole: bool,
) -> Result<Option<u64>, Error> {
    let (mut from, mut to, mut overlap, mut whole) = (from, to, overlap, whole);
    let mut body = body;
    loop {
        let b = match body.take() {
            Some(b) => b,
            None => {
                // The bytes re-read to check the resume (`overlap`) count in the cap too.
                if let Some(cap) = ctx.opts.cap().filter(|c| overlap < *c && ctx.ftp.is_none()) {
                    to = to.min(from - overlap + cap);
                }
                let asked = std::time::Instant::now();
                let b = request(ctx, target, from - overlap, to).await?;
                ctx.answered_in(asked.elapsed());
                b
            }
        };
        // Counted until its body ends: a busy server's refused connections wait for it.
        let _ours = crate::hosts::OwnConnection::open(&crate::hosts::server_of(&target.url));
        match receive(ctx, id, b, from, to, overlap, whole).await? {
            Received::Complete(end) => return Ok(Some(end)),
            Received::Lost => return Ok(None),
            // The capped request came whole, its segment goes on: the next piece of it.
            Received::More(pos) => {
                let Some(end) = request_end(ctx, id, pos) else {
                    return Ok(None);
                };
                (from, to, overlap, whole) = (pos, end, 0, false);
            }
        }
    }
}

/// How one answer's body ended in [`receive`].
pub(super) enum Received {
    /// The segment is complete, at this end.
    Complete(u64),
    /// Another connection took the segment over.
    Lost,
    /// All of a capped request (`request_cap`) came, up to here; the segment goes on.
    More(u64),
}

/// `GET` bytes `[from, to)`; checks the server returned exactly that range of the same file.
/// FTP: `REST from` and `RETR`.
pub(super) async fn request(ctx: &Ctx, target: &Target, from: u64, to: u64) -> Result<Body, Error> {
    if let Some(site) = &ctx.ftp {
        return match cancellable(&ctx.cancel, site.open_at(from, Some(ctx.size))).await {
            Ok(t) => {
                if from > 0 {
                    ctx.learn_ranges(true);
                }
                Ok(Body::Ftp(t))
            }
            // REST refused ("not implemented", "syntax error") where it wasn't known to work.
            Err(Error::FtpReply {
                code: 500 | 501 | 502 | 504,
                ..
            }) if from > 0 && ctx.ranges.load(Ordering::SeqCst) != RANGES_YES => {
                ctx.learn_ranges(false);
                Err(Error::NoRanges)
            }
            Err(e) => Err(e),
        };
    }
    let if_range = ctx
        .validators
        .lock()
        .unwrap()
        .if_range(target.url.host_str())
        .and_then(|v| HeaderValue::from_str(v).ok());
    let range = format!("bytes={from}-{}", to - 1);
    let (head, body) = match &ctx.browser {
        // The browser-like connection's own (#668): its redirects followed as `get` does.
        Some(b) => {
            let mut headers = target.headers.clone();
            headers.insert(header::RANGE, HeaderValue::from_str(&range).expect("ascii"));
            if let Some(v) = &if_range {
                headers.insert(header::IF_RANGE, v.clone());
            }
            let (head, body, _) = b
                .get(target.url.clone(), headers, true, &ctx.cancel)
                .await?;
            (head, body)
        }
        None => {
            let mut req = build(
                &ctx.client,
                target.url.clone(),
                target.post.as_ref(),
                &target.headers,
                ctx.opts.site_agent(),
                ctx.opts.cookie_jar.as_deref(),
            )
            .header(header::RANGE, range);
            if let Some(v) = &if_range {
                req = req.header(header::IF_RANGE, v);
            }
            let resp = cancellable(&ctx.cancel, async { Ok(req.send().await?) }).await?;
            (Head::of(&resp), Body::Http(resp))
        }
    };
    // A resumed download asks nothing before its connections: the first one's answer is the
    // first it gets (#954).
    if let Some(seen) = ctx.shared.seen.get() {
        seen.connection_answered(&head);
    }
    // #668: the browser-like connection got the file, but the first part asked of it is refused
    // (403, the bot check's among them, or 412) or comes whole (its Range ignored, below): the
    // download goes on with the connection it has, as a browser downloads, the others unopened.
    if ctx.browser.is_some()
        && ctx.ranges.load(Ordering::SeqCst) == RANGES_UNKNOWN
        && matches!(head.status.as_u16(), 403 | 412)
    {
        browser_ranges_refused(ctx, &head, &format!("refused ({})", head.status));
        return Err(Error::NoRanges);
    }
    if head.status.is_success() && !ctx.web_page_ok && is_web_page(&head.headers) {
        return Err(Error::GotWebPage);
    }
    // #2730: another copy of the file under a date of its own (a CDN's origins, no ETag): its
    // bytes are compared with the download's copy's before any of it is taken. The same, the
    // ranges go on with both; else it is another version, as before.
    if let Some(theirs) = other_dated_copy(ctx, target, &head) {
        drop(body);
        return match vet_dated_copy(ctx, target, &theirs).await? {
            true => Err(Error::RangesUnavailable),
            false => Err(Error::FileChanged),
        };
    }
    // Another copy's whole answer, with a digest, where the download has none yet to compare it
    // with: another connection's validated part may teach it in a moment (#1577).
    if head.status == StatusCode::OK && unproven_copy(ctx, if_range.as_ref(), &head) {
        await_digest(ctx).await?;
    }
    match head.status {
        // A part of another file: its whole file's digest isn't the download's (#1577).
        StatusCode::PARTIAL_CONTENT if !digest_agrees(ctx, if_range.is_some(), &head) => {
            return Err(Error::FileChanged);
        }
        StatusCode::PARTIAL_CONTENT => {
            ctx.learn_ranges(true);
            ctx.range_answered.notify_one();
        }
        // The same file under another ETag (each CDN node has its own): go on with the date.
        StatusCode::OK if per_node_etag(ctx, if_range.as_ref(), &head) => {
            return Err(Error::RangesUnavailable);
        }
        // Another server's copy, after the address moved there (a file host's fresh link):
        // its own ETag and date, the same length. Its validators are taken; the overlap check
        // still compares the bytes on disk as each connection goes on.
        StatusCode::OK if other_server_copy(ctx, &head) => {
            return Err(Error::RangesUnavailable);
        }
        // Another copy of the file behind the same address (a CDN whose nodes fetch it from
        // different origins, #1577): its own ETag and date, but the whole file's digest the
        // download has. The ranges go on without `If-Range`, each answer checked by its digest.
        StatusCode::OK if copy_by_digest(ctx, if_range.as_ref(), &head) => {
            return Err(Error::RangesUnavailable);
        }
        // A full body for a ranged request once ranges are known to work: If-Range failed (the
        // file changed), unless it is still the same file and this answer just lacks the range.
        StatusCode::OK if ctx.ranges.load(Ordering::SeqCst) == RANGES_YES => {
            if same_file(ctx, &head) {
                return Err(Error::RangesUnavailable);
            }
            // Not the file any more: the site's page where it was, whatever its type says
            // (#701), else another file.
            if ctx.never_page && !ctx.web_page_ok {
                not_a_page(body, &ctx.cancel).await?;
            }
            return Err(Error::FileChanged);
        }
        // A full body before any part came (the ranges not known yet) whose whole-file digest
        // isn't the download's: not a server without ranges but another version of the file
        // (#1646). Taken for one, the download went on with its first connection alone and
        // nothing said the file had changed. Without a digest on either side it can't be told
        // from a server that ignores ranges, and goes on as one below.
        StatusCode::OK if other_version(ctx, &head) => {
            return Err(Error::FileChanged);
        }
        StatusCode::OK if ctx.browser.is_some() => {
            browser_ranges_refused(ctx, &head, "answered with the whole file");
            return Err(Error::NoRanges);
        }
        StatusCode::OK => {
            ctx.learn_ranges(false);
            return Err(Error::NoRanges);
        }
        s if s == StatusCode::TOO_MANY_REQUESTS || s == StatusCode::SERVICE_UNAVAILABLE => {
            return Err(Error::Throttled(s, retry_after(&head.headers)));
        }
        s => return Err(Error::Status(s)),
    }
    let (start, _, total) = parse_content_range(&head.headers)?;
    if start != from || total.is_some_and(|t| t != ctx.size) {
        return Err(Error::BadRange(format!(
            "asked {from}-{}, got {start}..",
            to - 1
        )));
    }
    ctx.answered
        .fetch_max(target.generation + 1, Ordering::SeqCst);
    Ok(body)
}

/// The site takes no ranges on the browser-like connection (#668, `request`): learned once, and
/// told why in the event log.
pub(super) fn browser_ranges_refused(ctx: &Ctx, head: &Head, why: &str) {
    if ctx.learn_ranges(false) {
        ctx.shared.event(format!(
            "{}: a part of the file asked on the browser-like connection was {why}; going on with one connection",
            head.url.host_str().unwrap_or("?")
        ));
    }
}

/// A full answer that still describes the file being downloaded: the same length and, when the
/// download has validators, the same one it would send.
pub(super) fn same_file(ctx: &Ctx, resp: &Head) -> bool {
    let host = resp.url.host_str();
    let v = ctx.validators.lock().unwrap();
    let h = &resp.headers;
    let theirs = match v.if_range(host) {
        None => return resp.len == Some(ctx.size),
        Some(ours) if Some(ours) == v.etag.as_deref() => header_str(h, header::ETAG),
        Some(_) => header_str(h, header::LAST_MODIFIED),
    };
    resp.len == Some(ctx.size) && theirs.is_some() && theirs == v.if_range(host)
}

/// A full answer to an ETag `If-Range` that still matches by length and Last-Modified: the
/// ETag differs per node (CDNs, mirrors), not the file. The ETag is dropped for the rest of the
/// download, so the next request validates with the date (and the overlap check).
pub(super) fn per_node_etag(ctx: &Ctx, sent: Option<&HeaderValue>, resp: &Head) -> bool {
    let mut v = ctx.validators.lock().unwrap();
    // Sent with an ETag (dates never start with a quote) — possibly one another connection has
    // just dropped, so don't compare it with the current one.
    let sent_etag = sent.is_some_and(|s| s.as_bytes().starts_with(b"\""));
    // Another node's ETag differs from the one sent. The same ETag is that too only from a
    // server that advertised ranges: one that didn't, answering in full, has no ranges (#136),
    // and is told so at once rather than after a round of retries.
    let theirs = header_str(&resp.headers, header::ETAG);
    let other_node = ctx.advertised
        || (theirs.is_some() && theirs.map(str::as_bytes) != sent.map(HeaderValue::as_bytes));
    let same = sent_etag
        && other_node
        && resp.len == Some(ctx.size)
        && v.last_modified.is_some()
        && header_str(&resp.headers, header::LAST_MODIFIED) == v.last_modified.as_deref();
    if same {
        v.etag = None;
        v.etag_host = None;
    }
    same
}

/// A full answer from a server other than the one the download's validators came from (its
/// address moved: Rapidgator's fresh link may be on another of its servers, whose copy of the
/// file has its own ETag and date), with the file's length and validators of its own: that
/// server's are taken for the rest of the download, so its ranges are asked with them.
pub(super) fn other_server_copy(ctx: &Ctx, resp: &Head) -> bool {
    let mut v = ctx.validators.lock().unwrap();
    let host = resp.url.host_str();
    let theirs = Validators {
        digests: digests_of(&resp.headers),
        ..Validators::from_response(
            header_str(&resp.headers, header::ETAG),
            header_str(&resp.headers, header::LAST_MODIFIED),
            header_str(&resp.headers, header::DATE),
            host,
        )
    };
    let same = is_other_server_copy(&v, &theirs, &resp.url, resp.len == Some(ctx.size));
    if same {
        ctx.shared.event(format!(
            "{} has its own copy of the file (same size): going on with its version",
            host.unwrap_or("?")
        ));
        *v = theirs;
    }
    same
}

/// The decision of `other_server_copy`: `theirs` (the answer's validators, from `at`) is another
/// server's copy of the file when the download's validators came from another host, the length
/// is the file's, the answer has an ETag of its own, and both hosts are one file host's own
/// (`sites::expiring` for the answer, `sites::same_party` between the two). Any other site's
/// same-length answer under other validators is a file that changed on the server.
pub(super) fn is_other_server_copy(
    ours: &Validators,
    theirs: &Validators,
    at: &Url,
    same_len: bool,
) -> bool {
    let host = at.host_str();
    let Some(old) = ours.etag_host.as_deref().filter(|old| Some(*old) != host) else {
        return false;
    };
    let mut was = at.clone();
    let party =
        sites::expiring(at) && was.set_host(Some(old)).is_ok() && sites::same_party(&was, at);
    party && same_len && theirs.etag.is_some() && theirs != ours
}

/// A full answer to an `If-Range` the copy it came from didn't match (its own ETag or date)
/// that still carries the whole file's digest the download has, at the file's length: another
/// copy of the same file. From then on the download asks its ranges without `If-Range` and
/// takes only answers that carry that digest (`digest_agrees`): a part of another version
/// carries another digest, or none, and is never written.
pub(super) fn copy_by_digest(ctx: &Ctx, sent: Option<&HeaderValue>, resp: &Head) -> bool {
    if !refused_if_range(ctx, sent, resp) {
        return false;
    }
    let mut v = ctx.validators.lock().unwrap();
    if v.same_digest(&digests_of(&resp.headers)) != Some(true) {
        return false;
    }
    if !v.by_digest {
        v.etag = None;
        v.etag_host = None;
        v.last_modified = None;
        v.by_digest = true;
        ctx.shared.event(format!(
            "{} serves another copy of the file (its own ETag and date, the same content digest): going on by the digest",
            resp.url.host_str().unwrap_or("?")
        ));
    }
    true
}

/// A full answer, at the file's length, to an `If-Range` whose validator it doesn't carry: the
/// copy it came from isn't the one the download started on (or the file changed). The same
/// validator back means the server ignored the range (no ranges, or an edge without them).
pub(super) fn refused_if_range(ctx: &Ctx, sent: Option<&HeaderValue>, resp: &Head) -> bool {
    let Some(sent) = sent.and_then(|s| s.to_str().ok()) else {
        return false;
    };
    let h = &resp.headers;
    let theirs = match sent.starts_with('"') {
        true => header_str(h, header::ETAG),
        false => header_str(h, header::LAST_MODIFIED),
    };
    theirs != Some(sent) && resp.len == Some(ctx.size)
}

/// A full answer that carries a whole-file digest of the same kind as the download's with
/// another value: another version of the file, whatever the ranges turn out to be.
pub(super) fn other_version(ctx: &Ctx, resp: &Head) -> bool {
    let v = ctx.validators.lock().unwrap();
    v.same_digest(&digests_of(&resp.headers)) == Some(false)
}

/// How long an answer from another copy waits for the download to learn its digest.
pub(super) const DIGEST_WAIT: Duration = Duration::from_secs(10);

/// [`refused_if_range`] with a digest, where the download has none yet (it started before CDM
/// kept them, or on an answer without one): the same file or another can't be told yet.
pub(super) fn unproven_copy(ctx: &Ctx, sent: Option<&HeaderValue>, resp: &Head) -> bool {
    let v = ctx.validators.lock().unwrap();
    v.digests.is_empty()
        && !v.by_digest
        && refused_if_range(ctx, sent, resp)
        && !digests_of(&resp.headers).is_empty()
}

/// Wait, at most [`DIGEST_WAIT`], for another connection's validated part to teach the
/// download its digest (`digest_agrees`); then the answer is judged by it (`copy_by_digest`),
/// and without one it is a changed file, as before.
pub(super) async fn await_digest(ctx: &Ctx) -> Result<(), Error> {
    let learned = ctx.digest_learned.notified();
    tokio::pin!(learned);
    learned.as_mut().enable();
    if !ctx.validators.lock().unwrap().digests.is_empty() {
        return Ok(());
    }
    cancellable(&ctx.cancel, async {
        let _ = tokio::time::timeout(DIGEST_WAIT, learned).await;
        Ok(())
    })
    .await
}

/// Whether a part's answer may be this file's by its digest: one it carries must be the
/// download's; once copies are told apart only by it (`by_digest`), it must carry one. A
/// download without a digest yet (started before CDM kept them, or on a server that sent none)
/// learns it from a part the server validated (`validated`: it was asked with `If-Range`): that
/// part is the version on disk, so its digest is too.
pub(super) fn digest_agrees(ctx: &Ctx, validated: bool, resp: &Head) -> bool {
    let mut v = ctx.validators.lock().unwrap();
    let theirs = digests_of(&resp.headers);
    match v.same_digest(&theirs) {
        Some(same) => same,
        None if v.by_digest => false,
        None => {
            if validated && v.digests.is_empty() && !theirs.is_empty() {
                v.digests = theirs;
                ctx.digest_learned.notify_waiters();
            }
            true
        }
    }
}

/// The whole file's digests an answer carries, the same whatever its range (`name=value`):
/// object stores' and their CDNs' CRC-64 (Alibaba Cloud OSS, Tencent COS), the SHA-256 model
/// hubs send for a stored file (`X-Linked-ETag`: Hugging Face's, ModelScope's), Google Cloud
/// Storage's hashes and RFC 9530's `Repr-Digest`. Not `Content-MD5` or `Digest`, which may
/// describe only the part sent.
pub(crate) fn digests_of(h: &HeaderMap) -> Vec<String> {
    let mut found = Vec::new();
    for name in ["x-oss-hash-crc64ecma", "x-cos-hash-crc64ecma"] {
        if let Some(v) = h.get(name).and_then(|v| v.to_str().ok()).map(str::trim)
            && !v.is_empty()
            && v.bytes().all(|b| b.is_ascii_digit())
        {
            found.push(format!("{name}={v}"));
        }
    }
    if let Some(v) = h
        .get("x-linked-etag")
        .and_then(|v| v.to_str().ok())
        .map(|v| v.trim().trim_matches('"').to_ascii_lowercase())
        .filter(|v| v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        found.push(format!("x-linked-etag={v}"));
    }
    for name in ["x-goog-hash", "repr-digest"] {
        for v in h.get_all(name).iter().filter_map(|v| v.to_str().ok()) {
            for part in v.split(',') {
                if let Some((algo, value)) = part.trim().split_once('=') {
                    let algo = algo.trim().to_ascii_lowercase();
                    let value = value.trim().trim_matches(':');
                    if !algo.is_empty() && !value.is_empty() {
                        found.push(format!("{name}:{algo}={value}"));
                    }
                }
            }
        }
    }
    found
}

pub(super) fn header_str(h: &HeaderMap, name: header::HeaderName) -> Option<&str> {
    h.get(name).and_then(|v| v.to_str().ok())
}

/// The first `want` bytes of `body`; an answer that ends sooner is short.
async fn take_bytes(ctx: &Ctx, mut body: Body, want: usize) -> Result<Vec<u8>, Error> {
    let mut got = Vec::with_capacity(want);
    while got.len() < want {
        match cancellable(&ctx.cancel, body.chunk()).await? {
            Some(chunk) => got.extend_from_slice(&chunk),
            None => break,
        }
    }
    if got.len() < want {
        return Err(Error::ShortBody);
    }
    got.truncate(want);
    Ok(got)
}

/// How many bytes each sample of the comparison of two copies is.
const SAMPLE: u64 = 16 * 1024;

/// The parts of a file of `size` bytes compared between two copies: its start, its middle and
/// its end, `SAMPLE` bytes each (the whole file when it is smaller). `[from, to)` each.
fn sample_ranges(size: u64) -> Vec<(u64, u64)> {
    if size == 0 {
        return Vec::new();
    }
    if size <= 3 * SAMPLE {
        return vec![(0, size)];
    }
    let mid = (size / 2) / SAMPLE * SAMPLE;
    vec![(0, SAMPLE), (mid, mid + SAMPLE), (size - SAMPLE, size)]
}

/// How many times [`fetch_dated`] asks for a part before it gives up landing on its copy: which
/// copy answers is the CDN's choice, connection by connection.
const DATED_TRIES: usize = 8;

/// The date of the copy an answer comes from, when it is another copy than the download's under
/// a date of its own (#2730): a CDN keeps one copy of an upload on each of its origins, written
/// a minute apart, sends no ETag, and answers an `If-Range` by one copy's date from the other
/// with the whole file. Once ranges are known to work, the whole file (200) at its length under
/// a date the download doesn't know (`Validators::knows_date`); once ranges go without
/// `If-Range` (`Validators::same_dates`), a part (206) of the file under such a date too. None:
/// not that, judged as before (a download with an ETag or a digest has its own rules, #1577;
/// the browser-like connection and a form's POST are asked as they were).
fn other_dated_copy(ctx: &Ctx, target: &Target, head: &Head) -> Option<String> {
    if ctx.browser.is_some()
        || target.post.is_some()
        || header_str(&head.headers, header::ETAG).is_some()
    {
        return None;
    }
    let theirs = header_str(&head.headers, header::LAST_MODIFIED)?.trim();
    httpdate::parse_http_date(theirs).ok()?;
    let going_by_dates = {
        let v = ctx.validators.lock().unwrap();
        if v.etag.is_some()
            || v.by_digest
            || !v.digests.is_empty()
            || v.last_modified.is_none()
            || v.knows_date(theirs)
        {
            return None;
        }
        !v.same_dates.is_empty()
    };
    let the_file = match head.status {
        // Asked with `If-Range`, a part is the server's to vouch for, as before; asked without
        // one (copies found the same, `same_dates`), its date must be one of theirs.
        StatusCode::PARTIAL_CONTENT => {
            going_by_dates
                && matches!(parse_content_range(&head.headers), Ok((.., Some(t))) if t == ctx.size)
        }
        StatusCode::OK => {
            ctx.ranges.load(Ordering::SeqCst) == RANGES_YES && head.len == Some(ctx.size)
        }
        _ => false,
    };
    the_file.then(|| theirs.to_owned())
}

/// Whether the copy dated `theirs` is the download's file (#2730): the bytes at
/// [`sample_ranges`]' places, asked of each copy by `If-Range` with its own date
/// (`fetch_dated`), are the same. Then its date is kept (`Validators::same_dates`) and the
/// ranges go on without `If-Range`, an answer under either date taken. False when they differ
/// (another version of the file), or when a copy never answered for its part. One comparison at
/// a time: the connections that meet the same copy meanwhile take its outcome.
async fn vet_dated_copy(ctx: &Ctx, target: &Target, theirs: &str) -> Result<bool, Error> {
    let _one = ctx.vetting.lock().await;
    let ours = {
        let v = ctx.validators.lock().unwrap();
        if v.knows_date(theirs) {
            return Ok(true);
        }
        match v.last_modified.clone() {
            Some(d) => d,
            None => return Ok(false),
        }
    };
    let host = target.url.host_str().unwrap_or("?").to_owned();
    let ranges = sample_ranges(ctx.size);
    for &(from, to) in &ranges {
        let (Some(a), Some(b)) = (
            fetch_dated(ctx, target, from, to, &ours).await?,
            fetch_dated(ctx, target, from, to, theirs).await?,
        ) else {
            ctx.shared.event(format!(
                "{host} serves another copy of the file (dated {theirs}), which couldn't be compared with the download's"
            ));
            return Ok(false);
        };
        if a != b {
            ctx.shared.event(format!(
                "{host} serves another copy of the file (dated {theirs}) whose bytes differ"
            ));
            return Ok(false);
        }
    }
    ctx.validators
        .lock()
        .unwrap()
        .same_dates
        .push(theirs.to_owned());
    ctx.shared.event(format!(
        "{host} serves another copy of the file (dated {theirs}): the same bytes at {} places; going on with both",
        ranges.len()
    ));
    Ok(true)
}

/// The bytes `[from, to)` of the copy dated `date` (#2730): asked with `If-Range` and that date,
/// each time on a connection of its own (`Connection: close`: the CDN may pick another copy for
/// the next), up to [`DATED_TRIES`] times while another copy answers (in full, dropped unread).
/// None: that copy never answered.
async fn fetch_dated(
    ctx: &Ctx,
    target: &Target,
    from: u64,
    to: u64,
    date: &str,
) -> Result<Option<Vec<u8>>, Error> {
    let Ok(if_range) = HeaderValue::from_str(date) else {
        return Ok(None);
    };
    for _ in 0..DATED_TRIES {
        let req = build(
            &ctx.client,
            target.url.clone(),
            None,
            &target.headers,
            ctx.opts.site_agent(),
            ctx.opts.cookie_jar.as_deref(),
        )
        .header(header::RANGE, format!("bytes={from}-{}", to - 1))
        .header(header::IF_RANGE, if_range.clone())
        .header(header::CONNECTION, "close");
        let resp = cancellable(&ctx.cancel, async { Ok(req.send().await?) }).await?;
        let head = Head::of(&resp);
        match head.status {
            StatusCode::PARTIAL_CONTENT => {}
            s if s.is_success() => continue,
            s if s == StatusCode::TOO_MANY_REQUESTS || s == StatusCode::SERVICE_UNAVAILABLE => {
                return Err(Error::Throttled(s, retry_after(&head.headers)));
            }
            s => return Err(Error::Status(s)),
        }
        let from_there = parse_content_range(&head.headers)?.0 == from;
        let dated = header_str(&head.headers, header::LAST_MODIFIED).is_some_and(|d| {
            Validators {
                last_modified: Some(date.to_owned()),
                ..Validators::default()
            }
            .knows_date(d)
        });
        if !from_there || !dated {
            continue;
        }
        return take_bytes(ctx, Body::Http(resp), (to - from) as usize)
            .await
            .map(Some);
    }
    Ok(None)
}

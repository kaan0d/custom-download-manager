//! Receiving bytes and writing them: hold budgets, pace, slow connections shed, a single stream.

#[allow(unused_imports)]
use super::*;

/// Stream a response into the file at `from`. `Some(end)` when the segment is complete,
/// `None` when the segment was taken over by another connection.
///
/// Every chunk is claimed from the planner as soon as it arrives (not when the buffer is
/// written), so a split can never fall inside data this connection has already received.
///
/// Writing runs beside receiving (`Writer`): while the disk takes one write, what arrives waits
/// in memory, up to the connection's share of the download's budget (`hold_budget`), and only
/// then does the connection stand still for the disk (#361, #782, #2449).
pub(super) async fn receive(
    ctx: &Ctx,
    id: WorkerId,
    mut body: Body,
    from: u64,
    to: u64,
    mut verify: u64,
    whole: bool,
) -> Result<Received, Error> {
    ctx.shared.conn(id, |c| c.status = ConnStatus::Receiving);
    let mut out = Writer::new(ctx, id, from);
    let mut pace = Pace::new();
    let mut checked = std::time::Instant::now();
    let mut look_up = tokio::time::interval(LOOK_UP_EVERY);
    look_up.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        let next = {
            // One read, kept while the connection looks up (an FTP read would restart its
            // timeout).
            let mut read = std::pin::pin!(body.chunk());
            loop {
                tokio::select! {
                    _ = ctx.cancel.cancelled() => break None,
                    n = &mut read => break Some(n),
                    _ = look_up.tick() => {
                        // Nothing arrives: what it holds goes to the disk all the same (a
                        // takeover may have left its segment waiting for just these bytes) ...
                        if out.pending() > 0
                            && let Some(end) = out.step(&mut pace).await?
                        {
                            return Ok(Received::Complete(end));
                        }
                        // Over the number of connections wanted now: it stops here, once what
                        // it holds is written.
                        if ctx.shared.wanted.over(id) {
                            return Ok(match out.finish(&mut pace).await? {
                                Some(end) => Received::Complete(end),
                                None => Received::Lost,
                            });
                        }
                        // ... and silent while the others receive, it reconnects; not while the
                        // disk sets the pace, as for a slow one (`too_slow`).
                        if minds_slowness(ctx)
                            && !disk_sets_the_pace(ctx)
                            && ctx.shared.with_planner(|p| p.stalled(id))
                        {
                            return match out.finish(&mut pace).await? {
                                Some(end) => Ok(Received::Complete(end)),
                                None => Err(Error::SlowConnection),
                            };
                        }
                    }
                }
            }
        };
        let Some(next) = next else {
            // Paused or stopped: the connection closes now, whatever the disk still has to do
            // (#1328), and what arrived is kept (it is claimed, so it is ours to write).
            drop(body);
            out.finish(&mut pace).await?;
            return Err(Error::Cancelled);
        };
        // `complete`: the segment ended where this connection had written (a split shortened it).
        let (ended, err, complete) = match next {
            Ok(Some(mut chunk)) => {
                // The response starts `verify` bytes before `from`: they must equal the disk.
                if verify > 0 {
                    let k = verify.min(chunk.len() as u64);
                    let (file, at) = (ctx.file.clone(), from - verify);
                    let disk = tokio::task::spawn_blocking(move || read_at(&file, at, k as usize))
                        .await
                        .expect("reader panicked")?;
                    if disk[..] != chunk[..k as usize] {
                        out.finish(&mut pace).await?;
                        return Err(Error::FileChanged);
                    }
                    verify -= k;
                    chunk = chunk.slice(k as usize..);
                    if chunk.is_empty() {
                        continue;
                    }
                }
                let want = chunk.len() as u64;
                // Pay first: the wait is when other connections may split this segment, and
                // the claim below then grants only what still belongs to it. Stop ends the
                // wait (under a low limit it is seconds long; Stop used to wait it out).
                let paid = ctx.shared.limiter.pay(ctx.opts.global.as_deref(), want);
                let stopped = tokio::select! {
                    _ = ctx.cancel.cancelled() => true,
                    _ = paid => false,
                };
                if stopped {
                    // Not claimed yet: this chunk isn't ours to keep; what is, is written, the
                    // connection closed first.
                    drop(body);
                    out.finish(&mut pace).await?;
                    return Err(Error::Cancelled);
                }
                let at = out.next();
                // An answer that runs to the end of the file (`whole`: the probe's plain GET),
                // while ranges aren't known to work: at its segment's end it takes over the
                // split-off segments nothing has arrived for yet, rather than dropping bytes it
                // is already receiving for a range request the server may ignore.
                let keep_reading = whole && ctx.ranges.load(Ordering::SeqCst) != RANGES_YES;
                let claimed = ctx.shared.with_planner(|p| {
                    let Claim::Granted(mut n) = p.claim(id, at, want) else {
                        return None;
                    };
                    while keep_reading && n < want && p.absorb_next(id) {
                        match p.claim(id, at + n, want - n) {
                            Claim::Granted(m) => n += m,
                            Claim::Lost => break,
                        }
                    }
                    // Ending exactly at the boundary: take the next segment over too.
                    let full =
                        p.room(id, at + n) == Some(0) && !(keep_reading && p.absorb_next(id));
                    Some((n, full))
                });
                // Claimed bytes can't be taken over, so a lost segment has nothing waiting for
                // the disk (a write still running is waited for all the same, #201).
                let refund = |n: u64| {
                    ctx.shared.limiter.refund(n);
                    if let Some(g) = &ctx.opts.global {
                        g.refund(n);
                    }
                };
                let Some((n, full)) = claimed else {
                    refund(want);
                    out.finish(&mut pace).await?;
                    return Ok(Received::Lost);
                };
                if n < want {
                    refund(want - n);
                }
                if pace.received == 0
                    && n > 0
                    && let Some(limits) = &ctx.opts.host_limits
                {
                    // This connection's first data: tell the host's learned cap how many are
                    // receiving now.
                    let now = ctx.shared.with_planner(|p| p.receiving_workers()) as u32;
                    limits.working(ctx.target().url.host_str().unwrap_or(""), now);
                }
                out.push(&chunk[..n as usize]);
                pace.received += n;
                ctx.shared.received.fetch_add(n, Ordering::Relaxed);
                if checked.elapsed() >= Duration::from_millis(500) {
                    checked = std::time::Instant::now();
                    ctx.shared.conn(id, |c| c.speed = pace.speed());
                    note_best(ctx, &pace);
                    if should_shed(ctx, id, &pace, out.next()) {
                        out.finish(&mut pace).await?;
                        return Err(Error::SlowConnection);
                    }
                    if ctx.shared.wanted.over(id) {
                        return Ok(match out.finish(&mut pace).await? {
                            Some(end) => Received::Complete(end),
                            None => Received::Lost,
                        });
                    }
                }
                if full {
                    (false, None, None)
                } else {
                    match out.step(&mut pace).await? {
                        Some(end) => (false, None, Some(end)),
                        None => continue,
                    }
                }
            }
            Err(e) => (true, Some(e), None),
            Ok(None) => (true, None, None),
        };
        let complete = match complete {
            Some(end) => Some(end),
            None => out.finish(&mut pace).await?,
        };
        match complete {
            Some(end) => {
                note_best(ctx, &pace);
                // A segment another connection shortened leaves an HTTP body far from its end
                // (dropped); an FTP session is kept either way.
                if err.is_none() && (out.pos >= to || matches!(body, Body::Ftp(_))) {
                    // Not past a stop (`stop_connections` waits for this connection).
                    tokio::select! {
                        _ = ctx.cancel.cancelled() => {}
                        () = body.done(ended) => {}
                    }
                }
                return Ok(Received::Complete(end));
            }
            // A capped request (`request_cap`) answered in full: the next one goes on.
            None if ended && err.is_none() && out.pos >= to && ctx.opts.cap().is_some() => {
                return Ok(Received::More(out.pos));
            }
            None if ended => return Err(err.unwrap_or(Error::ShortBody)),
            None => {}
        }
    }
}

/// A connection's received bytes on their way to the disk (`receive`): written and committed
/// up to `pos`, then the write the disk is taking now (one at a time, in order), then the
/// batches waiting in memory (`queue`), then `buf`, the batch still filling. Every byte claimed
/// and not yet written counts in `Shared::held`.
///
/// Every batch is a buffer of `BATCH` capacity that is filled, never grown, and handed to the
/// disk as it is: the memory the connection holds is its batches, counted by capacity
/// (`in_memory`), and `hold_cap` bounds that. It counted the bytes once, not the memory: a
/// batch grew past `BATCH` when a chunk overran it (Vec doubling), and a write joined its
/// batches into one buffer grown in steps up to `WRITE_MAX`, copying them; 0.5.2 kept one
/// buffer per connection, grown by doubling up to its share of the cap. A 4 GB download from a
/// fast server committed 967 MB in 0.5.2's window, 575 MB before this, 523 MB after (235 MB of
/// it the window's own); `tests/memory.rs` counts every allocation.
pub(super) struct Writer<'a> {
    pub(super) ctx: &'a Ctx,
    pub(super) id: WorkerId,
    pub(super) pos: u64,
    pub(super) writing: Option<Writing>,
    pub(super) queue: std::collections::VecDeque<Vec<u8>>,
    pub(super) queued: u64,
    /// The batch filling: no buffer (capacity 0) until bytes come.
    pub(super) buf: Vec<u8>,
    /// Written batches, emptied, for the next ones (at most `SPARE_MAX`).
    pub(super) spare: Vec<Vec<u8>>,
    /// When `buf` was last closed: received bytes go to the disk at least `FLUSH_EVERY`.
    pub(super) closed_at: std::time::Instant,
}

/// The write the disk is taking (`Writer::send`): its task, which hands the batches back once
/// written, and how many bytes and batches it carries.
pub(super) struct Writing {
    pub(super) task: tokio::task::JoinHandle<io::Result<Vec<Vec<u8>>>>,
    pub(super) bytes: u64,
    pub(super) batches: usize,
}

impl<'a> Writer<'a> {
    pub(super) fn new(ctx: &'a Ctx, id: WorkerId, from: u64) -> Self {
        Writer {
            ctx,
            id,
            pos: from,
            writing: None,
            queue: Default::default(),
            queued: 0,
            buf: Vec::new(),
            spare: Vec::new(),
            closed_at: std::time::Instant::now(),
        }
    }

    /// Bytes claimed and not written yet.
    pub(super) fn pending(&self) -> u64 {
        self.writing.as_ref().map_or(0, |w| w.bytes) + self.queued + self.buf.len() as u64
    }

    /// The memory the bytes not written yet take: their batches' capacity.
    pub(super) fn in_memory(&self) -> u64 {
        in_memory(
            self.writing.as_ref().map_or(0, |w| w.batches),
            self.queue.len(),
            self.buf.capacity(),
        )
    }

    /// The next byte to claim.
    pub(super) fn next(&self) -> u64 {
        self.pos + self.pending()
    }

    /// `data` into batches: `buf` filled up to `BATCH` (a spare one, or a new one), then closed.
    pub(super) fn push(&mut self, mut data: &[u8]) {
        self.ctx
            .shared
            .held
            .fetch_add(data.len() as u64, Ordering::Relaxed);
        while !data.is_empty() {
            if self.buf.capacity() == 0 {
                self.buf = self
                    .spare
                    .pop()
                    .unwrap_or_else(|| Vec::with_capacity(BATCH));
            }
            let n = (BATCH - self.buf.len()).min(data.len());
            self.buf.extend_from_slice(&data[..n]);
            data = &data[n..];
            if self.buf.len() == BATCH {
                self.close();
            }
        }
    }

    /// After a chunk: once `buf` is a batch (`push` closes it) or `FLUSH_EVERY` old it goes to
    /// the disk, or waits in memory while the disk still takes an earlier write. Past `hold_cap`
    /// in memory, the connection waits for the disk. `Some(end)`: the segment is complete.
    pub(super) async fn step(&mut self, pace: &mut Pace) -> Result<Option<u64>, Error> {
        if self.writing.as_ref().is_some_and(|w| w.task.is_finished())
            && let Some(end) = self.wait().await?
        {
            return Ok(Some(end));
        }
        if self.closed_at.elapsed() >= FLUSH_EVERY {
            self.close();
        }
        if self.writing.is_some() && self.in_memory() >= hold_cap(self.ctx) {
            let began = std::time::Instant::now();
            self.on_disk(true);
            let done = self.wait().await;
            self.on_disk(false);
            pace.waited(self.ctx, began.elapsed());
            if let Some(end) = done? {
                return Ok(Some(end));
            }
        }
        if self.writing.is_none() {
            self.send();
        }
        Ok(None)
    }

    /// Everything to the disk, waiting for it (counted as a wait for the disk in `pace`).
    /// `Some(end)`: the segment is complete.
    pub(super) async fn finish(&mut self, pace: &mut Pace) -> Result<Option<u64>, Error> {
        let began = std::time::Instant::now();
        self.close();
        self.on_disk(true);
        let mut end = None;
        let done = loop {
            match self.wait().await {
                Ok(e) => end = e.or(end),
                Err(e) => break Err(e),
            }
            if self.queue.is_empty() {
                break Ok(end);
            }
            self.send();
        };
        self.on_disk(false);
        pace.waited(self.ctx, began.elapsed());
        done
    }

    /// The connection stands still for the disk, or is back from it: meanwhile it reads
    /// nothing, and isn't found silent for it (`Planner::disk_wait`).
    pub(super) fn on_disk(&self, waiting: bool) {
        self.ctx
            .shared
            .with_planner(|p| p.disk_wait(self.id, waiting));
    }

    /// `buf` joins the queue.
    pub(super) fn close(&mut self) {
        self.closed_at = std::time::Instant::now();
        if !self.buf.is_empty() {
            let batch = std::mem::take(&mut self.buf);
            debug_assert_eq!(batch.capacity(), BATCH, "a batch never grows");
            self.queued += batch.len() as u64;
            self.queue.push_back(batch);
        }
    }

    /// Start writing the queue's first batches, up to `WRITE_MAX` and half the connection's
    /// share of the memory (nothing else is being written): the other half takes what arrives
    /// meanwhile. Small writes keep the waits for a disk that sets the pace short and even. The
    /// batches go to the disk as they are, one after the other (no copy joins them).
    pub(super) fn send(&mut self) {
        debug_assert!(self.writing.is_none());
        let most = WRITE_MAX.min((hold_cap(self.ctx) / 2) as usize);
        let mut batches = Vec::new();
        let mut n = 0;
        while let Some(next) = self.queue.front()
            && (batches.is_empty() || n + next.len() <= most)
        {
            n += next.len();
            batches.extend(self.queue.pop_front());
        }
        if batches.is_empty() {
            return;
        }
        let n = n as u64;
        self.queued -= n;
        let count = batches.len();
        let (file, at) = (self.ctx.file.clone(), self.pos);
        let slow = self.ctx.opts.slow_disk.clone();
        let task = tokio::task::spawn_blocking(move || {
            let write = || write_batches(&file, at, &batches);
            match slow {
                Some(disk) => disk.write(n, write),
                None => write(),
            }
            .map(|()| batches)
        });
        self.writing = Some(Writing {
            task,
            bytes: n,
            batches: count,
        });
    }

    /// Wait for the write under way and commit it. `Some(end)`: the segment is complete.
    pub(super) async fn wait(&mut self) -> Result<Option<u64>, Error> {
        let Some(Writing { task, bytes: n, .. }) = self.writing.take() else {
            return Ok(None);
        };
        let written = task.await.expect("writer panicked");
        self.ctx.shared.held.fetch_sub(n, Ordering::Relaxed);
        // The written batches, emptied, take the next bytes (a few, within the connection's
        // share with what it holds; the rest are freed).
        let cap = hold_cap(self.ctx);
        for mut batch in written? {
            let kept = self.in_memory() + ((self.spare.len() + 1) * BATCH) as u64;
            if self.spare.len() < SPARE_MAX && kept <= cap {
                batch.clear();
                self.spare.push(batch);
            }
        }
        self.pos += n;
        self.ctx.shared.conn(self.id, |c| c.downloaded += n);
        Ok(self
            .ctx
            .shared
            .with_planner(|p| p.commit(self.id, self.pos)))
    }
}

impl Drop for Writer<'_> {
    /// Bytes that will never be written (an error ended the connection) are no longer held.
    fn drop(&mut self) {
        let left = self.pending();
        self.ctx.shared.held.fetch_sub(left, Ordering::Relaxed);
    }
}

/// How much memory a connection may fill while the disk takes its writes (`hold_budget`, shared
/// by the connections this download may open), counted as `Writer::in_memory` counts it: two
/// batches at least, one written and one filling.
pub(super) fn hold_cap(ctx: &Ctx) -> u64 {
    let connections = ctx
        .shared
        .wanted
        .get()
        .unwrap_or_else(|| ctx.opts.connections());
    (hold_budget(&ctx.shared) / u64::from(connections.max(1))).max(2 * BATCH as u64)
}

/// What the connections of a download may hold in memory now (#2449): the ceiling while a flush
/// holds every write (what arrives meanwhile is what the disk is behind by, and the flush only
/// starts when the ceiling covers it, `Synced::fits`), `HOLD_STEADY` otherwise.
pub(super) fn hold_budget(shared: &Shared) -> u64 {
    budget(
        shared.ceiling.load(Ordering::Relaxed),
        shared.flushing.load(Ordering::Relaxed),
    )
}

/// `hold_budget` with the ceiling `ceiling`, a flush running or not.
pub(super) fn budget(ceiling: u64, flushing: bool) -> u64 {
    if flushing {
        ceiling
    } else {
        ceiling.min(HOLD_STEADY)
    }
}

/// The most a download holds in memory (during a flush), `free` being the memory the computer
/// has free (`crate::ram`, `None` when the system can't say): `HOLD_MAX`, or `FREE_SHARE` of
/// what is free when that is less, never under `HOLD_STEADY`.
pub(super) fn hold_ceiling(free: Option<u64>) -> u64 {
    free.map_or(HOLD_MAX, |f| (f / FREE_SHARE).clamp(HOLD_STEADY, HOLD_MAX))
}

/// The memory a connection's bytes not yet written take: `writing` batches on their way to the
/// disk, `queued` ones waiting, and `filling`, the capacity of the one filling.
pub(super) fn in_memory(writing: usize, queued: usize, filling: usize) -> u64 {
    ((writing + queued) * BATCH + filling) as u64
}

/// One response's pace (`receive`): where a connection's speed comes from, for the list and for
/// the slow check alike.
pub(super) struct Pace {
    pub(super) started: std::time::Instant,
    pub(super) received: u64,
    /// The time the connection stood still for the disk (`Writer`): it wasn't reading the
    /// network then.
    pub(super) on_disk: Duration,
}

impl Pace {
    pub(super) fn new() -> Self {
        Pace {
            started: std::time::Instant::now(),
            received: 0,
            on_disk: Duration::ZERO,
        }
    }

    /// Bytes/s since the response began, every second counted: what the connection brought.
    /// The bytes the system kept for it while it stood still for the disk count over all the
    /// time they took to come, so reading them in a burst afterwards is not speed (#782).
    pub(super) fn speed(&self) -> u64 {
        rate(self.received, self.started.elapsed())
    }

    /// The time spent reading the network.
    pub(super) fn on_net(&self) -> Duration {
        self.started.elapsed().saturating_sub(self.on_disk)
    }

    /// Bytes/s while reading the network: for the slow check, so a wait for the disk never
    /// counts against a connection (#361). The burst after a wait makes it read high, which
    /// can keep a connection, never shed one.
    pub(super) fn net_speed(&self) -> u64 {
        rate(self.received, self.on_net())
    }

    /// The connection stood still `d` for the disk; a long wait tells the others (`disk_held`).
    pub(super) fn waited(&mut self, ctx: &Ctx, d: Duration) {
        self.on_disk += d;
        if d >= DISK_HELD {
            *ctx.shared.disk_held.lock().unwrap() = Some(std::time::Instant::now());
        }
    }
}

/// `bytes` over `d`, bytes/s (`u64::MAX` for no time at all: nothing is slower than that).
pub(super) fn rate(bytes: u64, d: Duration) -> u64 {
    let secs = d.as_secs_f64();
    if secs > 0.0 {
        (bytes as f64 / secs) as u64
    } else {
        u64::MAX
    }
}

/// Remember the speed of a response that ran long enough (`BEST_AFTER`, 256 KiB) to say what
/// this server can do over one connection, and what the connections bring together.
pub(super) fn note_best(ctx: &Ctx, pace: &Pace) {
    if let Some(speed) = yardstick(pace.received, pace.started.elapsed()) {
        ctx.shared.best_speed.fetch_max(speed, Ordering::Relaxed);
    }
    note_link(&ctx.shared);
}

/// Whether slow and stalled connections are acted on (`should_shed`, a
/// stall in `receive`). Never while a speed limit makes connections slow on purpose, nor under
/// `request_cap`: each request ends soon by itself, and the server's pace varies from one to the
/// next (YouTube's, #769: reconnecting cost more than it won).
pub(super) fn minds_slowness(ctx: &Ctx) -> bool {
    let limited = ctx.shared.limiter.get().is_some()
        || ctx.opts.global.as_ref().is_some_and(|g| g.get().is_some());
    !limited && ctx.opts.cap().is_none()
}

/// What a download's connections receive together, window by window (`LINK_WINDOW`).
#[derive(Debug, Default)]
pub(super) struct LinkMeter {
    /// Where the window under way began: when, and the bytes received by then.
    pub(super) since: Option<(std::time::Instant, u64)>,
    /// The most the connections brought together in one window, bytes/s.
    pub(super) best: u64,
}

/// Close the link's window once it is `LINK_WINDOW` old, and keep its speed if it is the best.
/// Not a window in which a connection stood still for the disk (`disk_held`), nor the one after:
/// what the system kept for the connections meanwhile came in a burst once the disk let them
/// read again, faster than the link (#782).
pub(super) fn note_link(shared: &Shared) {
    let now = std::time::Instant::now();
    let total = shared.received.load(Ordering::Relaxed);
    let held = *shared.disk_held.lock().unwrap();
    let mut m = shared.link.lock().unwrap();
    let Some((since, then)) = m.since else {
        m.since = Some((now, total));
        return;
    };
    let took = now.saturating_duration_since(since);
    if took < LINK_WINDOW {
        return;
    }
    let disk = held.is_some_and(|t| now.saturating_duration_since(t) < took + LINK_WINDOW);
    if !disk {
        m.best = m.best.max(rate(total.saturating_sub(then), took));
    }
    m.since = Some((now, total));
}

/// What one connection of this download can do, the bar `too_slow` measures connections
/// against: the best speed one connection sustained (`one`), but never more than its share of
/// the best the connections brought together (`link`) among the `receiving` ones. A first
/// connection alone on the line takes all of it, and once the others join each gets a part:
/// measured against that first speed every one of them read as slow, and they were reconnected
/// together every few seconds, a dip in the speed each time (#896, found by mhmdeve). Where each
/// connection has a speed of its own (a server that caps each one), the share is above it and
/// the bar stays that speed.
///
/// The link carried at least what one connection brought (`one`), so it is never measured at
/// less: the windows in which a connection stood still for the disk don't count (`note_link`),
/// and when the disk set the pace through every window of a download's fast part, the first
/// window that counted was its end's, where only the crawling connections were left. The link
/// then read a few KB/s, the bar their own pace, and a crawling connection held a last piece
/// too small to split for a minute instead of reconnecting (seen on busy test machines).
pub(super) fn shed_bar(one: u64, link: u64, receiving: usize) -> u64 {
    if link == 0 {
        return one;
    }
    one.min(link.max(one) / receiving.max(1) as u64)
}

/// The speed a response of `received` bytes in `elapsed` (all of its time, the disk's waits
/// too) sets as what one connection can do, if it says so yet. Over all its time, never its
/// time on the network only: a connection that stood still for the disk reads what the system
/// kept for it meanwhile in a few milliseconds, and that burst once raised the bar so high
/// that every connection fell under it and was shed, all at once (#782).
pub(super) fn yardstick(received: u64, elapsed: Duration) -> Option<u64> {
    (received >= 256 * 1024 && elapsed >= BEST_AFTER).then(|| rate(received, elapsed))
}

/// Whether a connection stood still for the disk within `SHED_GRACE` (`disk_held`): the disk sets
/// the pace, and a connection silent meanwhile isn't stalled on the network. Once a backlog is
/// held to `HOLD_STEADY` again after a flush (#2449), connections write it out while they claim
/// little, the others receive, and #2400's stall check reconnected them (1 or 2 in
/// `a_slow_disk_does_not_stop_the_transfer`, and the disk model's downloads stood still).
pub(super) fn disk_sets_the_pace(ctx: &Ctx) -> bool {
    ctx.shared
        .disk_held
        .lock()
        .unwrap()
        .is_some_and(|t| t.elapsed() < SHED_GRACE)
}

/// Whether connection `id` should reconnect (`too_slow`), its next byte `at`; never unless
/// `minds_slowness`.
pub(super) fn should_shed(ctx: &Ctx, id: WorkerId, pace: &Pace, at: u64) -> bool {
    if !minds_slowness(ctx) {
        return false;
    }
    let held = ctx.shared.disk_held.lock().unwrap().map(|t| t.elapsed());
    let one = ctx.shared.best_speed.load(Ordering::Relaxed);
    let link = ctx.shared.link.lock().unwrap().best;
    let (left, receiving) = ctx
        .shared
        .with_planner(|p| (p.room(id, at).unwrap_or(0), p.receiving_workers()));
    too_slow(
        pace.net_speed(),
        pace.on_net(),
        shed_bar(one, link, receiving),
        left,
        held,
    )
}

/// A connection at `speed` over `on_net` of reading the network, with `left` bytes of its
/// segment ahead, is slow enough to reconnect: far slower than `best`, what one connection of
/// this download can do (`shed_bar`; comparing with the others now fails once they are all
/// stuck on slow paths),
/// with a lot left at its pace. Not while the disk sets the pace (`held`: a connection last
/// stood still for it that long ago, #782): the connections' speeds then say what the disk
/// lets through, a new connection would wait for the same disk, and the ones that waited
/// restart slowly (their sender saw a closed window).
pub(super) fn too_slow(
    speed: u64,
    on_net: Duration,
    best: u64,
    left: u64,
    held: Option<Duration>,
) -> bool {
    if on_net < SHED_GRACE || held.is_some_and(|ago| ago < SHED_GRACE) {
        return false;
    }
    speed.saturating_mul(SHED_RATIO) < best
        && left as f64 / speed.max(1) as f64 > SHED_LEFT.as_secs_f64()
}

/// Servers without range support: one connection, written in order. Returns the size.
///
/// An answer that says no length ends where it is on [`Download::keep`] (#1780), its last
/// chunk received written first: what arrived is the file.
pub(super) async fn single_stream(
    mut body: Body,
    file: &Arc<File>,
    shared: &Arc<Shared>,
    global: Option<&Limiter>,
    cancel: &CancellationToken,
) -> Result<u64, Error> {
    shared.conn(0, |c| c.status = ConnStatus::Receiving);
    let expected = body.len();
    let endless = expected.is_none();
    let mut pos = 0u64;
    loop {
        let next = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(Error::Cancelled),
            _ = shared.keep.cancelled(), if endless => {
                // Nothing arrived yet (`Download::keep` asks only once something has): nothing
                // to keep, stopped as Pause stops it.
                if pos == 0 {
                    return Err(Error::Cancelled);
                }
                shared.kept.store(true, Ordering::Relaxed);
                shared.event(format!("Stopped and kept what arrived: {}", disk::human(pos)));
                break;
            }
            n = body.chunk() => n,
        };
        let Some(chunk) = next? else { break };
        // Stop ends a limiter's wait too (under a low limit it is seconds long); so does Stop
        // and keep, the chunk received still written.
        let paid = shared.limiter.pay(global, chunk.len() as u64);
        tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(Error::Cancelled),
            _ = shared.keep.cancelled(), if endless => {}
            _ = paid => {}
        }
        let (f, at, n) = (file.clone(), pos, chunk.len() as u64);
        tokio::task::spawn_blocking(move || write_all_at(&f, at, &chunk))
            .await
            .expect("writer panicked")?;
        pos += n;
        let mut v = shared.view.lock().unwrap();
        v.downloaded = pos;
        if let Some(c) = v.connections.first_mut() {
            c.downloaded = pos;
        }
    }
    if expected.is_some_and(|e| e != pos) {
        return Err(Error::ShortBody);
    }
    shared.conn(0, ConnView::finish);
    Ok(pos)
}

pub(super) fn read_at(file: &File, mut at: u64, len: usize) -> io::Result<Vec<u8>> {
    let mut buf = vec![0u8; len];
    let mut got = 0;
    while got < len {
        let n = std::os::windows::fs::FileExt::seek_read(file, &mut buf[got..], at)?;
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        got += n;
        at += n as u64;
    }
    Ok(buf)
}

/// `batches` one after the other into `file` from `at`.
pub(super) fn write_batches(file: &File, mut at: u64, batches: &[Vec<u8>]) -> io::Result<()> {
    for b in batches {
        write_all_at(file, at, b)?;
        at += b.len() as u64;
    }
    Ok(())
}

pub(super) fn write_all_at(file: &File, mut at: u64, mut data: &[u8]) -> io::Result<()> {
    while !data.is_empty() {
        let n = std::os::windows::fs::FileExt::seek_write(file, data, at)?;
        if n == 0 {
            return Err(io::ErrorKind::WriteZero.into());
        }
        at += n as u64;
        data = &data[n..];
    }
    Ok(())
}

/// `Content-Range: bytes a-b/total` → `(a, b, total)`; `total` is `None` for `*`.
pub(crate) fn parse_content_range(h: &HeaderMap) -> Result<(u64, u64, Option<u64>), Error> {
    let raw = h
        .get(header::CONTENT_RANGE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let bad = || Error::BadRange(raw.to_owned());
    let rest = raw.strip_prefix("bytes ").ok_or_else(bad)?;
    let (range, total) = rest.split_once('/').ok_or_else(bad)?;
    let (a, b) = range.split_once('-').ok_or_else(bad)?;
    let a = a.trim().parse().map_err(|_| bad())?;
    let b = b.trim().parse().map_err(|_| bad())?;
    let total = match total.trim() {
        "*" => None,
        t => Some(t.parse().map_err(|_| bad())?),
    };
    Ok((a, b, total))
}

/// `Retry-After`: delay in seconds, or an HTTP date.
pub(crate) fn retry_after(h: &HeaderMap) -> Option<Duration> {
    let v = h.get(header::RETRY_AFTER)?.to_str().ok()?.trim();
    if let Ok(secs) = v.parse::<u64>() {
        return Some(Duration::from_secs(secs));
    }
    let when = httpdate::parse_http_date(v).ok()?;
    Some(
        when.duration_since(std::time::SystemTime::now())
            .unwrap_or_default(),
    )
}

pub(crate) async fn cancellable<T>(
    cancel: &CancellationToken,
    fut: impl Future<Output = Result<T, Error>>,
) -> Result<T, Error> {
    tokio::select! {
        _ = cancel.cancelled() => Err(Error::Cancelled),
        r = fut => r,
    }
}

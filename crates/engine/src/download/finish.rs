//! Resuming, checking and decoding the part file, and finishing it into place.

#[allow(unused_imports)]
use super::*;

pub(super) async fn run_resume(
    saved: ResumeState,
    state_file: PathBuf,
    mut headers: HeaderMap,
    opts: Options,
    shared: Arc<Shared>,
    cancel: CancellationToken,
) -> Result<Outcome, Error> {
    let mut opts = opts.with_jar();
    if saved.asked_as_mdm
        && let Some(agent) = opts.agent_fallback.take()
    {
        opts.user_agent = agent;
    }
    // Only CDM's own name got past the site's bot check (#1422), for this download or for its
    // site earlier this session: it goes on under it.
    if !saved.browser_like
        && (saved.asked_as_own || crate::agent::own_for(&saved.url))
        && let Some(own) = own_agent(&opts, &headers)
    {
        shared.event(
            "Going on under Custom Download Manager's own name, as the site's bot check asked",
        );
        opts = speaking_own(&opts, own);
    }
    // #1660: its host refused the link over one IP family and answered over the other: this
    // run asks over that one too.
    if let (Some(v4), Some(host)) = (saved.ipv4, saved.final_url.host_str()) {
        opts.keep_family(host, v4);
        shared.event(format!(
            "Going on over {}: {host} refused the link over {}",
            family_name(v4),
            family_name(!v4)
        ));
    }
    // Its server serves the file in pieces only; it is asked so again.
    if opts.request_cap.is_none() {
        opts.request_cap = saved.request_cap;
    }
    shared.start_limit(opts.speed_limit);
    let bad = |what: &str| Error::BadState(format!("{}: {what}", state_file.display()));
    if state_file != state_path(&saved.dest) {
        return Err(bad("does not belong to the file it names"));
    }
    // Stopped a moment ago and still saving (#1328): it goes on from the state saved last.
    let saved = match after_settling(&Destination::File(saved.dest.clone()), &cancel).await? {
        true => ResumeState::load(&state_file).map_err(Error::BadState)?,
        false => saved,
    };
    if state_file != state_path(&saved.dest) {
        return Err(bad("does not belong to the file it names"));
    }
    let _reservation =
        naming::reserve(&saved.dest).ok_or_else(|| Error::InUse(saved.dest.clone()))?;
    let part = naming::part_path(&saved.dest);
    // A crash between the final rename and removing the state file: the download is complete.
    if !part.exists() && std::fs::metadata(&saved.dest).is_ok_and(|m| m.len() == saved.size) {
        let _ = std::fs::remove_file(&state_file);
        shared.set_state(State::Completing);
        return Ok(Outcome {
            path: saved.dest.clone(),
            size: saved.size,
            checksum_warning: None,
            size_unchecked: false,
        });
    }
    // Signed links from a redirect expire: ask the original address again for today's target
    // (it must still be the same file), else keep the stored one.
    let as_get = AsGet::default();
    let seen = shared.seen.get_or_init(Default::default).clone();
    let client = client(&opts, &saved.url, &as_get, &seen)?;
    // Only the browser-like connection got past the site's bot check (#668): it goes on with
    // it, at the address it had (CDM's own connection would be refused); its first connection
    // asks for its part before the others follow (`wait_for_ranges`).
    // So does one whose site rule asks for it (#1778).
    let browser_like = saved.browser_like || opts.browser_first && opts.post.is_none();
    let browser = match browser_like && crate::browserlike::AVAILABLE {
        true => Some(Arc::new(crate::browserlike::Browser::new(
            &opts,
            &saved.final_url,
            &headers,
        )?)),
        false => None,
    };
    if browser.is_some() {
        shared.event(if saved.browser_like {
            "Going on the way a browser connects, as the site's bot check asked"
        } else {
            "Going on the way a browser connects, as its site rule says"
        });
    }
    // Through a service account (#44), the service is asked for today's link even when the
    // state holds none of its links (the download went directly until now).
    let refreshed =
        if browser.is_none() && (saved.url != saved.final_url || opts.unlocker.is_some()) {
            let post = opts.post.as_ref();
            let agent = opts.site_agent();
            refresh_final_url(
                &client,
                &saved.url,
                &headers,
                post,
                agent,
                saved.size,
                &cancel,
                opts.unlocker.as_ref(),
                &shared,
                opts.cookie_jar.as_deref(),
            )
            .await
        } else {
            None
        };
    // A POST download's target is asked with GET when its redirects turned it into one.
    let (url, final_get, refreshed_headers) = match refreshed {
        Some((url, h)) => (url.clone(), as_get.contains(&url), Some(h)),
        None => (saved.final_url.clone(), saved.final_get, None),
    };
    let origin = origin_of(
        &saved.url,
        &headers,
        &url,
        browser.is_some(),
        &pages_of(&opts, &headers),
    );
    // Credentials stay with the host they were given for (the refresh's own way there scoped
    // them as it went).
    headers = refreshed_headers.unwrap_or_else(|| scoped_headers(&headers, &saved.url, &url));
    let post = post_for(&opts, final_get, &mut headers);
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&part)
        .map_err(|e| bad(&format!("part file: {e}")))?;
    if file.metadata()?.len() != saved.size {
        return Err(bad("part file has the wrong size"));
    }
    // FTP: the server's size and modification time must still be those of the data on disk.
    let ftp = if crate::ftp::is_ftp(&url) {
        let site = Arc::new(crate::ftp::Site::new(&url, &headers, &opts)?);
        match cancellable(&cancel, site.check()).await {
            Ok(facts) => {
                let modified = facts.modified.map(httpdate::fmt_http_date);
                let time_changed = modified.is_some()
                    && saved.validators.last_modified.is_some()
                    && modified != saved.validators.last_modified;
                if time_changed || facts.size.is_some_and(|n| n != saved.size) {
                    return Err(Error::FileChanged);
                }
            }
            // Not answering now: the connections retry, and each checks its overlap.
            Err(e) if e.transient() => {}
            Err(e) => return Err(enrich_cert(e, &seen)),
        }
        Some(site)
    } else {
        None
    };
    shared.event(format!(
        "Resuming: {} of {} on disk, from {}",
        disk::human(saved.downloaded()),
        disk::human(saved.size),
        url.host_str().unwrap_or("?"),
    ));
    let mut planner = Planner::resume(saved.size, opts.min_split, &saved.segments)
        .map_err(|_| bad("segments do not cover the file"))?;
    // Until the first answer says how long the server takes (`Ctx::answered_in`).
    planner.set_preempt_after(PREEMPT_MIN);
    planner.set_sequential(shared.sequential.load(Ordering::Relaxed));
    *shared.planner.lock().unwrap() = Some(planner);
    {
        let mut v = shared.view.lock().unwrap();
        v.state = State::Downloading;
        v.file = Some(saved.dest.clone());
        v.size = Some(saved.size);
        v.resumable = Some(true);
    }
    let file = Arc::new(file);
    let (dest, size) = (saved.dest.clone(), saved.size);
    let checksum = opts.checksum.clone().or_else(|| saved.checksum.clone());
    // Given again by whoever resumes, as the headers are: not in the resume state.
    let replace = opts.replace_existing;
    let web_page_ok = expects_web_page(&dest, saved.content_type.as_deref());
    // #2643: compressed for the way when it was first served: uncompressed once every byte is in.
    take_coding(&shared, &saved_coding(&saved), &dest);
    // The server's type for it then stands for the browser's (#701).
    let never_page = never_a_page(
        saved.content_type.as_deref(),
        &dest.file_name().unwrap_or_default().to_string_lossy(),
    );
    let ctx = Arc::new(Ctx {
        client,
        validators: Mutex::new(saved.validators.clone()),
        // A POST's ranges may never have been tried (it came on one connection): one
        // connection asks first, the others follow its 206. So does the browser-like
        // connection's (#668), which may have come on one connection too.
        wait_for_ranges: (post.is_some() || browser.is_some()) && ftp.is_none(),
        target: Mutex::new(Target {
            url,
            headers,
            post,
            generation: 0,
        }),
        origin,
        refreshed: Default::default(),
        answered: Default::default(),
        size,
        file: file.clone(),
        opts,
        shared: shared.clone(),
        cancel: cancel.child_token(),
        stop: cancel.clone(),
        // Ranges worked before: a 200 now is a changed file or a range-less edge.
        ranges: AtomicU8::new(RANGES_YES),
        advertised: true,
        range_answered: Default::default(),
        digest_learned: Default::default(),
        vetting: Default::default(),
        as_get,
        web_page_ok,
        never_page,
        ftp,
        browser,
        answer_time_unknown: AtomicBool::new(true),
    });
    segmented(ctx, saved, None).await?;
    verify_part(&shared, &dest, checksum.as_ref()).await?;
    let (file, size) = decode_part(&shared, file, &dest, size, checksum.as_ref()).await?;
    finish(&shared, file, &dest, size, replace)
}

/// Follow the original address again (with its own headers, and a POST download's body) as the
/// first request did (`get`: redirects, waiting pages, a site's own steps) and return where it
/// leads now, if that is still the same file: a ranged answer with the saved size; with the
/// headers to go on with there. None keeps the stored address (no redirect any more, a different
/// file, or the site is unreachable).
#[allow(clippy::too_many_arguments)]
pub(super) async fn refresh_final_url(
    client: &Client,
    origin: &Url,
    headers: &HeaderMap,
    post: Option<&Bytes>,
    site_agent: bool,
    size: u64,
    cancel: &CancellationToken,
    unlocker: Option<&Arc<dyn crate::unlock::Unlocker>>,
    shared: &Shared,
    jar: Option<&crate::cookies::CookieJar>,
) -> Option<(Url, HeaderMap)> {
    // Through a service account (#44): the service gives today's direct link (the host's link
    // itself leads to its web page); the host's cookies and logins stay with the host.
    let unlocked = match unlocker.filter(|_| post.is_none()) {
        Some(u) => unlock_noted(u, origin, Some(shared), cancel)
            .await
            .ok()
            .flatten(),
        None => None,
    };
    let (target, mut asked) = match &unlocked {
        Some(u) => (u.url.clone(), u.headers.clone()),
        None => (origin.clone(), headers.clone()),
    };
    asked.insert(header::RANGE, HeaderValue::from_static("bytes=0-0"));
    let (resp, mut headers, _) = get(client, target, asked, post, site_agent, false, jar, cancel)
        .await
        .ok()?;
    headers.remove(header::RANGE);
    if resp.status() != StatusCode::PARTIAL_CONTENT {
        return None;
    }
    let (_, _, total) = parse_content_range(resp.headers()).ok()?;
    let url = resp.url().clone();
    if total != Some(size) {
        return None;
    }
    // Read to its end (one byte), the connection goes back to the pool, where a connection that
    // asks for its part after it has gone back takes it rather than opening one more (two round
    // trips to a far server, #1328).
    let mut resp = resp;
    let mut read = 0;
    while read < PAGE_SNIFF_BYTES
        && let Ok(Some(chunk)) = cancellable(cancel, async { Ok(resp.chunk().await?) }).await
    {
        read += chunk.len();
    }
    Some((url, headers))
}

/// Check the finished part file against `hash`, as [`check_part`] does. A file sent compressed
/// (#2643) is checked now against the server's own hash only, which is of the bytes as sent; the
/// user's or a published one is of the file itself, checked once it is uncompressed
/// ([`decode_part`]).
pub(super) async fn verify_part(
    shared: &Shared,
    dest: &Path,
    hash: Option<&crate::verify::Hash>,
) -> Result<(), Error> {
    let after_decoding = hash.is_some_and(crate::verify::Hash::binding)
        && !shared.decode.lock().unwrap().is_empty()
        && !shared.kept.load(Ordering::Relaxed);
    if after_decoding {
        shared.every_byte_in();
        return Ok(());
    }
    check_part(shared, dest, hash).await
}

/// Check the finished part file against `hash` (at most two files at once: it reads them
/// whole). No hash, nothing to do. A file that doesn't match a hash the user gave or the site
/// published fails ([`Error::ChecksumMismatch`]); one that doesn't match the server's own
/// announcement goes on to complete, with a warning (#2064, [`Snapshot::checksum_warning`]).
pub(super) async fn check_part(
    shared: &Shared,
    dest: &Path,
    hash: Option<&crate::verify::Hash>,
) -> Result<(), Error> {
    static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
    shared.every_byte_in();
    let Some(hash) = hash.cloned() else {
        return Ok(());
    };
    // Stopped and kept (#1780): the part of the stream that arrived, never what a checksum
    // was given for.
    if shared.kept.load(Ordering::Relaxed) {
        shared.event("Not checked against its checksum: stopped and kept before its end");
        return Ok(());
    }
    shared.set_state(State::Verifying);
    let _slot = SLOTS.acquire().await.map_err(|_| Error::Cancelled)?;
    let part = naming::part_path(dest);
    let (algo, binding) = (hash.algo, hash.binding());
    // Counted as it reads (#736): the progress window and the list show how far it is.
    let checked = shared.checked.clone();
    checked.store(0, Ordering::Relaxed);
    let ok =
        tokio::task::spawn_blocking(move || crate::verify::matches_counted(&part, &hash, &checked))
            .await
            .expect("verifier panicked")?;
    if ok {
        shared.event(format!("Checksum verified ({})", algo.name()));
        Ok(())
    } else if binding {
        Err(Error::ChecksumMismatch(algo.name()))
    } else {
        // The server's own: it may be of the object as stored (encoded, #2064), not of what it
        // sent. IDM checks none; the file is kept, and the download says so.
        shared.event(format!(
            "Downloaded, but the server's {} checksum didn't match; the file may still be fine",
            algo.name()
        ));
        shared.view.lock().unwrap().checksum_warning = Some(algo);
        Ok(())
    }
}

/// The content codings of a download's answer with headers `h`, saved as `dest`, as
/// `coding::plan` takes them (#2643): what [`decode_part`] undoes once every byte is in, said in
/// its log.
pub(super) fn take_coding(shared: &Shared, h: &HeaderMap, dest: &Path) {
    use crate::coding::Plan;
    let name = dest
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let decode = match crate::coding::plan(h, &name) {
        Plan::Plain => Vec::new(),
        Plan::Decode(list) => {
            shared.event(format!(
                "The server sends the file compressed ({}): it is uncompressed once it has arrived",
                coding_names(&list)
            ));
            list
        }
        Plan::Compressed(c) => {
            shared.event(format!(
                "The server sends it as {}, and the file is itself compressed so: saved as it comes",
                c.name()
            ));
            Vec::new()
        }
        Plan::Unknown(sent) => {
            shared.event(format!(
                "The server sends it with a content coding Custom Download Manager doesn't know \
                 ({sent}): saved as it comes, which may not be the file itself"
            ));
            Vec::new()
        }
    };
    *shared.decode.lock().unwrap() = decode;
}

/// `Content-Encoding` as an answer sends it (its lines joined), for the resume state.
pub(super) fn content_encoding(h: &HeaderMap) -> Option<String> {
    let all: Vec<String> = h
        .get_all(header::CONTENT_ENCODING)
        .iter()
        .map(|v| String::from_utf8_lossy(v.as_bytes()).trim().to_owned())
        .filter(|v| !v.is_empty())
        .collect();
    (!all.is_empty()).then(|| all.join(", "))
}

/// The headers of a resumed download's first answer that decide its coding (`take_coding`): its
/// `Content-Encoding` and `Content-Type`, as its resume state kept them.
pub(super) fn saved_coding(saved: &ResumeState) -> HeaderMap {
    let mut h = HeaderMap::new();
    let mut put = |name: header::HeaderName, v: Option<&str>| {
        if let Some(v) = v.and_then(|v| HeaderValue::from_str(v).ok()) {
            h.insert(name, v);
        }
    };
    put(header::CONTENT_ENCODING, saved.content_encoding.as_deref());
    put(header::CONTENT_TYPE, saved.content_type.as_deref());
    h
}

pub(super) fn coding_names(list: &[crate::coding::Coding]) -> String {
    list.iter().map(|c| c.name()).collect::<Vec<_>>().join(", ")
}

/// Undo the content codings the file was sent with (#2643, `Shared::decode`), once every byte is
/// in and checked against the server's own hash (of the bytes as sent): the part file becomes the
/// file itself, the download's size the decoded one, and a hash the user gave (or a published
/// one) is checked on it. A file sent as it is goes on as it is. A part that doesn't uncompress
/// fails the download ([`Error::Undecodable`]) and stays as it came.
pub(super) async fn decode_part(
    shared: &Shared,
    file: Arc<File>,
    dest: &Path,
    size: u64,
    hash: Option<&crate::verify::Hash>,
) -> Result<(Arc<File>, u64), Error> {
    let codings = shared.decode.lock().unwrap().clone();
    if codings.is_empty() {
        return Ok((file, size));
    }
    // Stopped and kept (#1780): the start of a stream, which can't be whole.
    if shared.kept.load(Ordering::Relaxed) {
        shared.event("Not uncompressed: stopped and kept before its end");
        return Ok((file, size));
    }
    shared.set_state(State::Completing);
    let file = Arc::try_unwrap(file).map_err(|_| io::Error::other("part file still in use"))?;
    file.set_len(size)?;
    file.sync_all()?;
    drop(file);
    let part = naming::part_path(dest);
    let temp = {
        let mut t = part.clone().into_os_string();
        t.push(".decoding");
        PathBuf::from(t)
    };
    let read = shared.checked.clone();
    read.store(0, Ordering::Relaxed);
    let job = (part.clone(), temp.clone(), codings.clone());
    let decoded = tokio::task::spawn_blocking(move || {
        crate::coding::decode_file(&job.0, &job.1, &job.2, &read)
    })
    .await
    .expect("decoder panicked");
    let decoded = match decoded {
        Ok(d) => d,
        Err(e) => {
            let _ = std::fs::remove_file(&temp);
            return Err(match e {
                crate::coding::DecodeError::Io(e) => e.into(),
                crate::coding::DecodeError::Data(coding, detail) => {
                    Error::Undecodable { coding, detail }
                }
            });
        }
    };
    // The file itself in the part's place (a rename replaces a file on every system).
    let renamed = craft_atomic::retry_rename(craft_atomic::RenameRetry::platform(), || {
        std::fs::rename(&temp, &part)
    });
    if let Err(e) = renamed {
        let _ = std::fs::remove_file(&temp);
        return Err(e.into());
    }
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&part)?;
    shared.event(format!(
        "Uncompressed ({}): {} from the {} that arrived",
        coding_names(&codings),
        disk::human(decoded.size),
        disk::human(size)
    ));
    if decoded.trailing > 0 {
        shared.event(format!(
            "Left out {} after the end of the compressed data",
            disk::human(decoded.trailing)
        ));
    }
    // Its size is the file's now, not the bytes the server counted.
    *shared.planner.lock().unwrap() = None;
    {
        let mut v = shared.view.lock().unwrap();
        v.size = Some(decoded.size);
        v.downloaded = decoded.size;
        v.segments.clear();
    }
    if let Some(hash) = hash.filter(|h| h.binding()) {
        check_part(shared, dest, Some(hash)).await?;
    }
    Ok((Arc::new(file), decoded.size))
}

/// Flush and rename the part file to its final name. With `replace` (`Options::replace_existing`)
/// a file at `dest` is replaced now, as the download completes. With `keep`.
pub(super) fn finish(
    shared: &Shared,
    file: Arc<File>,
    dest: &Path,
    size: u64,
    replace: bool,
) -> Result<Outcome, Error> {
    shared.every_byte_in();
    shared.set_state(State::Completing);
    let file = Arc::try_unwrap(file).map_err(|_| io::Error::other("part file still in use"))?;
    file.set_len(size)?;
    // Every byte is written: a normal file again (nothing left to allocate).
    if size >= sparse::MIN_SIZE {
        sparse::set(&file, false);
    }
    file.sync_all()?;
    drop(file);
    let part = naming::part_path(dest);
    let original = dest;
    let numbered = || {
        let dir = original.parent().unwrap_or(Path::new("."));
        let name = original
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("download");
        naming::unique_path(dir, name)
    };
    let rename = |to: &Path| finish_part(&part, to);
    let dest = match final_place(dest, replace) {
        Final::Free => {
            rename(dest)?;
            dest.to_owned()
        }
        // The user chose to replace it (`Options::replace_existing`): renamed over it (on every
        // system `rename` replaces a file). One that can't be (open in another program,
        // read-only) is kept: the download is saved beside it, numbered.
        Final::Replace => match rename(dest) {
            Ok(()) => {
                shared.event(format!("Replaced the file that was at {}", dest.display()));
                dest.to_owned()
            }
            Err(e) => {
                let other = numbered();
                shared.event(format!(
                    "Could not replace {} ({e}): saved as {}",
                    dest.display(),
                    other.display()
                ));
                rename(&other)?;
                other
            }
        },
        // Never replace a file that appeared at the destination meanwhile (rename replaces on
        // Windows): take the next free numbered name instead.
        Final::Numbered => {
            let other = numbered();
            rename(&other)?;
            other
        }
    };
    let state = state_path(original);
    let _ = std::fs::remove_file(state);
    let checksum_warning = shared.view.lock().unwrap().checksum_warning;
    Ok(Outcome {
        path: dest,
        size,
        checksum_warning,
        size_unchecked: false,
    })
}

/// `part` renamed to `to`, tried again while an antivirus scanner or an indexer briefly holds it
/// (Windows). A program that keeps it open and won't let it be renamed (a video player Preview
/// opened it in, #1682) doesn't fail the finished download: `to` becomes a second name of the
/// data (a copy where the drive has no hard links: FAT32, exFAT), and `part` goes when it can
/// (the app removes it once the program lets go).
pub(super) fn finish_part(part: &Path, to: &Path) -> io::Result<()> {
    let renamed = craft_atomic::retry_rename(craft_atomic::RenameRetry::platform(), || {
        std::fs::rename(part, to)
    });
    match renamed {
        // ERROR_SHARING_VIOLATION
        Err(e) if e.raw_os_error() == Some(32) && !to.exists() => {
            if std::fs::hard_link(part, to).is_err()
                && let Err(c) = std::fs::copy(part, to)
            {
                let _ = std::fs::remove_file(to);
                return Err(c);
            }
            let _ = std::fs::remove_file(part);
            Ok(())
        }
        r => r,
    }
}

/// Whether a new download to `dest` may replace the file at its place
/// ([`Options::replace_existing`]): never one the server names in a folder.
pub(super) fn replaces(dest: &Destination, opts: &Options) -> bool {
    opts.replace_existing && !matches!(dest, Destination::Dir(_))
}

/// What a finished download's part file becomes ([`final_place`]).
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Final {
    /// Nothing is at its name: it takes it.
    Free,
    /// A file is there that the user chose to replace (`Options::replace_existing`).
    Replace,
    /// Something is there that it may not replace: the next free numbered name.
    Numbered,
}

/// Where a download finishing at `dest` goes, `replace` being `Options::replace_existing`. A
/// folder at that name is never replaced.
pub(super) fn final_place(dest: &Path, replace: bool) -> Final {
    if !dest.exists() {
        Final::Free
    } else if replace && !dest.is_dir() {
        Final::Replace
    } else {
        Final::Numbered
    }
}

/// Run the connections with the resume state saved every `save_interval`, and once more when
/// they stop. The state file is removed when the download completes.
pub(super) async fn segmented(
    ctx: Arc<Ctx>,
    mut saved: ResumeState,
    first: Option<Body>,
) -> Result<(), Error> {
    let path = state_path(&saved.dest);
    let dest = saved.dest.clone();
    let mut synced = Synced {
        at: std::time::Instant::now(),
        bytes: saved.downloaded(),
        took: Duration::ZERO,
        covered: 0,
    };
    let interval = ctx.opts.save_interval;
    ctx.shared
        .ceiling
        .store(hold_ceiling(crate::ram::available()), Ordering::Relaxed);
    // Asked to stop while the connections ran (`Shared::stopping`).
    let mut told = false;
    let result = {
        // Saves until told to stop or a save fails (resolving to that error). It stops only
        // between saves: a save's blocking write can't be cancelled, so dropping the saver
        // mid-save would leave that write running after the download has returned, writing a
        // stale state file next to a finished or already resumed download (#106).
        let stop = CancellationToken::new();
        let saver = async {
            // The state as the connections start, beside them: a resume's first request no
            // longer waits for a write to the disk (#1328).
            if let Err(e) = save_state(&ctx, &mut saved, &path, &mut synced, true).await {
                return Some(e);
            }
            loop {
                tokio::select! {
                    () = tokio::time::sleep(interval) => {}
                    () = stop.cancelled() => return None,
                }
                if let Err(e) = save_state(&ctx, &mut saved, &path, &mut synced, false).await {
                    return Some(e);
                }
            }
        };
        let supervisor = supervise(ctx.clone(), first);
        tokio::pin!(saver, supervisor);
        loop {
            tokio::select! {
                r = &mut supervisor => {
                    // The connections stopped: let a save under way finish. Its error, if any,
                    // is the final save's to report (it writes the same file, forced, below).
                    stop.cancel();
                    let _ = saver.as_mut().await;
                    break r;
                }
                e = &mut saver => {
                    // The connections are stopped and waited for, as every stop does (#201).
                    ctx.cancel.cancel();
                    let _ = supervisor.as_mut().await;
                    break Err(e.expect("the saver only stops when told to"));
                }
                // Paused or stopped (#1328): the download says so as its connections close, not
                // once a disk slower than the network has taken what they received and the
                // state (a flush under way, then the last one: over a minute, measured).
                () = ctx.stop.cancelled(), if !told => {
                    told = true;
                    ctx.shared.stopping(&dest);
                }
            }
        }
    };
    match &result {
        // Not resumable on one connection: the state is useless.
        Err(Error::NoRanges) => {
            let _ = std::fs::remove_file(&path);
        }
        // Complete: the final state stays until `finish` has renamed the part file, so a
        // crash in between still resumes (to an immediate rename).
        Ok(()) | Err(_) => save_state(&ctx, &mut saved, &path, &mut synced, true).await?,
    }
    // Said stopped, it stays stopped, even when its last bytes came in meanwhile: the next start
    // finds every byte in, checks and names the file (#1328).
    if told && result.is_ok() {
        return Err(Error::Cancelled);
    }
    result
}

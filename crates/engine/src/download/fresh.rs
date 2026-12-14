//! A download from the start, over HTTP or FTP.

#[allow(unused_imports)]
use super::*;

pub(super) async fn run_fresh(
    req: Request,
    opts: Options,
    shared: Arc<Shared>,
    cancel: CancellationToken,
    kept: Option<KeptAnswer>,
) -> Result<Outcome, Error> {
    // The cookie jar of the look whose answer it goes on with (#1540), else its own.
    let mut opts = match kept.as_ref().and_then(|k| k.jar.clone()) {
        Some(jar) => Options {
            cookie_jar: Some(jar),
            ..opts
        },
        None => opts.with_jar(),
    };
    // The first request had to give up the browser's User-Agent (#372).
    let mut asked_as_mdm = false;
    // It went under CDM's own name, the only one the site's bot check let through (#1422).
    let mut asked_own = false;
    shared.start_limit(opts.speed_limit);
    let (shared, cancel) = (&shared, &cancel);
    shared.conn(0, |_| {});
    // Probe on connection 0: a plain GET (or the form's POST) whose body becomes the segment
    // starting at 0; or the look's answer kept for it (#28), not asked for again.
    // A web page where the download expects another kind of file is an error (#533): the look's
    // answer, asked before the file's name was settled, is asked for again then (`get` says so).
    let expects = expects_other_file(
        opts.expected_type.as_deref(),
        opts.expected_size,
        dest_name(&req.dest),
        &req.url,
    );
    let kept = kept.filter(|k| {
        k.url == req.url
            && k.at.elapsed() < KEEP_ANSWER_FOR
            && !(expects && is_web_page(&k.head.headers) && !named(&k.head.headers))
    });
    let mut unlocked = kept.as_ref().and_then(|k| k.unlocked.clone());
    // Where the first request went: a service's (or a helper's, #769) direct link when one gave
    // it, which isn't a redirect.
    let mut first_at = req.url.clone();
    // The browser-like connection the download goes on with, when only it got through (#668).
    let mut browser: Option<Arc<crate::browserlike::Browser>> = None;
    let (as_get, client0, (head, body), headers, ttfb) = match kept {
        Some(k) => {
            shared.event(
                "Connection 1: continuing from the answer the file's information window got",
            );
            let _ = shared.seen.set(k.seen);
            if let Some(switch) = k.family {
                switch.keep(&mut opts);
                shared.event(switch.said());
            }
            browser = k.browser;
            // The look got through under CDM's own name (#1422): so does the rest.
            if let Some(own) = k.own_agent {
                opts = speaking_own(&opts, own);
                asked_own = true;
            }
            (k.as_get, k.client, (k.head, k.body), k.headers, k.took)
        }
        None => 'first: {
            // Through a service account (#44): its direct link, without the host's cookies
            // or logins. The host's link stays the download's origin, asked again (through the
            // service) when the direct link dies.
            unlocked = unlock_origin(&opts, &req.url, Some(shared), cancel).await?;
            let (target, mut asked) = match &unlocked {
                Some(u) => (u.url.clone(), u.headers.clone()),
                None => (req.url.clone(), req.headers.clone()),
            };
            // A server that slows long answers down (`request_cap`): the first request is a
            // range of that size too, its total the file's size.
            if let Some(cap) = opts.cap() {
                asked.insert(header::RANGE, range_value(0, cap));
            }
            first_at = target.clone();
            let as_get = AsGet::default();
            let seen = shared.seen.get_or_init(Default::default).clone();
            // The download's own User-Agent, which the browser-like connection carries (#668),
            // even when CDM's connection had to give it up (#372, #1422).
            let given_agent = (opts.user_agent.clone(), opts.automatic_agent);
            // #1422: a site whose bot check let only CDM's own name through earlier this
            // session is asked so at once, not refused twice more first.
            let own = own_agent(&opts, &asked).filter(|_| unlocked.is_none());
            if let Some(own) = own.clone().filter(|_| crate::agent::own_for(&target)) {
                shared.event(format!(
                    "{}: its bot check let only Custom Download Manager's own name through \
                     earlier; asking so",
                    target.host_str().unwrap_or("?"),
                ));
                opts = speaking_own(&opts, own);
                asked_own = true;
            }
            // Its own name tried already: not once more after the browser-like connection.
            let own_tried = asked_own;
            let as_given = opts.clone();
            let ask = FirstAsk {
                as_get: &as_get,
                seen: &seen,
                expects,
                shared,
                cancel,
            };
            // #1778: a site rule asks the way a browser connects from the first request.
            if unlocked.is_none()
                && let Some((b, answer, switch)) =
                    browser_at_once(&opts, &target, &asked, expects, |e| shared.event(e), cancel)
                        .await?
            {
                if let Some(switch) = switch {
                    switch.keep(&mut opts);
                }
                browser = Some(b);
                let (head, body, headers, ttfb) = answer;
                let client0 = client(&opts, &target, &as_get, &seen)?;
                break 'first (as_get, client0, (head, body), headers, ttfb);
            }
            let (mut client0, mut first, as_mdm) = ask.at(&mut opts, &target, &asked).await?;
            asked_as_mdm = as_mdm;
            // A server that serves its file only in bounded pieces (Bilibili's Akamai mirrors
            // refuse a request without a Range, an open one, or one past some size, with their
            // edge's 403 page) is asked once more for the first piece; a 206 says so, and the
            // whole download goes on in pieces of that size (`request_cap`).
            if let Err(e) = &first
                && in_pieces_may_help(e, &opts, &asked, unlocked.is_some())
            {
                let host = target.host_str().unwrap_or("?").to_owned();
                shared.event(format!(
                    "{host}: {e}; asking for its first {} only",
                    disk::human(PIECE_CAP)
                ));
                let mut again = opts.clone();
                let mut ranged = asked.clone();
                ranged.insert(header::RANGE, range_value(0, PIECE_CAP));
                match ask.at(&mut again, &target, &ranged).await {
                    Ok((client1, Ok(answer), as_mdm))
                        if answer.0.0.status() == StatusCode::PARTIAL_CONTENT =>
                    {
                        shared.event(format!("{host} serves the file in pieces only"));
                        again.request_cap = Some(PIECE_CAP);
                        (opts, client0, first, asked_as_mdm) = (again, client1, Ok(answer), as_mdm);
                    }
                    Ok((_, Err(Error::Cancelled), _)) | Err(Error::Cancelled) => {
                        return Err(Error::Cancelled);
                    }
                    // Not that: the first refusal stays the one handled below.
                    Ok((_, Ok(_), _)) => shared.event(format!("{host}: not in pieces either")),
                    Ok((_, Err(e), _)) | Err(e) => shared.event(format!("{host}: {e}")),
                }
            }
            // #630: the link refused, where the browser's own download of it ended is asked
            // once, as the link was (the browser's User-Agent first). The link's refusal is
            // the one told if that fails too.
            if let Err(e) = &first
                && link_refused(e)
                && unlocked.is_none()
                && let Some(other) = opts
                    .browser_final
                    .clone()
                    .filter(|o| *o != target && supported(o) && !crate::ftp::is_ftp(o))
            {
                shared.event(format!(
                    "{}: {e}; asking where the browser's download ended ({})",
                    target.host_str().unwrap_or("?"),
                    other.host_str().unwrap_or("?"),
                ));
                // A form's (#2461): the browser reached its file there with a GET (a
                // Post/Redirect/Get), so it is asked so, without the form's body or its headers;
                // the rest of the download asks that address with GET too (`as_get`).
                let mut again = as_given.clone();
                let mut headers = scoped_headers(&asked, &target, &other);
                post_for(&again, true, &mut headers);
                again.post = None;
                match ask.at(&mut again, &other, &headers).await {
                    Ok((client1, Ok(answer), as_mdm)) => {
                        if as_given.post.is_some() {
                            as_get.0.lock().unwrap().insert(answer.0.0.url().clone());
                            again.post = as_given.post.clone();
                        }
                        (opts, client0, first, asked_as_mdm) = (again, client1, Ok(answer), as_mdm);
                    }
                    Ok((_, Err(Error::Cancelled), _)) | Err(Error::Cancelled) => {
                        return Err(Error::Cancelled);
                    }
                    Ok((_, Err(e), _)) | Err(e) => {
                        shared.event(format!("{}: {e}", other.host_str().unwrap_or("?")));
                    }
                }
            }
            // A media/subresource server (e.g. a video CDN) may refuse a request with 403 when
            // browser `Sec-Fetch-*` headers are absent; retry once with `Sec-Fetch-Site` derived
            // from the page/Referer and `Sec-Fetch-Mode: no-cors` / `Sec-Fetch-Dest: video`.
            if matches!(first, Err(Error::Status(StatusCode::FORBIDDEN)))
                && unlocked.is_none()
                && opts.post.is_none()
                && !asked.contains_key("sec-fetch-dest")
                && (asked.contains_key(header::REFERER) || opts.page.is_some())
            {
                let with_fetch = with_media_sec_fetch(&asked, opts.page.as_ref(), &target);
                let mut again = as_given.clone();
                match ask.at(&mut again, &target, &with_fetch).await {
                    Ok((client1, Ok(answer), as_mdm)) => {
                        (opts, client0, first, asked_as_mdm) = (again, client1, Ok(answer), as_mdm);
                    }
                    Ok((_, Err(Error::Cancelled), _)) | Err(Error::Cancelled) => {
                        return Err(Error::Cancelled);
                    }
                    Ok((_, Err(_), _)) | Err(_) => {
                        if crate::browserlike::AVAILABLE {
                            let mut b_opts = as_given.clone();
                            match browser_ask(&b_opts, &target, &with_fetch, expects, cancel).await
                            {
                                Ok((b, (head, body, headers, ttfb), switch)) => {
                                    if let Some(switch) = switch {
                                        switch.keep(&mut b_opts);
                                    }
                                    opts = b_opts;
                                    browser = Some(b);
                                    let client0 = client(&opts, &target, &as_get, &seen)?;
                                    break 'first (as_get, client0, (head, body), headers, ttfb);
                                }
                                Err(Error::Cancelled) => return Err(Error::Cancelled),
                                Err(_) => {}
                            }
                        }
                    }
                }
            }
            // #668: the site refused CDM's connection as a program's (its bot check, or a 412):
            // asked once more, the way a browser connects, at the same address with the same
            // headers. Its refusal stays the one told if that fails too.
            match first {
                Ok(((resp, headers), ttfb)) => {
                    let head = Head::of(&resp);
                    (as_get, client0, (head, Body::Http(resp)), headers, ttfb)
                }
                Err(e) if refused_as_a_program(&e) && unlocked.is_none() && opts.post.is_none() => {
                    if asked_as_mdm || asked_own {
                        (opts.user_agent, opts.automatic_agent) = given_agent;
                        (asked_as_mdm, asked_own) = (false, false);
                    }
                    if own_tried {
                        // Remembered, but no longer let through: learnt again next time.
                        crate::agent::forget_own(&target);
                    }
                    match browser_first(&opts, &target, &asked, e, expects, shared, cancel).await {
                        Ok((b, head, body, headers, ttfb, switch)) => {
                            // #1660: the rest of the download keeps to the family it took.
                            if let Some(switch) = switch {
                                switch.keep(&mut opts);
                            }
                            browser = Some(b);
                            (as_get, client0, (head, body), headers, ttfb)
                        }
                        // #1422: refused the way a browser connects too; once more under CDM's
                        // own name, the last try.
                        Err(refused) if refused_as_a_program(&refused) && !own_tried => {
                            let Some(own) = own else {
                                return Err(refused);
                            };
                            let (o, client1, ((resp, headers), ttfb)) =
                                ask.as_own(&opts, own, &target, &asked, refused).await?;
                            (opts, asked_own) = (o, true);
                            let head = Head::of(&resp);
                            (as_get, client1, (head, Body::Http(resp)), headers, ttfb)
                        }
                        Err(e) => return Err(enrich_cert(e, &seen)),
                    }
                }
                Err(e) => return Err(enrich_cert(e, &seen)),
            }
        }
    };
    // Whichever connection it came through, the browser-like one too (#954); the look's answer,
    // kept, was told as it came.
    shared.seen.get_or_init(Default::default).answered(&head);
    // The browser-like connection (#668) downloads on as many connections as any download: the
    // first part asked of it tells whether the site takes ranges on it (`wait_for_ranges`,
    // `request`), else it goes on with this one connection, as a browser downloads.
    // The service's own cap on connections to its link (Real-Debrid's "chunks").
    if let Some(cap) = unlocked
        .as_ref()
        .and_then(|u| u.max_connections)
        .filter(|c| *c >= 1)
    {
        opts.max_connections = opts.max_connections.min(cap);
    }
    let preempt_after = (ttfb * PREEMPT_TTFB).max(PREEMPT_MIN);
    let size = match head.status {
        StatusCode::OK => head.len,
        // Some servers answer partially even without Range; accept it if it starts at 0.
        StatusCode::PARTIAL_CONTENT => match parse_content_range(&head.headers)? {
            (0, _, total) => total,
            (start, ..) => return Err(Error::BadRange(format!("probe started at {start}"))),
        },
        s => return Err(Error::Status(s)),
    };
    let ranges = if head.status == StatusCode::PARTIAL_CONTENT {
        RANGES_YES
    } else {
        RANGES_UNKNOWN
    };
    // The first answer says the server takes ranges (`Accept-Ranges: bytes`).
    let advertised = ranges == RANGES_YES
        || header_str(&head.headers, header::ACCEPT_RANGES)
            .is_some_and(|v| v.split(',').any(|t| t.trim().eq_ignore_ascii_case("bytes")));
    let final_url = head.url.clone();
    shared.event(format!(
        "Connected to {}{}: {}, size {}",
        final_url.host_str().unwrap_or("?"),
        if final_url != first_at {
            " (redirected)"
        } else {
            ""
        },
        head.status,
        size.map_or("unknown".to_owned(), disk::human),
    ));
    // #1460: no larger than a page where the browser's file is larger than any, however it was
    // asked (the look's kept answer, the browser-like connection, CDM's own name).
    if let Some(sent) = size {
        not_the_file(opts.expected_size, sent)?;
    }
    // Credentials stay with the host they were given for, with the cookies pages set on the way
    // (`get`); the first request's own range (`request_cap`) isn't theirs.
    let mut headers = headers;
    headers.remove(header::RANGE);
    // A POST stays one if its redirects kept it (307, 308); it is sent again only once the
    // server has answered a range (206): `Accept-Ranges` alone isn't proof, and a form may do
    // something each time it is posted (an export, an order).
    let post = post_for(&opts, as_get.contains(&final_url), &mut headers);
    // So is a download on the browser-like connection (#668): one connection asks for a part
    // first, and the others follow its 206; a site that takes the whole file on it but refuses
    // its ranges (or ignores them) leaves it on one connection (`request`).
    let wait_for_ranges = (post.is_some() || browser.is_some()) && ranges != RANGES_YES;
    let h = &head.headers;
    // The expected hash: the user's, else what a full (200) answer announces for its content
    // (the server's, which only warns, and none when the answer says its body was transformed).
    let checksum = opts.checksum.clone().or_else(|| {
        (head.status == StatusCode::OK)
            .then(|| crate::verify::Hash::from_headers(h))
            .flatten()
    });
    let validators = Validators {
        digests: digests_of(h),
        ..Validators::from_response(
            header_str(h, header::ETAG),
            header_str(h, header::LAST_MODIFIED),
            header_str(h, header::DATE),
            final_url.host_str(),
        )
    };

    let content_type = head
        .headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    // #701: a page where a kind of file that never is one was expected, whatever type it came
    // as (application/octet-stream, none, or text/html under a file's name of the server's): its
    // first bytes say so, before anything is saved. The name is the one it would be saved as.
    let never_page = never_a_page(
        opts.expected_type.as_deref(),
        &dest_name(&req.dest).map_or_else(
            || name_for(&head, None, unlocked.as_ref(), &opts),
            str::to_owned,
        ),
    );
    let body = if never_page {
        not_a_page(body, cancel).await?
    } else {
        body
    };
    // #1460: an answer that doesn't say its size, read as far as a page goes first where the
    // browser's file is larger: one that ends there isn't the file.
    let body = match size {
        None => not_short(body, opts.expected_size, cancel).await?,
        Some(_) => body,
    };
    // A file the engine names whose address and server leave its type unsaid: its first bytes
    // say it (#800), and still come first to the file.
    let (body, sniffed) =
        if matches!(req.dest, Destination::Dir(_)) && names_by_bytes(&head, unlocked.as_ref()) {
            sniff_body(body, cancel).await?
        } else {
            (body, None)
        };
    let (dest, _reservation, file) = open_destination(&req.dest, size, &opts, || {
        name_for(&head, sniffed, unlocked.as_ref(), &opts)
    })
    .await?;
    downloading(shared, &dest, size, ranges);
    // #2643: an answer compressed for the way is uncompressed once every byte is in.
    take_coding(shared, &head.headers, &dest);
    let file = Arc::new(file);
    // A part (206) whose range says where it ends, its file's size unsaid (`bytes 0-N/*`): its
    // body must reach that end (#2222).
    let range_len = (head.status == StatusCode::PARTIAL_CONTENT)
        .then(|| parse_content_range(&head.headers).ok())
        .flatten()
        .map(|(start, end, _)| end.saturating_sub(start) + 1);
    let mut size_unchecked = false;

    let size = if let Some(size) = size {
        let mut planner = Planner::new(size, opts.min_split);
        planner.set_preempt_after(preempt_after);
        planner.set_sequential(shared.sequential.load(Ordering::Relaxed));
        *shared.planner.lock().unwrap() = Some(planner);
        let mut saved = ResumeState::new(
            req.url.clone(),
            final_url.clone(),
            dest.clone(),
            size,
            validators.clone(),
        );
        saved.content_type = content_type.clone();
        saved.content_encoding = content_encoding(&head.headers);
        saved.checksum = checksum.clone();
        saved.final_get = opts.post.is_some() && post.is_none();
        saved.asked_as_mdm = asked_as_mdm;
        saved.asked_as_own = asked_own;
        saved.browser_like = browser.is_some();
        saved.ipv4 = final_url.host_str().and_then(|h| opts.family_of(h));
        saved.request_cap = opts.cap();
        let ctx = Arc::new(Ctx {
            client: client0.clone(),
            validators: Mutex::new(validators),
            target: Mutex::new(Target {
                url: final_url.clone(),
                headers: headers.clone(),
                post: post.clone(),
                generation: 0,
            }),
            origin: origin_of(
                &req.url,
                &req.headers,
                &final_url,
                browser.is_some(),
                &pages_of(&opts, &req.headers),
            ),
            refreshed: Default::default(),
            answered: Default::default(),
            size,
            file: file.clone(),
            opts: opts.clone(),
            shared: shared.clone(),
            // A child token: the supervisor stops its own connections without cancelling the
            // download (which may still fall back to one connection).
            cancel: cancel.child_token(),
            stop: cancel.clone(),
            ranges: AtomicU8::new(ranges),
            advertised,
            wait_for_ranges,
            range_answered: Default::default(),
            digest_learned: Default::default(),
            vetting: Default::default(),
            as_get,
            web_page_ok: expects_web_page(&dest, content_type.as_deref()),
            never_page,
            ftp: None,
            browser: browser.clone(),
            answer_time_unknown: AtomicBool::new(false),
        });
        match segmented(ctx, saved, Some(body)).await {
            Ok(()) => size,
            // The server ignores ranges and the probe's data can't be kept: start over on
            // one connection.
            Err(Error::NoRanges) => {
                *shared.planner.lock().unwrap() = None;
                shared.view.lock().unwrap().resumable = Some(false);
                let body = match &browser {
                    Some(b) => {
                        let (head, body, _) = b.get(final_url, headers, false, cancel).await?;
                        crate::browserlike::check_first(&head, expects)?;
                        body
                    }
                    None => {
                        let agent = opts.site_agent();
                        let (resp, ..) = get(
                            &client0,
                            final_url,
                            headers,
                            post.as_ref(),
                            agent,
                            expects,
                            opts.cookie_jar.as_deref(),
                            cancel,
                        )
                        .await?;
                        Body::Http(resp)
                    }
                };
                let body = if never_page {
                    not_a_page(body, cancel).await?
                } else {
                    body
                };
                single_stream(body, &file, shared, opts.global.as_deref(), cancel).await?
            }
            Err(e) => return Err(e),
        }
    } else {
        let got = single_stream(body, &file, shared, opts.global.as_deref(), cancel).await?;
        // #2222: an answer without a length ends the same way whether the file ended there or
        // its connection was cut (a clean close, a last chunk): it is never taken as whole
        // where something says it isn't. What arrived when the user stopped an endless stream
        // and kept it (#1780) is the file as they chose it.
        let kept = shared.kept.load(Ordering::Relaxed);
        if let Some(want) = range_len.filter(|n| *n != got && !kept) {
            shared.event(format!(
                "The server's answer ended at {} of the {} its range said: it was cut short",
                disk::human(got),
                disk::human(want)
            ));
            return Err(Error::ShortBody);
        }
        if !kept {
            size_unchecked = !check_end(
                got,
                &head.headers,
                &final_url,
                &headers,
                post.as_ref(),
                &client0,
                browser.as_deref(),
                &opts,
                shared,
                cancel,
            )
            .await?;
        }
        got
    };
    verify_part(shared, &dest, checksum.as_ref()).await?;
    let (file, size) = decode_part(shared, file, &dest, size, checksum.as_ref()).await?;
    let replace = replaces(&req.dest, &opts);
    let out = finish(shared, file, &dest, size, replace)?;
    Ok(Outcome {
        size_unchecked,
        ..out
    })
}

/// Prepare the destination of a new download of `size` bytes (if known), named `name()` in a
/// chosen folder: the folder exists, the file fits on the drive, the name is reserved in this
/// process, and the part file is created (exclusively, for a chosen folder: another program
/// may have taken the name meanwhile) at its full size, and shown to `opts.on_file_created`.
pub(super) async fn open_destination(
    dest: &Destination,
    size: Option<u64>,
    opts: &Options,
    name: impl FnOnce() -> String,
) -> Result<(PathBuf, naming::Reservation, File), Error> {
    // The folder must exist: we create it, but a removed drive or offline share can't be.
    let folder = dest.folder().to_owned();
    std::fs::create_dir_all(&folder).map_err(|_| Error::DestinationUnavailable(folder.clone()))?;
    if let Destination::File(p) | Destination::Free(p) = dest
        && !naming::path_fits(p)
    {
        return Err(Error::PathTooLong(p.clone()));
    }
    // Will it fit? Refuse now rather than fail half-way (a drive we can't identify is skipped).
    if let Some(size) = size {
        // Off the async threads, and bounded: a stale network drive can hang the volume probe.
        if let Some(volume) = disk::probe(folder).await {
            disk::check(&volume, size)?;
        }
    }
    let (dest, reservation, file) = match dest {
        Destination::File(p) => {
            let r = naming::reserve(p).ok_or_else(|| Error::InUse(p.clone()))?;
            let file = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(true)
                .open(naming::part_path(p))?;
            (p.clone(), r, file)
        }
        Destination::Dir(dir) => {
            let name = name();
            // Shortened to fit Windows' path limit; a folder too deep for any name is an error.
            let name =
                naming::fit_name(dir, &name).ok_or_else(|| Error::PathTooLong(dir.join(&name)))?;
            claim_free(dir, &name, false)?
        }
        Destination::Free(p) => {
            let dir = p.parent().unwrap_or(Path::new(""));
            let name = p.file_name().unwrap_or_default().to_string_lossy();
            claim_free(dir, &name, opts.replace_existing)?
        }
    };
    // Before any data: a mark the hook sets (Mark of the Web, quarantine) is on the file from
    // its first byte, and the final rename keeps it.
    if let Some(hook) = &opts.on_file_created {
        (hook.0)(&naming::part_path(&dest));
    }
    if let Some(size) = size {
        // Sparse first: writes far into a merely extended file make NTFS zero-fill up to them.
        if size >= sparse::MIN_SIZE {
            sparse::set(&file, true);
        }
        file.set_len(size)?;
    }
    Ok((dest, reservation, file))
}

/// `name` in `dir`, or the next free numbered name (`naming::unique_path`; with `replace`, a file
/// there to be replaced doesn't count: `naming::replacing_path`): reserved in this process, its
/// part file created exclusively (another program may take the name meanwhile).
pub(super) fn claim_free(
    dir: &Path,
    name: &str,
    replace: bool,
) -> Result<(PathBuf, naming::Reservation, File), Error> {
    let mut attempt = 0;
    loop {
        let dest = if replace {
            naming::replacing_path(dir, name)
        } else {
            naming::unique_path(dir, name)
        };
        if let Some(r) = naming::reserve(&dest) {
            // Read too: reconnecting connections re-read their last bytes (overlap check).
            match std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create_new(true)
                .open(naming::part_path(&dest))
            {
                Ok(file) => return Ok((dest, r, file)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists && attempt < 100 => {}
                Err(e) => return Err(e.into()),
            }
        }
        attempt += 1;
    }
}

/// The download has its file and is receiving it.
pub(super) fn downloading(shared: &Shared, dest: &Path, size: Option<u64>, ranges: u8) {
    let mut v = shared.view.lock().unwrap();
    v.state = State::Downloading;
    v.file = Some(dest.to_owned());
    v.size = size;
    v.resumable = (ranges == RANGES_YES)
        .then_some(true)
        .or(size.is_none().then_some(false));
}

/// A new FTP download: as `run_fresh`, with the server's `SIZE` and `MDTM` for the answer's
/// headers and `REST` for ranges.
pub(super) async fn run_fresh_ftp(
    req: Request,
    opts: Options,
    shared: Arc<Shared>,
    cancel: CancellationToken,
) -> Result<Outcome, Error> {
    shared.start_limit(opts.speed_limit);
    let (shared, cancel) = (&shared, &cancel);
    let site = Arc::new(crate::ftp::Site::new(&req.url, &req.headers, &opts)?);
    // Connection 0 asks about the file and receives it from byte 0 (the probe).
    shared.conn(0, |_| {});
    let ((facts, first), ttfb) = first_try(
        &opts,
        shared,
        cancel,
        &crate::hosts::server_of(&req.url),
        || site.start(),
    )
    .await?;
    let preempt_after = (ttfb * PREEMPT_TTFB).max(PREEMPT_MIN);
    let size = facts.size;
    shared.event(format!(
        "Connected to {} ({}), size {}",
        req.url.host_str().unwrap_or("?"),
        match req.url.scheme() {
            "ftp" => "FTP",
            _ => "FTPS",
        },
        size.map_or("unknown".to_owned(), disk::human),
    ));
    let ranges = if facts.rest {
        RANGES_YES
    } else {
        RANGES_UNKNOWN
    };
    // The modification time stands in for Last-Modified: resume checks it.
    let validators = Validators {
        last_modified: facts.modified.map(httpdate::fmt_http_date),
        ..Validators::default()
    };
    let (dest, _reservation, file) =
        open_destination(&req.dest, size, &opts, || naming::file_name(None, &req.url)).await?;
    downloading(shared, &dest, size, ranges);
    let file = Arc::new(file);
    let first = Body::Ftp(first);
    let size = if let Some(size) = size {
        let mut planner = Planner::new(size, opts.min_split);
        planner.set_preempt_after(preempt_after);
        planner.set_sequential(shared.sequential.load(Ordering::Relaxed));
        *shared.planner.lock().unwrap() = Some(planner);
        // No password on disk: whoever resumes gives the login again.
        let url = crate::ftp::without_password(&req.url);
        let mut saved = ResumeState::new(
            url.clone(),
            url.clone(),
            dest.clone(),
            size,
            validators.clone(),
        );
        saved.checksum = opts.checksum.clone();
        let ctx = Arc::new(Ctx {
            // FTP's connections are its own (`ftp`): this client's are none of the server's.
            client: client(&opts, &req.url, &AsGet::default(), &Default::default())?,
            validators: Mutex::new(validators),
            target: Mutex::new(Target {
                url,
                headers: HeaderMap::new(),
                post: None,
                generation: 0,
            }),
            origin: None,
            refreshed: Default::default(),
            answered: Default::default(),
            size,
            file: file.clone(),
            opts: opts.clone(),
            shared: shared.clone(),
            cancel: cancel.child_token(),
            stop: cancel.clone(),
            ranges: AtomicU8::new(ranges),
            // FTP's REST is asked for, not advertised.
            advertised: true,
            wait_for_ranges: false,
            range_answered: Default::default(),
            digest_learned: Default::default(),
            vetting: Default::default(),
            as_get: AsGet::default(),
            web_page_ok: true,
            never_page: false,
            ftp: Some(site.clone()),
            browser: None,
            answer_time_unknown: AtomicBool::new(false),
        });
        match segmented(ctx, saved, Some(first)).await {
            Ok(()) => size,
            // REST refused: the probe's data can't be kept; the whole file on one connection.
            Err(Error::NoRanges) => {
                *shared.planner.lock().unwrap() = None;
                shared.view.lock().unwrap().resumable = Some(false);
                let t = cancellable(cancel, site.open_at(0, Some(size))).await?;
                single_stream(Body::Ftp(t), &file, shared, opts.global.as_deref(), cancel).await?
            }
            Err(e) => return Err(e),
        }
    } else {
        single_stream(first, &file, shared, opts.global.as_deref(), cancel).await?
    };
    verify_part(shared, &dest, opts.checksum.as_ref()).await?;
    let replace = replaces(&req.dest, &opts);
    finish(shared, file, &dest, size, replace)
}

/// The piece a server that serves its file only in bounded ranges is asked for at a time: as
/// large as yt-dlp's usual `http_chunk_size`, well below the sizes such servers refuse
/// (Bilibili's Akamai mirrors took 50 MB and refused 200 MB).
const PIECE_CAP: u64 = 10 << 20;

/// A first request whose refusal a bounded range may get past: a 403 to a GET that asked for the
/// whole file, at a direct link a helper gave (`unlocked`: yt-dlp's for a video's stream).
fn in_pieces_may_help(e: &Error, opts: &Options, asked: &HeaderMap, unlocked: bool) -> bool {
    unlocked
        && (matches!(e, Error::BotCheck)
            || matches!(e, Error::Status(s) if *s == StatusCode::FORBIDDEN))
        && opts.cap().is_none()
        && opts.post.is_none()
        && !asked.contains_key(header::RANGE)
}

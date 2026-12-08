//! Probing a link without downloading it, and answers kept for the download that follows.

#[allow(unused_imports)]
use super::*;

/// What a quick look at a URL tells before downloading (for "Download File Info").
#[derive(Clone, Debug)]
pub struct ProbeInfo {
    pub final_url: Url,
    pub size: Option<u64>,
    /// Suggested local name (Content-Disposition, else URL).
    pub file_name: String,
    /// Where the server is, as the look saw it (#140).
    pub server: Option<crate::Server>,
    /// The answer was a web page (HTML the server didn't name as a file of its own): Link
    /// grabber reads an address given on its own for its links ([`page_links`], #705).
    pub web_page: bool,
}

/// One plain `GET` (or `Options::post`'s POST) to learn the final URL, size and name, through
/// the redirects `get` follows (a waiting page's look reads up to `PAGE_PEEK` of it and keeps its
/// wait); the file's own body is not read.
pub async fn probe(url: Url, headers: HeaderMap, opts: &Options) -> Result<ProbeInfo, Error> {
    probe_kept(url, headers, opts).await.map(|(info, _)| info)
}

/// The most of a site's API answer `api_info` reads (MediaFire's is a few hundred bytes a file).
pub(super) const API_INFO_MAX: usize = 64 * 1024;

/// A site's API asked for a file's name and size (`sites::info_api`); None when it doesn't
/// answer, or answers something `sites::read_info` doesn't understand.
pub(super) async fn api_info(
    client: &Client,
    api: Url,
) -> Option<Result<(String, Option<u64>), ()>> {
    let resp = client
        .get(api)
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .ok()?;
    // MediaFire answers a key it doesn't know with 404 and its error in the body (110).
    if !(resp.status().is_success() || resp.status() == StatusCode::NOT_FOUND) {
        return None;
    }
    // At most API_INFO_MAX bytes are read: a longer answer isn't one CDM understands.
    let body = read_up_to(resp, API_INFO_MAX + 1, &CancellationToken::new())
        .await
        .ok()?;
    (body.len() <= API_INFO_MAX)
        .then(|| sites::read_info(&body))
        .flatten()
}

/// The open answer of a look (`probe_kept`), for the download that follows it to read (#28): a
/// one-time link, or a host that allows one download at a time, refuses the download asking
/// again. Dropping it closes the connection.
pub struct KeptAnswer {
    /// The address asked: only a download of the same address takes it.
    pub(super) url: Url,
    pub(super) client: Client,
    /// The look's cookie jar, its client's (#1540): the download goes on with it.
    pub(super) jar: Option<Arc<crate::cookies::CookieJar>>,
    pub(super) as_get: AsGet,
    pub(super) head: Head,
    pub(super) body: Body,
    /// The browser-like connection it came through, when only that one got past the site's
    /// bot check (#668): the download goes on with it.
    pub(super) browser: Option<Arc<crate::browserlike::Browser>>,
    /// The User-Agent it got through with, when only CDM's own name got past the site's bot
    /// check (#1422): the download goes on under it.
    pub(super) own_agent: Option<String>,
    pub(super) headers: HeaderMap,
    pub(super) took: Duration,
    pub(super) at: std::time::Instant,
    /// The service's direct link it was asked at (#44), with its connection cap and name.
    pub(super) unlocked: Option<crate::unlock::Unlocked>,
    /// What its client learnt of the server (#140): the download goes on with it.
    pub(super) seen: Arc<crate::server::ServerSeen>,
    /// The look's host refused it over one IP family and answered over the other (#1660): the
    /// download goes on over that one, and says so in its log.
    pub(super) family: Option<FamilySwitch>,
}

impl std::fmt::Debug for KeptAnswer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KeptAnswer")
            .field("url", &self.url.as_str())
            .field("status", &self.head.status)
            .field("browser_like", &self.browser.is_some())
            .finish_non_exhaustive()
    }
}

/// How long a kept answer is worth taking: a server ends an idle connection after a while,
/// and the download then asks again (as when it isn't kept).
pub(super) const KEEP_ANSWER_FOR: Duration = Duration::from_secs(15 * 60);

/// `probe`, keeping its answer open when its body is the file from byte 0 (200, or 206 from
/// 0), for `Download::start_with`. Not for FTP, whose look is a separate command.
///
/// A link the browser handed over that is refused (`link_refused`: a one-time link its own
/// download spent, an ebook site's `/dl/`, #2358) is looked at where the browser's download ended
/// (`Options::browser_final`), once, as the download's first request is (#630): the file's own
/// name and size, and its answer kept for the download, which then asks nothing again. When
/// that is refused too, the link's own refusal is the one told.
pub async fn probe_kept(
    url: Url,
    headers: HeaderMap,
    opts: &Options,
) -> Result<(ProbeInfo, Option<KeptAnswer>), Error> {
    let e = match look_at(url.clone(), headers.clone(), opts).await {
        Err(e) if link_refused(&e) => e,
        looked => return looked,
    };
    let other = opts
        .browser_final
        .clone()
        .filter(|o| *o != url && supported(o) && !crate::ftp::is_ftp(o));
    let Some(other) = other.filter(|_| opts.unlocker.is_none()) else {
        return Err(e);
    };
    // As the download asks it: the link's cookies and logins only if it is the same site; the
    // browser's cookies for its host from the jar (#1540).
    let mut headers = scoped_headers(&headers, &url, &other);
    post_for(opts, true, &mut headers);
    let once = Options {
        browser_final: None,
        post: None,
        ..opts.clone()
    };
    match look_at(other, headers, &once).await {
        // The download of the link reads it (`run_fresh` takes an answer kept for its address).
        Ok((info, kept)) => {
            if let Some(k) = &kept
                && opts.post.is_some()
            {
                k.as_get.0.lock().unwrap().insert(info.final_url.clone());
            }
            Ok((info, kept.map(|k| KeptAnswer { url, ..k })))
        }
        Err(other @ Error::Cancelled) => Err(other),
        Err(_) => Err(e),
    }
}

/// One look at `url` (`probe_kept`), without asking where the browser's download ended.
pub(super) async fn look_at(
    url: Url,
    headers: HeaderMap,
    opts: &Options,
) -> Result<(ProbeInfo, Option<KeptAnswer>), Error> {
    if crate::ftp::is_ftp(&url) {
        let site = crate::ftp::Site::new(&url, &headers, opts)?;
        let facts = site.check().await?;
        return Ok((
            ProbeInfo {
                file_name: naming::file_name(None, &url),
                final_url: url,
                size: facts.size,
                server: None,
                web_page: false,
            },
            None,
        ));
    }
    // A cookie jar of its own (#1540), which the download takes on with the kept answer.
    let opts = &opts.with_jar();
    let as_get = AsGet::default();
    // Through a service account (#44): its direct link is looked at instead, without the host's
    // cookies or logins.
    let unlocked = unlock_origin(opts, &url, None, &CancellationToken::new()).await?;
    let (target, headers) = match &unlocked {
        Some(u) => (u.url.clone(), HeaderMap::new()),
        None => (url.clone(), headers),
    };
    let seen = Arc::new(crate::server::ServerSeen::default());
    // #1422: CDM's own name, when the site's bot check let only it through earlier this
    // session: asked so at once; otherwise the last try, after the browser-like connection.
    let own = own_agent(opts, &headers).filter(|_| unlocked.is_none());
    let remembered = own.clone().filter(|_| crate::agent::own_for(&target));
    let as_own = remembered.clone().map(|own| speaking_own(opts, own));
    let first_opts = as_own.as_ref().unwrap_or(opts);
    let client = client(first_opts, &target, &as_get, &seen)?;
    let expects = expects_other_file(
        opts.expected_type.as_deref(),
        opts.expected_size,
        None,
        &url,
    );
    // Where the look asked, and with what: asked again there if the site refuses (#668).
    let (asked_at, asked_with) = (target.clone(), headers.clone());
    // A site's API tells the file's name and size without the web page its bot check watches
    // (MediaFire's, #2029): asked first; an answer it can't read goes on to the page.
    if unlocked.is_none()
        && opts.post.is_none()
        && let Some(api) = sites::info_api(&target)
        && let Some(said) = api_info(&client, api).await
    {
        return match said {
            Ok((file_name, size)) => Ok((
                ProbeInfo {
                    final_url: url,
                    size,
                    file_name,
                    server: None,
                    web_page: false,
                },
                None,
            )),
            // No such file, as the site says it: the look's 404, not a page named `file`.
            Err(()) => Err(Error::Status(StatusCode::NOT_FOUND)),
        };
    }
    // #1778: a site rule asks the way a browser connects from the first request.
    let early = match unlocked.is_none() {
        true => {
            let cancel = CancellationToken::new();
            browser_at_once(opts, &target, &headers, expects, |_| {}, &cancel).await?
        }
        false => None,
    };
    let mut family = None;
    let (mut client, mut own_agent) = (client, remembered);
    let (head, body, browser, headers, took) = if let Some((b, answer, switch)) = early {
        family = switch;
        let (head, body, headers, took) = answer;
        (head, body, Some(b), headers, took)
    } else {
        let (asked, by) = noting_refuser(get(
            &client,
            target.clone(),
            headers.clone(),
            opts.post.as_ref(),
            first_opts.site_agent(),
            expects,
            opts.cookie_jar.as_deref(),
            &CancellationToken::new(),
        ))
        .await;
        // #1660: a 403 that may be this IP family's is asked once over the other one, as the
        // download's first request is (`FirstAsk::at`).
        let look = Look {
            url: &target,
            headers: &headers,
            as_get: &as_get,
            seen: &seen,
            expects,
        };
        let (looked, asked) = look
            .over_other_family(first_opts, client.clone(), asked, by, &mut family)
            .await?;
        // A browser's User-Agent refused (#372): asked once more as CDM, and over the other family
        // too when it is refused so again (a site that refuses both at once).
        let (got, asked) = match asked {
            Err(e) if agent_refused(&e) && first_opts.agent_fallback.is_some() => {
                let mut plain = opts.clone();
                plain.user_agent = opts.agent_fallback.clone().unwrap_or_default();
                let client = self::client(&plain, &target, &as_get, &seen)?;
                let (asked, by) = noting_refuser(get(
                    &client,
                    target.clone(),
                    headers.clone(),
                    opts.post.as_ref(),
                    plain.site_agent(),
                    expects,
                    plain.cookie_jar.as_deref(),
                    &CancellationToken::new(),
                ))
                .await;
                let _ = e;
                look.over_other_family(&plain, client, asked, by, &mut family)
                    .await?
            }
            asked => (looked, asked),
        };
        client = got;
        match asked {
            Ok((resp, headers, took)) => (Head::of(&resp), Body::Http(resp), None, headers, took),
            // #668: the site refused CDM's connection as a program's (`refused_as_a_program`):
            // looked at once more the way a browser connects, its answer kept for the download
            // (which then asks no more).
            Err(e) if refused_as_a_program(&e) && unlocked.is_none() && opts.post.is_none() => {
                if own_agent.take().is_some() {
                    // Remembered, but no longer let through: learnt again next time.
                    crate::agent::forget_own(&asked_at);
                }
                let cancel = CancellationToken::new();
                match browser_ask(opts, &asked_at, &asked_with, expects, &cancel).await {
                    Ok((b, (head, body, headers, took), switch)) => {
                        family = switch;
                        (head, body, Some(b), headers, took)
                    }
                    Err(other @ Error::Cancelled) => return Err(other),
                    // #1422: refused that way too; once more under CDM's own name, the last try.
                    Err(_) => match own.filter(|_| as_own.is_none()) {
                        Some(own) => {
                            let o = speaking_own(opts, own.clone());
                            client = self::client(&o, &asked_at, &as_get, &seen)?;
                            let (resp, headers, took) = get(
                                &client,
                                asked_at.clone(),
                                asked_with,
                                None,
                                o.site_agent(),
                                expects,
                                o.cookie_jar.as_deref(),
                                &cancel,
                            )
                            .await
                            .map_err(|other| match other {
                                Error::Cancelled => other,
                                _ => e,
                            })?;
                            crate::agent::remember_own(&asked_at);
                            own_agent = Some(own);
                            (Head::of(&resp), Body::Http(resp), None, headers, took)
                        }
                        None => return Err(e),
                    },
                }
            }
            Err(e) => return Err(enrich_cert(e, &seen)),
        }
    };
    // Whichever connection it came through, the browser-like one too (#954).
    seen.answered(&head);
    let final_url = head.url.clone();
    let (size, from_zero) = match head.status {
        StatusCode::PARTIAL_CONTENT => {
            let (start, _, total) = parse_content_range(&head.headers)?;
            (total, start == 0)
        }
        StatusCode::OK => (head.len, true),
        _ => (head.len, false),
    };
    // No larger than a page where the browser's file is larger than any (#1460): said here, before
    // anything is saved.
    if let Some(sent) = size {
        not_the_file(opts.expected_size, sent)?;
    }
    // A page where a file that never is one was expected, whatever type it came as (#701).
    let body = if from_zero
        && never_a_page(
            opts.expected_type.as_deref(),
            &name_for(&head, None, unlocked.as_ref(), opts),
        ) {
        not_a_page(body, &CancellationToken::new()).await?
    } else {
        body
    };
    // A name its address and the server leave untyped: the bytes' type, when they are the
    // file's first (#800).
    let (body, sniffed) = if from_zero && names_by_bytes(&head, unlocked.as_ref()) {
        sniff_body(body, &CancellationToken::new()).await?
    } else {
        (body, None)
    };
    let file_name = name_for(&head, sniffed, unlocked.as_ref(), opts);
    let info = ProbeInfo {
        final_url,
        size: size.or(unlocked.as_ref().and_then(|u| u.size)),
        file_name,
        server: seen.get(),
        web_page: is_web_page(&head.headers) && !named(&head.headers),
    };
    let kept = from_zero.then(|| KeptAnswer {
        url,
        client,
        jar: opts.cookie_jar.clone(),
        seen,
        family,
        as_get,
        head,
        body,
        browser,
        own_agent,
        headers,
        took,
        at: std::time::Instant::now(),
        unlocked,
    });
    Ok((info, kept))
}

/// A client for requests to `url`'s server that aren't downloads (a debrid service's API, #44):
/// the same DNS as `opts`' downloads.
pub fn http_client(opts: &Options, url: &Url) -> Result<Client, Error> {
    client(
        &opts.without_jar(),
        url,
        &AsGet::default(),
        &Default::default(),
    )
}

/// A client for one request to `url`'s server, as [`http_client`]'s, that follows no redirect
/// and adds no `Referer` of its own: its caller follows each hop itself, with a client for that
/// hop's server (its adapter checks are that server's), and decides which of its
/// headers go there (the browser's quality menu reading a stream's manifest, cdm-tools'
/// `manifest`: the browser's cookie never reaches another server).
pub fn hop_client(opts: &Options, url: &Url) -> Result<Client, Error> {
    client_with(
        &opts.without_jar(),
        url,
        &AsGet::default(),
        &Default::default(),
        false,
    )
}

/// The file's name: the server's (Content-Disposition), else the service's (#44), else the
/// address's, typed by the server's `Content-Type` or the bytes' own type (`sniffed`), and named
/// by the page's title when the address names nothing (#695, #800: [`naming::answer_name`]).
pub(super) fn name_for(
    head: &Head,
    sniffed: Option<&str>,
    unlocked: Option<&crate::unlock::Unlocked>,
    opts: &Options,
) -> String {
    let cd = header_text(&head.headers, header::CONTENT_DISPOSITION);
    match (&cd, unlocked.and_then(|u| u.file_name.as_deref())) {
        (None, Some(name)) if !name.trim().is_empty() => naming::sanitize(name),
        _ => naming::answer_name(
            &head.url,
            &naming::Answer {
                disposition: cd.as_deref(),
                content_type: header_str(&head.headers, header::CONTENT_TYPE),
                sniffed,
                title: opts.page_title.as_deref(),
            },
        ),
    }
}

/// Whether the answer's first bytes are needed for its name (`name_for`): it is named by its
/// address, whose name doesn't say the file's type, and neither does the server (#800).
pub(super) fn names_by_bytes(head: &Head, unlocked: Option<&crate::unlock::Unlocked>) -> bool {
    let cd = header_text(&head.headers, header::CONTENT_DISPOSITION);
    let service = unlocked
        .and_then(|u| u.file_name.as_deref())
        .is_some_and(|n| !n.trim().is_empty());
    !(cd.is_none() && service)
        && naming::needs_sniff(
            &head.url,
            cd.as_deref(),
            header_str(&head.headers, header::CONTENT_TYPE),
        )
}

/// The type `body`'s first bytes show ([`naming::sniff`]), and the body that still gives them:
/// read up to [`naming::SNIFF_BYTES`] (less at its end).
pub(super) async fn sniff_body(
    body: Body,
    cancel: &CancellationToken,
) -> Result<(Body, Option<&'static str>), Error> {
    let (body, seen) = peek(body, naming::SNIFF_BYTES, cancel).await?;
    Ok((body, naming::sniff(&seen)))
}

/// `opts.unlocker`'s direct link for `url` (#44), noted in the event log (never the link
/// itself): None without an unlocker, for a form's POST, or when the service declines the host.
pub(super) async fn unlock_origin(
    opts: &Options,
    url: &Url,
    shared: Option<&Shared>,
    cancel: &CancellationToken,
) -> Result<Option<crate::unlock::Unlocked>, Error> {
    let Some(u) = &opts.unlocker else {
        return Ok(None);
    };
    if opts.post.is_some() || !matches!(url.scheme(), "http" | "https") {
        return Ok(None);
    }
    unlock_noted(u, url, shared, cancel).await.map_err(|fault| {
        Error::Refused(Refusal::Service {
            service: u.name().to_owned(),
            fault,
        })
    })
}

/// `u`'s link for `url`, its waits told in the event log and the list's status ("40% at
/// TorBox") meanwhile, and the link it gave noted (never the link itself).
pub(super) async fn unlock_noted(
    u: &Arc<dyn crate::unlock::Unlocker>,
    url: &Url,
    shared: Option<&Shared>,
    cancel: &CancellationToken,
) -> Result<Option<crate::unlock::Unlocked>, crate::unlock::ServiceFault> {
    let note = |s: String, progress: Option<f32>| {
        if let Some(sh) = shared {
            sh.event(s);
            sh.view.lock().unwrap().at_service = Some((u.name().to_owned(), progress));
        }
    };
    let out = u.unlock(url, &note, cancel).await;
    if let Some(sh) = shared {
        sh.view.lock().unwrap().at_service = None;
        if let Ok(Some(x)) = &out {
            sh.event(u.noted(x));
        }
    }
    out
}

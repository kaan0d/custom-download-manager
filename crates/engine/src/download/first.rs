//! The first request: redirects, pages that lead to the file, sites' forms, the end check.

#[allow(unused_imports)]
use super::*;

/// A plain `GET` (no Range), or a POST of `post`, that must answer 200 or 206. A GET follows
/// the HTTP redirects (the client's policy) and then the redirects a page makes itself (#28):
/// a download site's "your download starts in a moment" page, sent with a `Refresh` header or a
/// `<meta http-equiv="refresh">`, leads on to the file as it does in a browser (`refresh_target`,
/// `meta_refresh`). Its wait, up to `PAGE_WAIT`, is kept, and the cookies it sets go on to its
/// own host. A page that leads on only with a script isn't followed: it stays the answer.
///
/// A site whose links aren't the file's address (`sites`, #34: Google Drive) is asked its own
/// way: its link goes to the file's address first, its pages say where to go next or why it
/// refuses (`Error::Refused`), and a page of its where the file was expected is an error, never
/// the file. So is any web page when the download `expects` another kind of file (#533,
/// `expects_other_file`): a server's refusal, a sign-in wall. A small answer without a type is
/// looked into then, and asked for again if it isn't a page.
///
/// With the answer, `headers` as the download goes on with them at the address it ended at:
/// credentials scoped to it (`scoped_headers`), the pages' cookies added; and how long the last
/// request took to answer (a page's wait and its own request not counted: the time to first byte).
#[allow(clippy::too_many_arguments)]
pub(super) async fn get(
    client: &Client,
    url: Url,
    headers: HeaderMap,
    post: Option<&Bytes>,
    site_agent: bool,
    expects: bool,
    jar: Option<&crate::cookies::CookieJar>,
    cancel: &CancellationToken,
) -> Result<(Response, HeaderMap, Duration), Error> {
    let (mut url, mut headers) = (url, headers);
    // #2591: a 401 is a refusal the other IP family may not get only when no login was sent.
    let with_login = headers.contains_key(header::AUTHORIZATION)
        || !url.username().is_empty()
        || url.password().is_some();
    // A site's link is asked at its file's address (a Drive link: Drive's file host), the same
    // party, so the user's cookies go too. A form's POST goes where it was given.
    if post.is_none() {
        if let Some(r) = sites::not_a_file(&url) {
            return Err(Error::Refused(r));
        }
        if let Some(next) = sites::rewrite(&url) {
            headers = scoped_headers(&headers, &url, &next);
            url = next;
        }
        // A WeTransfer link (#2706): its API gives the file's address.
        if let Some(transfer) = sites::wetransfer::transfer(&url) {
            let next =
                wetransfer_file(client, &url, &transfer, &headers, site_agent, jar, cancel).await?;
            headers = scoped_headers(&headers, &url, &next);
            url = next;
        }
    }
    // After a page's redirect, a page read but leading nowhere is asked for again, as is.
    let mut hops = 0;
    // A site's refusal while it is looked at once more (`sites::second_look`), with the address
    // that refused; and whether that look was taken.
    let mut held: Option<(Refusal, Url)> = None;
    let mut looked = false;
    // Redirects between a site's own hosts followed here (`get_policy`).
    let mut party_hops = 0;
    // A site's form to post with the next request only (`PageSays::Form`: LuluStream's), and how
    // many times one was: a site that answers with its form again didn't take it this time
    // (LuluStream's "Security error", about a post in three), and it is posted once more after a
    // pause (`form_repost_pause`), up to `MAX_FORM_POSTS`; those posts don't count as a page's
    // redirects.
    let mut form: Option<Bytes> = None;
    let mut posts = 0;
    loop {
        let req = match form.take() {
            Some(body) => {
                let mut with_type = headers.clone();
                with_type.insert(
                    header::CONTENT_TYPE,
                    HeaderValue::from_static("application/x-www-form-urlencoded"),
                );
                build(
                    client,
                    url.clone(),
                    Some(&body),
                    &with_type,
                    site_agent,
                    jar,
                )
            }
            None => build(client, url.clone(), post, &headers, site_agent, jar),
        };
        let asked = std::time::Instant::now();
        let resp = cancellable(cancel, async { Ok(req.send().await?) }).await?;
        let took = asked.elapsed();
        let from = resp.url().clone();
        // A redirect between a site's own hosts, which the client leaves (`get_policy`): followed
        // here, the user's credentials and the cookies it sets going on.
        if post.is_none()
            && resp.status().is_redirection()
            && party_hops < MAX_REDIRECTS
            && let Some(next) = header_str(resp.headers(), header::LOCATION)
                .and_then(|l| from.join(l).ok())
                .filter(|next| sites::same_party(&from, next))
        {
            headers = scoped_headers(&scoped_headers(&headers, &url, &from), &from, &next);
            if !(from.scheme() == "https" && next.scheme() != "https") {
                add_cookies(&mut headers, &set_cookies(resp.headers()));
            }
            url = next;
            party_hops += 1;
            continue;
        }
        // The second look stands only if it leads to the file another way (a Google Doc's
        // editor, whose export follows below); otherwise the refusal was the answer.
        if let Some((refusal, refused_at)) = held.take() {
            let other_way = resp.status() == StatusCode::OK
                && is_web_page(resp.headers())
                && sites::rewrite(&from).is_some_and(|n| n != refused_at);
            if !other_way {
                return Err(Error::Refused(refusal));
            }
        }
        if let Some(r) = sites::refused(&url, &from, resp.status().as_u16()) {
            return Err(Error::Refused(r));
        }
        match resp.status() {
            StatusCode::OK | StatusCode::PARTIAL_CONTENT => {}
            s if s == StatusCode::TOO_MANY_REQUESTS || s == StatusCode::SERVICE_UNAVAILABLE => {
                return Err(Error::Throttled(s, retry_after(resp.headers())));
            }
            s if is_bot_check(s, resp.headers()) => return Err(Error::BotCheck),
            s => {
                let unbound = s == StatusCode::UNAUTHORIZED && !with_login;
                if (s == StatusCode::FORBIDDEN || unbound)
                    && let (Some(host), Some(by)) = (from.host_str(), resp.remote_addr())
                {
                    // #1660: who refused, for a first request that may ask the other IP family.
                    // A 401 too when no login was sent (#2591): a share link's token bound to
                    // the address that asked for it, as a signed link's 403 is.
                    let _ = FORBIDDEN_BY.try_with(|c| c.set(Some((host.to_owned(), by.ip()))));
                }
                return Err(Error::Status(s));
            }
        }
        // Where the HTTP redirects ended: the headers' credentials follow as reqwest's did.
        headers = scoped_headers(&headers, &url, &from);
        // A site's page, without a file name, where its file was expected: the site talking
        // (a page it changed, a wall), never the file. A form's answer too (#2461): a form
        // posted again after its token was spent answers with its page.
        let site_page = resp.status() == StatusCode::OK
            && is_web_page(resp.headers())
            && !named(resp.headers())
            && (sites::expects_file(&from) || expects);
        // No type said where another kind of file is expected (#533): small, it is looked into.
        let untyped = post.is_none()
            && expects
            && hops < MAX_PAGE_REDIRECTS
            && resp.status() == StatusCode::OK
            && !resp.headers().contains_key(header::CONTENT_TYPE)
            && !named(resp.headers())
            && resp.content_length().is_none_or(|n| n <= PAGE_PEEK as u64);
        // A form is never posted again, and a page's own redirects end somewhere.
        if post.is_some() || resp.status() != StatusCode::OK || hops >= MAX_PAGE_REDIRECTS {
            if site_page {
                return Err(Error::GotWebPage);
            }
            return Ok((resp, headers, took));
        }
        let cookies = set_cookies(resp.headers());
        let refresh =
            header_text(resp.headers(), header::REFRESH).and_then(|v| refresh_target(&v, &from));
        // A site's link reached through redirects (a short link to a Drive file; a Google Doc's
        // editor after Drive's `open?id=`): its file's address.
        let site_link = is_web_page(resp.headers())
            .then(|| sites::rewrite(&from))
            .flatten();
        // A WeTransfer transfer's page reached through redirects (a `we.tl` short link, #2706).
        let transfer = is_web_page(resp.headers())
            .then(|| sites::wetransfer::transfer(&from))
            .flatten();
        let (wait, next) = if let Some(next) = refresh {
            next
        } else if let Some(next) = site_link {
            (Duration::ZERO, next)
        } else if let Some(transfer) = transfer {
            drop(resp);
            let next = wetransfer_file(client, &from, &transfer, &headers, site_agent, jar, cancel)
                .await?;
            (Duration::ZERO, next)
        } else if (is_web_page(resp.headers()) || untyped)
            // A web page small enough to look into (larger ones aren't waiting pages).
            && resp.content_length().is_none_or(|n| n <= PAGE_PEEK as u64)
        {
            let page = read_up_to(resp, PAGE_PEEK, cancel).await?;
            // Without a type and not a page: the file, asked for again as is.
            let site_page = site_page || (untyped && sniffs_as_html(&page));
            if untyped && !site_page {
                add_cookies(&mut headers, &cookies);
                url = from;
                hops = MAX_PAGE_REDIRECTS;
                continue;
            }
            match sites::read_page(&from, &page) {
                PageSays::Next(next) => (Duration::ZERO, next),
                // Posted, its answer read as a page (the file's link, a refusal, the form again).
                PageSays::Form { action, body } if posts < MAX_FORM_POSTS => {
                    if posts > 0 {
                        // The form again: posted once more, not a page's redirect.
                        hops -= 1;
                    }
                    // A form's first post goes at once; a repost waits first, below.
                    let pause = form_repost_pause(posts);
                    posts += 1;
                    form = Some(Bytes::from(body));
                    (pause, action)
                }
                // Still the form after its last post: the site didn't take it this time, said in
                // its name where it has one (`sites::form_refused`).
                PageSays::Form { .. } => {
                    return Err(
                        sites::form_refused(&from).map_or(Error::GotWebPage, Error::Refused)
                    );
                }
                PageSays::Refused(r) => match sites::second_look(&from).filter(|_| !looked) {
                    Some(look) => {
                        looked = true;
                        held = Some((r, from.clone()));
                        (Duration::ZERO, look)
                    }
                    None => return Err(Error::Refused(r)),
                },
                PageSays::Nothing => match meta_refresh(&page, &from) {
                    Some(next) => next,
                    None if site_page => return Err(Error::GotWebPage),
                    // Just a page: asked for again, as its body went into looking.
                    None => {
                        add_cookies(&mut headers, &cookies);
                        url = from;
                        hops = MAX_PAGE_REDIRECTS;
                        continue;
                    }
                },
            }
        } else if site_page {
            return Err(Error::GotWebPage);
        } else {
            return Ok((resp, headers, took));
        };
        if !wait.is_zero() {
            cancellable(cancel, async {
                tokio::time::sleep(wait.min(PAGE_WAIT)).await;
                Ok(())
            })
            .await?;
        }
        headers = scoped_headers(&headers, &from, &next);
        // Its own host's (or its site's, `sites::same_party`), and never from https down to http
        // (as the user's own cookies).
        if (next.host_str() == from.host_str() || sites::same_party(&from, &next))
            && !(from.scheme() == "https" && next.scheme() != "https")
        {
            add_cookies(&mut headers, &cookies);
        }
        url = next;
        hops += 1;
    }
}

/// The file's address for a WeTransfer transfer's `link` (#2706, `sites::wetransfer`): asked of
/// WeTransfer's API on the link's own site, with the download's headers there (the browser's
/// cookies for it) and the browser's tokens for this transfer the link carries.
#[allow(clippy::too_many_arguments)]
pub(super) async fn wetransfer_file(
    client: &Client,
    link: &Url,
    transfer: &sites::wetransfer::Transfer,
    headers: &HeaderMap,
    site_agent: bool,
    jar: Option<&crate::cookies::CookieJar>,
    cancel: &CancellationToken,
) -> Result<Url, Error> {
    use sites::wetransfer::{Answer, SITE, prepare_request, read_answer, read_prepared, request};
    let refused = || {
        Error::Refused(Refusal::NeedsBrowser {
            site: SITE.to_owned(),
        })
    };
    let (api, body, extra) = request(link, transfer).ok_or_else(refused)?;
    let (status, wait, answer) = wetransfer_post(
        client, link, api, body, extra, headers, site_agent, jar, cancel,
    )
    .await?;
    match read_answer(status.as_u16(), &answer) {
        Answer::File(file) => Ok(file),
        Answer::Refused(r) => Err(Error::Refused(r)),
        // No access: whether the transfer is gone (deleted, expired) or wants the browser.
        Answer::NoAccess => {
            let (api, body, extra) = prepare_request(link, transfer).ok_or_else(refused)?;
            let (status, _, answer) = wetransfer_post(
                client, link, api, body, extra, headers, site_agent, jar, cancel,
            )
            .await?;
            Err(Error::Refused(read_prepared(status.as_u16(), &answer)))
        }
        Answer::Busy => Err(Error::Throttled(status, wait)),
        Answer::Other => Err(Error::Status(status)),
    }
}

/// One JSON request to WeTransfer's API at `api` (`wetransfer_file`): its status, the wait it
/// asked for and its answer.
#[allow(clippy::too_many_arguments)]
pub(super) async fn wetransfer_post(
    client: &Client,
    link: &Url,
    api: Url,
    body: String,
    extra: sites::wetransfer::Headers,
    headers: &HeaderMap,
    site_agent: bool,
    jar: Option<&crate::cookies::CookieJar>,
    cancel: &CancellationToken,
) -> Result<(StatusCode, Option<Duration>, Vec<u8>), Error> {
    let mut with = scoped_headers(headers, link, &api);
    for name in [header::RANGE, header::IF_RANGE, header::CONTENT_LENGTH] {
        with.remove(name);
    }
    with.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    with.insert(header::ACCEPT, HeaderValue::from_static("application/json"));
    for (name, value) in extra {
        if let Ok(value) = HeaderValue::from_str(&value) {
            with.insert(name, value);
        }
    }
    let body = Bytes::from(body);
    let req = build(client, api, Some(&body), &with, site_agent, jar).timeout(WETRANSFER_API_WAIT);
    let resp = cancellable(cancel, async { Ok(req.send().await?) }).await?;
    let status = resp.status();
    let wait = retry_after(resp.headers());
    let answer = read_up_to(resp, API_INFO_MAX, cancel).await?;
    Ok((status, wait, answer))
}

/// How long WeTransfer's API may take to give a file's address (`wetransfer_file`).
pub(super) const WETRANSFER_API_WAIT: Duration = Duration::from_secs(30);

/// Most redirects in a row that pages make themselves (`get`).
pub(super) const MAX_PAGE_REDIRECTS: usize = 5;
/// Most times a site's form is posted in one look (`get`, `PageSays::Form`): a site that answers
/// with the form again now and then (LuluStream's, about a post in three) gives the file within
/// a few; one that never takes it is a web page after these. The first goes at once, each one
/// after it once `form_repost_pause` has passed.
pub(super) const MAX_FORM_POSTS: usize = 5;
/// The pause before a form's first repost, doubled before each one after it (0.5 s, 1 s, 2 s,
/// 4 s): someone in a browser clicks again after a moment, and all five posts sent within 2.6 s
/// were refused twice in a row where posts further apart may be taken (#1593).
pub(super) const FORM_REPOST_PAUSE: Duration = Duration::from_millis(500);

/// How long to wait before posting a site's form when it was already posted `posts` times in
/// this look: nothing before the first post, then `FORM_REPOST_PAUSE` doubling.
pub(super) fn form_repost_pause(posts: usize) -> Duration {
    match posts {
        0 => Duration::ZERO,
        n => FORM_REPOST_PAUSE * 2u32.pow((n - 1).min(10) as u32),
    }
}
/// How much of a web page is read to find its redirect.
pub(super) const PAGE_PEEK: usize = 256 << 10;
/// The longest wait a page asks for before it leads on that is kept.
pub(super) const PAGE_WAIT: Duration = Duration::from_secs(10);

/// The first `max` bytes of `resp`'s body (all of it when shorter).
pub(super) async fn read_up_to(
    mut resp: Response,
    max: usize,
    cancel: &CancellationToken,
) -> Result<Vec<u8>, Error> {
    let mut body = Vec::new();
    while body.len() < max {
        let chunk = cancellable(cancel, async { Ok(resp.chunk().await?) }).await?;
        let Some(chunk) = chunk else { break };
        body.extend_from_slice(&chunk);
    }
    body.truncate(max);
    Ok(body)
}

/// The most of a web page [`page_links`] reads.
pub(crate) const PAGE_LINKS_MAX: usize = 8 << 20;
/// The most of a web page [`page_videos`] reads: what it declares is in its head, or near it.
pub(super) const PAGE_VIDEOS_MAX: usize = 2 << 20;

/// The web page at `url`, asked as a download's look asks (`get`: the user's agent,
/// the redirects and waiting pages it follows), read up to `max` bytes, with the address it came
/// from. None for an answer that isn't a web page (its body isn't read).
pub(crate) async fn web_page(
    url: Url,
    headers: HeaderMap,
    opts: &Options,
    max: usize,
) -> Result<(Url, Option<String>), Error> {
    let cancel = CancellationToken::new();
    let client = http_client(opts, &url)?;
    let (resp, _, _) = get(
        &client,
        url,
        headers,
        None,
        opts.site_agent(),
        false,
        None,
        &cancel,
    )
    .await?;
    let at = resp.url().clone();
    if !is_web_page(resp.headers()) {
        return Ok((at, None));
    }
    let page = read_up_to(resp, max, &cancel).await?;
    Ok((at, Some(String::from_utf8_lossy(&page).into_owned())))
}

/// The links on the web page at `url`, for Link grabber (#705): an address given on its own
/// (pasted, copied, in a list) that is a page lists the page's links, as the browser's
/// "Download all links" does. Read as [`web_page`] reads it, up to `PAGE_LINKS_MAX`, and its
/// links found by [`html::links`] against the address the page came from, which comes back
/// too. An answer that isn't a web page has no links.
pub async fn page_links(
    url: Url,
    headers: HeaderMap,
    opts: &Options,
) -> Result<(Url, Vec<Url>), Error> {
    let (at, page) = web_page(url, headers, opts, PAGE_LINKS_MAX).await?;
    let links = page.map(|p| html::links(&p, &at)).unwrap_or_default();
    Ok((at, links))
}

/// The videos the web page at `url` declares its own (#1076: its JSON-LD, Open Graph and
/// Twitter card, [`html::declared_videos`]), read as [`web_page`] reads it, up to
/// `PAGE_VIDEOS_MAX`, against the address the page came from, which comes back too. An answer
/// that isn't a web page declares none.
pub async fn page_videos(
    url: Url,
    headers: HeaderMap,
    opts: &Options,
) -> Result<(Url, html::DeclaredVideos), Error> {
    let (at, page) = web_page(url, headers, opts, PAGE_VIDEOS_MAX).await?;
    let videos = page
        .map(|p| html::declared_videos(&p, &at))
        .unwrap_or_default();
    Ok((at, videos))
}

/// Where a page leads on to and after how long, from its `Refresh` value or a meta refresh's
/// `content` (`5; url=next.html`, `0;URL='https://…'`, `3, https://…`), relative to `base`.
/// None unless it leads to another http(s) address: a page that only reloads itself is the
/// answer.
pub(super) fn refresh_target(value: &str, base: &Url) -> Option<(Duration, Url)> {
    let (delay, rest) = value.split_once([';', ','])?;
    let delay = delay
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|d| d.is_finite() && *d >= 0.0)?;
    let rest = rest.trim();
    // `url=` is optional; the address may be quoted.
    let target = match rest.get(..3) {
        Some(u) if u.eq_ignore_ascii_case("url") && rest[3..].trim_start().starts_with('=') => {
            rest[3..].trim_start()[1..].trim()
        }
        _ => rest,
    };
    let target = target
        .strip_prefix(['"', '\''])
        .map_or(target, |t| t.trim_end_matches(['"', '\'']));
    // A meta tag's value is HTML: `&amp;` and the like.
    let target = html::decode(target);
    let next = base.join(target.trim()).ok()?;
    let mut same = next.clone();
    same.set_fragment(base.fragment());
    (matches!(next.scheme(), "http" | "https") && same != *base).then(|| {
        (
            Duration::from_secs_f64(delay.min(PAGE_WAIT.as_secs_f64())),
            next,
        )
    })
}

/// The redirect a page's `<meta http-equiv="refresh" content="…">` makes (`refresh_target`).
pub(super) fn meta_refresh(page: &[u8], base: &Url) -> Option<(Duration, Url)> {
    let page = String::from_utf8_lossy(page);
    html::tags(&page, "meta").find_map(|(_, tag)| {
        html::attribute(tag, "http-equiv")
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("refresh"))
            .then(|| html::attribute(tag, "content"))
            .flatten()
            .and_then(|c| refresh_target(&c, base))
    })
}

/// The `name=value` pairs a response's `Set-Cookie` headers set.
pub(crate) fn set_cookies(h: &HeaderMap) -> Vec<String> {
    h.get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .filter_map(|v| v.split(';').next())
        .map(str::trim)
        .filter(|c| c.contains('='))
        .map(str::to_owned)
        .collect()
}

/// `cookies` added to the request's `Cookie` header, each replacing one of the same name.
pub(crate) fn add_cookies(headers: &mut HeaderMap, cookies: &[String]) {
    if cookies.is_empty() {
        return;
    }
    let name = |c: &str| c.split('=').next().unwrap_or_default().trim().to_owned();
    let new: HashSet<String> = cookies.iter().map(|c| name(c)).collect();
    let mut all: Vec<String> = header_str(headers, header::COOKIE)
        .unwrap_or_default()
        .split(';')
        .map(str::trim)
        .filter(|c| !c.is_empty() && !new.contains(&name(c)))
        .map(str::to_owned)
        .collect();
    all.extend(cookies.iter().cloned());
    if let Ok(v) = HeaderValue::from_str(&all.join("; ")) {
        headers.insert(header::COOKIE, v);
    }
}

/// The first request of a download, retried as a connection is (`retry_wait`) when it fails
/// in a way a later try may not: a server busy at the moment the download starts no longer
/// fails the whole download. With the answer (and the headers to go on with, `get`), how long its
/// last request waited for it: a waiting page's delay isn't the server's time to first byte.
pub(super) async fn first_get(
    client: &Client,
    url: &Url,
    headers: &HeaderMap,
    opts: &Options,
    expects: bool,
    shared: &Shared,
    cancel: &CancellationToken,
) -> Result<((Response, HeaderMap), Duration), Error> {
    let server = crate::hosts::server_of(url);
    let ((resp, headers, took), _) = first_try(opts, shared, cancel, &server, || {
        get(
            client,
            url.clone(),
            headers.clone(),
            opts.post.as_ref(),
            opts.site_agent(),
            expects,
            opts.cookie_jar.as_deref(),
            cancel,
        )
    })
    .await?;
    // #1460: an answer no larger than a page where the browser's file is larger than any, told
    // here so the address the browser's download ended at is asked instead (#630).
    if let Some(sent) = answer_size(resp.status(), resp.headers(), resp.content_length()) {
        not_the_file(opts.expected_size, sent)?;
    }
    Ok(((resp, headers), took))
}

/// The whole file's size an answer gives: a 200's length, a 206's total; None when it doesn't
/// say (a chunked answer, a 206 of unknown total).
pub(super) fn answer_size(
    status: StatusCode,
    headers: &HeaderMap,
    len: Option<u64>,
) -> Option<u64> {
    match status {
        StatusCode::OK => len,
        StatusCode::PARTIAL_CONTENT => parse_content_range(headers).ok().and_then(|(.., t)| t),
        _ => None,
    }
}

/// `Error::NotTheFile` when the server's answer, `sent` bytes in all, is no larger than a web
/// page (`PAGE_PEEK`) where the browser's own download of the link announced a file of `size`
/// bytes, larger than any page (#1460, `Options::expected_size`): an error, a notice or an empty
/// answer in the file's place, which a type alone doesn't tell (JSON, plain text, none). Sizes
/// that differ less are left alone: a file the server changed, a browser's estimate.
pub(super) fn not_the_file(size: Option<u64>, sent: u64) -> Result<(), Error> {
    match size {
        Some(size) if size > PAGE_PEEK as u64 && sent <= PAGE_PEEK as u64 => {
            Err(Error::NotTheFile { size, sent })
        }
        _ => Ok(()),
    }
}

/// [`not_the_file`] for an answer that doesn't say its size (chunked): its first bytes, up to
/// one more than a page has, are read (still first in the body returned); an answer that ends
/// before is no larger than a page. Nothing is read when the browser announced no larger file.
pub(super) async fn not_short(
    body: Body,
    size: Option<u64>,
    cancel: &CancellationToken,
) -> Result<Body, Error> {
    if size.is_none_or(|n| n <= PAGE_PEEK as u64) {
        return Ok(body);
    }
    let (body, first) = peek(body, PAGE_PEEK + 1, cancel).await?;
    not_the_file(size, first.len() as u64)?;
    Ok(body)
}

/// What asking again says about an answer that ended without saying its length (#2222).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EndSays {
    /// The file is as long as what arrived: it came whole.
    Whole,
    /// The file goes on past what arrived: cut short. Its size when the server said it.
    Short(Option<u64>),
    /// Nothing to go by: no size or range this time either, another version, no answer.
    Unknown,
}

/// How long the second look at a file whose end said nothing (#2222) may take: a server that
/// doesn't answer by then leaves it unchecked.
pub(super) const END_CHECK_WAIT: Duration = Duration::from_secs(30);

/// The range a second look asks for after `got` bytes arrived without a length (#2222): from
/// the last byte that arrived, so that a whole file answers with that byte and its size, and a
/// longer one with the rest.
pub(super) fn end_check_from(got: u64) -> u64 {
    got.saturating_sub(1)
}

/// The answer (`status`, `headers`) to a request for the bytes from [`end_check_from`] on, after
/// an answer whose headers were `first` ended at `got` bytes without saying its length (#2222):
/// its size (a 206's Content-Range, a 200's Content-Length) against what arrived. An answer for
/// another version (another ETag, Last-Modified or content coding) says nothing about this one.
/// A 200 is the whole file sent again, the range ignored: a file made as it is asked for (a zip
/// built on the fly, an export, a page) may come longer the second time, so a longer one counts
/// as this file only when both answers carry the same strong ETag or the same Last-Modified.
pub(super) fn end_says(
    got: u64,
    first: &HeaderMap,
    status: StatusCode,
    headers: &HeaderMap,
) -> EndSays {
    let differs = |name: header::HeaderName| match (
        header_str(first, name.clone()),
        header_str(headers, name),
    ) {
        (Some(a), Some(b)) => a.trim() != b.trim(),
        _ => false,
    };
    if differs(header::ETAG)
        || differs(header::LAST_MODIFIED)
        || content_encoding(first) != content_encoding(headers)
    {
        return EndSays::Unknown;
    }
    let size = |total: u64| match total.cmp(&got) {
        std::cmp::Ordering::Equal => EndSays::Whole,
        std::cmp::Ordering::Greater => EndSays::Short(Some(total)),
        // Shorter than what arrived: not the file that came.
        std::cmp::Ordering::Less => EndSays::Unknown,
    };
    match status {
        StatusCode::PARTIAL_CONTENT => match parse_content_range(headers) {
            Ok((.., Some(total))) => size(total),
            // Its size unsaid, but bytes past the last one that arrived.
            Ok((start, end, None)) if start <= got && end >= got => EndSays::Short(None),
            _ => EndSays::Unknown,
        },
        StatusCode::OK => {
            let same_version = || {
                let strong = |h: &HeaderMap| {
                    header_str(h, header::ETAG)
                        .map(str::trim)
                        .filter(|e| !e.starts_with("W/"))
                        .map(str::to_owned)
                };
                let date = |h: &HeaderMap| {
                    header_str(h, header::LAST_MODIFIED).map(|d| d.trim().to_owned())
                };
                matches!((strong(first), strong(headers)), (Some(a), Some(b)) if a == b)
                    || matches!((date(first), date(headers)), (Some(a), Some(b)) if a == b)
            };
            match header_str(headers, header::CONTENT_LENGTH).and_then(|n| n.trim().parse().ok()) {
                Some(len) if len == got => EndSays::Whole,
                Some(len) if len > got && same_version() => EndSays::Short(Some(len)),
                _ => EndSays::Unknown,
            }
        }
        // Nothing from the last byte on: an empty file is whole; a longer one isn't this file.
        StatusCode::RANGE_NOT_SATISFIABLE if got == 0 => EndSays::Whole,
        _ => EndSays::Unknown,
    }
}

/// The server's answer to `asked`, `got` bytes in, ended without saying its length (#2222): with
/// a clean close (no length, no chunks) or its last chunk, which a cut connection, a proxy or the
/// server's own time limit sends as well as the file's real end. Asked once more for the bytes
/// from the last one that arrived (as connection 1 asked, through the browser-like connection
/// when it is the one that got through), its size says: Ok(true) when the file is whole,
/// `Error::ShortBody` when it goes on past what arrived, Ok(false) when nothing tells (said in
/// the download's log). A form's answer isn't asked again: a POST may do something each time.
#[allow(clippy::too_many_arguments)]
pub(super) async fn check_end(
    got: u64,
    first: &HeaderMap,
    url: &Url,
    headers: &HeaderMap,
    post: Option<&Bytes>,
    client: &Client,
    browser: Option<&crate::browserlike::Browser>,
    opts: &Options,
    shared: &Shared,
    cancel: &CancellationToken,
) -> Result<bool, Error> {
    let says = if post.is_some() {
        EndSays::Unknown
    } else {
        let mut asked = headers.clone();
        asked.insert(header::RANGE, range_value_open(end_check_from(got)));
        let look = async {
            match browser {
                Some(b) => {
                    let (head, body, _) = b.get(url.clone(), asked, true, cancel).await?;
                    drop(body);
                    Ok((head.status, head.headers))
                }
                None => {
                    let req = build(
                        client,
                        url.clone(),
                        None,
                        &asked,
                        opts.site_agent(),
                        opts.cookie_jar.as_deref(),
                    );
                    // Its body isn't read: dropped, its connection closes.
                    let resp = req.send().await?;
                    Ok((resp.status(), resp.headers().clone()))
                }
            }
        };
        match cancellable(cancel, async {
            Ok(tokio::time::timeout(END_CHECK_WAIT, look).await)
        })
        .await?
        {
            Ok(Ok((status, h))) => end_says(got, first, status, &h),
            Ok(Err(Error::Cancelled)) => return Err(Error::Cancelled),
            Ok(Err(_)) | Err(_) => EndSays::Unknown,
        }
    };
    match says {
        EndSays::Whole => {
            shared.event(format!(
                "The server didn't say the file's size until asked again: {}, all of it arrived",
                disk::human(got)
            ));
            Ok(true)
        }
        EndSays::Short(total) => {
            shared.event(match total {
                Some(total) => format!(
                    "The server's answer ended at {} without saying its size, but the file is {}: it was cut short",
                    disk::human(got),
                    disk::human(total)
                ),
                None => format!(
                    "The server's answer ended at {} without saying its size, but the file goes on: it was cut short",
                    disk::human(got)
                ),
            });
            Err(Error::ShortBody)
        }
        EndSays::Unknown => {
            shared.event(format!(
                "The server never said the file's size, and asking again didn't tell: whether all of it arrived ({}) can't be checked",
                disk::human(got)
            ));
            Ok(false)
        }
    }
}

/// `attempt` retried as `first_get` does; with its result, how long the try that got it took.
pub(super) async fn first_try<T, F, Fut>(
    opts: &Options,
    shared: &Shared,
    cancel: &CancellationToken,
    server: &str,
    mut attempt: F,
) -> Result<(T, Duration), Error>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<T, Error>>,
{
    let mut failures = 0;
    let mut silences = 0;
    let mut busy = Busy::default();
    let mut since = None;
    loop {
        let asked = std::time::Instant::now();
        match cancellable(cancel, attempt()).await {
            Ok(got) => return Ok((got, asked.elapsed())),
            // A server silent for the whole timeout, twice: it fails now, with why.
            Err(e) if e.silent() && silences + 1 >= FIRST_SILENCES => return Err(e),
            Err(e @ Error::Throttled(_, after)) => {
                let Some(wait) = busy.next(opts, server, after) else {
                    return Err(e);
                };
                shared.event(busy_event(0, &e, &wait));
                shared.conn(0, |c| c.status = ConnStatus::Retrying(e.clone()));
                busy_wait(opts, cancel, server, wait).await?;
            }
            Err(e) if e.transient() && keep_trying(opts, failures + 1, &e, since) => {
                since.get_or_insert_with(std::time::Instant::now);
                failures += 1;
                silences += u32::from(e.silent());
                shared.event(format!("Connection 1: {e}; retrying"));
                shared.conn(0, |c| c.status = ConnStatus::Retrying(e.clone()));
                if let Some(delay) = retry_wait(opts, failures, &e) {
                    cancellable(cancel, async {
                        tokio::time::sleep(delay).await;
                        Ok(())
                    })
                    .await?;
                }
            }
            Err(e) => return Err(e),
        }
    }
}

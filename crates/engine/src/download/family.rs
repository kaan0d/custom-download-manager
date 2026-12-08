//! Address families, refusals and the first request's browser-like retry.

#[allow(unused_imports)]
use super::*;

/// The flush time the next flush is judged by. A forced save says nothing of the next one: the
/// last runs once the connections have stopped, and the first as they start, before they have
/// written much (it usually claims nothing and flushes nothing); the first one, which also paid
/// for creating the part file, once delayed the first save of progress past the end of a short
/// download (#518).
pub(super) fn forced_gap(force: bool, took: Duration) -> Duration {
    if force { Duration::ZERO } else { took }
}

/// A refusal of the address asked for that the browser's own download got past (#630): any
/// status but the file's. A one-time link the browser already spent answers whatever its site
/// chose: 404 or 410 (forgotten, gone), 401 or 403 (a token bound to the browser's session),
/// 412 (FileHippo's answer to whatever isn't a browser), 400, 500, a status of its own
/// (an ebook site's 517, #2358), or "busy" (429, 503) forever. Where the browser's download ended
/// is asked once then; when that is refused too, the link's own answer stands. A site's bot
/// check stays the site's call (#376).
pub(super) fn link_refused(e: &Error) -> bool {
    matches!(e, Error::Status(_) | Error::Throttled(..))
        // The site's page where the browser got the file (#701): its link spent, or bound to
        // the browser's visit. So is an answer far smaller than the browser's file (#1460).
        || matches!(e, Error::GotWebPage | Error::NotTheFile { .. })
        // A bot check on the link while the browser's download ended where there is none
        // (#2614: Moddb's mirror address behind Cloudflare, its file on a CDN without it).
        || matches!(e, Error::BotCheck)
}

tokio::task_local! {
    /// The host that answered a first request with a plain 403 (or a 401 without a login sent,
    /// #2591), and its address that did (#1660): set by `get`, read by `FirstAsk::at` around it.
    pub(super) static FORBIDDEN_BY: std::cell::Cell<Option<Refuser>>;
}

/// Who refused a request with a plain 403 (or a 401 to a request without a login, #2591): the
/// host, and its address that answered.
pub(super) type Refuser = (String, std::net::IpAddr);

pub(super) fn family_name(v4: bool) -> &'static str {
    if v4 { "IPv4" } else { "IPv6" }
}

/// #1660: a host a download asks over its other IP family, after it refused a request with a
/// plain 403. Some file hosts sign a link for the address that loaded its page, and a browser
/// that loaded it over IPv4 leaves a link CDM's IPv6 connection is refused with (or the other
/// way round): a fresh link that looks expired.
///
/// The choice is the download's own (`Options::family`), never the process's: another download
/// of the same host, running or to come, keeps the family its own link works over, and meets
/// its own 403 if it has one. [`FamilySwitch::begin`] gives the options to ask once more with,
/// through a new client (no kept-alive socket of the refused family), once, without the
/// retries of a temporary failure. When that is answered, [`FamilySwitch::keep`] makes the
/// download's options keep the host to that family (every client it makes from then on, its
/// resume state for a later run) and [`FamilySwitch::said`] goes to its log; otherwise nothing
/// was changed and the 403 goes on as it did.
#[derive(Clone, Debug)]
pub(super) struct FamilySwitch {
    pub(super) host: String,
    pub(super) v4: bool,
}

impl FamilySwitch {
    /// Begun when the host has an address of the other family
    /// and the refusal came from the host itself (never through a proxy, whose address the host
    /// sees: `dns::other_family`): with `opts` kept to that family. Otherwise what the log
    /// should say of it, if anything.
    pub(super) fn begin(
        opts: &Options,
        by: Option<Refuser>,
    ) -> Result<(FamilySwitch, Options), Option<String>> {
        let Some((host, by)) = by else {
            return Err(None);
        };
        // Once per host and download: one already kept to a family was switched before.
        if opts.family_of(&host).is_some() {
            return Err(None);
        }
        let v4 = !by.is_ipv4();
        match dns::other_family(&host, by) {
            dns::OtherFamily::Has => {
                let switch = FamilySwitch { host, v4 };
                let mut kept = opts.clone();
                switch.keep(&mut kept);
                Ok((switch, kept))
            }
            dns::OtherFamily::No => Err(None),
        }
    }

    pub(super) fn keep(&self, opts: &mut Options) {
        opts.keep_family(&self.host, self.v4);
    }

    pub(super) fn said(&self) -> String {
        format!(
            "{} refused over {}, downloading over {}",
            self.host,
            family_name(!self.v4),
            family_name(self.v4)
        )
    }
}

impl Options {
    /// Keeps `host` to one IP family for this download (IPv4 when `v4`; `Options::family`).
    pub(super) fn keep_family(&mut self, host: &str, v4: bool) {
        self.family.retain(|(h, _)| !h.eq_ignore_ascii_case(host));
        self.family.push((host.to_ascii_lowercase(), v4));
    }

    /// The IP family this download keeps `host` to, if any (IPv4 when true).
    pub(super) fn family_of(&self, host: &str) -> Option<bool> {
        let kept = self
            .family
            .iter()
            .find(|(h, _)| h.eq_ignore_ascii_case(host));
        kept.map(|(_, v4)| *v4)
    }
}

/// `asking` (a `get`), with who refused it with a plain 403, if someone did.
pub(super) async fn noting_refuser<T>(asking: impl Future<Output = T>) -> (T, Option<Refuser>) {
    FORBIDDEN_BY
        .scope(Default::default(), async {
            let got = asking.await;
            (got, FORBIDDEN_BY.with(|c| c.take()))
        })
        .await
}

/// What asking over the other IP family came to ([`FamilySwitch`]).
pub(super) enum OtherFamilyAsk {
    /// Answered: the client and answer to go on with, and the switch to keep.
    Answered(Box<(Client, (Response, HeaderMap, Duration), FamilySwitch)>),
    /// Not asked, or not answered: the 403 stands. With what the log says of it, if anything.
    No(Option<String>),
}

/// #1660: `get` once more over the other IP family, after `by` refused it with 403
/// ([`FamilySwitch`]): one request with a new client, never retried.
#[allow(clippy::too_many_arguments)]
pub(super) async fn get_over_other_family(
    opts: &Options,
    url: &Url,
    headers: &HeaderMap,
    as_get: &AsGet,
    seen: &Arc<crate::server::ServerSeen>,
    expects: bool,
    by: Option<Refuser>,
    cancel: &CancellationToken,
) -> Result<OtherFamilyAsk, Error> {
    let (switch, kept) = match FamilySwitch::begin(opts, by) {
        Ok(begun) => begun,
        Err(said) => return Ok(OtherFamilyAsk::No(said)),
    };
    let again = match client(&kept, url, as_get, seen) {
        Ok(client) => {
            let (url, headers) = (url.clone(), headers.clone());
            let (post, agent) = (kept.post.as_ref(), kept.site_agent());
            cancellable(
                cancel,
                get(
                    &client,
                    url,
                    headers,
                    post,
                    agent,
                    expects,
                    kept.cookie_jar.as_deref(),
                    cancel,
                ),
            )
            .await
            .map(|answer| (client, answer))
        }
        Err(e) => Err(e),
    };
    match again {
        Ok((client, answer)) => Ok(OtherFamilyAsk::Answered(Box::new((client, answer, switch)))),
        Err(e @ Error::Cancelled) => Err(e),
        Err(_) => Ok(OtherFamilyAsk::No(None)),
    }
}

/// A look's request (`probe_kept`), for asking it over the other IP family.
pub(super) struct Look<'a> {
    pub(super) url: &'a Url,
    pub(super) headers: &'a HeaderMap,
    pub(super) as_get: &'a AsGet,
    pub(super) seen: &'a Arc<crate::server::ServerSeen>,
    pub(super) expects: bool,
}

impl Look<'_> {
    /// `asked` (through `client`, with `opts`), or when it is a 403 (or a 401 without a login,
    /// #2591) the other family answers, that answer with its client; the switch is noted in
    /// `family` for the download.
    pub(super) async fn over_other_family(
        &self,
        opts: &Options,
        client: Client,
        asked: Result<(Response, HeaderMap, Duration), Error>,
        by: Option<Refuser>,
        family: &mut Option<FamilySwitch>,
    ) -> Result<(Client, Result<(Response, HeaderMap, Duration), Error>), Error> {
        let Err(e) = asked else {
            return Ok((client, asked));
        };
        if !family_refused(&e) {
            return Ok((client, Err(e)));
        }
        let cancel = CancellationToken::new();
        let (url, headers, expects) = (self.url, self.headers, self.expects);
        match get_over_other_family(
            opts,
            url,
            headers,
            self.as_get,
            self.seen,
            expects,
            by,
            &cancel,
        )
        .await?
        {
            OtherFamilyAsk::Answered(answered) => {
                let (client, answer, switch) = *answered;
                *family = Some(switch);
                Ok((client, Ok(answer)))
            }
            OtherFamilyAsk::No(_) => Ok((client, Err(e))),
        }
    }
}

/// What a download's first request needs besides its address, headers and options.
pub(super) struct FirstAsk<'a> {
    pub(super) as_get: &'a AsGet,
    pub(super) seen: &'a Arc<crate::server::ServerSeen>,
    pub(super) expects: bool,
    pub(super) shared: &'a Shared,
    pub(super) cancel: &'a CancellationToken,
}

/// A first request's client, its answer (or why not) and whether it went as CDM (#372).
pub(super) type FirstAnswer = (
    Client,
    Result<((Response, HeaderMap), Duration), Error>,
    bool,
);

impl FirstAsk<'_> {
    /// `first_get` at `url` with its client; asked once more as CDM when the browser's
    /// User-Agent is refused (#372, `opts` then goes on as CDM: the third value says so).
    pub(super) async fn at(
        &self,
        opts: &mut Options,
        url: &Url,
        headers: &HeaderMap,
    ) -> Result<FirstAnswer, Error> {
        let (shared, cancel, expects) = (self.shared, self.cancel, self.expects);
        let client0 = client(opts, url, self.as_get, self.seen)?;
        let (first, by) = noting_refuser(first_get(
            &client0, url, headers, opts, expects, shared, cancel,
        ))
        .await;
        // #1660: a 403 may be the link's signature refusing this IP family; the other one is
        // asked first, since it changes nothing else about the download (its User-Agent stays).
        let (client0, first) = self
            .over_other_family(opts, url, headers, client0, first, by)
            .await?;
        match first {
            Err(e) if agent_refused(&e) && opts.agent_fallback.is_some() => {
                // #372: the rest of the download goes as CDM too.
                opts.user_agent = opts.agent_fallback.take().unwrap_or_default();
                shared.event(
                    "The server refused the browser's User-Agent; asking as Custom Download Manager",
                );
                let client1 = client(opts, url, self.as_get, self.seen)?;
                let (first, by) = noting_refuser(first_get(
                    &client1, url, headers, opts, expects, shared, cancel,
                ))
                .await;
                // Refused so again: a site that refuses the browser's User-Agent and this
                // family at once is asked as CDM over the other family too.
                let (client1, first) = self
                    .over_other_family(opts, url, headers, client1, first, by)
                    .await?;
                Ok((client1, first, true))
            }
            first => Ok((client0, first, false)),
        }
    }

    /// `first` (asked through `client`), or when it is a plain 403 (or a 401 without a login,
    /// #2591) that the other IP family answers (#1660, [`FamilySwitch`]), that answer with its
    /// client: `opts` then keeps the host to that family, and the log says so.
    pub(super) async fn over_other_family(
        &self,
        opts: &mut Options,
        url: &Url,
        headers: &HeaderMap,
        client: Client,
        first: Result<((Response, HeaderMap), Duration), Error>,
        by: Option<Refuser>,
    ) -> Result<(Client, Result<((Response, HeaderMap), Duration), Error>), Error> {
        let Err(e) = first else {
            return Ok((client, first));
        };
        if !family_refused(&e) {
            return Ok((client, Err(e)));
        }
        let (as_get, seen, expects) = (self.as_get, self.seen, self.expects);
        match get_over_other_family(opts, url, headers, as_get, seen, expects, by, self.cancel)
            .await?
        {
            OtherFamilyAsk::Answered(answered) => {
                let (client, (resp, headers, took), switch) = *answered;
                switch.keep(opts);
                self.shared.event(switch.said());
                // As `first_get` checks its answer (#1460).
                let sized = answer_size(resp.status(), resp.headers(), resp.content_length());
                let checked = sized.map_or(Ok(()), |s| not_the_file(opts.expected_size, s));
                Ok((client, checked.map(|()| ((resp, headers), took))))
            }
            OtherFamilyAsk::No(said) => {
                if let Some(said) = said {
                    self.shared.event(said);
                }
                Ok((client, Err(e)))
            }
        }
    }

    /// #1422: the first request once more, after the site's bot check refused the download's
    /// User-Agent and the browser-like connection too (`refused`, the error told if this fails
    /// as well): on CDM's own connection under `own` (`Options::own_agent`), at the same address
    /// with the same headers (cookies, Referer, range), once. With the answer, the options and
    /// client the download goes on with; the site is remembered for the session.
    pub(super) async fn as_own(
        &self,
        opts: &Options,
        own: String,
        url: &Url,
        headers: &HeaderMap,
        refused: Error,
    ) -> Result<(Options, Client, ((Response, HeaderMap), Duration)), Error> {
        let (shared, cancel) = (self.shared, self.cancel);
        let host = url.host_str().unwrap_or("?");
        shared.event(format!(
            "{host}: refused the way a browser connects too; asking once more as Mister \
             Download Manager itself ({own})"
        ));
        let opts = speaking_own(opts, own);
        let client = client(&opts, url, self.as_get, self.seen)?;
        match first_get(&client, url, headers, &opts, self.expects, shared, cancel).await {
            Ok(answer) => {
                crate::agent::remember_own(url);
                shared.event(format!(
                    "{host}: let Custom Download Manager through under its own name; \
                     downloading so (remembered for this session)"
                ));
                Ok((opts, client, answer))
            }
            Err(e @ Error::Cancelled) => Err(e),
            Err(e) => {
                shared.event(format!("{host}, asked as Custom Download Manager: {e}"));
                Err(refused)
            }
        }
    }
}

/// A refusal the other IP family may not get (#1660): a plain 403, or a 401 to a request that
/// sent no login (#2591; `get` notes who refused only then, so a login's 401 is never asked
/// again: its prompt comes as before).
pub(super) fn family_refused(e: &Error) -> bool {
    matches!(e, Error::Status(s) if matches!(s.as_u16(), 401 | 403))
}

/// A plain 403, which a browser's User-Agent may have brought on (#372). A site's bot check
/// isn't asked again as CDM: it gets one try the way a browser connects (`browser_first`).
pub(super) fn agent_refused(e: &Error) -> bool {
    matches!(e, Error::Status(s) if s.as_u16() == 403)
}

/// A first answer that refuses CDM's connection for not being a browser's (#668): the site's bot
/// check (`Error::BotCheck`, Cloudflare's), or 412 Precondition Failed, which CDM's first
/// request, sent without any precondition (no `If-…` header), can only get as such a refusal
/// (FileHippo's, #630).
pub(super) fn refused_as_a_program(e: &Error) -> bool {
    matches!(e, Error::BotCheck) || matches!(e, Error::Status(s) if s.as_u16() == 412)
}

/// The User-Agent a download may name itself with at a site whose bot check refused it
/// (#1422, `Options::own_agent`): never in place of one the request's own headers carry (the
/// caller's choice), nor when it is the download's already.
pub(super) fn own_agent(opts: &Options, headers: &HeaderMap) -> Option<String> {
    opts.own_agent
        .clone()
        .filter(|own| *own != opts.user_agent && !headers.contains_key(header::USER_AGENT))
}

/// `opts` speaking under CDM's own name `own` (#1422): no other User-Agent is tried after it.
pub(super) fn speaking_own(opts: &Options, own: String) -> Options {
    let mut opts = opts.clone();
    opts.speak_as(own);
    opts.agent_fallback = None;
    opts
}

/// #668: the first request once more, after the site refused CDM's own connection as a
/// program's (`refused_as_a_program`, its error `refused`): through the browser-like connection
/// (`crate::browserlike`), at the same address with the same headers, once, its answer checked
/// as the first one is. When that fails too, `refused` is what is told (the error users know,
/// with its way out: the browser), the reason in the event log. With the answer, the connection
/// the download goes on with.
pub(super) async fn browser_first(
    opts: &Options,
    url: &Url,
    headers: &HeaderMap,
    refused: Error,
    expects: bool,
    shared: &Shared,
    cancel: &CancellationToken,
) -> Result<
    (
        Arc<crate::browserlike::Browser>,
        Head,
        Body,
        HeaderMap,
        Duration,
        Option<FamilySwitch>,
    ),
    Error,
> {
    if !crate::browserlike::AVAILABLE {
        return Err(refused);
    }
    let host = url.host_str().unwrap_or("?");
    shared.event(format!(
        "{host}: {refused}; asking once more the way a browser connects"
    ));
    let (b, asked, switch) = match browser_ask(opts, url, headers, expects, cancel).await {
        Ok(got) => got,
        Err(e @ Error::Cancelled) => return Err(e),
        Err(e) => {
            shared.event(format!("{host}, asked the way a browser connects: {e}"));
            return Err(refused);
        }
    };
    let (head, body, headers, took) = asked;
    if let Some(switch) = &switch {
        shared.event(switch.said());
    }
    shared.event(format!(
        "{host}: the browser-like connection got through; downloading on it"
    ));
    Ok((b, head, body, headers, took, switch))
}

/// A first request and its answer through the browser-like connection.
pub(super) type BrowserAnswer = (
    Arc<crate::browserlike::Browser>,
    (Head, Body, HeaderMap, Duration),
    Option<FamilySwitch>,
);

/// #1778: the first request the way a browser connects at once, when a site rule asks for it
/// (`Options::browser_first`), with its answer (the file's: `check_first`). None when it isn't
/// asked for, can't be (a build without it, a form's POST) or didn't get the file: the request
/// then goes on CDM's own connection as any other, the reason told to `event`.
pub(super) async fn browser_at_once(
    opts: &Options,
    url: &Url,
    headers: &HeaderMap,
    expects: bool,
    event: impl Fn(String),
    cancel: &CancellationToken,
) -> Result<Option<BrowserAnswer>, Error> {
    if !opts.browser_first || !crate::browserlike::AVAILABLE || opts.post.is_some() {
        return Ok(None);
    }
    let host = url.host_str().unwrap_or("?");
    match browser_ask(opts, url, headers, expects, cancel).await {
        Ok(got) => {
            event(format!(
                "{host}: asked the way a browser connects from the start, as its site rule says"
            ));
            if let Some(switch) = &got.2 {
                event(switch.said());
            }
            Ok(Some(got))
        }
        Err(e @ Error::Cancelled) => Err(e),
        Err(e) => {
            event(format!(
                "{host}, asked the way a browser connects as its site rule says: {e}; asking on                  Custom Download Manager's own connection"
            ));
            Ok(None)
        }
    }
}

/// The browser-like connection for `url`, and its answer to the first request (`browser_first`,
/// `probe_kept`): the file's, or why not.
pub(super) async fn browser_ask(
    opts: &Options,
    url: &Url,
    headers: &HeaderMap,
    expects: bool,
    cancel: &CancellationToken,
) -> Result<
    (
        Arc<crate::browserlike::Browser>,
        (Head, Body, HeaderMap, Duration),
        Option<FamilySwitch>,
    ),
    Error,
> {
    let b = Arc::new(crate::browserlike::Browser::new(opts, url, headers)?);
    let asked = std::time::Instant::now();
    let (head, body, with) = b.get(url.clone(), headers.clone(), false, cancel).await?;
    let took = asked.elapsed();
    // #1660: past the bot check, the link's own 403 may be this IP family's: asked once over
    // the other one, on a browser-like connection of its own.
    let by = (head.status == StatusCode::FORBIDDEN && !is_bot_check(head.status, &head.headers))
        .then(|| Some((head.url.host_str()?.to_owned(), head.from?.ip())))
        .flatten();
    if let Ok((switch, kept)) = FamilySwitch::begin(opts, by) {
        drop(body);
        let b = Arc::new(crate::browserlike::Browser::new(&kept, url, headers)?);
        let asked = std::time::Instant::now();
        let again = match b.get(url.clone(), headers.clone(), false, cancel).await {
            Ok((head, body, with)) => crate::browserlike::check_first(&head, expects)
                .map(|()| (head, body, with, asked.elapsed())),
            Err(e) => Err(e),
        };
        return match again {
            Ok(answer) => Ok((b, answer, Some(switch))),
            Err(e @ Error::Cancelled) => Err(e),
            // The 403 stands, as `check_first` tells it.
            Err(_) => Err(Error::Status(head.status)),
        };
    }
    crate::browserlike::check_first(&head, expects)?;
    Ok((b, (head, body, with, took), None))
}

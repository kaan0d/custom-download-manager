//! Custom Download Manager's browser native messaging host (Chrome, Edge, Brave and the other Chromium browsers).
//!
//! - Started by the browser: reads native messages (u32 LE length + JSON) from stdin, hands each
//!   download to the running Custom Download Manager over cdm-ipc (starting Custom Download Manager if needed), answers
//!   `{"ok": …}`. A download Options says to leave to the browser (browser, integration off:
//!   `cdm_ipc::capture`) is answered `{"ok": false}` without starting anything, and the
//!   extension lets the browser have it. `{"rules": true}` asks whether this browser's downloads
//!   are taken: `{"ok": true, "capture": true}`.
//! - The download button over videos: `{"panel": true, "url": page}` asks whether it may show on
//!   that page (`{"ok": …}`, Options' rules);
//!   `{"video": true, "url": page}` opens the Download
//!   video window for it (`src`: the video's own file, or its stream's manifest; with
//!   `explicit`, the toolbar button's list of the tab's media asked, wherever the button shows);
//!   `{"hideSite": host}` keeps it off that site from now on;
//!   `{"openOptions": true}` opens Options where it is set up; `{"setTake": bool}`, `{"setVideo":
//!   bool}` and `{"setBelow": bytes}` save the popup's settings in the app.
//! - The button's quality menu (announced by `"videoLookup": true` in the answer to `hello` and
//!   `rules`): `{"videoLookup": {page, src, title, referrer, storeId}}` has the running app look
//!   the video up, `{"videoPoll": {token}}` asks how it goes, `{"videoPick": {token, choice,
//!   storeId}}` downloads the choice made. Each is answered `{"ok": true, "lookup": {state, …}}`
//!   (`cdm_ipc::api::VideoLookupAnswer`), never with a `why`; none of them starts the app
//!   (`use-window`: the button's click then opens the Download video window as before). A
//!   question waits here while the look-up runs, up to 1.5 s ([`POLL_WAIT`]).
//! - The right-click menu's links (a page's, a selection's): `{"links": [...], referrer, cookies}`,
//!   handed over as one list. A list longer than a message may be (`cdm_ipc::MAX_MESSAGE`, 1 MB)
//!   comes in parts, each with `"linksPart": {batch, index, count}` and the page's context, each
//!   handed over as it comes; the app puts them back together (crates/app/src/linkparts.rs).
//!   `"pageImages": [...]` (#1781) names those of the links that are pictures located on the page,
//!   which Link grabber hides while "Hide images located on this web page" is ticked.
//! - The toolbar button's list of downloads (#1496): `{"recent": {filter, search, limit, have,
//!   px}}` asks the running app for its newest downloads (`cdm_ipc::RecentAsk`), answered
//!   `{"ok": true, "recent": {…}}` (`cdm_ipc::api::RecentAnswer`: the downloads, the counts, the
//!   file type icons the popup lacks); `{"downloadAct": {act, id}}` acts on one (open it, show
//!   it in its folder, copy its file, share it, pause, resume, remove, delete…), answered
//!   `{"ok": true, "act": {done, why}}`. Neither starts the app: without one running, or with
//!   one older than the list, the answer says so in `appState` (`off`, `old`, `busy`), never
//!   in a `why` that would mark the browser as not connected.
//! - `customdownloadmanager-nmhost --register` / `--unregister`: writes / removes the host
//!   manifests (Chromium's name the extension's origin): beside this exe, with the per-user (HKCU) registry entries the browsers look up; with `--all-users`
//!   (the installer, installing for everyone, elevated) under HKLM instead, where an entry in
//!   its 32-bit view naming another manifest, which the browsers would read first, is removed
//!   (#1688).
//! - `customdownloadmanager-nmhost --repair`: what the app runs at its start (#818): a browser's
//!   registration that leads nowhere (its manifest or helper gone: a copy run from inside a zip,
//!   moved or deleted) is pointed at this copy, for this user; one that works is left alone,
//!   whichever copy it names. It adds none where there was none (the setup's box).
//! - Neither registers a copy in a temporary folder (an archive run without extracting it first,
//!   whose tool deletes the folder afterwards), nor a portable one.

use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

mod win32;

use cdm_ipc::browsers::HOST_NAME;
use cdm_ipc::browsers::{Holder, HostEntries, RegView, Repair, WINDOWS_HOST_KEYS, test_registry};
use cdm_ipc::extension::chromium_ids;

/// A message from the extension.
#[derive(Debug, Default, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
struct Message {
    /// Only asking for the capture rules (whether this browser is taken). `hello` (the extension
    /// installed, or the browser started) asks the same and tells the app it is there.
    rules: bool,
    hello: bool,
    /// The extension's version.
    v: Option<String>,
    url: String,
    referrer: Option<String>,
    /// The web page the download was started from, whole (#607; `cdm_ipc::Command::page_url`).
    page_url: Option<String>,
    cookies: Option<String>,
    /// The browser's cookies with their domains and flags (`cdm_ipc::Command::cookie_jar`): a
    /// video's, or a file's for every host its download went through (#1540); an older
    /// extension sends none.
    cookie_jar: Vec<cdm_ipc::BrowserCookie>,
    /// The Google account the tab's YouTube page used (`cdm_ipc::Command::google_account`).
    google_account: Option<cdm_ipc::GoogleAccount>,
    user_agent: Option<String>,
    /// `navigator.userAgentData` brands: Brave and Opera name themselves there, not in the
    /// User-Agent.
    brands: Vec<String>,
    filename: Option<String>,
    /// `filename` is only the address's, the browser having had no other (#948: Chromium, a file
    /// it would show or play, made a download by the extension's rule, which drops the answer's
    /// own name): the app names the file from the server's answer, as with no name at all.
    name_guessed: bool,
    /// Where the browser's redirects from `url` ended.
    final_url: Option<String>,
    /// The browser's own download: its size (bytes, when known) and type.
    size: Option<u64>,
    mime: Option<String>,
    /// A form's download: the body to post again, and its Content-Type.
    post: Option<String>,
    post_type: Option<String>,
    /// From a private window.
    private: bool,
    /// The user asked for this download (right-click → Download with Custom Download Manager):
    /// Options' automatic-capture rules don't apply, as IDM's "Download with IDM" takes any link.
    explicit: bool,
    /// May the download button show over videos on page `url`? With `referrer`: the tab's
    /// address, when `url` is a frame embedded from another page (its site counts too, #532).
    panel: bool,
    /// The download button was clicked: `url` is the video's page, `src` the video's own
    /// address when the page plays a plain file (not a stream assembled in the page), or the
    /// manifest of the stream its player loaded. With `explicit`, the toolbar button's list of
    /// the tab's media asked for it (#38).
    video: bool,
    src: Option<String>,
    /// The page's title (`video`): the tab's for a player in a frame of it, without the site's
    /// name (the extension's `withoutSiteName`).
    title: Option<String>,
    /// The button over a plain file (`src`, #703): it is downloaded as any file, at once.
    direct: bool,
    /// The button's "Download a part from here..." (`video`, #1662): the seconds into the video
    /// its player was at, where the part starts.
    part: Option<u32>,
    /// The button's "Show": the main window with the newest download of this address selected.
    show_download: Option<String>,
    /// The button's "Turn on": show it on this site (a host name) again.
    show_site: Option<String>,
    /// The button's menu: keep it off this site (a host name).
    hide_site: Option<String>,
    /// The button's menu: open its settings in Options (`page`: the toolbar button's popup asks
    /// for `general`).
    open_options: bool,
    page: Option<String>,
    /// The popup's "Leave small files to the browser": the size in bytes to save.
    set_below: Option<u64>,
    /// The popup's "Take downloads from the browser" and "Download button over videos".
    set_take: Option<bool>,
    set_video: Option<bool>,
    /// The toolbar button: bring Custom Download Manager's window up.
    open: bool,
    /// The extension left a download to the browser by Options' rules (it has them from
    /// `rules`) without asking about it: for CDM's log. Under its own key, with no `url`: an
    /// older host takes it for an address it can't download, and hands nothing over.
    declined: Option<Notice>,
    /// The video button's quality menu: look this video up (with the message's `cookies`,
    /// `cookieJar`, `userAgent` and `private`), ask how it goes, download the choice made. Under
    /// their own keys, with no `url`: an older host refuses them without effect.
    video_lookup: Option<LookupAsk>,
    video_poll: Option<PollAsk>,
    video_pick: Option<PickAsk>,
    /// With `video` and `videoLookup`: what the browser sent with `src` as its page's player
    /// asked for it (#900), sent again with it and each of its pieces. An older extension sends
    /// none: the page is the stream's Referer then, as before.
    fetched_with: FetchedWith,
    /// The toolbar button's list of downloads (#1496): the newest the running app has. Under
    /// its own key, with no `url`: an older host refuses it without effect.
    recent: Option<cdm_ipc::RecentAsk>,
    /// That list's buttons: one download acted on.
    download_act: Option<cdm_ipc::RecentAct>,
}

/// The headers the browser sent with a stream (`Message::fetched_with`): its Referer and Origin.
#[derive(Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
struct FetchedWith {
    referer: Option<String>,
    origin: Option<String>,
}

impl FetchedWith {
    /// The Referer for `src` (some) fetched from `page`: the one the browser sent, else the page.
    /// None without `src` (the page itself is looked up).
    fn referer(&self, src: Option<&str>, page: &str) -> Option<String> {
        src?;
        Some(
            web_header(self.referer.as_deref())
                .unwrap_or(page)
                .to_owned(),
        )
    }

    /// The Origin the browser sent with `src`, if any (only with `src`).
    fn origin(&self, src: Option<&str>) -> Option<String> {
        src?;
        web_header(self.origin.as_deref()).map(str::to_owned)
    }
}

/// `v` when it is a web address fit for a header (http or https, no space or control character,
/// at most 8 KB): what the extension takes from the browser's own request.
fn web_header(v: Option<&str>) -> Option<&str> {
    v.map(str::trim).filter(|v| {
        (v.starts_with("http://") || v.starts_with("https://"))
            && v.len() <= 8192
            && !v.chars().any(|c| c.is_whitespace() || c.is_control())
    })
}

/// The quality menu's look-up: the video's page (as the button's click sends it), the video's
/// own file or its stream's manifest when the page plays one (`src`), the page's title, the
/// page's referrer, and the cookie store the tab is in (`cookieStoreId`).
#[derive(Debug, Default, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
struct LookupAsk {
    page: String,
    src: Option<String>,
    title: Option<String>,
    referrer: Option<String>,
    store_id: Option<String>,
    silent: bool,
}

/// The quality menu: how is the look-up of `token` going?
#[derive(Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
struct PollAsk {
    token: String,
}

/// The quality menu: the choice at `choice` of look-up `token`, made in a tab of cookie store
/// `store_id` (the message's `private` says whether in a private window).
#[derive(Debug, Default, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
struct PickAsk {
    token: String,
    choice: usize,
    store_id: Option<String>,
}

/// A download the extension left to the browser: why (a `Declined` code, or `site-access`:
/// the browser doesn't let it read the site), its site and file name.
#[derive(Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
struct Notice {
    why: String,
    site: String,
    name: String,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Reply {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    /// Why it failed, for the extension to say: `not-running`, `too-large`, `refused`, `options`.
    #[serde(skip_serializing_if = "Option::is_none")]
    why: Option<&'static str>,
    /// Custom Download Manager's version (this host comes with it).
    #[serde(skip_serializing_if = "Option::is_none")]
    version: Option<&'static str>,
    /// For `rules`: whether this browser's downloads are taken at all (integration on, the
    /// browser captured); the extension leaves those alone without asking (the host checks again
    /// at each hand-off).
    #[serde(skip_serializing_if = "Option::is_none")]
    capture: Option<bool>,
    /// For `rules` when `capture` is false: why (`integration-off`, `browser`).
    #[serde(skip_serializing_if = "Option::is_none")]
    capture_off: Option<&'static str>,
    /// For `rules`: whether a .torrent is taken (Torrent settings → "Open magnet links and
    /// .torrent files with Custom Download Manager", #1058); false, the extension leaves one to
    /// the browser (`torrents`). A host before it doesn't say: the extension takes them as listed.
    #[serde(skip_serializing_if = "Option::is_none")]
    torrents: Option<bool>,
    /// A download left to the browser by Options: which rule (a `Declined` code), for the
    /// extension to say (its popup).
    #[serde(skip_serializing_if = "Option::is_none")]
    declined: Option<&'static str>,
    /// For `rules`: the app's settings the popup shows ("Leave small files to the browser",
    /// "Take downloads from the browser", the button over videos).
    #[serde(skip_serializing_if = "Option::is_none")]
    below: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    take: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    video: Option<bool>,
    /// For `hello` and `rules`: this host and its app have the button's quality menu (they are
    /// installed together); without it the extension never asks for one.
    #[serde(skip_serializing_if = "Option::is_none")]
    video_lookup: Option<bool>,
    /// The quality menu's answer: where the look-up is, or what became of the choice. Its
    /// states are never a `why`: they say nothing of whether CDM is reachable.
    #[serde(skip_serializing_if = "Option::is_none")]
    lookup: Option<cdm_ipc::api::VideoLookupAnswer>,
    /// For `recent` (#1496): the app's list.
    #[serde(skip_serializing_if = "Option::is_none")]
    recent: Option<cdm_ipc::api::RecentAnswer>,
    /// For `downloadAct`: what the app did.
    #[serde(skip_serializing_if = "Option::is_none")]
    act: Option<cdm_ipc::api::RecentActAnswer>,
    /// For `recent` and `downloadAct` when the app didn't answer them: `off` (no app running:
    /// neither starts one), `old` (an app older than the list, which knows neither), `busy`
    /// (it didn't answer in time).
    #[serde(skip_serializing_if = "Option::is_none")]
    app_state: Option<&'static str>,
}

impl Reply {
    fn done() -> Reply {
        Reply {
            ok: true,
            ..Default::default()
        }
    }

    /// The quality menu's answer.
    fn lookup(answer: cdm_ipc::api::VideoLookupAnswer) -> Reply {
        Reply {
            ok: true,
            lookup: Some(answer),
            ..Default::default()
        }
    }

    fn failed(why: &'static str, error: impl Into<String>) -> Reply {
        Reply {
            why: Some(why),
            error: Some(error.into()),
            ..Default::default()
        }
    }
}

/// The name a download will have: the browser's, else the address's last part.
fn file_name_of(m: &Message) -> String {
    let from_browser = m
        .filename
        .as_deref()
        .and_then(|f| f.rsplit(['\\', '/']).next())
        .filter(|f| !f.is_empty());
    match from_browser {
        Some(f) => f.to_owned(),
        None => m
            .url
            .split(['?', '#'])
            .next()
            .unwrap_or("")
            .rsplit('/')
            .next()
            .unwrap_or("")
            .to_owned(),
    }
}

/// The browser `m` comes from, by the names Options lists.
fn browser(m: &Message) -> &'static str {
    cdm_ipc::capture::browser_named(m.user_agent.as_deref().unwrap_or_default(), &m.brands)
}

/// The answer to one message, under `rules` (the app's saved Options).
fn answer(m: Message, rules: &cdm_ipc::capture::CaptureRules) -> Reply {
    let browser = browser(&m);
    if m.rules || m.hello {
        return Reply {
            ok: true,
            version: Some(env!("CARGO_PKG_VERSION")),
            capture: Some(rules.captures(browser)),
            capture_off: rules.capture_off(browser).map(|d| d.code()),
            torrents: Some(rules.takes_torrents()),
            video_lookup: Some(true),
            below: Some(rules.browser_below),
            take: Some(rules.advanced_integration),
            video: Some(rules.video_panel),
            ..Default::default()
        };
    }
    if let Some(n) = &m.declined {
        log_left(browser, &n.site, &n.name, notice_reason(&n.why), m.private);
        return Reply::done();
    }
    // The toolbar button's list of downloads and its buttons (#1496): asked of a running app
    // only.
    if let Some(ask) = &m.recent {
        return recent_list(ask);
    }
    if let Some(act) = &m.download_act {
        return recent_act(act, browser);
    }
    // The video button's quality menu: asked of a running app only, answered in `lookup`.
    if let Some(ask) = menu_ask(&m) {
        return quality_menu(ask, &m, rules, browser);
    }
    // The video button: asked about, clicked, its menu. What it sends goes to the app (started
    // if need be), which opens its window or keeps the setting.
    if m.panel {
        let ok = rules.panel_on(&m.url, m.referrer.as_deref(), browser);
        return Reply {
            ok,
            ..Default::default()
        };
    }
    let hide = m
        .hide_site
        .as_deref()
        .map(str::trim)
        .filter(|h| !h.is_empty());
    let show_site = m
        .show_site
        .as_deref()
        .map(str::trim)
        .filter(|h| !h.is_empty());
    let show_download = m
        .show_download
        .as_deref()
        .map(str::trim)
        .filter(|a| a.starts_with("http://") || a.starts_with("https://"));
    let setting = m.set_below.is_some() || m.set_take.is_some() || m.set_video.is_some();
    let panel_cmd = if setting {
        Some(cdm_ipc::Command {
            browser_below: m.set_below,
            take_downloads: m.set_take,
            video_panel: m.set_video,
            ..Default::default()
        })
    } else if let Some(host) = hide {
        Some(cdm_ipc::Command {
            panel_hide_site: Some(host.to_owned()),
            ..Default::default()
        })
    } else if let Some(host) = show_site {
        Some(cdm_ipc::Command {
            panel_show_site: Some(host.to_owned()),
            ..Default::default()
        })
    } else if let Some(address) = show_download {
        Some(cdm_ipc::Command {
            show_download: Some(address.to_owned()),
            ..Default::default()
        })
    } else if m.open_options {
        let page = match m.page.as_deref() {
            Some("general") => "options:general",
            _ => "options:panels",
        };
        Some(cdm_ipc::Command {
            show: Some(page.into()),
            ..Default::default()
        })
    } else if m.open {
        // An empty command: the running app comes to the front (a second launch's).
        Some(cdm_ipc::Command::default())
    } else if m.video {
        match video_command(&m, rules, browser) {
            Ok(cmd) => Some(cmd),
            Err((why, error)) => return Reply::failed(why, error),
        }
    } else {
        None
    };
    if let Some(cmd) = panel_cmd {
        return delivered(&cmd);
    }
    if !downloadable(&m.url) && !(m.explicit && is_magnet(&m.url)) {
        return Reply::failed("refused", "not an http(s) or ftp(s) URL");
    }
    if let Err(why) = verdict(&m, rules) {
        let site = cdm_ipc::capture::host_of(&m.url);
        log_left(browser, &site, &file_name_of(&m), why.reason(), m.private);
        return Reply {
            declined: Some(why.code()),
            ..Reply::failed(
                "options",
                format!("left to the browser by Options ({why:?})"),
            )
        };
    }
    delivered(&to_command(m))
}

/// Why the extension left a download alone, from its notice's code.
fn notice_reason(code: &str) -> String {
    match cdm_ipc::capture::Declined::from_code(code) {
        Some(d) => d.reason().to_owned(),
        None if code == "site-access" => {
            "the browser doesn't let the extension read this site (its site access is limited)"
                .to_owned()
        }
        None => format!("{:?}", clean(code, 32)),
    }
}

/// `s` for one line of the log: no line breaks or other control characters, at most `max`
/// characters.
fn clean(s: &str, max: usize) -> String {
    s.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(max)
        .collect()
}

/// The log line for a download left to the browser. A private window's site and file name are
/// left out: the log outlives the window.
fn left_line(browser: &str, site: &str, name: &str, reason: &str, private: bool) -> String {
    let browser = if browser.is_empty() {
        "a browser"
    } else {
        browser
    };
    let what = if private {
        "a download from a private window".to_owned()
    } else {
        match (clean(name, 200), clean(site, 200)) {
            (n, s) if n.trim().is_empty() && s.trim().is_empty() => "a download".to_owned(),
            (n, s) if s.trim().is_empty() => n,
            (n, s) if n.trim().is_empty() => format!("a download from {s}"),
            (n, s) => format!("{n} from {s}"),
        }
    };
    format!("browser integration: {browser} keeps {what}: {reason}")
}

fn log_left(browser: &str, site: &str, name: &str, reason: impl AsRef<str>, private: bool) {
    log_line(&left_line(browser, site, name, reason.as_ref(), private));
}

/// A line in CDM's log (`<data>/logs/cdm.log`, crates/crash/src/logs.rs), dated as the app's
/// own lines: the host runs apart from the app, which may not be running at all. Appended
/// whole, so it never splits a line the app writes at the same time.
fn log_line(message: &str) {
    // Unit tests run without a data folder of their own: never into the real CDM's log
    // (tests/host.rs runs the program with its own and reads what it wrote).
    if cfg!(test) {
        return;
    }
    let Some(dir) = cdm_ipc::data_dir().map(|d| d.join("logs")) else {
        return;
    };
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let line = format!(
        "{}  INFO nmhost cdm_nmhost: {message}\n",
        chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S%.6fZ")
    );
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("cdm.log"))
    {
        let _ = f.write_all(line.as_bytes());
    }
}

/// The Download video window's command for a video message: the page, or the video's own file
/// or its stream's manifest (`src`) fetched as from its page; or why it is refused (the reply's
/// `why` and `error`).
fn video_command(
    m: &Message,
    rules: &cdm_ipc::capture::CaptureRules,
    browser: &str,
) -> Result<cdm_ipc::Command, (&'static str, &'static str)> {
    if !(m.url.starts_with("http://") || m.url.starts_with("https://")) {
        return Err(("refused", "not an http(s) page"));
    }
    // The toolbar button's list of the tab's media (#38) asks for one explicitly: whether the
    // button over videos shows on this site doesn't matter then.
    if !m.explicit && !rules.panel_on(&m.url, m.referrer.as_deref(), browser) {
        return Err(("options", "the video button is off here"));
    }
    // The video clicked, not the page's first one (a feed plays many): its own file when there
    // is one, fetched as from its page.
    let src = m
        .src
        .clone()
        .filter(|s| s.starts_with("http://") || s.starts_with("https://"));
    // A stream or file of the page's, fetched as the browser fetched it (#900): with the Referer
    // and Origin its player sent, else from the page.
    let referer = match &src {
        Some(s) => m.fetched_with.referer(Some(s), &m.url),
        None => m.referrer.clone().filter(|r| !r.is_empty()),
    };
    let origin = m.fetched_with.origin(src.as_deref());
    // The button over a plain file (#703): that file, as a file.
    let direct = m.direct && src.is_some();
    Ok(cdm_ipc::Command {
        video_direct: direct,
        // The type the plain file's server said when the tab loaded it (#800).
        mime: m.mime.clone().filter(|t| direct && !t.trim().is_empty()),
        video_page: Some(src.unwrap_or_else(|| m.url.clone())),
        video_title: m.title.clone().filter(|t| !t.trim().is_empty()),
        video_part_from: m.part.filter(|_| !direct),
        referer,
        origin,
        cookies: m.cookies.clone().filter(|c| !c.is_empty()),
        cookie_jar: m.cookie_jar.clone(),
        google_account: google_account(&m.google_account),
        user_agent: m.user_agent.clone(),
        private: m.private,
        ..Default::default()
    })
}

/// Which of the quality menu's messages: what an answer that isn't the app's means depends on
/// it ([`menu_answer`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MenuAsk {
    Lookup,
    Poll,
    Pick,
}

/// The quality menu's message `m` is, if it is one.
fn menu_ask(m: &Message) -> Option<MenuAsk> {
    if m.video_lookup.is_some() {
        Some(MenuAsk::Lookup)
    } else if m.video_poll.is_some() {
        Some(MenuAsk::Poll)
    } else if m.video_pick.is_some() {
        Some(MenuAsk::Pick)
    } else {
        None
    }
}

/// The longest page title passed on (the extension cuts it there too).
const TITLE_MAX: usize = 300;
/// The longest look-up token taken (the app's are 64 hex digits).
const TOKEN_MAX: usize = 128;

/// The app's command for one of the quality menu's messages, or, without asking the app, its
/// answer's state: `use-window` for a page not on the web (or a choice without a token), `off`
/// where the button is off (Options' rules, as `panel` asks), `gone` for a question without a
/// token. Each command says `startup` too: an older app, which knows none of them, takes it for
/// its startup entry's and opens nothing (a bare command would bring its window up).
fn menu_command(
    ask: MenuAsk,
    m: &Message,
    rules: &cdm_ipc::capture::CaptureRules,
    browser: &str,
) -> Result<cdm_ipc::Command, &'static str> {
    use cdm_ipc::api::lookup;
    let token =
        |t: &str| Some(t.trim().to_owned()).filter(|t| !t.is_empty() && t.len() <= TOKEN_MAX);
    let store = |s: &Option<String>| s.clone().filter(|s| !s.trim().is_empty());
    let cmd = match ask {
        MenuAsk::Lookup => {
            let l = m.video_lookup.as_ref().ok_or(lookup::USE_WINDOW)?;
            let web = |s: &str| s.starts_with("http://") || s.starts_with("https://");
            if !web(&l.page) {
                return Err(lookup::USE_WINDOW);
            }
            if !rules.panel_on(&l.page, l.referrer.as_deref(), browser) {
                return Err(lookup::OFF);
            }
            // As the button's click (`video_command`): the video clicked, its own file when
            // there is one, fetched as from its page, with the page's title (a video yt-dlp
            // knows only by its address is named by it, #345).
            let src = l.src.clone().filter(|s| web(s));
            let referer = match &src {
                Some(s) => m.fetched_with.referer(Some(s), &l.page),
                None => l.referrer.clone().filter(|r| !r.is_empty()),
            };
            let origin = m.fetched_with.origin(src.as_deref());
            let title = l
                .title
                .as_deref()
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map(|t| t.chars().take(TITLE_MAX).collect());
            cdm_ipc::Command {
                video_lookup: Some(cdm_ipc::VideoLookup {
                    address: src.unwrap_or_else(|| l.page.clone()),
                    title,
                    store_id: store(&l.store_id),
                    silent: l.silent,
                }),
                // The page it was picked on (#607): a stream's address is often signed for each
                // load of it, so the app knows the same video picked again by its page.
                page_url: Some(l.page.clone()).filter(|p| p.len() <= PAGE_MAX),
                referer,
                origin,
                cookies: m.cookies.clone().filter(|c| !c.is_empty()),
                cookie_jar: m.cookie_jar.clone(),
                google_account: google_account(&m.google_account),
                user_agent: m.user_agent.clone(),
                private: m.private,
                ..Default::default()
            }
        }
        MenuAsk::Poll => {
            let p = m.video_poll.as_ref().ok_or(lookup::GONE)?;
            cdm_ipc::Command {
                video_poll: Some(token(&p.token).ok_or(lookup::GONE)?),
                ..Default::default()
            }
        }
        MenuAsk::Pick => {
            let p = m.video_pick.as_ref().ok_or(lookup::USE_WINDOW)?;
            cdm_ipc::Command {
                video_pick: Some(cdm_ipc::VideoPick {
                    token: token(&p.token).ok_or(lookup::USE_WINDOW)?,
                    choice: p.choice,
                    store_id: store(&p.store_id),
                }),
                private: m.private,
                ..Default::default()
            }
        }
    };
    Ok(cdm_ipc::Command {
        startup: true,
        ..cmd
    })
}

/// One of the quality menu's messages, asked of the running app (never started for it: a menu
/// over a video isn't worth starting CDM unseen; the button's click does that).
fn quality_menu(
    ask: MenuAsk,
    m: &Message,
    rules: &cdm_ipc::capture::CaptureRules,
    browser: &str,
) -> Reply {
    let cmd = match menu_command(ask, m, rules, browser) {
        Ok(cmd) => cmd,
        Err(state) => return Reply::lookup(cdm_ipc::api::VideoLookupAnswer::of(state)),
    };
    // The choice may bring a window up: the app may bring it to the front
    // (as in `deliver`). A look-up and the questions about it open nothing.
    if ask == MenuAsk::Pick
        && let Some(pid) = cdm_ipc::app_pid()
    {
        win32::allow_foreground(pid);
    }
    let token = cmd.video_poll.clone().unwrap_or_default();
    let ask_app = || menu_answer(ask, cdm_ipc::request_checked(&cmd), &token);
    let answer = match ask {
        MenuAsk::Poll => until_settled(ask_app, POLL_WAIT, POLL_EVERY),
        MenuAsk::Lookup | MenuAsk::Pick => ask_app(),
    };
    if let Some(l) = &cmd.video_lookup {
        log_line(&lookup_line(browser, &l.address, m.private, &answer.state));
    }
    Reply::lookup(answer)
}

/// How long a question about a look-up waits here while it runs, asking the app again every
/// [`POLL_EVERY`]: the browser then asks about once every 1.5 s while yt-dlp works (a host
/// started for each question), and hears of the answer within a tenth of a second of it.
const POLL_WAIT: Duration = Duration::from_millis(1500);
const POLL_EVERY: Duration = Duration::from_millis(100);

/// `ask`'s answer once it is no longer `pending`, asked again every `every`, for `wait` at most
/// (then `pending` as it is).
fn until_settled(
    ask: impl FnMut() -> cdm_ipc::api::VideoLookupAnswer,
    wait: Duration,
    every: Duration,
) -> cdm_ipc::api::VideoLookupAnswer {
    let start = std::time::Instant::now();
    until_settled_on(ask, wait, every, || start.elapsed(), std::thread::sleep)
}

/// [`until_settled`] on any clock: `elapsed` is the time since the first question, `sleep`
/// waits. The tests run it on a clock of their own, so how often it asks doesn't depend on how
/// busy the machine is (a loaded CI runner oversleeps and asks less often).
fn until_settled_on(
    mut ask: impl FnMut() -> cdm_ipc::api::VideoLookupAnswer,
    wait: Duration,
    every: Duration,
    elapsed: impl Fn() -> Duration,
    mut sleep: impl FnMut(Duration),
) -> cdm_ipc::api::VideoLookupAnswer {
    loop {
        let answer = ask();
        if answer.state != cdm_ipc::api::lookup::PENDING || elapsed() + every > wait {
            return answer;
        }
        sleep(every);
    }
}

/// The app's answer to the quality menu's `ask` (`token`: the look-up a question is about), or
/// what its absence means. No app running, no answer, a refusal (`denied`, `gone`,
/// `too-large`), or `ok` (an older app, which knows no quality menu): a look-up or a choice is
/// left to the Download video window (`use-window`). `timeout` is different: the app's port
/// says it only after handing the command over (`cdm_ipc`'s server queues it, then waits for
/// the answer), so the app has it and will act on it. A choice is then `sent` (downloading
/// soon; the Download video window would download it twice), a look-up `busy` (its yt-dlp is
/// running; another window would start another), and a question `pending` again. Anything
/// else a question gets is `gone`.
fn menu_answer(
    ask: MenuAsk,
    got: Result<String, cdm_ipc::SendError>,
    token: &str,
) -> cdm_ipc::api::VideoLookupAnswer {
    use cdm_ipc::api::{VideoLookupAnswer, lookup};
    if let Ok(line) = &got
        && let Ok(answer) = serde_json::from_str::<VideoLookupAnswer>(line)
        && !answer.state.is_empty()
    {
        return answer;
    }
    let timeout = matches!(&got, Ok(l) if l.trim() == "timeout");
    match ask {
        MenuAsk::Poll if timeout => VideoLookupAnswer::pending(token),
        MenuAsk::Poll => VideoLookupAnswer::of(lookup::GONE),
        MenuAsk::Pick if timeout => VideoLookupAnswer::of(lookup::SENT),
        MenuAsk::Lookup if timeout => VideoLookupAnswer::of(lookup::BUSY),
        MenuAsk::Lookup | MenuAsk::Pick => VideoLookupAnswer::of(lookup::USE_WINDOW),
    }
}

/// The longest search the toolbar button's list sends on (#1496), in characters.
const SEARCH_MAX: usize = 200;
/// The most icon keys it says it has, and the longest key (an extension is at most 16).
const HAVE_MAX: usize = 512;
const KEY_MAX: usize = 40;

/// The toolbar button's question as the app gets it: its search, limit and icon size within
/// bounds. `startup` too, as the quality menu's commands say it: an older app, which knows no
/// list, takes the command for its startup entry's and opens nothing (a bare command would
/// bring its window up).
fn recent_command(ask: &cdm_ipc::RecentAsk) -> cdm_ipc::Command {
    let have = ask
        .have
        .iter()
        .filter(|k| !k.is_empty() && k.len() <= KEY_MAX)
        .take(HAVE_MAX)
        .cloned()
        .collect();
    cdm_ipc::Command {
        recent: Some(cdm_ipc::RecentAsk {
            filter: cdm_ipc::RECENT_FILTERS
                .into_iter()
                .find(|f| *f == ask.filter)
                .unwrap_or("all")
                .to_owned(),
            search: ask.search.trim().chars().take(SEARCH_MAX).collect(),
            limit: ask.limit.min(cdm_ipc::RECENT_MAX),
            have,
            px: ask.px.clamp(16, 64),
        }),
        startup: true,
        ..Default::default()
    }
}

/// What a question to the app that wasn't answered with what it asked means for the popup:
/// no app (`off`), an older one (`old`: it answered `ok`, or something else it can't mean), or
/// one that didn't answer in time (`busy`).
fn app_state(got: &Result<String, cdm_ipc::SendError>) -> &'static str {
    match got {
        Err(cdm_ipc::SendError::NotRunning(_)) => "off",
        Ok(line) if line.trim() == "timeout" => "busy",
        _ => "old",
    }
}

/// The reply for a question the app didn't answer: not `ok`, with the app's state, and no `why`
/// (the extension takes a `why` for the browser not reaching CDM).
fn unanswered(state: &'static str) -> Reply {
    Reply {
        app_state: Some(state),
        ..Default::default()
    }
}

/// The toolbar button's list of downloads (#1496), asked of the running app.
fn recent_list(ask: &cdm_ipc::RecentAsk) -> Reply {
    recent_reply(cdm_ipc::request_checked(&recent_command(ask)))
}

/// [`recent_list`]'s reply for the app's answer `got`.
fn recent_reply(got: Result<String, cdm_ipc::SendError>) -> Reply {
    if let Ok(line) = &got
        && line.starts_with('{')
        && let Ok(answer) = serde_json::from_str::<cdm_ipc::api::RecentAnswer>(line)
        && serde_json::from_str::<cdm_ipc::api::ErrorAnswer>(line).is_err()
    {
        return Reply {
            ok: true,
            recent: Some(answer),
            ..Default::default()
        };
    }
    unanswered(app_state(&got))
}

/// The toolbar button's list: one download acted on, by the running app. Opening the file,
/// its folder or the share sheet, and a download started again (its corner card), bring a
/// window up: the app may bring it to the front, as in `deliver`.
fn recent_act(act: &cdm_ipc::RecentAct, browser: &str) -> Reply {
    if !cdm_ipc::RECENT_ACTS.contains(&act.act.as_str()) {
        return Reply::failed(
            "refused",
            format!("unknown action {:?}", clean(&act.act, 32)),
        );
    }
    if matches!(act.act.as_str(), "open" | "folder" | "share" | "redownload")
        && let Some(pid) = cdm_ipc::app_pid()
    {
        win32::allow_foreground(pid);
    }
    let cmd = cdm_ipc::Command {
        recent_act: Some(act.clone()),
        startup: true,
        ..Default::default()
    };
    let reply = act_reply(cdm_ipc::request_checked(&cmd));
    let how = match &reply.act {
        Some(a) if a.done => "done".to_owned(),
        Some(a) => format!("not done ({})", a.why.as_deref().unwrap_or("?")),
        None => format!("unanswered ({})", reply.app_state.unwrap_or("?")),
    };
    let browser = if browser.is_empty() {
        "a browser"
    } else {
        browser
    };
    log_line(&format!(
        "browser integration: {browser}'s download list: {} download {}: {how}",
        act.act, act.id
    ));
    reply
}

/// [`recent_act`]'s reply for the app's answer `got`.
fn act_reply(got: Result<String, cdm_ipc::SendError>) -> Reply {
    if let Ok(line) = &got
        && line.starts_with('{')
        && let Ok(answer) = serde_json::from_str::<cdm_ipc::api::RecentActAnswer>(line)
        && serde_json::from_str::<cdm_ipc::api::ErrorAnswer>(line).is_err()
    {
        return Reply {
            ok: answer.done,
            act: Some(answer),
            ..Default::default()
        };
    }
    unanswered(app_state(&got))
}

/// The log line for a look-up the quality menu asked for: the video's site (not its address,
/// which may carry a signed link's keys) and how it went. A private window's site is left out,
/// as in [`left_line`]: the log outlives the window.
fn lookup_line(browser: &str, address: &str, private: bool, state: &str) -> String {
    let browser = if browser.is_empty() {
        "a browser"
    } else {
        browser
    };
    let site = clean(&cdm_ipc::capture::host_of(address), 200);
    let what = if private {
        "a video in a private window".to_owned()
    } else if site.trim().is_empty() {
        "a video".to_owned()
    } else {
        format!("a video on {site}")
    };
    format!(
        "browser integration: {browser} looked up the qualities of {what}: {}",
        clean(state, 32)
    )
}

/// `cmd` handed to the app: the reply saying so, or why not.
fn delivered(cmd: &cdm_ipc::Command) -> Reply {
    match deliver(cmd) {
        Ok(()) => Reply::done(),
        Err(Undelivered::NotRunning(e)) => Reply::failed("not-running", e),
        Err(Undelivered::Refused(e)) if e.starts_with("too-large") => Reply::failed("too-large", e),
        Err(Undelivered::Refused(e)) => Reply::failed("refused", e),
    }
}

/// Whether Options let the browser hand `m` over; an explicit request always may. Both
/// addresses must pass when redirects led elsewhere.
fn verdict(
    m: &Message,
    rules: &cdm_ipc::capture::CaptureRules,
) -> Result<(), cdm_ipc::capture::Declined> {
    if m.explicit {
        return Ok(());
    }
    let (name, browser) = (file_name_of(m), browser(m));
    rules.accepts(&m.url, &name, browser)?;
    // A .torrent only its type tells (a name of another listed type), as the app's Add torrent
    // would take it (#1058).
    if !rules.takes_torrents() && cdm_ipc::capture::is_torrent(&m.url, &name, m.mime.as_deref()) {
        return Err(cdm_ipc::capture::Declined::Torrents);
    }
    if let Some(f) = m.final_url.as_deref().filter(|f| *f != m.url) {
        rules.accepts(f, &name, browser)?;
    }
    // An unknown size is CDM's; a .torrent is a few KB whatever it downloads.
    let small = m.size.is_some_and(|s| s > 0 && s < rules.browser_below);
    let torrent = [Some(&m.url), m.final_url.as_ref()]
        .into_iter()
        .flatten()
        .any(|u| cdm_ipc::capture::is_torrent(u, &name, m.mime.as_deref()));
    if small && !torrent {
        return Err(cdm_ipc::capture::Declined::Small);
    }
    Ok(())
}

/// Read one native message; None at end of input.
/// Read one native message; None at end of input. `Err` inside: a message over the limit (its
/// size), read past and dropped, to be answered "too-large".
fn read_message(r: &mut impl Read) -> io::Result<Option<Result<Vec<u8>, usize>>> {
    let mut len = [0u8; 4];
    match r.read_exact(&mut len) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let len = u32::from_le_bytes(len) as usize;
    // Browsers send at most 4 GB, but a download request is small: refuse anything silly (the
    // app's channel takes this much, so whatever is read here reaches it). Read past it, so
    // the extension hears why instead of a closed host.
    if len > cdm_ipc::MAX_MESSAGE {
        io::copy(&mut r.take(len as u64), &mut io::sink())?;
        return Ok(Some(Err(len)));
    }
    let mut buf = vec![0u8; len];
    r.read_exact(&mut buf)?;
    Ok(Some(Ok(buf)))
}

fn write_message(w: &mut impl Write, json: &[u8]) -> io::Result<()> {
    w.write_all(&(json.len() as u32).to_le_bytes())?;
    w.write_all(json)?;
    w.flush()
}

/// The Google account a YouTube tab used, kept only when yt-dlp wouldn't pick it by itself
/// (not the first one's own channel) and its page id can't break the header it goes in.
fn google_account(a: &Option<cdm_ipc::GoogleAccount>) -> Option<cdm_ipc::GoogleAccount> {
    let a = a.as_ref()?;
    let page_id = a
        .page_id
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(str::to_owned);
    if page_id
        .as_deref()
        .is_some_and(|p| p.len() > 64 || !p.bytes().all(|b| b.is_ascii_alphanumeric()))
    {
        return None;
    }
    let a = cdm_ipc::GoogleAccount {
        auth_user: a.auth_user,
        page_id,
    };
    (a.chosen() && a.auth_user < 100).then_some(a)
}

fn to_command(m: Message) -> cdm_ipc::Command {
    let some = |s: Option<String>| s.filter(|s| !s.is_empty());
    // The browser's file name, without its folder; none when it is only the address's guess.
    let name = some(m.filename).filter(|_| !m.name_guessed).and_then(|f| {
        f.rsplit(['\\', '/'])
            .next()
            .filter(|n| !n.is_empty())
            .map(str::to_owned)
    });
    cdm_ipc::Command {
        final_url: some(m.final_url).filter(|f| *f != m.url),
        url: Some(m.url),
        name,
        referer: some(m.referrer),
        page_url: some(m.page_url).filter(|p| {
            (p.starts_with("http://") || p.starts_with("https://")) && p.len() <= PAGE_MAX
        }),
        cookies: some(m.cookies),
        cookie_jar: m.cookie_jar,
        user_agent: m.user_agent,
        size: m.size.filter(|s| *s > 0),
        mime: some(m.mime),
        // A page's media from the toolbar button's list (#800): its page's title names a file
        // whose address names nothing.
        video_title: m
            .title
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(|t| t.chars().take(TITLE_MAX).collect()),
        post_type: m.post.as_ref().and(some(m.post_type)),
        post: m.post,
        private: m.private,
        // The browser's own download handed over, not the user's explicit "Download with CDM"
        // (right-click menu, toolbar list): that is an add of its own.
        browser_handoff: !m.explicit,
        ..Default::default()
    }
}

/// The longest page address taken from the browser (#607): the most the extension sends.
const PAGE_MAX: usize = 8192;

/// Why a command didn't reach the app.
enum Undelivered {
    /// It isn't running and couldn't be started (in time).
    NotRunning(String),
    /// It is running and said no (or stopped answering): starting another can't help.
    Refused(String),
}

/// How long a Custom Download Manager just started gets to open its channel (a first start, a
/// slow disk or an antivirus scan can take a while); the browser's download waits meanwhile.
const START_WAIT: Duration = Duration::from_secs(20);

/// Hand `cmd` to Custom Download Manager, starting it only if none is running.
fn deliver(cmd: &cdm_ipc::Command) -> Result<(), Undelivered> {
    // Whatever it asks may open a window: the app may bring it to the front.
    if let Some(pid) = cdm_ipc::app_pid() {
        win32::allow_foreground(pid);
    }
    match cdm_ipc::send(cmd) {
        Ok(()) => return Ok(()),
        Err(cdm_ipc::SendError::Refused(e)) => return Err(Undelivered::Refused(e)),
        Err(cdm_ipc::SendError::NotRunning(_)) => {}
    }
    let dir = exe_dir().map_err(Undelivered::NotRunning)?;
    let app = dir.join("customdownloadmanager.exe");
    let mut child = start_detached(&app)
        .map_err(|e| Undelivered::NotRunning(format!("cannot start {}: {e}", app.display())))?;
    win32::allow_foreground(child.id());
    let started = std::time::Instant::now();
    while started.elapsed() < START_WAIT {
        std::thread::sleep(Duration::from_millis(100));
        match cdm_ipc::send(cmd) {
            Ok(()) => return Ok(()),
            Err(cdm_ipc::SendError::Refused(e)) => return Err(Undelivered::Refused(e)),
            Err(cdm_ipc::SendError::NotRunning(_)) => {}
        }
        // It quit (another copy took over, or it failed to start): that one may answer still.
        if child.try_wait().is_ok_and(|s| s.is_some()) && started.elapsed() > START_WAIT / 4 {
            break;
        }
    }
    Err(Undelivered::NotRunning(
        "Custom Download Manager did not start".into(),
    ))
}

/// Start the app outside the browser's reach: browsers end a host's whole process tree (on
/// Windows a job object, elsewhere its process group) once it has answered, which would end an
/// app this host started along with it (MDN, "Native messaging": closing the native app).
/// Started in the notification area / minimized (#226, #1333); only the dialog opens.
fn start_detached(app: &std::path::Path) -> io::Result<std::process::Child> {
    use std::process::{Command, Stdio};
    let mut cmd = Command::new(app);
    cmd.arg(cdm_ipc::FROM_HOST);
    // The browser's message pipes are this host's standard streams: never the app's.
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
        let flags = DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP;
        // Leaving the job is refused when the job doesn't allow it: then without.
        if let Ok(child) = cmd
            .creation_flags(flags | CREATE_BREAKAWAY_FROM_JOB)
            .spawn()
        {
            return Ok(child);
        }
        cmd.creation_flags(flags);
    }
    cmd.spawn()
}

fn exe_dir() -> Result<PathBuf, String> {
    std::env::current_exe()
        .map_err(|e| e.to_string())?
        .parent()
        .map(PathBuf::from)
        .ok_or_else(|| "no exe dir".into())
}

fn serve() -> io::Result<()> {
    let mut stdin = io::stdin().lock();
    let mut stdout = io::stdout().lock();
    while let Some(raw) = read_message(&mut stdin)? {
        let raw = match raw {
            Ok(raw) => raw,
            Err(len) => {
                let reply = Reply::failed("too-large", format!("a message of {len} bytes"));
                write_message(
                    &mut stdout,
                    &serde_json::to_vec(&reply).map_err(io::Error::other)?,
                )?;
                continue;
            }
        };
        let reply = match serde_json::from_slice::<Message>(&raw) {
            // The rules as saved now: a change in Options applies to the next download.
            Ok(m) => {
                // This browser has the extension: the app stops offering it (extension.rs).
                cdm_ipc::extension::mark_seen(browser(&m), m.v.as_deref().unwrap_or_default());
                // The popup's list asks every second while it is open (#1496) and needs no rules:
                // not read for it (they are in downloads.json, with the whole list).
                let rules = if m.recent.is_some() || m.download_act.is_some() {
                    cdm_ipc::capture::CaptureRules::default()
                } else {
                    cdm_ipc::capture::CaptureRules::load()
                };
                answer(m, &rules)
            }
            Err(e) => Reply::failed("refused", e.to_string()),
        };
        write_message(
            &mut stdout,
            &serde_json::to_vec(&reply).map_err(io::Error::other)?,
        )?;
    }
    Ok(())
}

/// This program, which the manifests name.
fn this_program() -> Result<PathBuf, String> {
    std::env::current_exe().map_err(|e| e.to_string())
}

/// The manifest Chromium browsers read: the host (`program`) may serve our extension's origin
/// only.
fn chromium_manifest(program: &std::path::Path) -> serde_json::Value {
    serde_json::json!({
        "name": HOST_NAME,
        "description": "Custom Download Manager",
        "path": program,
        "type": "stdio",
        "allowed_origins": chromium_ids().into_iter().map(origin).collect::<Vec<_>>(),
    })
}

fn write_json(path: &std::path::Path, value: &serde_json::Value) -> Result<(), String> {
    std::fs::write(
        path,
        serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?,
    )
    .map_err(|e| format!("{}: {e}", path.display()))
}

fn portable_refused() -> Result<(), String> {
    if cdm_ipc::portable_dir().is_some() {
        return Err(
            "portable mode: browser integration is not registered (nothing is written outside \
             its folder); install Custom Download Manager to use it"
                .into(),
        );
    }
    Ok(())
}

/// #818: this program runs from a folder that is deleted later (a zip or rar run without
/// extracting it first, whose archive tool deletes its temporary folder afterwards; anything
/// under the temporary folder): the browsers would be pointed at a helper that is soon gone, and
/// would find no other copy.
fn temporary_refused() -> Result<(), String> {
    let program = this_program()?;
    if cdm_ipc::browsers::in_temporary_folder(&program) {
        return Err(format!(
            "{} is a temporary folder, deleted once it quits (an archive run without extracting \
             it first): browser integration is not registered. Extract Custom Download Manager \
             to a folder of its own and run it from there",
            program.parent().unwrap_or(&program).display()
        ));
    }
    Ok(())
}

/// A Chromium extension's origin, as browsers name the caller.
fn origin(id: &str) -> String {
    format!("chrome-extension://{id}/")
}

/// Is this the caller the browsers start us for? Chromium passes the extension's origin first.
fn our_caller(args: &[String]) -> bool {
    args.first()
        .is_some_and(|a| chromium_ids().iter().any(|id| *a == origin(id)))
}

/// Windows: the manifest beside this exe that the browsers read, written when it isn't
/// already what it should be (an installation for everyone can't write there, and needn't).
fn own_manifest() -> Result<PathBuf, String> {
    let program = this_program()?;
    let (name, value) = (format!("{HOST_NAME}.json"), chromium_manifest(&program));
    let path = exe_dir()?.join(name);
    let current = std::fs::read(&path)
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
    if current.as_ref() != Some(&value) {
        write_json(&path, &value)?;
    }
    Ok(path)
}

/// Windows: a registry entry's path as reg.exe takes it (`HKCU\…`, `HKLM\…`) in `view`, and the
/// switch that picks the computer's 32-bit view (#1688; the 64-bit one is reg.exe's own). In a
/// test registry (`cdm_ipc::browsers::test_registry`), that test's keys under HKCU instead.
fn reg_path(view: RegView, key: &str) -> (String, Option<&'static str>) {
    let place = cdm_ipc::browsers::reg_place(view, key, test_registry().as_deref());
    let root = if place.machine { "HKLM" } else { "HKCU" };
    let switch = (place.view == Some(RegView::Machine32)).then_some("/reg:32");
    (format!(r"{root}\{}", place.key), switch)
}

/// Windows: what `view`'s entry under `key` (`<key>\HOST_NAME`) says, when there is one.
fn reg_value(view: RegView, key: &str) -> Option<String> {
    let entry = format!(r"{key}\{HOST_NAME}");
    win32::reg_string(&cdm_ipc::browsers::reg_place(
        view,
        &entry,
        test_registry().as_deref(),
    ))
}

/// Windows: reg.exe's `args` (its command first) with `path` after the command, and its view's
/// switch last.
fn reg_at(args: &[&str], (path, switch): &(String, Option<&'static str>)) -> Result<(), String> {
    let mut all = vec![args[0], path.as_str()];
    all.extend_from_slice(&args[1..]);
    all.extend(*switch);
    reg(&all)
}

/// Windows: point `view`'s (HKCU, or HKLM's) entry under `key` at `manifest`.
fn reg_point(view: RegView, key: &str, manifest: &std::path::Path) -> Result<(), String> {
    reg_at(
        &[
            "add",
            "/ve",
            "/t",
            "REG_SZ",
            "/d",
            &manifest.display().to_string(),
            "/f",
        ],
        &reg_path(view, &format!(r"{key}\{HOST_NAME}")),
    )
}

/// Windows, registering for everyone (#1688): the browsers read the computer's 32-bit view
/// before its 64-bit one, so an entry there naming another manifest (an older copy's, or a
/// 32-bit program's) would be read instead of the one just written. It is removed; only CDM's
/// own host name is ever touched.
fn clear_32_bit(key: &str, manifest: &std::path::Path) -> Result<(), String> {
    let Some(value) = reg_value(RegView::Machine32, key) else {
        return Ok(());
    };
    if cdm_ipc::browsers::names_manifest(&value, manifest) {
        return Ok(());
    }
    let entry = format!(r"{key}\{HOST_NAME}");
    reg_at(&["delete", "/f"], &reg_path(RegView::Machine32, &entry))?;
    println!(
        r"{}: {value}, removed (the browsers read it before {})",
        RegView::Machine32.shown(&entry),
        RegView::Machine64.shown(&entry)
    );
    Ok(())
}

/// Windows: the manifests beside this exe, and the registry entries naming them, per user
/// (HKCU) or for everyone (HKLM, where a 32-bit entry that would be read first is cleared).
fn register(all_users: bool) -> Result<(), String> {
    portable_refused()?;
    temporary_refused()?;
    let view = if all_users {
        RegView::Machine64
    } else {
        RegView::User
    };
    for key in WINDOWS_HOST_KEYS {
        let manifest = own_manifest()?;
        reg_point(view, key, &manifest)?;
        if all_users {
            clear_32_bit(key, &manifest)?;
        }
    }
    println!(
        "registered {HOST_NAME} for Chrome, Edge, Brave, Helium and the other Chromium browsers ({})",
        own_manifest()?.display()
    );
    Ok(())
}

/// Windows, at the app's start (#818): each browser's registration that leads nowhere (a copy
/// run from inside a zip, whose temporary folder is gone; a copy moved or deleted) is pointed at
/// this copy, for this user. One that works is left alone, whichever copy it names, and none is
/// added where there was none (`cdm_ipc::browsers::windows_repair`). The computer's entry is the
/// one the browsers read: its 32-bit view's first (#1688).
fn repair() -> Result<(), String> {
    portable_refused()?;
    temporary_refused()?;
    let holder = |view, key: &str| {
        reg_value(view, key).map(|v| Holder::of(&cdm_ipc::browsers::registered_manifest(&v)))
    };
    let mut repaired = 0;
    for key in WINDOWS_HOST_KEYS {
        let entries = HostEntries {
            user: holder(RegView::User, key),
            machine32: holder(RegView::Machine32, key),
            machine64: holder(RegView::Machine64, key),
        };
        let entry = format!(r"{key}\{HOST_NAME}");
        let user = &entries.user;
        match cdm_ipc::browsers::windows_repair(user.as_ref(), entries.machine()) {
            Repair::Keep => continue,
            Repair::Take => {
                let manifest = own_manifest()?;
                reg_point(RegView::User, key, &manifest)?;
                match (user, entries.in_the_way()) {
                    (None, Some(read)) => println!(
                        r"HKCU\{entry}: none, and {} is {read:?}; now {}",
                        RegView::Machine32.shown(&entry),
                        manifest.display()
                    ),
                    _ => println!(r"HKCU\{entry}: {user:?}, now {}", manifest.display()),
                }
            }
            Repair::Clear => {
                reg_at(&["delete", "/f"], &reg_path(RegView::User, &entry))?;
                println!(r"HKCU\{entry}: {user:?}, removed (the computer's works)");
            }
        }
        repaired += 1;
    }
    if repaired == 0 {
        println!("{HOST_NAME}: nothing to repair");
    }
    Ok(())
}

fn unregister(all_users: bool) -> Result<(), String> {
    let view = if all_users {
        RegView::Machine64
    } else {
        RegView::User
    };
    let dir = exe_dir()?;
    for key in WINDOWS_HOST_KEYS {
        let entry = format!(r"{key}\{HOST_NAME}");
        let _ = reg_at(&["delete", "/f"], &reg_path(view, &entry));
        // #1688: and the computer's 32-bit one, when it names this copy's manifest.
        let manifest = dir.join(format!("{HOST_NAME}.json"));
        if all_users
            && reg_value(RegView::Machine32, key)
                .is_some_and(|v| cdm_ipc::browsers::names_manifest(&v, &manifest))
        {
            let _ = reg_at(&["delete", "/f"], &reg_path(RegView::Machine32, &entry));
        }
    }
    let _ = std::fs::remove_file(dir.join(format!("{HOST_NAME}.json")));
    println!("unregistered {HOST_NAME}");
    Ok(())
}

fn reg(args: &[&str]) -> Result<(), String> {
    let out = std::process::Command::new("reg")
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let all_users = args.iter().any(|a| a == "--all-users");
    let result = match args.first().map(String::as_str).unwrap_or_default() {
        "--register" => register(all_users),
        "--unregister" => unregister(all_users),
        "--repair" => repair(),
        // Browsers start the host naming the caller: serve only our own extension (the
        // manifests' allowed_origins / allowed_extensions say the same; this is a second check).
        _ if our_caller(&args) => serve().map_err(|e| e.to_string()),
        _ => Err(format!(
            "refusing caller {args:?}: not the Custom Download Manager extension"
        )),
    };
    if let Err(e) = result {
        eprintln!("customdownloadmanager-nmhost: {e}");
        std::process::exit(1);
    }
}

/// The addresses CDM downloads (cdm_engine::supported): http(s), and ftp links sent from a page
/// (browsers no longer download ftp themselves).
fn downloadable(url: &str) -> bool {
    let scheme = url.split_once("://").map_or("", |(s, _)| s);
    ["http", "https", "ftp", "ftps", "ftpes"]
        .iter()
        .any(|k| scheme.eq_ignore_ascii_case(k))
}

/// A magnet link (`magnet:?...`), accepted only on an explicit user request (#2025).
fn is_magnet(url: &str) -> bool {
    url.get(..8)
        .is_some_and(|s| s.eq_ignore_ascii_case("magnet:?"))
}

#[cfg(test)]
#[path = "main/tests/tests.rs"]
mod tests;

//! What the browser extension may hand to Custom Download Manager: Options → General ("Use
//! advanced browser integration", the browsers to capture from). Every file type and site is
//! taken, so there is nothing else to decide. One implementation for the app and
//! the native messaging host: the host reads the app's saved settings at every hand-off (so a
//! change applies at once) and answers "not taken" for the rest, and the extension then lets the
//! browser download it (extension/background.js).

use serde::Deserialize;

/// The capture settings, named as the app saves them (`Settings` in downloads.json).
#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct CaptureRules {
    pub advanced_integration: bool,
    /// (browser name as Options lists it, capture from it?)
    pub browsers: Vec<(String, bool)>,
    /// Options → General → Download panels: the download button over videos in the browsers.
    pub video_panel: bool,
    /// The sites it stays off (space-separated, `*.example.com` takes subdomains too).
    pub video_panel_sites: String,
    /// Its size (#1278): Compact, the round form over every video; Full (`video_panel_full`),
    /// its words wherever they fit; neither, Automatic: the round form in a feed and over a small
    /// player, the words over a big one. Told with the answer to `panel`.
    pub video_panel_compact: bool,
    pub video_panel_full: bool,
    /// Its scale (#1923), percent: one of [`VIDEO_PANEL_SCALES`] (80, 100 or 120; anything else
    /// reads as 100). Told with the answer to `panel`.
    pub video_panel_scale: u16,
    /// Torrent settings → "Open magnet links and .torrent files with Custom Download Manager"
    /// as the app settled it (`Settings::torrent_associations`, saved under this name). Off, a
    /// .torrent the browser downloads stays with the browser too, which opens it in the user's
    /// own torrent client (#1058), though TORRENT is in File types. None (not decided yet: an
    /// app that hasn't started since its update): taken, as before (`takes_torrents`).
    pub torrent_handler: Option<bool>,
}

/// Options → Download panels → Button size's scale steps (#1923), in percent.
pub const VIDEO_PANEL_SCALES: [u16; 3] = [80, 100, 120];

/// `scale` when it is one of [`VIDEO_PANEL_SCALES`], else `100`.
pub fn clean_video_panel_scale(scale: u16) -> u16 {
    if VIDEO_PANEL_SCALES.contains(&scale) {
        scale
    } else {
        100
    }
}

impl Default for CaptureRules {
    fn default() -> Self {
        CaptureRules {
            advanced_integration: true,
            browsers: Vec::new(),
            video_panel: true,
            video_panel_sites: String::new(),
            video_panel_compact: false,
            video_panel_full: false,
            video_panel_scale: 100,
            torrent_handler: None,
        }
    }
}

/// Why a download is left to the browser.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Declined {
    IntegrationOff,
    Browser,
    Torrents,
}

impl Declined {
    pub const ALL: [Declined; 3] = [
        Declined::IntegrationOff,
        Declined::Browser,
        Declined::Torrents,
    ];

    /// Its name between the native host and the extension: the host's reply (`declined`), and
    /// the extension's notice of a download it left alone by the same rules
    /// (extension/background.js).
    pub fn code(self) -> &'static str {
        match self {
            Declined::IntegrationOff => "integration-off",
            Declined::Browser => "browser",
            Declined::Torrents => "torrents",
        }
    }

    pub fn from_code(code: &str) -> Option<Declined> {
        Declined::ALL.into_iter().find(|d| d.code() == code)
    }

    /// Why, for MDM's log (English, as the rest of it), naming the setting that decides.
    pub fn reason(self) -> &'static str {
        match self {
            Declined::IntegrationOff => {
                "Options > General > Use advanced browser integration is off"
            }
            Declined::Browser => {
                "the browser is unticked in Options > General > Capture downloads from the following browsers"
            }
            Declined::Torrents => {
                "it is a .torrent and Tasks > Torrent settings > Open magnet links and .torrent files with Custom Download Manager is off"
            }
        }
    }
}

impl CaptureRules {
    /// The rules as the app last saved them (defaults when there is no list yet).
    pub fn load() -> CaptureRules {
        #[derive(Deserialize, Default)]
        #[serde(default)]
        struct Stored {
            settings: CaptureRules,
        }
        crate::data_dir()
            .and_then(|d| std::fs::read(d.join("downloads.json")).ok())
            .and_then(|b| serde_json::from_slice::<Stored>(&b).ok())
            .map(|s| s.settings)
            .unwrap_or_default()
    }

    /// Does the browser hand a .torrent over (Torrent settings' switch on, or not decided yet)?
    pub fn takes_torrents(&self) -> bool {
        self.torrent_handler != Some(false)
    }

    /// Are downloads from `browser` (a name `browser_named` gives) taken at all?
    pub fn captures(&self, browser: &str) -> bool {
        self.capture_off(browser).is_none()
    }

    /// Why no download from `browser` is taken (integration off, the browser unticked), if so.
    pub fn capture_off(&self, browser: &str) -> Option<Declined> {
        if !self.advanced_integration {
            Some(Declined::IntegrationOff)
        } else if self.browsers.iter().any(|(b, on)| b == browser && !on) {
            Some(Declined::Browser)
        } else {
            None
        }
    }

    /// May `browser` hand `url` (saved as `file_name`) over? Any file type from any site is
    /// taken; only the browser, the integration and the Torrent settings can leave one.
    pub fn accepts(&self, url: &str, file_name: &str, browser: &str) -> Result<(), Declined> {
        if let Some(off) = self.capture_off(browser) {
            return Err(off);
        }
        if !self.takes_torrents() && is_torrent(url, file_name, None) {
            return Err(Declined::Torrents);
        }
        Ok(())
    }
}

/// Is `host` on a site of `sites` (space-separated: Options → File types' excluded sites, the
/// Download panels' list)? A name without `*` takes its subdomains too (#532, #1049), and `*`
/// matches anything ([`panel_site_matches`], #759).
pub fn site_listed(sites: &str, host: &str) -> bool {
    sites.split_whitespace().any(|p| {
        panel_site_matches(host, p)
            || (!p.starts_with('*') && panel_site_matches(host, &format!("*.{p}")))
    })
}

impl CaptureRules {
    /// May the download button show over videos on `page` (its address) in `browser`?
    /// Integration on, that browser captured, the button on and the site not one it stays off.
    /// `top`: the tab's address when `page` is a frame of another page's (a player embedded from
    /// another site): the site in the address bar is the one a person lists (#532).
    pub fn panel_on(&self, page: &str, top: Option<&str>, browser: &str) -> bool {
        self.captures(browser)
            && self.video_panel
            && !self.panel_hidden_on(page)
            && !top.is_some_and(|t| !t.is_empty() && self.panel_hidden_on(t))
    }

    /// Is `page` (an address) on a site the button stays off? A name without `*.` takes its
    /// subdomains too (#532: `youtube.com` listed, the button still showed on www.youtube.com).
    /// Supports wildcards (`*`) like `*.youtube.*` or `youtube.*` (#759).
    pub fn panel_hidden_on(&self, page: &str) -> bool {
        site_listed(&self.video_panel_sites, &host_of(page))
    }
}

/// `sites` (space-separated) with `host` added, unless a pattern already covers it or it isn't
/// one host name (a space would add several patterns, `*` all sites).
pub fn add_site(sites: &str, host: &str) -> String {
    let host = host.trim().to_ascii_lowercase();
    let one_host = !host.is_empty()
        && host
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | ':' | '[' | ']'));
    if !one_host || sites.split_whitespace().any(|p| host_matches(&host, p)) {
        return sites.to_owned();
    }
    let mut out = sites.trim().to_owned();
    if !out.is_empty() {
        out.push(' ');
    }
    out.push_str(&host);
    out
}

/// `sites` without the names that stand for `host` alone (the video button's "Turn on", undoing
/// its "Never on <site>"): a pattern for more sites (`*.example.com`) stays, as the user wrote it
/// for all of them.
pub fn remove_site(sites: &str, host: &str) -> String {
    let host = host.trim().to_ascii_lowercase();
    sites
        .split_whitespace()
        .filter(|p| p.contains('*') || !host_matches(&host, p))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The sites a list holds (space-separated), as a file: one a line (Options → Download panels,
/// #424).
pub fn sites_to_text(sites: &str) -> String {
    sites.split_whitespace().fold(String::new(), |mut out, s| {
        out.push_str(s);
        out.push('\n');
        out
    })
}

/// `sites` with the patterns of a file (one or more names a line, or space-separated) added, those
/// not there already whatever their case, and how many that was. A name holding anything else
/// than a host pattern's characters is left out.
pub fn merge_sites(sites: &str, text: &str) -> (String, usize) {
    let mut out: Vec<String> = sites.split_whitespace().map(str::to_owned).collect();
    let mut added = 0;
    for name in text.split_whitespace().take(5000) {
        let usable = name.len() <= 253
            && name.chars().all(|c| {
                c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | ':' | '[' | ']' | '*' | '/')
            });
        if usable && !out.iter().any(|s| s.eq_ignore_ascii_case(name)) {
            out.push(name.to_owned());
            added += 1;
        }
    }
    (out.join(" "), added)
}

/// Is it a .torrent, as the app's Add torrent tells one (crates/app/src/torrents.rs
/// `is_torrent_url`): its name or its address's path ends in `.torrent`, or its type (the
/// browser's, when it has one) is `application/x-bittorrent`. The extension tells one the same
/// way (extension/background.js `isTorrent`).
pub fn is_torrent(url: &str, name: &str, mime: Option<&str>) -> bool {
    let ends = |s: &str| s.to_ascii_lowercase().ends_with(".torrent");
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let path = rest.split(['?', '#']).next().unwrap_or("");
    let path = path.split_once('/').map_or("", |(_, p)| p);
    ends(name)
        || ends(path)
        || mime.is_some_and(|m| {
            m.split(';')
                .next()
                .is_some_and(|m| m.trim().eq_ignore_ascii_case("application/x-bittorrent"))
        })
}

/// The browser by the names Options lists, from its User-Agent and, for those that say who
/// they are only there, its `brands`: `navigator.userAgentData`'s (Brave, Opera), and for
/// Firefox's forks the name `runtime.getBrowserInfo` gives (Zen, LibreWolf, Floorp, Waterfox;
/// extension/background.js). Helium names itself Google Chrome on purpose.
pub fn browser_named(user_agent: &str, brands: &[String]) -> &'static str {
    let brand = |b: &str| brands.iter().any(|x| x == b);
    if brand("Zen") {
        "Zen Browser"
    } else if brand("LibreWolf") {
        "LibreWolf"
    } else if brand("Floorp") {
        "Floorp"
    } else if brand("Waterfox") {
        "Waterfox"
    } else if brand("Brave") {
        "Brave Browser"
    } else if brand("Opera") || brand("Opera GX") {
        "Opera"
    } else if brand("Microsoft Edge") {
        "Microsoft Edge"
    } else {
        browser_of(user_agent)
    }
}

/// The browser a User-Agent belongs to, by the names Options lists. Brave says it is Chrome.
pub fn browser_of(user_agent: &str) -> &'static str {
    if user_agent.contains("Edg/") {
        "Microsoft Edge"
    } else if user_agent.contains("OPR/") || user_agent.contains("Opera") {
        "Opera"
    } else if user_agent.contains("Firefox/") {
        "Mozilla Firefox"
    } else if user_agent.contains("Chrome/") {
        "Google Chrome"
    } else if user_agent.contains("Safari/") {
        "Apple Safari"
    } else {
        ""
    }
}

/// The host of an http(s) address, lower case.
pub fn host_of(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = if host.starts_with('[') {
        host.split(']').next().map_or(host, |h| &h[1..])
    } else {
        host.split(':').next().unwrap_or(host)
    };
    // `example.com.` is the same host as `example.com` (the root's dot): a site listed by one
    // spelling is listed for both.
    host.trim_end_matches('.').to_ascii_lowercase()
}

/// `host` is `pattern` (case-insensitive) or, for `*.example.com`, one of its subdomains.
pub fn host_matches(host: &str, pattern: &str) -> bool {
    let pattern = pattern.trim().to_ascii_lowercase();
    let pattern = pattern
        .split_once("://")
        .map_or(pattern.as_str(), |(_, r)| r);
    let pattern = pattern.split('/').next().unwrap_or("");
    match pattern.strip_prefix("*.") {
        Some(base) => host == base || host.ends_with(&format!(".{base}")),
        None => !pattern.is_empty() && host == pattern,
    }
}

/// `host` matches download panel site `pattern` (case-insensitive), supporting wildcards (`*`)
/// like `*.youtube.*`, `youtube.*` or `*dailymotion*` (#759) and, for `*.example.com`,
/// matching both the domain and its subdomains.
pub fn panel_site_matches(host: &str, pattern: &str) -> bool {
    let pattern = pattern.trim().to_ascii_lowercase();
    let pattern = pattern
        .split_once("://")
        .map_or(pattern.as_str(), |(_, r)| r);
    let pattern = pattern.split('/').next().unwrap_or("");
    let pattern = pattern.trim_end_matches('.');
    if pattern.is_empty() {
        return false;
    }
    match pattern.strip_prefix("*.") {
        Some(base) => wildcard(base, host) || wildcard(pattern, host),
        None => wildcard(pattern, host),
    }
}

/// `*` matches any run of characters (IDM's address patterns).
fn wildcard(pattern: &str, text: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return pattern == text;
    }
    let mut rest = text;
    for (i, part) in parts.iter().enumerate() {
        if i == 0 {
            match rest.strip_prefix(part) {
                Some(r) => rest = r,
                None => return false,
            }
        } else if i == parts.len() - 1 {
            return rest.ends_with(part);
        } else {
            match rest.find(part) {
                Some(at) => rest = &rest[at + part.len()..],
                None => return false,
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHROME_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36";
    const EDGE_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36 Edg/141.0.0.0";
    const FIREFOX_UA: &str =
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:145.0) Gecko/20100101 Firefox/145.0";
    const CHROME: &str = "Google Chrome";
    const EDGE: &str = "Microsoft Edge";
    const FIREFOX: &str = "Mozilla Firefox";

    /// #424: the list of sites as a file and back: one a line, duplicates (whatever their case)
    /// not added, what isn't a site left out.
    #[test]
    fn sites_export_and_import() {
        assert_eq!(sites_to_text("a.test *.b.test"), "a.test\n*.b.test\n");
        assert_eq!(sites_to_text(""), "");
        let (merged, added) = merge_sites(
            "a.test b.test",
            "A.TEST\r\nc.test  d.test\n*.e.test\nbad<name\n",
        );
        assert_eq!(merged, "a.test b.test c.test d.test *.e.test");
        assert_eq!(added, 3);
        assert_eq!(merge_sites("a.test", "").0, "a.test");
    }

    #[test]
    fn browsers_by_name() {
        assert_eq!(browser_named(CHROME_UA, &[]), CHROME);
        assert_eq!(browser_named(EDGE_UA, &[]), EDGE);
        assert_eq!(browser_named(FIREFOX_UA, &[]), FIREFOX);
        let brands = |b: &[&str]| b.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            browser_named(CHROME_UA, &brands(&["Not.A/Brand", "Chromium", "Brave"])),
            "Brave Browser"
        );
        assert_eq!(
            browser_named(CHROME_UA, &brands(&["Chromium", "Google Chrome"])),
            CHROME
        );
        assert_eq!(browser_named(CHROME_UA, &brands(&["Opera"])), "Opera");
        // #41: Firefox's forks by runtime.getBrowserInfo's name; Firefox itself by its UA.
        assert_eq!(browser_named(FIREFOX_UA, &brands(&["Zen"])), "Zen Browser");
        assert_eq!(
            browser_named(FIREFOX_UA, &brands(&["LibreWolf"])),
            "LibreWolf"
        );
        assert_eq!(browser_named(FIREFOX_UA, &brands(&["Firefox"])), FIREFOX);
        // Helium's brands are Chrome's (spoofed on purpose).
        assert_eq!(
            browser_named(
                CHROME_UA,
                &brands(&["Chromium", "Google Chrome", "Not.A/Brand"])
            ),
            CHROME
        );
    }

    #[test]
    fn the_video_button_follows_its_options() {
        let mut r = CaptureRules {
            video_panel_sites: "*.example.com tube.test".into(),
            ..CaptureRules::default()
        };
        assert!(r.panel_on("https://videos.site/watch?v=1", None, CHROME));
        assert!(
            !r.panel_on("https://www.example.com/v", None, CHROME),
            "a listed site"
        );
        assert!(
            !r.panel_on("https://example.com/v", None, CHROME),
            "*. takes the domain too"
        );
        assert!(!r.panel_on("https://TUBE.test/v", None, FIREFOX));
        r.browsers = vec![("Mozilla Firefox".into(), false)];
        assert!(
            !r.panel_on("https://videos.site/", None, FIREFOX),
            "a browser not captured"
        );
        assert!(r.panel_on("https://videos.site/", None, CHROME));
        r.video_panel = false;
        assert!(!r.panel_on("https://videos.site/", None, CHROME));
        // #532: a name without `*.` takes its subdomains (www. above all); a player embedded
        // from another site follows the tab's site.
        r.video_panel = true;
        r.video_panel_sites = "quiet.test".into();
        assert!(!r.panel_on("https://www.quiet.test/v", None, CHROME));
        assert!(!r.panel_on("https://quiet.test/v", None, CHROME));
        assert!(r.panel_on("https://notquiet.test/v", None, CHROME));
        assert!(!r.panel_on(
            "https://videos.site/embed/1",
            Some("https://www.quiet.test/post"),
            CHROME
        ));
        assert!(r.panel_on(
            "https://videos.site/embed/1",
            Some("https://blog.site/"),
            CHROME
        ));
        assert!(r.panel_on("https://videos.site/embed/1", Some(""), CHROME));
        // #759: wildcard support in download panel blacklist.
        r.video_panel = true;
        r.video_panel_sites = "*.youtube.* www.vimeo.co* *dailymotion*".into();
        assert!(!r.panel_on("https://www.youtube.com/watch?v=1", None, CHROME));
        assert!(!r.panel_on("https://youtube.com/watch?v=1", None, CHROME));
        assert!(!r.panel_on("https://m.youtube.co.uk/watch?v=1", None, CHROME));
        assert!(!r.panel_on("https://www.vimeo.com/123", None, CHROME));
        assert!(!r.panel_on("https://www.vimeo.co/123", None, CHROME));
        assert!(r.panel_on("https://www.vimeo.org/123", None, CHROME));
        assert!(!r.panel_on("https://www.dailymotion.com/video/x", None, CHROME));
        assert!(!r.panel_on("https://sub.dailymotion.fr/video/x", None, CHROME));
        assert!(r.panel_on("https://other-site.com/video", None, CHROME));
        r.video_panel = true;
        r.advanced_integration = false;
        assert!(!r.panel_on("https://videos.site/", None, CHROME));
    }

    #[test]
    fn a_site_is_added_once() {
        assert_eq!(add_site("", "Video.Site"), "video.site");
        assert_eq!(add_site("a.test", "b.test"), "a.test b.test");
        assert_eq!(
            add_site("*.b.test", "www.b.test"),
            "*.b.test",
            "already covered"
        );
        assert_eq!(add_site("a.test", " "), "a.test");
        assert_eq!(add_site("a.test", "b.test *"), "a.test", "one host only");
        assert_eq!(add_site("a.test", "*"), "a.test");
        assert_eq!(
            remove_site("a.test Video.Site b.test", "video.site"),
            "a.test b.test"
        );
        assert_eq!(
            remove_site("*.b.test", "www.b.test"),
            "*.b.test",
            "a pattern stays"
        );
        assert_eq!(remove_site("a.test", "c.test"), "a.test");
    }

    #[test]
    fn any_file_from_any_site_is_taken_from_any_browser() {
        let r = CaptureRules::default();
        for name in ["setup.exe", "page.html", "movie.part.r01", "noext"] {
            assert_eq!(
                r.accepts(&format!("https://example.com/{name}"), name, FIREFOX),
                Ok(()),
                "{name}"
            );
        }
        // A .torrent too, while Torrent settings aren't decided yet (#1058).
        assert_eq!(
            r.accepts("https://example.com/dl/set.torrent", "set.torrent", CHROME),
            Ok(())
        );
    }

    #[test]
    fn a_torrent_goes_to_mdm_only_while_torrent_settings_open_torrents_with_it() {
        // #1058: a tracker's `download.php?id=…` serving a .torrent (its name from
        // Content-Disposition), and a plain .torrent link.
        let off = CaptureRules {
            torrent_handler: Some(false),
            ..CaptureRules::default()
        };
        let on = CaptureRules {
            torrent_handler: Some(true),
            ..CaptureRules::default()
        };
        // Not decided yet (an app that hasn't started since its update): as before, taken.
        let undecided = CaptureRules::default();
        for (url, name) in [
            (
                "https://tracker.test/download.php?id=42",
                "Some.Show.S01.torrent",
            ),
            ("https://tracker.test/dl/set.TORRENT", "set.TORRENT"),
        ] {
            assert_eq!(
                off.accepts(url, name, CHROME),
                Err(Declined::Torrents),
                "{url}"
            );
            assert_eq!(on.accepts(url, name, FIREFOX), Ok(()), "{url}");
            assert_eq!(undecided.accepts(url, name, CHROME), Ok(()), "{url}");
        }
        // Every other file as before, either way.
        for r in [&off, &on] {
            for name in ["setup.exe", "a.zip", "page.html"] {
                assert_eq!(
                    r.accepts(&format!("https://tracker.test/{name}"), name, CHROME),
                    Ok(()),
                    "{name}"
                );
            }
        }
        // The other rules still say first why it stays (integration off).
        let integration_off = CaptureRules {
            advanced_integration: false,
            ..off.clone()
        };
        assert_eq!(
            integration_off.accepts("https://x.test/a.torrent", "a.torrent", CHROME),
            Err(Declined::IntegrationOff)
        );
        // Read from the app's saved settings under the app's name. A list saved before #1058
        // (its `torrent_associations: false` says nothing: unticked or never looked at) is
        // undecided until the app settles it: taken.
        let saved: CaptureRules = serde_json::from_str(r#"{"torrent_handler":false}"#).unwrap();
        assert!(!saved.takes_torrents());
        let saved: CaptureRules = serde_json::from_str(r#"{"torrent_handler":true}"#).unwrap();
        assert!(saved.takes_torrents());
        let before: CaptureRules =
            serde_json::from_str(r#"{"torrent_associations":false}"#).unwrap();
        assert_eq!(before.torrent_handler, None);
        assert!(before.takes_torrents());
        assert!(Declined::Torrents.reason().contains("Torrent settings"));
    }

    #[test]
    fn a_torrent_is_told_by_its_name_its_path_or_its_type() {
        assert!(is_torrent(
            "https://t.test/download.php?id=1",
            "x.torrent",
            None
        ));
        assert!(is_torrent("https://t.test/f/x.Torrent?k=1#a", "", None));
        assert!(is_torrent(
            "https://t.test/download.php?id=1",
            "download.php",
            Some("application/x-bittorrent; charset=binary")
        ));
        assert!(!is_torrent(
            "https://t.test/download.php?name=x.torrent",
            "x.zip",
            Some("application/zip")
        ));
        assert!(!is_torrent("https://x.torrent/", "a.zip", None));
        assert!(!is_torrent(
            "https://t.test/a.torrent.zip",
            "a.torrent.zip",
            None
        ));
    }

    #[test]
    fn unticked_browsers_and_integration_off_are_left_to_the_browser() {
        let mut r = CaptureRules::default();
        r.browsers = vec![
            ("Microsoft Edge".into(), false),
            ("Google Chrome".into(), true),
        ];
        assert_eq!(
            r.accepts("https://example.com/a.zip", "a.zip", EDGE),
            Err(Declined::Browser)
        );
        assert_eq!(
            r.accepts("https://example.com/a.zip", "a.zip", CHROME),
            Ok(())
        );
        r.advanced_integration = false;
        assert_eq!(
            r.accepts("https://example.com/a.zip", "a.zip", CHROME),
            Err(Declined::IntegrationOff)
        );
    }

    #[test]
    fn hosts_and_patterns() {
        assert_eq!(
            host_of("https://user:pw@Example.COM:8080/x?y"),
            "example.com"
        );
        assert_eq!(host_of("http://[::1]:80/"), "::1");
        assert!(host_matches("a.b.example.com", "*.example.com"));
        assert!(host_matches("example.com", "*.example.com"));
        assert!(!host_matches("badexample.com", "*.example.com"));
        assert!(
            !host_matches("othermysite.com", "*mysite.com"),
            "host_matches treats * literally"
        );
        // Wildcard patterns for download panel (#759)
        assert!(panel_site_matches("www.youtube.com", "*.youtube.*"));
        assert!(panel_site_matches("youtube.com", "*.youtube.*"));
        assert!(panel_site_matches("youtube.co", "youtube.*"));
        assert!(panel_site_matches("youtube.com", "youtube.*"));
        assert!(!panel_site_matches("vimeo.com", "youtube.*"));
        assert!(panel_site_matches("www.youtube.com", "www.youtube.co*"));
        assert!(panel_site_matches("www.youtube.co", "www.youtube.co*"));
        assert!(panel_site_matches("www.youtube.co.uk", "www.youtube.co*"));
        assert!(!panel_site_matches("www.youtube.es", "www.youtube.co*"));
        assert!(panel_site_matches("www.youtube.com", "*youtube*"));
        assert!(panel_site_matches("youtube.com", "*youtube*"));
        assert!(!panel_site_matches("vimeo.com", "*youtube*"));
        assert!(wildcard("*/files/*.zip", "https://x.org/files/a.zip"));
        assert!(!wildcard("*/files/*.zip", "https://x.org/files/a.rar"));
    }

    #[test]
    fn each_refusal_has_a_name_and_a_reason() {
        for d in Declined::ALL {
            assert_eq!(Declined::from_code(d.code()), Some(d));
            assert!(
                d.reason().contains("Options >") || d.reason().contains("Torrent settings >"),
                "{d:?}"
            );
        }
        assert_eq!(Declined::from_code("FileType"), None);
        let mut r = CaptureRules {
            browsers: vec![(EDGE.into(), false)],
            ..CaptureRules::default()
        };
        assert_eq!(r.capture_off(CHROME), None);
        assert_eq!(r.capture_off(EDGE), Some(Declined::Browser));
        r.advanced_integration = false;
        assert_eq!(r.capture_off(CHROME), Some(Declined::IntegrationOff));
        assert!(!r.captures(CHROME));
    }
}

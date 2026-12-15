//! App settings, saved with the download list (store.rs). Defaults are IDM 6.42's
//! (notes/ui-spec/options-dialog.md, scheduler-and-misc.md).

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The speed limit: one for all downloads together (torrents share it, `App::apply_global_limit`),
    /// KB/s, optionally only while the user is at the computer. Off by default; on or off as last
    /// left. (The limit for one file and "on at startup" were dropped; a list that saved them
    /// keeps this one.)
    pub global_limit_on: bool,
    pub global_limit_kb: u64,
    /// Options → Speed: while two or more downloads run, each file download is held to an equal
    /// part of the speed they have together ([`crate::equalshare`]). Not with a limit for all.
    pub share_equally: bool,
    /// Options → Downloads: the most connections one file download opens (a download's own
    /// setting overrides it).
    pub connections: u32,
    pub global_only_active: bool,
    /// Options → Downloads: "Don't show pop-ups while a full-screen app or presentation is
    /// running" (#1773, hold.rs): Download complete and CDM's other windows that come up by
    /// themselves wait while a full-screen game, app or video, a presentation or the locked
    /// screen is on, and show when the user is back. On by default, for lists saved before it
    /// too.
    pub hold_popups: bool,
    /// Options → Notifications: when the corner panel shows a download (`options::NOTIFY_MODES`: 0 until
    /// it finishes, 1 a few seconds as it starts, 2 as it starts and as it finishes, 3 only as it
    /// finishes, 4 never).
    pub notify_mode: u8,
    /// Options → Notifications: how long a card stays, seconds.
    pub notify_secs: u32,
    /// Options → Notifications: the screen corner the panel shows in (0 top left, 1 top right,
    /// 2 bottom left, 3 bottom right).
    pub notify_corner: u8,
    /// No longer asked in Options: Delete asks only when files or an unfinished download's part
    /// would be lost (#1563), the rest leaves the list and can be taken back. Kept so a saved
    /// list reads as before.
    pub confirm_delete: bool,
    /// Delete also deletes the downloaded file from the disk (off: only the list entry goes;
    /// a running or unfinished download always loses its part file).
    pub delete_files: bool,
    /// Options → General: ask GitHub for a newer version as the app starts.
    pub check_updates: bool,
    /// Options: when a finished download leaves the list by itself, its file kept
    /// (`options::CLEAR_FINISHED`'s order: 0 never, 1 as the window closes, 2 after an hour,
    /// 3 after a day).
    pub clear_finished: u8,
    /// Options → Downloads: what a double-click on a finished download does (0 opens its file, 1
    /// its folder, 2 its details; `options::DOUBLE_CLICK`'s order). An unfinished one always
    /// shows its details.
    pub double_click: u8,
    /// The main window as last left: position and size (x, y, width, height, in points at 100 %
    /// interface size: the system's own logical pixels), and maximized.
    pub window: Option<[i32; 4]>,
    pub window_maximized: bool,
    /// A view this version doesn't know (a category's, from before) reads as none.
    #[serde(deserialize_with = "known")]
    pub view: Option<crate::app::View>,
    /// View → Dark Mode support (IDM 6.37): follow Windows' dark app mode; off = always light.
    pub dark_mode_support: bool,
    /// View → Always dark (#60): dark whatever the system says (a desktop that reports no
    /// preference, or a dark CDM on a light desktop).
    pub always_dark: bool,
    /// View → Draw with (#89): OpenGL or Direct3D (Windows only), used from the next start.
    /// None: CDM's default (`renderer::DEFAULT`), which may change.
    #[serde(deserialize_with = "known")]
    pub renderer: Option<crate::renderer::Api>,
    // ---- Options (notes/ui-spec/options-dialog.md; IDM 6.42 defaults unless noted) ----
    /// General: start with Windows. IDM's default is on; ours is off until the user asks
    /// (a download manager shouldn't register itself silently).
    pub launch_on_startup: bool,
    /// The video helpers (yt-dlp, ffmpeg) have been offered once, at a start (helpers.rs).
    pub helpers_asked: bool,
    /// The browser extension is offered at a start until a browser has it, unless "Don't ask
    /// again" was pressed (extension.rs).
    pub extension_never_ask: bool,
    /// When the extension was last offered and closed (its window or the first start's step),
    /// unix seconds: not offered again before [`crate::extension::OFFER_AGAIN`] has passed.
    pub extension_offered: Option<i64>,
    /// General: Minimize hides the main window to the
    /// notification area, as closing the main window does (#63). Off by default (a normal
    /// minimize), for every copy. Only where a tray shows CDM's icon.
    // Stored under a new name: the old key held the old default (on) for every copy.
    #[serde(rename = "hide_on_minimize")]
    pub minimize_to_tray: bool,
    /// General: closing the main window keeps CDM running, hidden in the notification area (else
    /// closing quits). On by default, for existing lists too, in every copy. Only where a tray
    /// shows CDM's icon.
    pub close_to_tray: bool,
    /// General: "Show downloads when the notification area icon is clicked" (#1365): a click on
    /// the icon shows the running downloads as corner cards (corner.rs), a double click the window; unticked,
    /// the click shows the window again or hides it there, as before. Ticked for a new list; a
    /// list saved before it reads unticked (the field's own default), so nobody's click changes
    /// under them. Only where a tray shows CDM's icon.
    #[serde(default)]
    pub tray_panel: bool,
    /// General: a private (incognito) window's downloads are written to the saved list like any
    /// other, so they survive CDM closing or restarting (their cookies stay in memory, as every
    /// download's do); unticked, they live in memory only, as the browser keeps them. On by
    /// default (#1581: a finished download that left the list a day later looked lost). Saved
    /// as `keep_private_list`: the lists before #1581 saved `keep_private_downloads: false`,
    /// the default then, unticked and never looked at alike, so a list that has no
    /// `keep_private_list` (every list before it) gets the new default, and a choice made from
    /// then on is kept.
    #[serde(rename = "keep_private_list")]
    pub keep_private_downloads: bool,
    /// The first private-window download has come (#1581): the notice that says they are kept,
    /// and where to turn that off, was shown, once (`App::private_added`).
    pub private_notice_shown: bool,
    pub advanced_integration: bool,
    /// General: "Capture downloads from the following browsers" (name, on).
    pub browsers: Vec<(String, bool)>,
    /// General → Download panels: the download button over videos in the browsers, and the
    /// sites it stays off (space separated; the native host reads both, cdm_ipc::capture).
    pub video_panel: bool,
    pub video_panel_sites: String,
    /// Save to: the one folder every new download goes to (as shown; None: Downloads).
    pub download_dir: Option<String>,
    /// Downloads → "Mark downloaded files as coming from the internet" (#813): Windows' Mark of
    /// the Web (`webmark`).
    pub mark_downloads: bool,
    /// Downloads → "Start downloads immediately", inverted.
    pub show_start_dialog: bool,
    /// Downloads → "Leave small files to the browser": the size in bytes (0: none); the native
    /// host reads it (`cdm_ipc::capture`).
    pub browser_below: u64,
    /// HTTPS sites whose refused certificate the user chose "Always for this site" for (#1964),
    /// pinned to `(host, port, sha256)`. Written even when empty: Options' OK applies only
    /// the keys it changed (`merge_changes`), so a list emptied there must still be a key.
    #[serde(default)]
    pub allowed_certs: Vec<cdm_engine::AllowedCert>,
    /// Torrents keep sharing after they finish (D-018: off; a finished torrent stops, like any
    /// download).
    pub torrent_keep_sharing: bool,
    /// Torrent settings' "Open magnet links and .torrent files with Custom Download Manager":
    /// the system opens them with CDM (D-018: opt-in, current user), and the browser hands a
    /// .torrent download over (#1058: off, it stays with the browser for the user's own torrent
    /// client). None: never decided, settled once at the first start (`settle_torrent_handler`)
    /// and saved. Saved as `torrent_handler`, which cdm_ipc::capture::CaptureRules reads (None
    /// there: taken, as before): every list before #1058 saved `torrent_associations: false`,
    /// unticked and never looked at alike.
    #[serde(rename = "torrent_handler")]
    pub torrent_associations: Option<bool>,
    /// The switch as lists before #1058 saved it, read only: true was the user's tick; false
    /// says nothing (`settle_torrent_handler`).
    #[serde(rename = "torrent_associations", skip_serializing)]
    pub torrent_associations_before: bool,
    /// Torrents → "Limit upload speed to": KB/s, every torrent together (0: no limit).
    pub torrent_upload_kb: u64,
    /// Torrents → "Open a port on the router (UPnP)": off. A new key, so the `torrent_upnp: true`
    /// every list saved before (never shown in a window) doesn't keep it on.
    pub torrent_open_port: bool,
    /// The torrent engine's network (`torrent_config`): incoming connections, the DHT, peers on
    /// the local network. All on; no window shows them.
    pub torrent_incoming: bool,
    pub torrent_dht: bool,
    pub torrent_lsd: bool,
    /// Download video from a page: the subtitles last chosen (#68), offered again for the
    /// next video when it has that language (none at first).
    pub video_subs: cdm_tools::video::Subs,
}

/// The browsers Options lists, all captured on.
pub const BROWSERS: [&str; 6] = [
    "Brave Browser",         // a product name
    "Google Chrome",         // a product name
    "Internet Explorer",     // a product name
    "Microsoft Edge",        // a product name
    "Microsoft Edge Legacy", // a product name
    "Opera",                 // a product name
];

impl Settings {
    /// A list saved before a browser was known gets it, captured (as an unlisted browser
    /// already is, capture::CaptureRules::captures), so Options shows it.
    pub fn list_known_browsers(&mut self) {
        for b in BROWSERS {
            if !self.browsers.iter().any(|(n, _)| n == b) {
                self.browsers.push((b.to_owned(), true));
            }
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            global_limit_on: false,
            global_limit_kb: 500,
            share_equally: false,
            connections: 8,
            global_only_active: false,
            hold_popups: true,
            notify_mode: 0,
            notify_secs: 10,
            notify_corner: 3,
            confirm_delete: true,
            delete_files: false,
            check_updates: true,
            clear_finished: 0,
            double_click: 0,
            window: None,
            window_maximized: false,
            view: None,
            dark_mode_support: true,
            always_dark: false,
            renderer: None,
            launch_on_startup: false,
            helpers_asked: false,
            extension_never_ask: false,
            extension_offered: None,
            minimize_to_tray: false,
            tray_panel: true,
            close_to_tray: true,
            keep_private_downloads: true,
            private_notice_shown: false,
            advanced_integration: true,
            browsers: BROWSERS.iter().map(|b| (b.to_string(), true)).collect(),
            video_panel: true,
            video_panel_sites: String::new(),
            download_dir: None,
            mark_downloads: true,
            show_start_dialog: true,
            browser_below: 0,
            allowed_certs: Vec::new(),
            torrent_keep_sharing: false,
            torrent_associations: None,
            torrent_associations_before: false,
            torrent_upload_kb: 0,
            torrent_open_port: false,
            torrent_incoming: true,
            torrent_dht: true,
            torrent_lsd: true,
            video_subs: Default::default(),
        }
    }
}

impl Settings {
    /// #1058: Torrent settings' switch as the user chose it, for a list that never decided it
    /// (None): ticked in an earlier version (a saved true was the user's), else what the
    /// installer's task left (`installer`: ticked or not; None for a portable copy or no
    /// installer), else whether this program is what the system opens .torrent files with now
    /// (`registered`, asked only then). Once decided, the box and the browser's hand-off follow
    /// the saved value only: a later look at the system would tick it again after the user
    /// unticked it while everyone's association (HKLM) stays. True when it changed (to save).
    pub fn settle_torrent_handler(
        &mut self,
        installer: Option<bool>,
        registered: impl FnOnce() -> bool,
    ) -> bool {
        if self.torrent_associations.is_some() {
            return false;
        }
        let on = self.torrent_associations_before || installer.unwrap_or_else(registered);
        self.torrent_associations = Some(on);
        true
    }
}

/// A choice this build doesn't know (a settings file from elsewhere) reads as none, so the rest
/// of the settings still loads.
fn known<'de, D: serde::Deserializer<'de>, T: serde::de::DeserializeOwned>(
    d: D,
) -> Result<Option<T>, D::Error> {
    let saved = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(saved).unwrap_or(None))
}

impl Settings {
    /// `live` with the settings a dialog changed (`from` → `to`) put in, field by field: what
    /// changed elsewhere while it was open (the toolbar's Speed Limiter, Torrent settings, the
    /// Categories pane) is kept, not reverted to the copy the dialog started from.
    pub fn merge_changes(live: &Settings, from: &Settings, to: &Settings) -> Settings {
        let value = |s: &Settings| serde_json::to_value(s).unwrap_or_default();
        let (mut out, before, after) = (value(live), value(from), value(to));
        if let (Some(out), Some(before), Some(after)) =
            (out.as_object_mut(), before.as_object(), after.as_object())
        {
            for (k, v) in after {
                if before.get(k) != Some(v) {
                    out.insert(k.clone(), v.clone());
                }
            }
        }
        serde_json::from_value(out).unwrap_or_else(|_| to.clone())
    }

    /// The folder every new download goes to (Options → Save to, else `downloads`); a folder
    /// may be saved as shown, relative to the user's home.
    pub fn save_dir(&self, downloads: &std::path::Path) -> std::path::PathBuf {
        self.download_dir
            .as_deref()
            .filter(|d| !d.trim().is_empty())
            .map(crate::dialogs::resolve_path)
            .unwrap_or_else(|| downloads.to_owned())
    }

    /// The folder just saved into becomes the one every download takes, when it is another one
    /// (an unchanged folder stays "the default", following Downloads). True when it changed.
    pub fn keep_save_dir(&mut self, dir: &std::path::Path, downloads: &std::path::Path) -> bool {
        if dir.as_os_str().is_empty() || dir == self.save_dir(downloads) {
            return false;
        }
        self.download_dir = Some(dir.display().to_string());
        true
    }

    /// The torrent engine as Torrent settings say (#40), its data in `state_dir`.
    pub fn torrent_config(&self, state_dir: std::path::PathBuf) -> cdm_torrent::Config {
        cdm_torrent::Config {
            listen: self.torrent_incoming,
            upnp: self.torrent_open_port,
            dht: self.torrent_dht,
            lsd: self.torrent_lsd,
            ..cdm_torrent::Config::new(state_dir)
        }
    }
}

impl Settings {
    /// Pin `sha256` for `(host, port, problem)` (#1964), replacing any previous certificate for
    /// that site and refusal reason.
    pub fn allow_cert(
        &mut self,
        host: String,
        port: u16,
        sha256: String,
        problem: cdm_engine::CertProblem,
    ) {
        if !problem.can_allow() {
            return;
        }
        let host = host.to_ascii_lowercase();
        let sha256 = sha256.to_ascii_lowercase();
        self.allowed_certs.retain(|c| {
            !(c.port == port && c.host.eq_ignore_ascii_case(&host) && c.problem == problem)
        });
        self.allowed_certs.push(cdm_engine::AllowedCert {
            host,
            port,
            sha256,
            problem,
        });
    }
}

/// How CDM downloads its own files: its engine, as itself.
pub fn own_net() -> cdm_engine::Options {
    cdm_tools::net()
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_unknown_renderer_reads_as_none() {
        let read = |json| {
            serde_json::from_str::<super::Settings>(json)
                .unwrap()
                .renderer
        };
        assert_eq!(read(r#"{"renderer":"vulkan"}"#), None);
        assert_eq!(
            read(r#"{"renderer":"opengl"}"#),
            Some(crate::renderer::Api::OpenGl)
        );
    }

    use std::path::Path;

    /// #475: a folder saved into is the one every download takes next time; the default stays
    /// "the default", following Downloads.
    #[test]
    fn a_folder_saved_into_becomes_the_download_folder() {
        let root = std::env::temp_dir();
        let downloads = root.join("Downloads");
        let downloads = downloads.as_path();
        let mut s = super::Settings::default();
        assert_eq!(s.save_dir(downloads), downloads);
        assert!(!s.keep_save_dir(downloads, downloads));
        assert!(s.download_dir.is_none(), "the default stays the default");
        assert!(!s.keep_save_dir(Path::new(""), downloads));
        let chosen = root.join("clips");
        assert!(s.keep_save_dir(&chosen, downloads));
        assert_eq!(s.save_dir(downloads), chosen);
        assert!(!s.keep_save_dir(&chosen, downloads));
    }

    /// #1563: a list from 0.5.2 that remembered "Also delete the files from disk" ticked (and
    /// the question turned off) loads as before otherwise, and its next save drops the tick.
    #[test]
    fn a_remembered_files_tick_is_dropped() {
        let old: super::Settings = serde_json::from_value(serde_json::json!({
            "confirm_delete": false,
            "delete_files_too": true,
        }))
        .unwrap();
        assert!(!old.confirm_delete);
        let saved = serde_json::to_value(&old).unwrap();
        assert!(saved.get("delete_files_too").is_none(), "{saved}");
        assert!(saved.get("confirm_delete").is_some());
    }

    /// #1365: a click on the tray icon shows the downloads panel in a new list, and keeps
    /// opening the window in a list saved before the panel; the choice is kept across a save.
    #[test]
    fn the_tray_panel_is_on_for_new_lists_only() {
        use super::Settings;
        assert!(Settings::default().tray_panel, "a new list: the panel");
        let old: Settings = serde_json::from_value(serde_json::json!({})).unwrap();
        assert!(
            !old.tray_panel,
            "a list saved before it: the window, as before"
        );
        for on in [true, false] {
            let s = Settings {
                tray_panel: on,
                ..Settings::default()
            };
            let again: Settings =
                serde_json::from_value(serde_json::to_value(&s).unwrap()).unwrap();
            assert_eq!(again.tray_panel, on);
        }
    }

    /// #1773: pop-ups wait during a full-screen app, in a new list and in one saved before the
    /// switch; turned off, it stays off across a save.
    #[test]
    fn pop_ups_wait_by_default_in_new_and_old_lists() {
        use super::Settings;
        assert!(Settings::default().hold_popups);
        let old: Settings = serde_json::from_value(serde_json::json!({})).unwrap();
        assert!(old.hold_popups, "a list saved before it");
        let off = Settings {
            hold_popups: false,
            ..Settings::default()
        };
        let again: Settings = serde_json::from_value(serde_json::to_value(&off).unwrap()).unwrap();
        assert!(!again.hold_popups);
    }

    #[test]
    fn a_dialog_keeps_what_changed_elsewhere_meanwhile() {
        let from = super::Settings::default();
        let mut live = from.clone();
        live.global_limit_on = !from.global_limit_on; // the footer, while Options was open
        let mut to = from.clone();
        to.global_limit_kb = 3; // Options
        let out = super::Settings::merge_changes(&live, &from, &to);
        assert_eq!(out.global_limit_on, live.global_limit_on);
        assert_eq!(out.global_limit_kb, 3);
    }

    /// The one speed limit: a list that saved the limit for one file and the limit for all
    /// downloads keeps the latter as it was; one that had only the per-file limit on is not
    /// limited now.
    #[test]
    fn the_limit_for_all_downloads_is_the_one_kept() {
        let old: super::Settings = serde_json::from_value(serde_json::json!({
            "speed_limit_on": true, "speed_limit_kb": 10, "limiter_on_startup": true,
            "global_limit_on": true, "global_limit_kb": 800, "global_only_active": true,
        }))
        .unwrap();
        assert!(old.global_limit_on && old.global_only_active);
        assert_eq!(old.global_limit_kb, 800);
        let saved = serde_json::to_value(&old).unwrap();
        assert!(saved.get("speed_limit_kb").is_none(), "{saved}");
        let per_file: super::Settings =
            serde_json::from_value(serde_json::json!({"speed_limit_on": true})).unwrap();
        assert!(!per_file.global_limit_on);
        assert_eq!(super::Settings::default().global_limit_kb, 500);
        assert_eq!(super::Settings::default().connections, 8);
    }

    use super::*;

    /// #1058: the browser integration (the native host, cdm_ipc::capture::CaptureRules) reads
    /// the capture settings from the saved list by the app's own names: Torrent settings' switch
    /// too, as settled; not decided yet, it takes torrents, as before.
    #[test]
    fn the_host_reads_the_capture_settings_as_saved() {
        use cdm_ipc::capture::CaptureRules;
        let read = |s: &Settings| -> CaptureRules {
            serde_json::from_value(serde_json::to_value(s).unwrap()).unwrap()
        };
        let d = Settings::default();
        let r = read(&d);
        assert_eq!((d.torrent_associations, r.torrent_handler), (None, None));
        assert!(r.takes_torrents());
        for on in [false, true] {
            let s = Settings {
                torrent_associations: Some(on),
                ..Settings::default()
            };
            let r = read(&s);
            assert_eq!(r.torrent_handler, Some(on));
            assert_eq!(r.takes_torrents(), on);
        }
    }

    /// #1581: private-window downloads are kept in the list by default, for a new list and for
    /// every list that never chose (before #1581 the unticked default was saved as
    /// `keep_private_downloads: false`, which says nothing); a choice saved since is kept.
    #[test]
    fn private_window_downloads_are_kept_unless_the_user_unticked_it() {
        let read = |json: serde_json::Value| serde_json::from_value::<Settings>(json).unwrap();
        assert!(Settings::default().keep_private_downloads, "on by default");
        assert!(!Settings::default().private_notice_shown);
        // A list from 0.5.2 or before (no such key) and one from a build between #1364 and
        // #1581 (its saved default): on.
        assert!(read(serde_json::json!({})).keep_private_downloads);
        assert!(read(serde_json::json!({"keep_private_downloads": false})).keep_private_downloads);
        assert!(read(serde_json::json!({"keep_private_downloads": true})).keep_private_downloads);
        // Unticked (or ticked) since: as chosen, through a save and a read again.
        for on in [false, true] {
            let s = Settings {
                keep_private_downloads: on,
                ..Settings::default()
            };
            let saved = serde_json::to_value(&s).unwrap();
            assert_eq!(saved["keep_private_list"], on);
            assert!(saved.get("keep_private_downloads").is_none());
            assert_eq!(read(saved).keep_private_downloads, on);
            // Even beside the old key an earlier build left in the file.
            let both = serde_json::json!({"keep_private_list": on, "keep_private_downloads": !on});
            assert_eq!(read(both).keep_private_downloads, on);
        }
        // The notice's flag is kept once set.
        let s = Settings {
            private_notice_shown: true,
            ..Settings::default()
        };
        assert!(read(serde_json::to_value(&s).unwrap()).private_notice_shown);
    }

    /// #1058: Torrent settings' switch is settled once, as the user chose it.
    #[test]
    fn the_torrent_switch_is_settled_once_as_chosen() {
        let undecided = Settings::default;
        let settle = |mut s: Settings, installer: Option<bool>, registered: bool| {
            let changed = s.settle_torrent_handler(installer, || registered);
            (s.torrent_associations, changed)
        };
        // Never decided: CDM opens .torrent files now (the installer's task, an earlier tick,
        // an all-users association) → on; it doesn't → off.
        assert_eq!(settle(undecided(), None, true), (Some(true), true));
        assert_eq!(settle(undecided(), None, false), (Some(false), true));
        // The installer's value wins over what the system says.
        assert_eq!(settle(undecided(), Some(false), true), (Some(false), true));
        assert_eq!(settle(undecided(), Some(true), false), (Some(true), true));
        // An earlier version's tick stays.
        let ticked = Settings {
            torrent_associations_before: true,
            ..Settings::default()
        };
        assert_eq!(settle(ticked, Some(false), false), (Some(true), true));
        // Decided: kept, whatever the system says (an everyone's association, HKLM, that
        // unticking couldn't remove), and the system isn't asked.
        for on in [false, true] {
            let mut s = Settings {
                torrent_associations: Some(on),
                ..Settings::default()
            };
            assert!(!s.settle_torrent_handler(Some(!on), || panic!("asked")));
            assert_eq!(s.torrent_associations, Some(on));
        }
        // A list saved before #1058: its false is undecided, its true ticked.
        let old: Settings = serde_json::from_str(r#"{"torrent_associations":false}"#).unwrap();
        assert_eq!(
            (old.torrent_associations, old.torrent_associations_before),
            (None, false)
        );
        let old: Settings = serde_json::from_str(r#"{"torrent_associations":true}"#).unwrap();
        assert_eq!(
            (old.torrent_associations, old.torrent_associations_before),
            (None, true)
        );
        // Settled and saved, it reads back decided: no second settling.
        let mut s = old;
        s.settle_torrent_handler(None, || false);
        let json = serde_json::to_value(&s).unwrap();
        assert_eq!(json["torrent_handler"], serde_json::json!(true));
        assert!(json.get("torrent_associations").is_none(), "{json}");
        let mut back: Settings = serde_json::from_value(json).unwrap();
        assert!(!back.settle_torrent_handler(Some(false), || false));
        assert_eq!(back.torrent_associations, Some(true));
    }

    /// #41: a list saved before a browser was known gets it, captured; a choice made is kept.
    #[test]
    fn saved_browser_lists_get_new_browsers() {
        let mut s = Settings {
            browsers: vec![("Google Chrome".into(), false)],
            ..Settings::default()
        };
        s.list_known_browsers();
        assert_eq!(s.browsers[0], ("Google Chrome".into(), false));
        assert!(s.browsers.contains(&("Opera".into(), true)));
        assert_eq!(s.browsers.len(), BROWSERS.len());
        s.list_known_browsers();
        assert_eq!(s.browsers.len(), BROWSERS.len(), "each once");
    }
}

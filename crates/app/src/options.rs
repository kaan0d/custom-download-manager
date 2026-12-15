//! Options: tabs in the instrument panel look (ink.rs). It
//! edits a copy of the settings: Save applies it, Cancel, the close box and Escape discard it.

use egui::{Rect, Ui, vec2};

use crate::dialogs::{MAX_KB, Outcome, speed_box, window};
use crate::ink::{self, Look};
use crate::settings::Settings;

/// Options → Notifications → Show the panel: its five choices, `Settings::notify_mode`'s order,
/// each with a line under it.
pub const NOTIFY_MODES: [(&str, &str); 5] = [
    (
        "Until the download finishes",
        "Then it stays a few seconds with Open and Open folder",
    ),
    (
        "For a few seconds when it starts",
        "Then it slides away; the download goes on in the list",
    ),
    (
        "When it starts and when it finishes",
        "A few seconds each time",
    ),
    ("Only when it finishes", "Nothing while it downloads"),
    ("Never", "Downloads show only in the main window"),
];

/// "Clear finished downloads", `Settings::clear_finished`'s order.
const CLEAR_FINISHED: [&str; 4] = [
    "Off",
    "When the window closes",
    "After 1 hour",
    "After 1 day",
];

/// "Double-click on a finished download", `Settings::double_click`'s order.
const DOUBLE_CLICK: [&str; 3] = ["Open the file", "Open its folder", "Show its details"];

/// The tabs, in the order shown, and the names `/show options:<tab>` takes.
const TABS: [(&str, &str); 6] = [
    ("General", "general"),
    ("Downloads", "downloads"),
    ("Browser", "browser"),
    ("Speed limit", "speed"),
    ("Torrents", "torrents"),
    ("Notifications", "notifications"),
];

const SIZE: [f32; 2] = [560.0, 560.0];

const UPDATE: ink::Glyph = ink::glyph!(
    "update",
    r#"<path d="M21 12a9 9 0 1 1-9-9c2.52 0 4.93 1 6.74 2.74L21 8"/><path d="M21 3v5h-5"/>"#
);
const NETWORK: ink::Glyph = ink::glyph!(
    "network",
    r#"<rect x="16" y="16" width="6" height="6" rx="1"/><rect x="2" y="16" width="6" height="6" rx="1"/><rect x="9" y="2" width="6" height="6" rx="1"/><path d="M5 16v-3a1 1 0 0 1 1-1h12a1 1 0 0 1 1 1v3"/><path d="M12 12V8"/>"#
);
const UPLOAD: ink::Glyph = ink::glyph!(
    "upload",
    r#"<path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><path d="m17 8-5-5-5 5"/><path d="M12 3v12"/>"#
);
const PLUG: ink::Glyph = ink::glyph!(
    "plug",
    r#"<path d="M12 22v-5"/><path d="M9 8V2"/><path d="M15 8V2"/><path d="M18 8v5a4 4 0 0 1-4 4h-4a4 4 0 0 1-4-4V8Z"/>"#
);
const INFO: ink::Glyph = ink::glyph!(
    "info",
    r#"<circle cx="12" cy="12" r="10"/><path d="M12 16v-4"/><path d="M12 8h.01"/>"#
);
const FILE_X: ink::Glyph = ink::glyph!(
    "file-x",
    r#"<path d="M6 22a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h8a2.4 2.4 0 0 1 1.704.706l3.588 3.588A2.4 2.4 0 0 1 20 8v12a2 2 0 0 1-2 2z"/><path d="M14 2v5a1 1 0 0 0 1 1h5"/><path d="m14.5 12.5-5 5"/><path d="m9.5 12.5 5 5"/>"#
);
const POWER: ink::Glyph = ink::glyph!(
    "power",
    r#"<path d="M12 2v10"/><path d="M18.4 6.6a9 9 0 1 1-12.77.04"/>"#
);
const CLOSE: ink::Glyph = ink::glyph!(
    "close",
    r#"<rect width="18" height="18" x="3" y="3" rx="2"/><path d="m15 9-6 6"/><path d="m9 9 6 6"/>"#
);
const MINIMIZE: ink::Glyph = ink::glyph!("minimize", r#"<path d="M5 12h14"/><path d="M5 20h14"/>"#);
const PANEL: ink::Glyph = ink::glyph!(
    "panel",
    r#"<rect width="18" height="18" x="3" y="3" rx="2"/><path d="M3 15h18"/>"#
);
const THEME: ink::Glyph = ink::glyph!("theme", r#"<path d="M12 3a6 6 0 0 0 9 9 9 9 0 1 1-9-9Z"/>"#);
const FOLDER: ink::Glyph = ink::glyph!(
    "folder",
    r#"<path d="M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z"/>"#
);
const GLOBE: ink::Glyph = ink::glyph!(
    "globe",
    r#"<circle cx="12" cy="12" r="10"/><path d="M12 2a14.5 14.5 0 0 0 0 20 14.5 14.5 0 0 0 0-20"/><path d="M2 12h20"/>"#
);
const PLAY: ink::Glyph = ink::glyph!("play", r#"<path d="m6 3 14 9-14 9Z"/>"#);
const VIDEO: ink::Glyph = ink::glyph!(
    "video",
    r#"<path d="m16 13 5.2 3.5a.5.5 0 0 0 .8-.4V7.9a.5.5 0 0 0-.8-.4L16 10.5"/><rect x="2" y="6" width="14" height="12" rx="2"/>"#
);
const FILE: ink::Glyph = ink::glyph!(
    "file",
    r#"<path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/>"#
);
const BROOM: ink::Glyph = ink::glyph!(
    "broom",
    r#"<path d="m3 17 2 2 4-4"/><path d="m3 7 2 2 4-4"/><path d="M13 6h8"/><path d="M13 12h8"/><path d="M13 18h8"/>"#
);
const GAUGE: ink::Glyph = ink::glyph!(
    "gauge",
    r#"<path d="m12 14 4-4"/><path d="M3.34 19a10 10 0 1 1 17.32 0"/>"#
);
const USER: ink::Glyph = ink::glyph!(
    "user",
    r#"<circle cx="12" cy="8" r="5"/><path d="M20 21a8 8 0 0 0-16 0"/>"#
);
const SHARE: ink::Glyph = ink::glyph!(
    "share",
    r#"<circle cx="18" cy="5" r="3"/><circle cx="6" cy="12" r="3"/><circle cx="18" cy="19" r="3"/><path d="m8.6 13.5 6.8 4"/><path d="m15.4 6.5-6.8 4"/>"#
);
const MAGNET: ink::Glyph = ink::glyph!(
    "magnet",
    r#"<path d="m6 15-4-4 6.75-6.77a7.79 7.79 0 0 1 11 11L13 22l-4-4 6.39-6.36a2.14 2.14 0 0 0-3-3L6 15"/><path d="m5 8 4 4"/><path d="m12 15 4 4"/>"#
);
const BELL: ink::Glyph = ink::glyph!(
    "bell",
    r#"<path d="M6 8a6 6 0 0 1 12 0c0 7 3 9 3 9H3s3-2 3-9"/><path d="M10.3 21a1.94 1.94 0 0 0 3.4 0"/>"#
);
const CLOCK: ink::Glyph = ink::glyph!(
    "clock",
    r#"<circle cx="12" cy="12" r="10"/><path d="M12 6v6l4 2"/>"#
);
const CORNER: ink::Glyph = ink::glyph!(
    "corner",
    r#"<rect width="18" height="18" x="3" y="3" rx="2"/><path d="M13 13h4v4h-4z"/>"#
);
const SCREEN: ink::Glyph = ink::glyph!(
    "screen",
    r#"<rect width="20" height="14" x="2" y="3" rx="2"/><path d="M8 21h8"/><path d="M12 17v4"/>"#
);

/// The size units offered, smallest first.
const UNITS: [(&str, u64); 3] = [("KB", 1 << 10), ("MB", 1 << 20), ("GB", 1 << 30)];

/// `bytes` as a number of the largest unit that holds it whole (MB when there is none).
fn split_size(bytes: u64) -> (String, usize) {
    if bytes == 0 {
        return (String::new(), 1);
    }
    let unit = UNITS
        .iter()
        .rposition(|u| bytes.is_multiple_of(u.1))
        .unwrap_or(0);
    ((bytes / UNITS[unit].1).to_string(), unit)
}

/// The bytes the typed number and its unit name (0 when it is no number).
fn join_size(number: &str, unit: usize) -> u64 {
    number
        .trim()
        .parse::<u64>()
        .unwrap_or(0)
        .saturating_mul(UNITS[unit].1)
}

/// Downloads → Connections per download: the choices.
const CONNECTIONS: [u32; 9] = [1, 2, 4, 6, 8, 12, 16, 24, 32];

pub struct OptionsDialog {
    s: Settings,
    /// The settings it opened with: Save applies only what changed from them.
    pub from: Settings,
    tab: usize,
    /// The download folder, as typed.
    dir: String,
    /// Speed limit → the limit as typed.
    global_kb: String,
    /// Torrents' upload limit as typed, KB/s; empty: none.
    up_kb: String,
    /// Notifications → How long: the seconds as typed.
    secs: String,
    /// Browser → Leave small files to the browser: the number as typed and its unit ([`UNITS`]).
    below: String,
    below_unit: usize,
    /// Test browser integration's window, open over Options.
    tester: Option<crate::extension::Tester>,
}

impl OptionsDialog {
    /// Shows the tab called `name` ([`TABS`]); another name keeps the tab.
    pub fn on_tab(&mut self, name: &str) {
        if let Some(n) = TABS.iter().position(|t| t.1 == name) {
            self.tab = n;
        }
    }

    /// With Test browser integration open over it (`/show options:test`, for screenshots).
    pub fn with_tester(mut self) -> Self {
        self.tester = Some(crate::extension::Tester::new(self.s.advanced_integration));
        self
    }

    pub fn new(settings: &Settings, downloads: &std::path::Path) -> Self {
        let s = settings.clone();
        let (below, below_unit) = split_size(s.browser_below);
        OptionsDialog {
            from: s.clone(),
            tab: 0,
            global_kb: s.global_limit_kb.to_string(),
            up_kb: match s.torrent_upload_kb {
                0 => String::new(),
                kb => kb.to_string(),
            },
            dir: s.save_dir(downloads).display().to_string(),
            secs: s.notify_secs.to_string(),
            below,
            below_unit,
            s,
            tester: None,
        }
    }

    /// `Done(settings)` on Save.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        downloads: &std::path::Path,
        rt: &tokio::runtime::Handle,
    ) -> Outcome<Settings> {
        let title = "Options";
        let modal = self.tester.is_some();
        let outcome = window(ctx, "options", title, SIZE, false, ink::bg(), |ui, o| {
            ink::style(ui);
            let all = Rect::from_min_size(o, SIZE.into());
            let body = Rect::from_min_max(
                all.min + vec2(16.0, 14.0),
                egui::pos2(all.right() - 16.0, all.bottom() - 54.0),
            );
            ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
                ui.horizontal(|ui| {
                    for (i, (label, _)) in TABS.iter().enumerate() {
                        if ink::chip(ui, label, "", self.tab == i).clicked() {
                            self.tab = i;
                        }
                    }
                });
                ui.add_space(10.0);
                egui::ScrollArea::vertical()
                    .id_salt(("options-tab", self.tab))
                    .auto_shrink([false, false])
                    .show(ui, |ui| match self.tab {
                        0 => self.general(ui, rt),
                        1 => self.downloads(ui, downloads),
                        2 => self.browser(ui),
                        3 => self.speed(ui),
                        4 => self.torrents(ui),
                        _ => self.notifications(ui),
                    });
            });
            let foot = Rect::from_min_max(
                egui::pos2(all.left() + 16.0, all.bottom() - 48.0),
                all.max - vec2(16.0, 0.0),
            );
            // No rule above the buttons here.
            let (save, cancel) = ui
                .scope_builder(
                    egui::UiBuilder::new()
                        .max_rect(foot)
                        .layout(egui::Layout::right_to_left(egui::Align::Center)),
                    |ui| {
                        let save = ink::button_sized(ui, "Save", Look::Solid, 80.0, 28.0);
                        ui.add_space(4.0);
                        let cancel = ink::button_sized(ui, "Cancel", Look::Plain, 80.0, 28.0);
                        (save.clicked(), cancel.clicked())
                    },
                )
                .inner;
            if modal {
                Outcome::Open
            } else if cancel || crate::winui::escape_pressed(ui) {
                Outcome::Closed
            } else if save {
                Outcome::Done(())
            } else {
                Outcome::Open
            }
        });
        self.tester_window(ctx);
        match outcome {
            Outcome::Done(()) => {
                let mut s = self.s.clone();
                // The typed folder becomes the download folder (Downloads again when empty or
                // the same).
                let typed = self.dir.trim();
                let default = downloads.display().to_string();
                s.download_dir = (!typed.is_empty()
                    && typed.trim_end_matches(['\\', '/'])
                        != default.trim_end_matches(['\\', '/']))
                .then(|| typed.to_owned());
                s.notify_secs = self.secs.trim().parse().unwrap_or(10).clamp(1, 3600);
                s.browser_below = join_size(&self.below, self.below_unit);
                // An untouched box keeps the setting as it is.
                let kb = |t: &str| crate::winui::number_in(t, 1, MAX_KB);
                s.torrent_upload_kb = upload_kb(&self.up_kb);
                if self.global_kb != self.from.global_limit_kb.to_string() {
                    s.global_limit_kb = kb(&self.global_kb);
                }
                Outcome::Done(s)
            }
            Outcome::Closed => Outcome::Closed,
            Outcome::Open => Outcome::Open,
        }
    }

    fn general(&mut self, ui: &mut Ui, rt: &tokio::runtime::Handle) {
        let portable = cdm_ipc::portable_dir().is_some();
        let s = &mut self.s;
        if portable {
            s.launch_on_startup = false;
        }
        ink::setting(
            ui,
            POWER,
            "Start CDM with Windows",
            Some("Runs in the background (notification area)"),
            |ui| {
                ui.add_enabled_ui(!portable, |ui| {
                    ink::toggle(ui, &mut s.launch_on_startup, "startup");
                });
            },
        );
        let toggles: [(ink::Glyph, &str, &mut bool); 3] = [
            (
                CLOSE,
                "Keep running when the window is closed",
                &mut s.close_to_tray,
            ),
            (
                MINIMIZE,
                "Minimize to notification area",
                &mut s.minimize_to_tray,
            ),
            (
                PANEL,
                "Click the tray icon to see downloads",
                &mut s.tray_panel,
            ),
        ];
        for (icon, label, on) in toggles {
            ink::setting(ui, icon, label, None, |ui| {
                ink::toggle(ui, on, label);
            });
        }
        theme(ui, s);
        updates(ui, s, rt);
    }

    fn downloads(&mut self, ui: &mut Ui, downloads: &std::path::Path) {
        let folder = "Download folder";
        ink::setting(ui, FOLDER, folder, None, |ui| {
            if ink::button(ui, "Browse", Look::Plain).clicked() {
                let (title, from) = (folder.to_owned(), self.dir.clone());
                crate::winui::start_pick(ui.ctx(), "options-download-folder", move || {
                    crate::winui::file_dialog(&title)
                        .set_directory(from)
                        .pick_folder()
                });
            }
            ink::field(ui, &mut self.dir, 220.0, false, folder);
        });
        if let Some(dir) = crate::winui::picked(ui.ctx(), "options-download-folder") {
            self.dir = dir.display().to_string();
        }
        if self.dir.trim().is_empty() {
            self.dir = downloads.display().to_string();
        }
        let s = &mut self.s;
        let mut at = CONNECTIONS
            .iter()
            .position(|&n| n >= s.connections)
            .unwrap_or(CONNECTIONS.len() - 1);
        let counts = CONNECTIONS.map(|n| n.to_string());
        ink::setting(
            ui,
            NETWORK,
            "Connections per download",
            Some("More can be faster; some servers limit them."),
            |ui| {
                if ink::select(ui, "opt-connections", &mut at, &counts, 80.0) {
                    s.connections = CONNECTIONS[at];
                }
            },
        );
        let s = &mut self.s;
        let mut clear = usize::from(s.clear_finished).min(CLEAR_FINISHED.len() - 1);
        let ages = CLEAR_FINISHED.map(str::to_owned);
        ink::setting(
            ui,
            BROOM,
            "Clear finished downloads from the list",
            Some("Files stay on disk"),
            |ui| {
                if ink::select(ui, "opt-clear", &mut clear, &ages, 200.0) {
                    s.clear_finished = clear as u8;
                }
            },
        );
        let mut twice = usize::from(s.double_click).min(DOUBLE_CLICK.len() - 1);
        let acts = DOUBLE_CLICK.map(str::to_owned);
        ink::setting(
            ui,
            FILE,
            "Double-click on a finished download",
            Some("An unfinished download always shows its details"),
            |ui| {
                if ink::select(ui, "opt-double-click", &mut twice, &acts, 200.0) {
                    s.double_click = twice as u8;
                }
            },
        );
        ink::setting(
            ui,
            FILE_X,
            "Delete removes the file too",
            Some(
                "On: moves the finished file to the Recycle Bin after asking. Off: only removes it from the list. A torrent's downloaded files are always kept.",
            ),
            |ui| {
                ink::toggle(ui, &mut self.s.delete_files, "delete-files");
            },
        );
    }

    fn browser(&mut self, ui: &mut Ui) {
        let s = &mut self.s;
        let mut test = false;
        ink::setting(
            ui,
            GLOBE,
            "Capture browser downloads",
            Some("Hold Alt while clicking a link to keep it in the browser."),
            |ui| {
                ink::toggle(ui, &mut s.advanced_integration, "browser");
                test = ink::button(ui, "Test…", Look::Plain).clicked();
            },
        );
        if test {
            self.tester = Some(crate::extension::Tester::new(self.s.advanced_integration));
        }
        ink::setting(
            ui,
            VIDEO,
            "Download button on videos",
            Some("Top-right corner of videos in the browser"),
            |ui| {
                ink::toggle(ui, &mut self.s.video_panel, "video-panel");
            },
        );
        let s = &mut self.s;
        let mut now = !s.show_start_dialog;
        ink::setting(
            ui,
            PLAY,
            "Start downloads without asking",
            Some("Off: choose where to save each browser download"),
            |ui| {
                ink::toggle(ui, &mut now, "start-now");
            },
        );
        s.show_start_dialog = !now;
        let below = "Keep small files in the browser";
        ink::setting(
            ui,
            FILE,
            below,
            Some("Files under this size stay in the browser. Empty or 0: off."),
            |ui| {
                let units = UNITS.map(|u| u.0.to_owned());
                ink::select(ui, "opt-below-unit", &mut self.below_unit, &units, 64.0);
                ink::field(ui, &mut self.below, 64.0, true, below);
            },
        );
    }

    fn speed(&mut self, ui: &mut Ui) {
        let s = &mut self.s;
        let all = "Limit total speed to";
        let hint = "Includes torrents and videos. Very low limits can make some downloads fail.";
        let on = s.global_limit_on;
        ink::setting(ui, GAUGE, all, Some(hint), |ui| {
            ink::toggle(ui, &mut s.global_limit_on, all);
            ink::unit(ui, "KB/s");
            speed_box(ui, &mut self.global_kb, on, all);
        });
        let only = "Only while I'm using the computer";
        ink::setting(ui, USER, only, None, |ui| {
            ui.add_enabled_ui(on, |ui| ink::toggle(ui, &mut s.global_only_active, only));
        });
        let equal = "Split speed equally";
        ink::setting(
            ui,
            SHARE,
            equal,
            Some("Each download gets an equal share. Not used while a total speed limit is on."),
            |ui| {
                ink::toggle(ui, &mut s.share_equally, equal);
            },
        );
    }

    fn torrents(&mut self, ui: &mut Ui) {
        let s = &mut self.s;
        ink::setting(
            ui,
            UPLOAD,
            "Keep seeding after torrents finish",
            Some("Off: torrents stop when done"),
            |ui| {
                ink::toggle(ui, &mut s.torrent_keep_sharing, "share");
            },
        );
        let up = "Limit upload speed to";
        ink::setting(
            ui,
            GAUGE,
            up,
            Some("Empty: no limit. Minimum 16 KB/s. A low upload limit can slow downloads."),
            |ui| {
                ink::unit(ui, "KB/s");
                let resp = ink::field(ui, &mut self.up_kb, 90.0, true, up);
                self.up_kb.retain(|c| c.is_ascii_digit());
                self.up_kb.truncate(MAX_KB.to_string().len());
                if resp.lost_focus() {
                    self.up_kb = match upload_kb(&self.up_kb) {
                        0 => String::new(),
                        kb => kb.to_string(),
                    };
                }
            },
        );
        ink::setting(
            ui,
            PLUG,
            "Open router port (UPnP)",
            Some("Lets more peers connect. Applies when no torrent is running."),
            |ui| {
                ink::toggle(ui, &mut s.torrent_open_port, "open-port");
            },
        );
        let mut assoc = s.torrent_associations == Some(true);
        ink::setting(
            ui,
            MAGNET,
            "Open magnet links and .torrent files with CDM",
            Some("Your Windows account only"),
            |ui| {
                if ink::toggle(ui, &mut assoc, "associations").clicked() {
                    s.torrent_associations = Some(assoc);
                }
            },
        );
    }

    fn notifications(&mut self, ui: &mut Ui) {
        let s = &mut self.s;
        ui.label(
            egui::RichText::new("Small cards in a screen corner, one per download")
                .font(ink::sans(13.0))
                .color(ink::mute()),
        );
        ui.add_space(12.0);
        let mut mode = usize::from(s.notify_mode).min(NOTIFY_MODES.len() - 1);
        let modes = NOTIFY_MODES.map(|(label, _)| label.to_owned());
        let hint = NOTIFY_MODES[mode].1;
        ink::setting(ui, BELL, "Show download cards", Some(hint), |ui| {
            if ink::select(ui, "opt-notify", &mut mode, &modes, 250.0) {
                s.notify_mode = mode as u8;
            }
        });
        if s.notify_mode != 4 {
            let label = if s.notify_mode == 1 {
                "How long it stays"
            } else {
                "Stays after a download finishes"
            };
            let secs = &mut self.secs;
            ink::setting(ui, CLOCK, label, None, |ui| {
                ui.label(egui::RichText::new("s").color(ink::mute()));
                ink::field(ui, secs, 64.0, true, label);
                for n in [30, 10, 5] {
                    let on = secs.trim() == n.to_string();
                    let look = if on { Look::Accent } else { Look::Plain };
                    if ink::button_sized(ui, &n.to_string(), look, 36.0, 26.0).clicked() {
                        *secs = n.to_string();
                    }
                }
            });
        }
        ink::setting(ui, CORNER, "Corner", None, |ui| {
            corner(ui, &mut s.notify_corner)
        });
        ink::setting(
            ui,
            SCREEN,
            "Hide during full-screen apps and presentations",
            None,
            |ui| {
                ink::toggle(ui, &mut s.hold_popups, "full-screen");
            },
        );
    }

    /// Test browser integration (General → Test…): each check with a mark, what to do about a
    /// failed one, and Set it up when CDM's helper isn't registered.
    fn tester_window(&mut self, ctx: &egui::Context) {
        let Some(tester) = &self.tester else { return };
        // Read beside the window (#1218): the last checks while new ones are read (Set it up
        // finished), "Checking..." before the first.
        let found = tester.checks(Some(ctx));
        let checking = found.is_none();
        let checks = found.unwrap_or_default();
        let h = 150.0
            + checks.len().max(1) as f32 * 30.0
            + checks.iter().filter(|c| c.detail.is_some()).count() as f32 * 18.0
            + crate::dialogs::grow_extra(ctx, "opt-test-how");
        let mut set_up = false;
        let size = [520.0, h];
        let title = "Test browser integration";
        let out = window(
            ctx,
            "options-test",
            title,
            size,
            false,
            ink::bg(),
            |ui, o| {
                ink::style(ui);
                let rect = Rect::from_min_size(o, size.into()).shrink(24.0);
                ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                    let mut how_h = 0.0;
                    if checking {
                        ui.label(egui::RichText::new("Checking...").color(ink::mute()));
                    }
                    for c in &checks {
                        ui.horizontal(|ui| {
                            let (mark, color) = if c.ok {
                                ("✓", ink::amber())
                            } else {
                                ("✕", ink::err())
                            };
                            ui.label(egui::RichText::new(mark).font(ink::mono(14.0)).color(color));
                            ui.label(egui::RichText::new(&c.text).color(ink::ink()));
                        });
                        if let Some(d) = &c.detail {
                            ui.label(
                                egui::RichText::new(d)
                                    .font(ink::mono(12.0))
                                    .color(ink::mute()),
                            );
                        }
                        if let Some(how) = &c.how {
                            let r = ui.label(
                                egui::RichText::new(how)
                                    .font(ink::sans(12.0))
                                    .color(ink::mute()),
                            );
                            how_h += r.rect.height();
                        }
                    }
                    crate::dialogs::grow_px(ui.ctx(), "opt-test-how", how_h);
                });
                let foot = Rect::from_min_max(
                    egui::pos2(o.x + 24.0, o.y + h - 66.0),
                    egui::pos2(o.x + size[0] - 24.0, o.y + h),
                );
                {
                    ink::footer(ui, foot, |ui| {
                        let close = ink::button_sized(ui, "Close", Look::Plain, 80.0, 28.0);
                        // Not from a portable copy, nor one in a temporary folder: neither registers
                        // (#818).
                        let first = checks.iter().find(|c| !c.ok);
                        if first.is_some_and(|c| c.why == Some("not-installed"))
                            && cdm_ipc::portable_dir().is_none()
                            && !crate::extension::temporary_copy()
                            && ink::button(ui, "Set it up", Look::Plain).clicked()
                        {
                            set_up = true;
                        }
                        if close.clicked()
                            || crate::winui::enter_pressed(ui)
                            || crate::winui::escape_pressed(ui)
                        {
                            Outcome::<()>::Closed
                        } else {
                            Outcome::Open
                        }
                    })
                }
            },
        );
        // Set it up runs on a thread of its own; the checks are read again once it's done.
        if set_up {
            crate::extension::set_up(ctx);
        }
        if !matches!(out, Outcome::Open) {
            self.tester = None;
        }
    }
}

/// The themes, in [`theme_of`]'s order: dark (always), light (never dark) or as Windows has it.
pub const THEMES: [&str; 3] = ["Dark", "Light", "Match Windows"];

pub fn theme_of(s: &Settings) -> usize {
    if s.always_dark {
        0
    } else if s.dark_mode_support {
        2
    } else {
        1
    }
}

pub fn set_theme(s: &mut Settings, theme: usize) {
    s.always_dark = theme == 0;
    s.dark_mode_support = theme == 2;
}

/// General → Theme ([`THEMES`]).
fn theme(ui: &mut Ui, s: &mut Settings) {
    let mut theme = theme_of(s);
    let themes = THEMES.map(str::to_owned);
    ink::setting(ui, THEME, "Theme", None, |ui| {
        if ink::select(ui, "opt-theme", &mut theme, &themes, 200.0) {
            set_theme(s, theme);
        }
    });
}

/// General → Updates: this version, whether GitHub has a newer one, and asking at each start.
fn updates(ui: &mut Ui, s: &mut Settings, rt: &tokio::runtime::Handle) {
    use crate::update::{self, State};
    let state = update::state();
    let hint = match &state {
        State::NotAsked => None,
        State::Checking => Some("Checking...".to_owned()),
        State::Latest => Some("You have the latest version".to_owned()),
        State::Newer(v) => Some(format!("Version {v} is available")),
        State::Failed => Some("Couldn't reach GitHub".to_owned()),
    };
    let label = format!("Version {}", crate::version::VERSION);
    // The hint sits beside the button, so the row keeps one height whether it is there or not.
    ink::setting(ui, INFO, &label, None, |ui| {
        if matches!(state, State::Newer(_)) {
            // An installed copy downloads its setup, checks and runs it; another opens the page.
            if update::can_install() {
                let busy = matches!(update::install_state(), update::Install::Downloading(_));
                let pressed = ui
                    .add_enabled_ui(!busy, |ui| ink::button(ui, "Update", Look::Plain))
                    .inner
                    .clicked();
                if pressed {
                    update::install(rt, ui.ctx());
                }
            } else if ink::button(ui, "Download", Look::Plain).clicked() {
                crate::launch::open_page(&update::page());
            }
        } else if ink::button(ui, "Check now", Look::Plain).clicked() {
            update::check(rt, ui.ctx());
        }
        if let Some(hint) = &hint {
            ui.add_space(12.0);
            ui.label(
                egui::RichText::new(hint)
                    .font(ink::sans(11.5))
                    .color(ink::mute()),
            );
        }
    });
    let at_start = "Check for updates at startup";
    ink::setting(ui, UPDATE, at_start, None, |ui| {
        ink::toggle(ui, &mut s.check_updates, at_start);
    });
}

/// Notifications → Corner: a 2 × 2 picker drawn as a little screen, the chosen corner amber.
fn corner(ui: &mut Ui, at: &mut u8) {
    let (rect, _) = ui.allocate_exact_size(vec2(96.0, 60.0), egui::Sense::hover());
    let p = ui.painter().clone();
    p.rect(
        rect,
        egui::CornerRadius::ZERO,
        ink::panel(),
        egui::Stroke::new(1.0, ink::edge()),
        egui::StrokeKind::Inside,
    );
    let names = ["Top left", "Top right", "Bottom left", "Bottom right"];
    for (i, name) in names.into_iter().enumerate() {
        let (x, y) = ((i % 2) as f32, (i / 2) as f32);
        let cell = Rect::from_min_size(
            rect.min + vec2(6.0 + x * 44.0, 6.0 + y * 25.0),
            vec2(40.0, 22.0),
        );
        let r = ui.interact(
            cell,
            ui.make_persistent_id(("opt-corner", i)),
            egui::Sense::click(),
        );
        let on = usize::from(*at) == i;
        let fill = if on {
            ink::amber()
        } else if r.hovered() {
            ink::raise()
        } else {
            ink::bg()
        };
        p.rect_filled(cell.shrink(2.0), egui::CornerRadius::ZERO, fill);
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, name));
        if r.clicked() {
            *at = i as u8;
        }
    }
}

/// The upload limit typed, KB/s: empty or 0 is none (0), else at least what the torrent
/// engine can hold to.
fn upload_kb(typed: &str) -> u64 {
    match typed.trim().parse::<u64>() {
        Ok(0) | Err(_) => 0,
        Ok(kb) => kb.clamp(cdm_torrent::MIN_RATE / 1024, MAX_KB),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_box_keeps_the_size() {
        for bytes in [0, 512 << 10, 5 << 20, 1536 << 20, 2 << 30] {
            let (n, unit) = split_size(bytes);
            assert_eq!(join_size(&n, unit), bytes);
        }
    }
}

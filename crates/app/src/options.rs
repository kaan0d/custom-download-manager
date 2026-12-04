//! Options: two sections in the instrument panel look (ink.rs), General and Notifications. It
//! edits a copy of the settings: Save applies it, Cancel, the close box and Escape discard it.

use egui::{Rect, Ui, vec2};

use crate::dialogs::{Outcome, window};
use crate::i18n::{mark, t};
use crate::ink::{self, Look};
use crate::settings::Settings;

/// Options → Notifications → Show the panel: its five choices, `Settings::notify_mode`'s order,
/// each with a line under it.
pub const NOTIFY_MODES: [(&str, &str); 5] = [
    (
        mark("Until the download finishes"),
        mark("Then it stays a few seconds with Open and Open folder"),
    ),
    (
        mark("For a few seconds when it starts"),
        mark("Then it slides away; the download goes on in the list"),
    ),
    (
        mark("When it starts and when it finishes"),
        mark("A few seconds each time"),
    ),
    (
        mark("Only when it finishes"),
        mark("Nothing while it downloads"),
    ),
    (
        mark("Never"),
        mark("Downloads show only in the main window"),
    ),
];

/// The sections, in the side bar's order.
const SECTIONS: [&str; 2] = [mark("General"), mark("Notifications")];

const SIZE: [f32; 2] = [780.0, 600.0];
const NAV_W: f32 = 200.0;

pub struct OptionsDialog {
    s: Settings,
    /// The settings it opened with: Save applies only what changed from them.
    pub from: Settings,
    section: usize,
    /// The download folder, as typed.
    dir: String,
    /// Notifications → How long: the seconds as typed.
    secs: String,
    /// General → Shortcut to show or hide window (#558): waiting for a key combination.
    recording_hotkey: bool,
    /// The chosen shortcut could not be registered: another program holds it.
    hotkey_taken: bool,
    /// Test browser integration's window, open over Options.
    tester: Option<crate::extension::Tester>,
}

impl OptionsDialog {
    /// True while the user is recording a new global shortcut in General (#558).
    pub fn is_recording_hotkey(&self) -> bool {
        self.recording_hotkey
    }

    /// The shortcut currently shown in General (#558), for live registration while Options is
    /// open.
    pub fn draft_hotkey(&self) -> &str {
        &self.s.show_hide_hotkey
    }

    /// Whether the current shortcut failed to register because another program holds it.
    pub fn set_hotkey_taken(&mut self, taken: bool) {
        self.hotkey_taken = taken;
    }

    /// Open on section `n` (0 General, 1 Notifications), for `/show options:<section>`.
    pub fn on_section(mut self, n: usize) -> Self {
        self.section = n.min(SECTIONS.len() - 1);
        self
    }

    /// With Test browser integration open over it (`/show options:test`, for screenshots).
    pub fn with_tester(mut self) -> Self {
        self.tester = Some(crate::extension::Tester::new(self.s.advanced_integration));
        self
    }

    pub fn new(settings: &Settings, downloads: &std::path::Path) -> Self {
        let s = settings.clone();
        OptionsDialog {
            from: s.clone(),
            section: 0,
            dir: s.save_dir(downloads).display().to_string(),
            secs: s.notify_secs.to_string(),
            s,
            recording_hotkey: false,
            hotkey_taken: false,
            tester: None,
        }
    }

    /// `Done(settings)` on Save.
    pub fn show(&mut self, ctx: &egui::Context, downloads: &std::path::Path) -> Outcome<Settings> {
        if self.tester.is_some() || self.section != 0 {
            self.recording_hotkey = false;
        }
        // i18n: window title: the Options window
        let title = t("Options");
        let modal = self.tester.is_some();
        let outcome = window(ctx, "options", title, SIZE, false, ink::BG, |ui, o| {
            ink::style(ui);
            let all = Rect::from_min_size(o, SIZE.into());
            let nav = Rect::from_min_size(o, vec2(NAV_W, SIZE[1]));
            ui.painter().rect_filled(nav, 0.0, ink::PANEL);
            ui.painter().vline(
                nav.right(),
                nav.y_range(),
                egui::Stroke::new(1.0, ink::LINE),
            );
            ui.scope_builder(
                egui::UiBuilder::new().max_rect(nav.shrink2(vec2(12.0, 20.0))),
                |ui| {
                    ui.horizontal(|ui| {
                        ui.add_space(14.0);
                        ink::caps(ui, t("Options"));
                    });
                    ui.add_space(8.0);
                    for (i, name) in SECTIONS.iter().enumerate() {
                        if ink::nav(ui, t(name), None, i == self.section, NAV_W - 24.0).clicked() {
                            self.section = i;
                        }
                    }
                },
            );
            let body = Rect::from_min_max(
                egui::pos2(nav.right() + 32.0, all.top() + 24.0),
                egui::pos2(all.right() - 32.0, all.bottom() - 72.0),
            );
            ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
                ui.label(
                    egui::RichText::new(t(SECTIONS[self.section]))
                        .font(ink::semi(22.0))
                        .color(ink::INK),
                );
                ui.add_space(8.0);
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| match self.section {
                        0 => self.general(ui, downloads),
                        _ => self.notifications(ui),
                    });
            });
            let foot = Rect::from_min_max(
                egui::pos2(nav.right() + 1.0, all.bottom() - 66.0),
                all.max - vec2(32.0, 0.0),
            );
            let (save, cancel) = ui
                .scope_builder(egui::UiBuilder::new().max_rect(foot), |ui| {
                    ink::footer(ui, |ui| {
                        // i18n: Options: the button that keeps the changes
                        let save = ink::button_sized(ui, t("Save"), Look::Solid, 96.0, 36.0);
                        ui.add_space(4.0);
                        let cancel = ink::button_sized(ui, t("Cancel"), Look::Plain, 96.0, 36.0);
                        (save.clicked(), cancel.clicked())
                    })
                })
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
                Outcome::Done(s)
            }
            Outcome::Closed => Outcome::Closed,
            Outcome::Open => Outcome::Open,
        }
    }

    fn general(&mut self, ui: &mut Ui, downloads: &std::path::Path) {
        let portable = mdm_ipc::portable_dir().is_some();
        let s = &mut self.s;
        if portable {
            s.launch_on_startup = false;
        }
        ink::setting(
            ui,
            t("Launch Custom Download Manager on startup"),
            // i18n: Options → General: under "Launch … on startup": started with the computer, MDM's window stays hidden, its icon in the notification area (system tray)
            Some(t(
                "Started with the computer, it waits in the notification area",
            )),
            |ui| {
                ui.add_enabled_ui(!portable, |ui| {
                    ink::toggle(ui, &mut s.launch_on_startup, "startup");
                });
            },
        );
        let toggles: [(&str, &mut bool); 3] = [
            (
                // i18n: Options → General: closing keeps MDM running, in the notification area, instead of quitting
                mark("Keep running when closing the window"),
                &mut s.close_to_tray,
            ),
            (
                // i18n: Options → General: the Minimize button hides MDM's windows to the notification area (system tray) instead of the taskbar
                mark("Minimize to the notification area"),
                &mut s.minimize_to_tray,
            ),
            (
                // i18n: Options → General: a click on MDM's icon in the notification area shows a small panel with the downloads now running; off, the click shows or hides the main window
                mark("Show downloads when the notification area icon is clicked"),
                &mut s.tray_panel,
            ),
        ];
        for (label, on) in toggles {
            ink::setting(ui, t(label), None, |ui| {
                ink::toggle(ui, on, label);
            });
        }
        // i18n: Options → General: the folder downloads are saved in
        let folder = t("Download folder");
        ink::setting(ui, folder, None, |ui| {
            // i18n: verb: choose a folder
            if ink::button(ui, t("Browse"), Look::Plain).clicked() {
                let (title, from) = (folder.to_owned(), self.dir.clone());
                crate::winui::start_pick(ui.ctx(), "options-download-folder", move || {
                    crate::winui::file_dialog(&title)
                        .set_directory(from)
                        .pick_folder()
                });
            }
            ink::field(ui, &mut self.dir, 300.0, false, folder);
        });
        if let Some(dir) = crate::winui::picked(ui.ctx(), "options-download-folder") {
            self.dir = dir.display().to_string();
        }
        if self.dir.trim().is_empty() {
            self.dir = downloads.display().to_string();
        }
        let s = &mut self.s;
        let mut test = false;
        ink::setting(
            ui,
            // i18n: Options → General: the browser extension hands every download to MDM
            t("Take downloads from the browser"),
            // i18n: Options → General: under "Take downloads from the browser"
            Some(t(
                "Every file the browser downloads comes here. Hold Alt while clicking a link to let the browser download it instead.",
            )),
            |ui| {
                ink::toggle(ui, &mut s.advanced_integration, "browser");
                // i18n: Options → General: the button that opens Test browser integration
                test = ink::button(ui, t("Test…"), Look::Plain).clicked();
            },
        );
        if test {
            self.tester = Some(crate::extension::Tester::new(self.s.advanced_integration));
        }
        let s = &mut self.s;
        ink::setting(
            ui,
            // i18n: Options → General: a browser download first shows the small corner card to choose where it goes
            t("Ask where to save each browser download"),
            None,
            |ui| {
                ink::toggle(ui, &mut s.show_start_dialog, "ask");
            },
        );
        self.hotkey(ui);
        let s = &mut self.s;
        // Theme: dark (always), light (never dark) or as Windows has it.
        let mut theme = if s.always_dark {
            0
        } else if s.dark_mode_support {
            2
        } else {
            1
        };
        let themes = [
            // i18n: Options → General → Theme: always dark
            t("Dark").to_owned(),
            // i18n: Options → General → Theme: always light
            t("Light").to_owned(),
            // i18n: Options → General → Theme and Language: as Windows is set
            t("As the system").to_owned(),
        ];
        ink::setting(ui, t("Theme"), None, |ui| {
            if ink::select(ui, "opt-theme", &mut theme, &themes, 200.0) {
                s.always_dark = theme == 0;
                s.dark_mode_support = theme == 2;
            }
        });
        let langs = crate::i18n::languages();
        let mut names = vec![t("As the system").to_owned()];
        names.extend(langs.iter().map(|(_, _, name)| (*name).to_owned()));
        let mut at = s
            .language
            .as_deref()
            .and_then(|c| langs.iter().position(|(_, code, _)| *code == c))
            .map_or(0, |i| i + 1);
        ink::setting(ui, t("Language"), None, |ui| {
            if ink::select(ui, "opt-language", &mut at, &names, 200.0) {
                s.language = at.checked_sub(1).map(|i| langs[i].1.to_owned());
                s.language_asked = true;
            }
        });
    }

    /// General → Shortcut to show or hide window (#558): a box that records the next key
    /// combination when clicked; Delete or Backspace clears it, Escape gives up.
    fn hotkey(&mut self, ui: &mut Ui) {
        let s = &mut self.s;
        let taken = self.hotkey_taken && !self.recording_hotkey && !s.show_hide_hotkey.is_empty();
        let label = if taken {
            // i18n: Options → General: the chosen global shortcut is already registered by another program (#558)
            t("This shortcut is already in use")
        } else {
            // i18n: Options → General: the global keyboard shortcut that shows or hides MDM's main window (#558)
            t("Shortcut to show or hide window")
        };
        let recording = &mut self.recording_hotkey;
        ink::setting(ui, label, None, |ui| {
            let shown = if *recording {
                ui.input(|i| crate::hotkey::pending_modifiers_preview(i.modifiers))
                    // i18n: Options → General: inside the shortcut box while waiting for keys (#558)
                    .unwrap_or_else(|| t("Press keys...").to_owned())
            } else if s.show_hide_hotkey.is_empty() {
                t("None").to_owned()
            } else {
                crate::hotkey::Shortcut::parse(&s.show_hide_hotkey).map_or_else(
                    || s.show_hide_hotkey.clone(),
                    crate::hotkey::Shortcut::display,
                )
            };
            let look = if *recording {
                Look::Accent
            } else {
                Look::Plain
            };
            let b = ink::button_sized(ui, &crate::i18n::ltr(&shown), look, 200.0, 36.0);
            if b.clicked() {
                *recording = !*recording;
            }
            if *recording {
                match ui.input(crate::hotkey::capture_from_egui) {
                    crate::hotkey::CaptureEvent::Recorded(sc) => {
                        s.show_hide_hotkey = sc.canonical();
                        *recording = false;
                        crate::winui::take_key(ui, egui::Key::Escape);
                        crate::winui::take_key(ui, egui::Key::Enter);
                    }
                    crate::hotkey::CaptureEvent::Clear => {
                        s.show_hide_hotkey.clear();
                        *recording = false;
                        crate::winui::take_key(ui, egui::Key::Escape);
                    }
                    crate::hotkey::CaptureEvent::Cancel => {
                        *recording = false;
                        crate::winui::take_key(ui, egui::Key::Escape);
                    }
                    crate::hotkey::CaptureEvent::None => {
                        if ui.input(|i| i.pointer.any_pressed()) && !b.hovered() {
                            *recording = false;
                        }
                    }
                }
            }
        });
    }

    fn notifications(&mut self, ui: &mut Ui) {
        let s = &mut self.s;
        ui.label(
            egui::RichText::new(t(
                "A small panel in a corner of the screen, never a window in the middle. Each download has its own card with a close button.",
            ))
            .font(ink::sans(13.0))
            .color(ink::MUTE),
        );
        ui.add_space(12.0);
        // i18n: Options → Notifications: the heading over the five choices of when the corner panel shows
        ink::caps(ui, t("Show the panel"));
        ui.add_space(4.0);
        for (i, (label, hint)) in NOTIFY_MODES.iter().enumerate() {
            if ink::choice(ui, t(label), t(hint), usize::from(s.notify_mode) == i).clicked() {
                s.notify_mode = i as u8;
            }
            ui.add_space(2.0);
        }
        ui.add_space(8.0);
        if s.notify_mode != 4 {
            let label = if s.notify_mode == 1 {
                // i18n: Options → Notifications: the seconds a card shows when a download starts
                t("How long it shows")
            } else {
                // i18n: Options → Notifications: the seconds a card stays once its download finished
                t("How long it stays after a download finishes")
            };
            let secs = &mut self.secs;
            ink::setting(ui, label, None, |ui| {
                // i18n: Options → Notifications: after the seconds box: the unit, seconds
                ui.label(egui::RichText::new(t("s")).color(ink::MUTE));
                ink::field(ui, secs, 64.0, true, label);
                for n in [30, 10, 5] {
                    let on = secs.trim() == n.to_string();
                    let look = if on { Look::Accent } else { Look::Plain };
                    if ink::button_sized(ui, &n.to_string(), look, 44.0, 36.0).clicked() {
                        *secs = n.to_string();
                    }
                }
            });
        }
        // i18n: Options → Notifications: the screen corner the panel shows in
        ink::setting(ui, t("Corner"), None, |ui| corner(ui, &mut s.notify_corner));
        ink::setting(
            ui,
            // i18n: Options → Notifications: Windows' own notification as well
            t("Also send a system notification when a download finishes"),
            None,
            |ui| {
                ink::toggle(ui, &mut s.notify_system, "system");
            },
        );
        ink::setting(
            ui,
            // i18n: Options → Notifications: the panel and the windows that come by themselves wait while a full-screen game, video or presentation is on (#1773)
            t("Don't show it while a full-screen app or presentation is running"),
            None,
            |ui| {
                ink::toggle(ui, &mut s.hold_popups, "full-screen");
            },
        );
    }

    /// Test browser integration (General → Test…): each check with a mark, what to do about a
    /// failed one, and Set it up when MDM's helper isn't registered.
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
        // i18n: window title: General → Test browser integration's window
        let title = t("Test browser integration");
        let out = window(ctx, "options-test", title, size, false, ink::BG, |ui, o| {
            ink::style(ui);
            let rect = Rect::from_min_size(o, size.into()).shrink(24.0);
            ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                let mut how_h = 0.0;
                if checking {
                    ui.label(egui::RichText::new(t("Checking...")).color(ink::MUTE));
                }
                for c in &checks {
                    ui.horizontal(|ui| {
                        let (mark, color) = if c.ok {
                            ("✓", ink::AMBER)
                        } else {
                            ("✕", ink::ERR)
                        };
                        ui.label(egui::RichText::new(mark).font(ink::mono(14.0)).color(color));
                        ui.label(egui::RichText::new(&c.text).color(ink::INK));
                    });
                    if let Some(d) = &c.detail {
                        ui.label(
                            egui::RichText::new(crate::i18n::ltr(d))
                                .font(ink::mono(12.0))
                                .color(ink::MUTE),
                        );
                    }
                    if let Some(how) = &c.how {
                        let r = ui.label(
                            egui::RichText::new(how)
                                .font(ink::sans(12.0))
                                .color(ink::MUTE),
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
            ui.scope_builder(egui::UiBuilder::new().max_rect(foot), |ui| {
                ink::footer(ui, |ui| {
                    let close = ink::button_sized(ui, t("Close"), Look::Plain, 96.0, 36.0);
                    // Not from a portable copy, nor one in a temporary folder: neither registers
                    // (#818).
                    let first = checks.iter().find(|c| !c.ok);
                    if first.is_some_and(|c| c.why == Some("not-installed"))
                        && mdm_ipc::portable_dir().is_none()
                        && !crate::extension::temporary_copy()
                        // i18n: the button in Test browser integration that registers MDM's helper with the browsers
                        && ink::button(ui, t("Set it up"), Look::Accent).clicked()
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
            })
            .inner
        });
        // Set it up runs on a thread of its own; the checks are read again once it's done.
        if set_up {
            crate::extension::set_up(ctx);
        }
        if !matches!(out, Outcome::Open) {
            self.tester = None;
        }
    }
}

/// Notifications → Corner: a 2 × 2 picker drawn as a little screen, the chosen corner amber.
fn corner(ui: &mut Ui, at: &mut u8) {
    let (rect, _) = ui.allocate_exact_size(vec2(96.0, 60.0), egui::Sense::hover());
    let p = ui.painter().clone();
    p.rect(
        rect,
        egui::CornerRadius::same(6),
        ink::PANEL,
        egui::Stroke::new(1.0, ink::LINE),
        egui::StrokeKind::Inside,
    );
    let names = [
        // i18n: Options → Notifications → Corner: a choice's name, for screen readers
        t("Top left"),
        // i18n: Options → Notifications → Corner: a choice's name, for screen readers
        t("Top right"),
        // i18n: Options → Notifications → Corner: a choice's name, for screen readers
        t("Bottom left"),
        // i18n: Options → Notifications → Corner: a choice's name, for screen readers
        t("Bottom right"),
    ];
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
            ink::AMBER
        } else if r.hovered() {
            ink::RAISE
        } else {
            ink::BG
        };
        p.rect_filled(cell.shrink(2.0), egui::CornerRadius::same(3), fill);
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, name));
        if r.clicked() {
            *at = i as u8;
        }
    }
}

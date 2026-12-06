//! Options: two sections in the instrument panel look (ink.rs), General and Notifications. It
//! edits a copy of the settings: Save applies it, Cancel, the close box and Escape discard it.

use egui::{Rect, Ui, vec2};

use crate::dialogs::{Outcome, window};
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

/// The sections, in the side bar's order.
const SECTIONS: [&str; 2] = ["General", "Notifications"];

const SIZE: [f32; 2] = [660.0, 590.0];
const NAV_W: f32 = 160.0;

pub struct OptionsDialog {
    s: Settings,
    /// The settings it opened with: Save applies only what changed from them.
    pub from: Settings,
    section: usize,
    /// The download folder, as typed.
    dir: String,
    /// Notifications → How long: the seconds as typed.
    secs: String,
    /// Test browser integration's window, open over Options.
    tester: Option<crate::extension::Tester>,
}

impl OptionsDialog {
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
            tester: None,
        }
    }

    /// `Done(settings)` on Save.
    pub fn show(&mut self, ctx: &egui::Context, downloads: &std::path::Path) -> Outcome<Settings> {
        let title = "Options";
        let modal = self.tester.is_some();
        let outcome = window(ctx, "options", title, SIZE, false, ink::bg(), |ui, o| {
            ink::style(ui);
            let all = Rect::from_min_size(o, SIZE.into());
            let nav = Rect::from_min_size(o, vec2(NAV_W, SIZE[1]));
            ui.painter().rect_filled(nav, 0.0, ink::panel());
            ui.painter().vline(
                nav.right(),
                nav.y_range(),
                egui::Stroke::new(1.0, ink::edge()),
            );
            ui.scope_builder(
                egui::UiBuilder::new().max_rect(nav.shrink2(vec2(8.0, 14.0))),
                |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.horizontal(|ui| {
                        ui.add_space(10.0);
                        ink::caps(ui, "Options");
                    });
                    ui.add_space(4.0);
                    for (i, name) in SECTIONS.iter().enumerate() {
                        if ink::nav(ui, name, None, i == self.section, NAV_W - 16.0).clicked() {
                            self.section = i;
                        }
                    }
                },
            );
            let body = Rect::from_min_max(
                egui::pos2(nav.right() + 20.0, all.top() + 14.0),
                egui::pos2(all.right() - 16.0, all.bottom() - 54.0),
            );
            ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
                ui.label(
                    egui::RichText::new(SECTIONS[self.section])
                        .font(ink::semi(16.0))
                        .color(ink::ink()),
                );
                ui.add_space(2.0);
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| match self.section {
                        0 => self.general(ui, downloads),
                        _ => self.notifications(ui),
                    });
            });
            let foot = Rect::from_min_max(
                egui::pos2(nav.right() + 20.0, all.bottom() - 48.0),
                all.max - vec2(16.0, 0.0),
            );
            let (save, cancel) = ink::footer(ui, foot, |ui| {
                let save = ink::button_sized(ui, "Save", Look::Solid, 80.0, 28.0);
                ui.add_space(4.0);
                let cancel = ink::button_sized(ui, "Cancel", Look::Plain, 80.0, 28.0);
                (save.clicked(), cancel.clicked())
            });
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
        let portable = cdm_ipc::portable_dir().is_some();
        let s = &mut self.s;
        if portable {
            s.launch_on_startup = false;
        }
        ink::setting(
            ui,
            "Launch Custom Download Manager on startup",
            Some("Started with the computer, it waits in the notification area"),
            |ui| {
                ui.add_enabled_ui(!portable, |ui| {
                    ink::toggle(ui, &mut s.launch_on_startup, "startup");
                });
            },
        );
        let toggles: [(&str, &mut bool); 3] = [
            ("Keep running when closing the window", &mut s.close_to_tray),
            ("Minimize to the notification area", &mut s.minimize_to_tray),
            (
                "Show downloads when the notification area icon is clicked",
                &mut s.tray_panel,
            ),
        ];
        for (label, on) in toggles {
            ink::setting(ui, label, None, |ui| {
                ink::toggle(ui, on, label);
            });
        }
        let folder = "Download folder";
        ink::setting(ui, folder, None, |ui| {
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
        let mut test = false;
        ink::setting(
            ui,
            "Take downloads from the browser",
            Some(
                "Every file the browser downloads comes here. Hold Alt while clicking a link to let the browser download it instead.",
            ),
            |ui| {
                ink::toggle(ui, &mut s.advanced_integration, "browser");
                test = ink::button(ui, "Test…", Look::Plain).clicked();
            },
        );
        if test {
            self.tester = Some(crate::extension::Tester::new(self.s.advanced_integration));
        }
        let s = &mut self.s;
        ink::setting(ui, "Ask where to save each browser download", None, |ui| {
            ink::toggle(ui, &mut s.show_start_dialog, "ask");
        });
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
            "Dark".to_owned(),
            "Light".to_owned(),
            "As the system".to_owned(),
        ];
        ink::setting(ui, "Theme", None, |ui| {
            if ink::select(ui, "opt-theme", &mut theme, &themes, 200.0) {
                s.always_dark = theme == 0;
                s.dark_mode_support = theme == 2;
            }
        });
    }

    fn notifications(&mut self, ui: &mut Ui) {
        let s = &mut self.s;
        ui.label(
            egui::RichText::new("A small panel in a corner of the screen, never a window in the middle. Each download has its own card with a close button.")
            .font(ink::sans(13.0))
            .color(ink::mute()),
        );
        ui.add_space(12.0);
        ink::caps(ui, "Show the panel");
        ui.add_space(4.0);
        for (i, (label, hint)) in NOTIFY_MODES.iter().enumerate() {
            if ink::choice(ui, label, hint, usize::from(s.notify_mode) == i).clicked() {
                s.notify_mode = i as u8;
            }
            ui.add_space(2.0);
        }
        ui.add_space(8.0);
        if s.notify_mode != 4 {
            let label = if s.notify_mode == 1 {
                "How long it shows"
            } else {
                "How long it stays after a download finishes"
            };
            let secs = &mut self.secs;
            ink::setting(ui, label, None, |ui| {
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
        ink::setting(ui, "Corner", None, |ui| corner(ui, &mut s.notify_corner));
        ink::setting(
            ui,
            "Don't show it while a full-screen app or presentation is running",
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
                            && ink::button(ui, "Set it up", Look::Accent).clicked()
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

/// Notifications → Corner: a 2 × 2 picker drawn as a little screen, the chosen corner amber.
fn corner(ui: &mut Ui, at: &mut u8) {
    let (rect, _) = ui.allocate_exact_size(vec2(96.0, 60.0), egui::Sense::hover());
    let p = ui.painter().clone();
    p.rect(
        rect,
        egui::CornerRadius::same(6),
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
        p.rect_filled(cell.shrink(2.0), egui::CornerRadius::same(3), fill);
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, name));
        if r.clicked() {
            *at = i as u8;
        }
    }
}

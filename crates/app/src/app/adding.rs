//! The Add download window: an address, a folder and a file name; the download starts at once
//! or waits in the queue.

use egui::{Align2, vec2};

use super::*;
use crate::dialogs::{self, DIALOG_PAD, Outcome, foot_of};
use crate::ink::{self, Look};

const W: f32 = 440.0;
const H: f32 = 252.0;

/// What is typed in the window so far.
pub(super) struct AddDownload {
    url: String,
    dir: String,
    name: String,
    /// The clipboard's answer, taken into the address once when it holds a link.
    clip: crate::clipboard::Prefill,
}

impl AddDownload {
    pub(super) fn new(dir: &std::path::Path) -> Self {
        Self {
            url: String::new(),
            dir: dir.display().to_string(),
            name: String::new(),
            clip: crate::clipboard::Prefill::ask(),
        }
    }

    fn valid(&self) -> bool {
        url::Url::parse(self.url.trim()).is_ok_and(|u| cdm_engine::supported(&u))
    }
}

impl App {
    pub(super) fn add_window(&mut self, ctx: &egui::Context) {
        let Some(mut add) = self.add.take() else {
            return;
        };
        if let Some(text) = add.clip.take()
            && add.url.is_empty()
            && let Some(link) = super::links_in(&text).into_iter().next()
        {
            add.url = link;
        }
        if let Some(dir) = crate::winui::picked(ctx, "add-dir") {
            add.dir = dir.display().to_string();
        }
        let out = dialogs::window(
            ctx,
            "add-download",
            "Add download",
            [W, H],
            false,
            ink::bg(),
            |ui, o| {
                ink::style(ui);
                let inner = W - 2.0 * DIALOG_PAD;
                let rows = [
                    ("Address", 0, "add-url"),
                    ("Save in", 1, "add-dir"),
                    ("File name (optional)", 2, "add-name"),
                ];
                for (label, n, name) in rows {
                    let y = 14.0 + n as f32 * 62.0;
                    ui.painter().text(
                        o + vec2(DIALOG_PAD, y),
                        Align2::LEFT_TOP,
                        label,
                        ink::sans(11.5),
                        ink::mute(),
                    );
                    let at = egui::Rect::from_min_size(
                        o + vec2(DIALOG_PAD, y + 18.0),
                        vec2(inner, 28.0),
                    );
                    ui.scope_builder(egui::UiBuilder::new().max_rect(at), |ui| {
                        let bad = n == 0 && !add.url.trim().is_empty() && !add.valid();
                        let text = match n {
                            0 => &mut add.url,
                            1 => &mut add.dir,
                            _ => &mut add.name,
                        };
                        let w = if n == 1 { inner - 84.0 } else { inner };
                        let r = ink::field_marked(ui, text, w, false, name, bad);
                        if n == 0 && dialogs::focus_when_shown(ui.ctx(), "add-download") {
                            r.request_focus();
                        }
                        if n == 1 {
                            let from = std::path::PathBuf::from(add.dir.trim());
                            let b = egui::Rect::from_min_size(
                                at.right_top() - vec2(76.0, 0.0),
                                vec2(76.0, 28.0),
                            );
                            let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(b));
                            if ink::button_sized(&mut ui, "Browse...", Look::Plain, 76.0, 28.0)
                                .clicked()
                            {
                                crate::winui::start_pick(ui.ctx(), "add-dir", move || {
                                    crate::winui::file_dialog("Save in")
                                        .set_directory(from)
                                        .pick_folder()
                                });
                            }
                        }
                    });
                }
                let ready = add.valid() && !add.dir.trim().is_empty();
                let pick = ink::footer(ui, foot_of(o, W, H), |ui| {
                    let mut pick = Pick::Open;
                    ui.add_enabled_ui(ready, |ui| {
                        if ink::button_sized(ui, "Download", Look::Solid, 88.0, 28.0).clicked() {
                            pick = Pick::Now;
                        }
                        if ink::button_sized(ui, "Add to queue", Look::Plain, 104.0, 28.0).clicked()
                        {
                            pick = Pick::Later;
                        }
                    });
                    if ink::button_sized(ui, "Cancel", Look::Plain, 72.0, 28.0).clicked() {
                        pick = Pick::Cancel;
                    }
                    pick
                });
                let enter = ready && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let esc = ui.input(|i| i.key_pressed(egui::Key::Escape));
                match pick {
                    Pick::Now => Outcome::Done(true),
                    Pick::Later => Outcome::Done(false),
                    Pick::Cancel => Outcome::Closed,
                    Pick::Open if enter => Outcome::Done(true),
                    Pick::Open if esc => Outcome::Closed,
                    Pick::Open => Outcome::Open,
                }
            },
        );
        match out {
            Outcome::Open => self.add = Some(add),
            Outcome::Closed => {}
            Outcome::Done(now) => {
                let name = add.name.trim();
                self.handle_command(
                    ipc::Command {
                        url: Some(add.url.trim().to_owned()),
                        dir: Some(add.dir.trim().to_owned()),
                        name: (!name.is_empty()).then(|| name.to_owned()),
                        later: !now,
                        silent: true,
                        ..Default::default()
                    },
                    ctx,
                );
            }
        }
    }
}

enum Pick {
    Open,
    Now,
    Later,
    Cancel,
}

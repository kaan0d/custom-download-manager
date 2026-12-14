//! The Add download window, the one place to add anything: an address, a folder and a file name;
//! the download starts at once or waits in the queue. A magnet link, a .torrent or a video's
//! page is known from the address: the window says so, and Next goes on to the window that
//! picks the files or the quality (Add torrent, Download video), which has its own folder.

use egui::{Align2, vec2};

use super::*;
use crate::dialogs::{self, DIALOG_PAD, Outcome, foot_of};
use crate::ink::{self, Look};

const W: f32 = 500.0;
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

    /// The address typed, as a test copy's `/show add-link:<kind>` does.
    pub(super) fn type_url(&mut self, url: &str) {
        self.url = url.to_owned();
    }

    /// What the address is, None while it is not one CDM can download.
    fn kind(&self) -> Option<Kind> {
        kind_of(&self.url)
    }

    fn valid(&self) -> bool {
        self.kind().is_some()
    }
}

/// What an address is, None while it is not one CDM can download.
fn kind_of(address: &str) -> Option<Kind> {
    {
        let s = address.trim();
        if cdm_torrent::Source::magnet(s).is_some() || super::torrent_file_path(s) {
            return Some(Kind::Torrent);
        }
        let u = url::Url::parse(s).ok().filter(cdm_engine::supported)?;
        Some(if u.path().to_ascii_lowercase().ends_with(".torrent") {
            Kind::Torrent
        } else if cdm_tools::pages::is_video_page(&u) {
            Kind::Video
        } else {
            Kind::File
        })
    }
}

/// What an address in the window is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    /// A file: downloaded here.
    File,
    /// A torrent (magnet link or .torrent): its own window picks the files.
    Torrent,
    /// A video's page: its own window picks the quality.
    Video,
}

impl App {
    pub(super) fn open_bulk(&mut self, text: String) {
        let dir = self.settings.save_dir(&self.downloads);
        self.bulk.get_or_insert_with(|| BulkAdd {
            text,
            dir: dir.display().to_string(),
        });
    }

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
        let mut to_bulk = false;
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
                let kind = add.kind();
                let rows = [
                    ("Link", 0, "add-url"),
                    ("Save to", 1, "add-dir"),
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
                    // The folder and the name are for a file; a torrent or a video asks its own.
                    let here = n == 0 || matches!(kind, None | Some(Kind::File));
                    if n == 0
                        && let Some(k) = kind.filter(|k| *k != Kind::File)
                    {
                        let hint = match k {
                            Kind::Torrent => "Torrent: you'll choose the files next.",
                            _ => "Video page: you'll choose the quality next.",
                        };
                        ui.painter().text(
                            o + vec2(W - DIALOG_PAD, y),
                            Align2::RIGHT_TOP,
                            hint,
                            ink::sans(11.5),
                            ink::mute(),
                        );
                    }
                    ui.scope_builder(egui::UiBuilder::new().max_rect(at), |ui| {
                        ui.add_enabled_ui(here, |ui| {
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
                                        crate::winui::file_dialog("Save to")
                                            .set_directory(from)
                                            .pick_folder()
                                    });
                                }
                            }
                        });
                    });
                }
                let goes_on = matches!(kind, Some(Kind::Torrent | Kind::Video));
                let ready = add.valid() && (goes_on || !add.dir.trim().is_empty());
                let foot = foot_of(o, W, H);
                let pick = ink::footer(ui, foot, |ui| {
                    let mut pick = Pick::Open;
                    let mut left = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(foot)
                            .layout(egui::Layout::left_to_right(egui::Align::Center)),
                    );
                    if ink::button_sized(&mut left, "Add many", Look::Plain, 84.0, 28.0).clicked() {
                        to_bulk = true;
                    }
                    if ink::button_sized(&mut left, "Clear", Look::Plain, 60.0, 28.0).clicked() {
                        add.url.clear();
                        add.name.clear();
                    }
                    ui.add_enabled_ui(ready, |ui| {
                        if goes_on {
                            if ink::button_sized(ui, "Next", Look::Solid, 112.0, 28.0).clicked() {
                                pick = Pick::Now;
                            }
                        } else {
                            if ink::button_sized(ui, "Download now", Look::Solid, 112.0, 28.0)
                                .clicked()
                            {
                                pick = Pick::Now;
                            }
                            if ink::button_sized(ui, "Download later", Look::Plain, 72.0, 28.0)
                                .clicked()
                            {
                                pick = Pick::Later;
                            }
                        }
                    });
                    if ink::button_sized(ui, "Cancel", Look::Plain, 72.0, 28.0).clicked() {
                        pick = Pick::Cancel;
                    }
                    pick
                });
                let enter = ready && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let esc = ui.input(|i| i.key_pressed(egui::Key::Escape));
                if to_bulk {
                    return Outcome::Closed;
                }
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
            Outcome::Closed if to_bulk => self.open_bulk(add.url),
            Outcome::Closed => {}
            Outcome::Done(_) if matches!(add.kind(), Some(Kind::Torrent | Kind::Video)) => {
                // Their own window goes on from the address (the window that picks files or quality).
                self.dropped(vec![add.url.trim().to_owned()], ctx);
            }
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

/// What is typed in the Bulk add window: the links, one on each line, and the folder.
pub(super) struct BulkAdd {
    text: String,
    dir: String,
}

const BULK_H: f32 = 400.0;

impl App {
    pub(super) fn bulk_window(&mut self, ctx: &egui::Context) {
        let Some(mut bulk) = self.bulk.take() else {
            return;
        };
        if let Some(dir) = crate::winui::picked(ctx, "bulk-dir") {
            bulk.dir = dir.display().to_string();
        }
        let mut back = false;
        let out = dialogs::window(
            ctx,
            "bulk-add",
            "Add many links",
            [W, BULK_H],
            false,
            ink::bg(),
            |ui, o| {
                ink::style(ui);
                let inner = W - 2.0 * DIALOG_PAD;
                let links = super::links_in(&bulk.text);
                let label = |ui: &mut Ui, y: f32, text: &str, side: Align2, x: f32| {
                    ui.painter()
                        .text(o + vec2(x, y), side, text, ink::sans(11.5), ink::mute());
                };
                label(ui, 14.0, "One link per line", Align2::LEFT_TOP, DIALOG_PAD);
                let n = links.len();
                let count = format!("{n} {}", if n == 1 { "link" } else { "links" });
                label(ui, 14.0, &count, Align2::RIGHT_TOP, W - DIALOG_PAD);
                let list =
                    egui::Rect::from_min_size(o + vec2(DIALOG_PAD, 32.0), vec2(inner, 236.0));
                ui.scope_builder(egui::UiBuilder::new().max_rect(list), |ui| {
                    let r = ink::multiline(ui, &mut bulk.text, list.size(), "bulk-links", "Links");
                    if dialogs::focus_when_shown(ui.ctx(), "bulk-add") {
                        r.request_focus();
                    }
                });
                label(ui, 284.0, "Save to", Align2::LEFT_TOP, DIALOG_PAD);
                let at = egui::Rect::from_min_size(o + vec2(DIALOG_PAD, 302.0), vec2(inner, 28.0));
                ui.scope_builder(egui::UiBuilder::new().max_rect(at), |ui| {
                    ink::field_marked(ui, &mut bulk.dir, inner - 84.0, false, "bulk-dir", false);
                    let from = std::path::PathBuf::from(bulk.dir.trim());
                    let b = egui::Rect::from_min_size(
                        at.right_top() - vec2(76.0, 0.0),
                        vec2(76.0, 28.0),
                    );
                    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(b));
                    if ink::button_sized(&mut ui, "Browse...", Look::Plain, 76.0, 28.0).clicked() {
                        crate::winui::start_pick(ui.ctx(), "bulk-dir", move || {
                            crate::winui::file_dialog("Save to")
                                .set_directory(from)
                                .pick_folder()
                        });
                    }
                });
                let ready = n > 0 && !bulk.dir.trim().is_empty();
                let foot = foot_of(o, W, BULK_H);
                let pick = ink::footer(ui, foot, |ui| {
                    let mut pick = Pick::Open;
                    let mut left = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(foot)
                            .layout(egui::Layout::left_to_right(egui::Align::Center)),
                    );
                    if ink::button_sized(&mut left, "Add one link", Look::Plain, 96.0, 28.0)
                        .clicked()
                    {
                        back = true;
                    }
                    if ink::button_sized(&mut left, "Clear", Look::Plain, 60.0, 28.0).clicked() {
                        bulk.text.clear();
                    }
                    ui.add_enabled_ui(ready, |ui| {
                        if ink::button_sized(ui, "Download now", Look::Solid, 112.0, 28.0).clicked()
                        {
                            pick = Pick::Now;
                        }
                        if ink::button_sized(ui, "Download later", Look::Plain, 72.0, 28.0)
                            .clicked()
                        {
                            pick = Pick::Later;
                        }
                    });
                    if ink::button_sized(ui, "Cancel", Look::Plain, 72.0, 28.0).clicked() {
                        pick = Pick::Cancel;
                    }
                    pick
                });
                if back {
                    return Outcome::Closed;
                }
                let esc = ui.input(|i| i.key_pressed(egui::Key::Escape));
                match pick {
                    Pick::Now => Outcome::Done(true),
                    Pick::Later => Outcome::Done(false),
                    Pick::Cancel => Outcome::Closed,
                    Pick::Open if esc => Outcome::Closed,
                    Pick::Open => Outcome::Open,
                }
            },
        );
        match out {
            Outcome::Open => self.bulk = Some(bulk),
            Outcome::Closed if back => {
                let first = super::links_in(&bulk.text).into_iter().next();
                self.add.get_or_insert_with(|| {
                    adding::AddDownload::new(std::path::Path::new(bulk.dir.trim()))
                });
                if let (Some(add), Some(link)) = (&mut self.add, first) {
                    add.type_url(&link);
                }
            }
            Outcome::Closed => {}
            Outcome::Done(now) => self.add_all(super::links_in(&bulk.text), &bulk.dir, now, ctx),
        }
    }

    /// Every link is added: files into `dir`, queued when not `now`; a torrent or a video's page
    /// goes on to its own window, which picks the files or the quality.
    fn add_all(&mut self, links: Vec<String>, dir: &str, now: bool, ctx: &egui::Context) {
        let (files, own): (Vec<String>, Vec<String>) = links
            .into_iter()
            .partition(|l| kind_of(l) == Some(Kind::File));
        for url in files {
            self.handle_command(
                ipc::Command {
                    url: Some(url),
                    dir: Some(dir.trim().to_owned()),
                    later: !now,
                    silent: true,
                    ..Default::default()
                },
                ctx,
            );
        }
        if !own.is_empty() {
            self.dropped(own, ctx);
        }
    }
}

enum Pick {
    Open,
    Now,
    Later,
    Cancel,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(address: &str) -> Option<Kind> {
        let mut add = AddDownload::new(std::path::Path::new("C:/Test"));
        add.type_url(address);
        add.kind()
    }

    /// Bulk add: each file's link is added once, a blank or repeated line is not another.
    #[test]
    fn bulk_add_takes_a_link_a_line() {
        let text = "https://a.test/a.zip

  https://a.test/b.zip  
https://a.test/a.zip
not a link";
        let links = crate::app::links_in(text);
        assert_eq!(links, ["https://a.test/a.zip", "https://a.test/b.zip"]);
    }

    /// The address tells which window goes on from it: a torrent, a video's page, or a file here.
    #[test]
    fn the_address_says_what_it_is() {
        assert_eq!(kind("https://a.test/x.zip"), Some(Kind::File));
        assert_eq!(
            kind("magnet:?xt=urn:btih:c12fe1c06bba254a9dc9f519b335aa7c1367a88a"),
            Some(Kind::Torrent)
        );
        assert_eq!(kind(r"C:\Test\a.torrent"), Some(Kind::Torrent));
        assert_eq!(kind("https://a.test/b.torrent"), Some(Kind::Torrent));
        assert_eq!(
            kind("https://www.youtube.com/watch?v=aqz-KE-bpKQ"),
            Some(Kind::Video)
        );
        assert_eq!(kind("not an address"), None);
        assert_eq!(kind(""), None);
    }
}

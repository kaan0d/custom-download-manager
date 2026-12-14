//! A download's own window (a double-click on its row): what it is doing, its facts, its
//! connections and its own settings, with the buttons that act on it.

use egui::{Align2, CornerRadius, Rect, Sense, Stroke, Ui, pos2, vec2};

use super::main_window::{self, Shown};
use super::*;
use crate::dialogs::{self, Outcome};
use crate::ink::{self, Look};

/// A command chosen in the window, and the files ticked in it.
type Chosen = Option<(Cmd, Option<u64>)>;
type Picked = Option<(Vec<usize>, bool, u64)>;
/// The Settings tab's trackers: the box while it asks, what it gave, and a wish to open it.
type TrackersAsk<'a> = (
    &'a mut Option<crate::torrentdlg::AddTrackers>,
    &'a mut Outcome<Vec<String>>,
    &'a mut bool,
);

const W: f32 = 480.0;
const H: f32 = 480.0;
/// A download's own speed limits in the settings tab: `model::OWN_LIMITS`, then Custom.
const LIMITS: [&str; 6] = [
    "No limit",
    "100 KB/s",
    "500 KB/s",
    "1 MB/s",
    "5 MB/s",
    "Custom…",
];
/// A download's own number of connections: the Options' one, then these.
const CONNECTIONS: [u32; 9] = [1, 2, 4, 6, 8, 12, 16, 24, 32];

fn key(id: u64) -> String {
    format!("details-{id}")
}

/// The tab download `id`'s window shows: 0 Info, 1 Settings.
pub(super) fn details_tab(ctx: &egui::Context, id: u64, tab: usize) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique(("details-tab", id)), tab));
}

impl App {
    /// Opens the window of download `id`, or brings it to the front when it is open.
    pub(super) fn show_details(&mut self, id: u64) {
        if self.details.contains(&id) {
            self.details_raise = Some(id);
        } else {
            self.details.push(id);
        }
    }

    pub(super) fn details_windows(&mut self, ctx: &egui::Context) {
        if let Some(id) = self.details_raise.take() {
            dialogs::raise(ctx, dialogs::dialog_viewport(&key(id)));
        }
        for id in self.details.clone() {
            let out = if self.items.iter().any(|i| i.id == id) {
                self.details_window(ctx, id)
            } else {
                Outcome::Closed
            };
            if matches!(out, Outcome::Closed) {
                self.details.retain(|d| *d != id);
            }
        }
    }

    fn details_window(&mut self, ctx: &egui::Context, id: u64) -> Outcome<()> {
        let Some(it) = self.items.iter().find(|i| i.id == id) else {
            return Outcome::Closed;
        };
        let s = main_window::shown(it);
        let title = it.file_name.clone();
        let (url, page, folder) = (
            it.url.to_string(),
            it.web_page().map(str::to_owned),
            it.save_folder().display().to_string(),
        );
        let facts = self.facts(it, &s);
        let error = s.failed.then(|| {
            main_window::sentence_start(&it.error.clone().unwrap_or_else(|| it.status_text()))
        });
        let (web_page, refresh) = (it.got_web_page(), it.torrent.is_none());
        let (recording, endless) = (it.live_state(), it.endless());
        let of = it.size.map(|z| format!("of {}", model::size(z)));
        let own_limit = model::OWN_LIMITS
            .iter()
            .position(|l| *l == it.speed_limit)
            .unwrap_or(LIMITS.len() - 1);
        let own_connections = it.own.connections;
        let torrent = it.torrent.is_some();
        let big = match it.size {
            Some(z) if s.status == Status::Complete => model::size(z),
            _ => s.pct.clone(),
        };
        let delayed = self.delays.contains_key(&id);
        let files = self.torrent_rows(id, ctx);

        let mut chosen: Option<(Cmd, Option<u64>)> = None;
        let mut set_limit: Option<usize> = None;
        let mut set_connections: Option<Option<u32>> = None;
        // A custom limit asked for in this window's own Settings tab, not under the toolbar.
        let mut own = self.own_limit.take_if(|o| o.ids == [id]);
        let took_own = own.is_some();
        let mut own_out = Outcome::Open;
        // The trackers to add, asked for in the same tab.
        let mut trackers = self.add_trackers.take_if(|a| a.id == id);
        let took_trackers = trackers.is_some();
        let mut trackers_out = Outcome::Open;
        let mut want_trackers = false;
        let mut choose: Option<(Vec<usize>, bool, u64)> = None;
        let tab_key = egui::Id::unique(("details-tab", id));
        let open_key = egui::Id::unique(("details-connections", id));
        let out = dialogs::window(ctx, &key(id), &title, [W, H], false, ink::bg(), |ui, o| {
            ink::style(ui);
            let all = Rect::from_min_size(o, vec2(W, H));
            let body = Rect::from_min_max(
                all.min + vec2(16.0, 12.0),
                pos2(all.right() - 16.0, all.bottom() - 52.0),
            );
            let mut tab = ui.ctx().data(|d| d.get_temp::<usize>(tab_key)).unwrap_or(0);
            ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
                ui.horizontal(|ui| {
                    for (n, label) in ["Info", "Settings"].into_iter().enumerate() {
                        if ink::chip(ui, label, "", tab == n).clicked() {
                            tab = n;
                        }
                    }
                });
                ui.add_space(8.0);
                egui::ScrollArea::vertical()
                    .id_salt(("details-body", id, tab))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        if tab == 0 {
                            info_tab(
                                ui,
                                &s,
                                &big,
                                of.as_deref(),
                                &facts,
                                (&folder, &url, page.as_deref()),
                                error.as_deref(),
                                (web_page, refresh),
                                open_key,
                                &files,
                                (&mut chosen, &mut choose),
                            );
                        } else {
                            settings_tab(
                                ui,
                                if own.is_some() {
                                    LIMITS.len() - 1
                                } else {
                                    own_limit
                                },
                                own_connections,
                                (&mut set_limit, &mut set_connections),
                                (&mut own, &mut own_out),
                                torrent.then_some((
                                    &mut trackers,
                                    &mut trackers_out,
                                    &mut want_trackers,
                                )),
                            );
                        }
                    });
            });
            ui.ctx().data_mut(|d| d.insert_temp(tab_key, tab));
            let foot = Rect::from_min_max(
                pos2(all.left() + 16.0, all.bottom() - 48.0),
                all.max - vec2(16.0, 0.0),
            );
            ui.painter()
                .hline(foot.x_range(), foot.top(), Stroke::new(1.0, ink::edge()));
            let mut close = false;
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(foot)
                    .layout(egui::Layout::right_to_left(egui::Align::Center)),
                |ui| {
                    close = ink::button_sized(ui, "Close", Look::Plain, 76.0, 28.0).clicked();
                    if ink::button_sized(ui, "Delete", Look::Plain, 76.0, 28.0).clicked() {
                        chosen = Some((Cmd::Remove, Some(id)));
                    }
                },
            );
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(foot)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
                |ui| {
                    use cdm_tools::video::LiveState;
                    let (label, cmd) = match s.status {
                        _ if s.live && recording.is_some() => ("Stop and save file", Cmd::Stop),
                        _ if s.live && endless => ("Stop and keep", Cmd::Keep),
                        _ if s.live => ("Stop", Cmd::Stop),
                        Status::Complete => ("Open", Cmd::Open),
                        Status::Error => ("Retry", Cmd::Resume),
                        _ if delayed => ("Start now", Cmd::Resume),
                        _ if s.pct.is_empty() => ("Start", Cmd::Resume),
                        _ => ("Resume", Cmd::Resume),
                    };
                    let saving = s.live && recording == Some(LiveState::Saving);
                    ui.add_enabled_ui(!saving && !s.gone, |ui| {
                        if ink::button_sized(ui, label, Look::Plain, 0.0, 28.0).clicked() {
                            chosen = Some((cmd, Some(id)));
                        }
                    });
                    if ink::button_sized(ui, "Open folder", Look::Plain, 0.0, 28.0).clicked() {
                        chosen = Some((Cmd::OpenFolder, Some(id)));
                    }
                    if ink::button_sized(ui, "Copy link", Look::Plain, 0.0, 28.0).clicked() {
                        chosen = Some((Cmd::CopyAddress, Some(id)));
                    }
                },
            );
            if close || crate::winui::escape_pressed(ui) {
                Outcome::Closed
            } else {
                Outcome::Open
            }
        });
        // Set, Cancel, or another choice in the list ends the boxes; else they stay.
        if took_own {
            let chosen_other = set_limit.is_some_and(|n| n < model::OWN_LIMITS.len());
            match own_out {
                Outcome::Done(rate) => self.set_own_limit(&[id], Some(rate)),
                Outcome::Open if !chosen_other => self.own_limit = own,
                _ => {}
            }
        }
        if took_trackers {
            match trackers_out {
                Outcome::Done(list) => {
                    self.torrent_act(id, crate::torrents::Act::AddTrackers(list))
                }
                Outcome::Open => self.add_trackers = trackers,
                Outcome::Closed => {}
            }
        }
        if want_trackers {
            self.add_trackers = Some(crate::torrentdlg::AddTrackers::new(id));
        }
        if let Some(n) = set_limit {
            if n < model::OWN_LIMITS.len() {
                self.set_own_limit(&[id], model::OWN_LIMITS[n]);
            } else {
                self.run(Cmd::OwnLimitCustom, Some(id), ctx);
            }
        }
        if let Some(n) = set_connections
            && let Some(it) = self.items.iter_mut().find(|i| i.id == id)
        {
            it.own.connections = n;
            // A running file takes it at once.
            if let Some(crate::model::Job::File(dl)) = it.live.as_ref().map(|l| l.dl.as_ref()) {
                dl.set_connections(n.unwrap_or(self.settings.connections));
            }
            self.dirty = true;
        }
        if let Some((files, all, size)) = choose {
            self.choose_files(id, files, all, size);
        }
        if let Some((cmd, target)) = chosen {
            self.run(cmd, target, ctx);
        }
        out
    }

    /// The rows of the window's Info tab beyond the name and the bar: how it runs, its sizes,
    /// where it is saved and from.
    fn facts(&self, it: &Item, s: &Shown) -> Vec<(&'static str, String)> {
        let mut facts = main_window::facts_of(it, self.limit_of(it));
        if !facts.iter().any(|f| f.0 == "Status") {
            let word = match it.status {
                Status::Complete if s.gone => "Deleted",
                Status::Complete => "Finished",
                Status::Error => "Failed",
                Status::Queued => "Waiting",
                _ => "Paused",
            };
            facts.insert(0, ("Status", word.to_owned()));
        }
        let mut sizes = vec![("Size", it.size.map_or("Unknown".to_owned(), model::size))];
        if it.downloaded > 0 && it.status != Status::Complete {
            sizes.push(("Downloaded", model::size(it.downloaded)));
        }
        facts.splice(1..1, sizes);
        if !s.added.is_empty() {
            facts.push(("Added", s.added.clone()));
        }
        if !s.finished.is_empty() {
            facts.push(("Finished", s.finished.clone()));
        }
        facts
    }
}

#[allow(clippy::too_many_arguments)]
fn info_tab(
    ui: &mut Ui,
    s: &Shown,
    big: &str,
    of: Option<&str>,
    facts: &[(&'static str, String)],
    (folder, url, page): (&str, &str, Option<&str>),
    error: Option<&str>,
    (web_page, refresh): (bool, bool),
    open_key: egui::Id,
    files: &Option<Option<Vec<crate::torrents::FileRow>>>,
    (chosen, choose): (&mut Chosen, &mut Picked),
) {
    let done = s.status == Status::Complete;
    if !done && !big.is_empty() {
        ui.horizontal(|ui| {
            let color = if s.live { ink::amber() } else { ink::ink() };
            ui.label(
                egui::RichText::new(big)
                    .font(ink::display(24.0))
                    .color(color),
            );
            if let Some(of) = of {
                ui.label(
                    egui::RichText::new(of)
                        .font(ink::num(11.5))
                        .color(ink::mute()),
                );
            }
        });
    }
    if !done && let Some(f) = s.frac {
        let (bar, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
        crate::winui::expose_progress(ui, bar, resp.id, f64::from(f));
        let p = ui.painter();
        p.rect_filled(bar, CornerRadius::ZERO, ink::raise());
        let fill = if s.live {
            ink::amber()
        } else if s.failed {
            ink::err()
        } else {
            ink::mute()
        };
        p.rect_filled(
            Rect::from_min_size(bar.min, vec2(bar.width() * f, bar.height())),
            CornerRadius::ZERO,
            fill,
        );
    }
    ui.add_space(6.0);
    let fact = |ui: &mut Ui, label: &str, value: &str, mono: bool| {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(92.0, 16.0), Sense::hover());
            ui.painter().text(
                rect.left_center(),
                Align2::LEFT_CENTER,
                label,
                ink::sans(12.0),
                ink::mute(),
            );
            let text = egui::RichText::new(value)
                .font(if mono {
                    ink::mono(11.0)
                } else {
                    ink::sans(12.0)
                })
                .color(ink::ink());
            ui.add(egui::Label::new(text).truncate())
                .on_hover_text(value);
        });
    };
    for (label, value) in facts {
        fact(ui, label, value, false);
    }
    fact(ui, "Saved to", folder, false);
    fact(ui, "Link", url, true);
    if let Some(page) = page {
        fact(ui, "Found on", page, true);
    }
    if let Some(why) = error {
        ui.add_space(6.0);
        ui.add(
            egui::Label::new(
                egui::RichText::new(why)
                    .font(ink::sans(12.0))
                    .color(ink::err()),
            )
            .wrap()
            .selectable(true),
        );
        let w = ui.available_width();
        if web_page && ink::button_sized(ui, "Open in browser", Look::Plain, w, 26.0).clicked() {
            crate::launch::open_page(url);
        }
        if refresh && ink::button_sized(ui, "Get new link", Look::Plain, w, 26.0).clicked() {
            *chosen = Some((Cmd::RefreshAddress, Some(s.id)));
        }
    }
    if !s.lanes.is_empty() {
        ui.add_space(6.0);
        let mut open = ui
            .ctx()
            .data(|d| d.get_temp::<bool>(open_key))
            .unwrap_or(false);
        let label = if open {
            "Hide connections"
        } else {
            "Show connections"
        };
        if ink::button_sized(ui, label, Look::Plain, 0.0, 24.0).clicked() {
            open = !open;
        }
        ui.ctx().data_mut(|d| d.insert_temp(open_key, open));
        if open {
            for (k, part) in s.parts.iter().enumerate() {
                let (rect, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 14.0), Sense::hover());
                let p = ui.painter();
                p.text(
                    pos2(rect.left(), rect.center().y),
                    Align2::LEFT_CENTER,
                    (k + 1).to_string(),
                    ink::num(11.0),
                    ink::dim(),
                );
                let bar = Rect::from_min_max(
                    pos2(rect.left() + 20.0, rect.center().y - 2.0),
                    pos2(rect.right() - 76.0, rect.center().y + 2.0),
                );
                p.rect_filled(bar, CornerRadius::ZERO, ink::raise());
                p.rect_filled(
                    Rect::from_min_size(bar.min, vec2(bar.width() * part, bar.height())),
                    CornerRadius::ZERO,
                    ink::amber(),
                );
                let rate = s
                    .lanes
                    .get(k)
                    .map_or("—".into(), |b| model::rate(*b as f64));
                p.text(
                    pos2(rect.right(), rect.center().y),
                    Align2::RIGHT_CENTER,
                    rate,
                    ink::num(11.0),
                    ink::mute(),
                );
            }
        }
    }
    match files {
        Some(Some(files)) => *choose = main_window::files_list(ui, files),
        Some(None) => {
            ui.add_space(6.0);
            ui.add(
                egui::Label::new(
                    egui::RichText::new(
                        "Files appear here once CDM reads the torrent's file list.",
                    )
                    .font(ink::sans(11.5))
                    .color(ink::mute()),
                )
                .wrap(),
            );
        }
        None => {}
    }
}

fn settings_tab(
    ui: &mut Ui,
    own_limit: usize,
    own_connections: Option<u32>,
    (set_limit, set_connections): (&mut Option<usize>, &mut Option<Option<u32>>),
    (own, own_out): (&mut Option<crate::dialogs::OwnLimit>, &mut Outcome<u64>),
    trackers: Option<TrackersAsk>,
) {
    let row = |ui: &mut Ui, label: &str, hint: &str, add: &mut dyn FnMut(&mut Ui)| {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(120.0, 28.0), Sense::hover());
            ui.painter().text(
                rect.left_center(),
                Align2::LEFT_CENTER,
                label,
                ink::sans(12.5),
                ink::ink(),
            );
            add(ui);
        });
        ui.label(
            egui::RichText::new(hint)
                .font(ink::sans(11.5))
                .color(ink::mute()),
        );
        ui.add_space(8.0);
    };
    let mut at = own_limit;
    let limits = LIMITS.map(str::to_owned);
    row(
        ui,
        "Speed limit",
        "Applies to this download only, within the overall limit.",
        &mut |ui| {
            if ink::select(ui, "details-limit", &mut at, &limits, 120.0) {
                *set_limit = Some(at);
            }
        },
    );
    // Custom: its number, in place of a window.
    if let Some(d) = own {
        ui.horizontal(|ui| {
            *own_out = d.bar(ui);
        });
        ui.add_space(8.0);
    }
    let mut n = own_connections
        .and_then(|c| CONNECTIONS.iter().position(|x| *x >= c))
        .map_or(0, |p| p + 1);
    let counts: Vec<String> = std::iter::once("Default".to_owned())
        .chain(CONNECTIONS.iter().map(|c| c.to_string()))
        .collect();
    row(
        ui,
        "Connections",
        "Connections used by this download. Changes apply right away.",
        &mut |ui| {
            if ink::select(ui, "details-connections-count", &mut n, &counts, 120.0) {
                *set_connections = Some(n.checked_sub(1).map(|p| CONNECTIONS[p]));
            }
        },
    );
    // A torrent's own trackers: a box in place of a window.
    if let Some((asking, out, want)) = trackers {
        row(
            ui,
            "Trackers",
            "Added after the torrent's own trackers.",
            &mut |ui| {
                if asking.is_none()
                    && ink::button_sized(ui, "Add trackers…", Look::Plain, 0.0, 28.0).clicked()
                {
                    *want = true;
                }
            },
        );
        if let Some(d) = asking {
            *out = d.bar(ui);
        }
    }
}

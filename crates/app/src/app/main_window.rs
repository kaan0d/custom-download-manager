//! The main window in the instrument panel look (ink.rs): a command bar with the search box
//! (it also runs commands), the total speed's trace over the last minute, the views and the
//! queue's card on the left, the downloads with a strip per connection, the selected one in the
//! inspector on the right, and a footer.

use egui::{Align2, Color32, CornerRadius, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use super::{App, Cmd, Popup, View};
use crate::chrome::MenuEntry;
use crate::i18n::{mark, t};
use crate::ink::{self, Look};
use crate::model::{self, Item, Status};

const HEADER_H: f32 = 56.0;
const SCOPE_H: f32 = 92.0;
const FOOTER_H: f32 = 30.0;
const NAV_W: f32 = 232.0;
const INSPECTOR_W: f32 = 320.0;
const ROW_H: f32 = 60.0;
/// The seconds of total speed the trace shows.
pub(super) const TRACE_LEN: usize = 60;

/// What the search box runs when its words match: the commands the old menus had.
const COMMANDS: [(&str, Cmd); 10] = [
    (mark("Open torrent file..."), Cmd::OpenTorrentFile),
    (mark("Add magnet link..."), Cmd::AddMagnet),
    (mark("Download video from a page..."), Cmd::VideoPage),
    (mark("Torrent settings..."), Cmd::TorrentSettings),
    (mark("Speed limiter settings..."), Cmd::LimiterSettings),
    (mark("Options"), Cmd::Options),
    (mark("Stop all"), Cmd::StopAll),
    (mark("Delete completed"), Cmd::DeleteCompleted),
    (mark("Select all"), Cmd::SelectAll),
    (mark("Exit"), Cmd::Exit),
];

/// A download as a row and the inspector show it, read once a frame.
struct Shown {
    id: u64,
    ext: String,
    name: String,
    sub: String,
    failed: bool,
    status: Status,
    live: bool,
    pct: String,
    speed: String,
    left: String,
    /// Each connection's part of the file: how much of it is in, 0..=1.
    parts: Vec<f32>,
    /// Each connection's speed, bytes a second.
    lanes: Vec<u64>,
}

fn ext_of(name: &str) -> String {
    std::path::Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.chars().take(4).collect::<String>().to_uppercase())
        .unwrap_or_else(|| "·".into())
}

fn host_of(it: &Item) -> String {
    if it.torrent.is_some() {
        return t("Torrent").to_owned();
    }
    it.url.host_str().unwrap_or_default().to_owned()
}

fn shown(it: &Item) -> Shown {
    let live = it.live.is_some() && it.status == Status::Downloading;
    let (parts, lanes) = match &it.live {
        Some(l) if live => {
            let s = l.dl.snapshot();
            let parts = s
                .segments
                .iter()
                .map(|g| {
                    let len = g.end.saturating_sub(g.start).max(1) as f32;
                    (g.cursor.saturating_sub(g.start) as f32 / len).clamp(0.0, 1.0)
                })
                .collect();
            (parts, s.connections.iter().map(|c| c.speed).collect())
        }
        _ => (Vec::new(), Vec::new()),
    };
    let size = it.size.map(model::size);
    let sub = match it.status {
        Status::Error => it.error.clone().unwrap_or_else(|| it.status_text()),
        Status::Complete => format!("{} · {}", host_of(it), size.unwrap_or_default()),
        _ if live => match &size {
            Some(s) => crate::i18n::fmt(
                // i18n: main window: a running download's line under its name: {done} of {size} come in
                t("{done} of {size}"),
                &[("done", &model::size(it.downloaded)), ("size", s)],
            ),
            None => model::size(it.downloaded),
        },
        _ => it.status_text(),
    };
    let sub = if live {
        format!("{} · {sub}", host_of(it))
    } else {
        sub
    };
    Shown {
        id: it.id,
        ext: ext_of(&it.file_name),
        name: it.file_name.clone(),
        sub,
        failed: it.status == Status::Error,
        status: it.status,
        live,
        pct: it
            .list_fraction()
            .map_or("—".into(), |f| crate::i18n::percent(f, 0)),
        speed: if live {
            model::rate(it.rate())
        } else {
            String::new()
        },
        left: if live { it.time_left() } else { String::new() },
        parts,
        lanes,
    }
}

impl App {
    /// The main window, drawn in the whole of `ui`.
    pub(super) fn paint_ink(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        ink::style(ui);
        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0.0, ink::BG);
        self.sample_trace();
        let mut chosen: Option<(Cmd, Option<u64>)> = None;

        let header = Rect::from_min_size(full.min, vec2(full.width(), HEADER_H));
        self.header(ui, header, &mut chosen);
        let scope = Rect::from_min_size(
            pos2(full.left(), header.bottom()),
            vec2(full.width(), SCOPE_H),
        );
        self.scope(ui, scope);
        let foot = Rect::from_min_max(pos2(full.left(), full.bottom() - FOOTER_H), full.max);
        let body = Rect::from_min_max(
            pos2(full.left(), scope.bottom()),
            pos2(full.right(), foot.top()),
        );
        let nav = Rect::from_min_size(body.min, vec2(NAV_W, body.height()));
        let aside = Rect::from_min_max(pos2(body.right() - INSPECTOR_W, body.top()), body.max);
        let list = Rect::from_min_max(
            pos2(nav.right(), body.top()),
            pos2(aside.left(), body.bottom()),
        );

        let rows: Vec<Shown> = self.shown_items().into_iter().map(shown).collect();
        let ids: Vec<u64> = rows.iter().map(|r| r.id).collect();
        self.selection.retain(&ids);

        self.nav(ui, nav, &mut chosen);
        self.list_pane(ui, list, &rows, &ids, &mut chosen);
        let sel = self
            .selection
            .one()
            .or_else(|| self.selection.ids().first().copied())
            .and_then(|id| rows.iter().find(|r| r.id == id));
        self.inspector(ui, aside, sel, &mut chosen);
        self.footer_bar(ui, foot, rows.len());
        for (a, b) in [(nav.right(), body), (aside.left(), body)] {
            ui.painter()
                .vline(a, b.y_range(), Stroke::new(1.0, ink::LINE));
        }

        // Something droppable over the window: the list is where it goes.
        if self.drops.over() || ctx.input(|i| !i.raw.hovered_files.is_empty()) {
            ui.painter().rect_stroke(
                list.shrink(2.0),
                CornerRadius::same(6),
                Stroke::new(2.0, ink::AMBER),
                StrokeKind::Inside,
            );
        }
        self.context_menu(&ctx, &mut chosen);
        self.keys(&ctx, &ids, &mut chosen);
        if let Some((c, target)) = chosen {
            self.run(c, target, &ctx);
        }
    }

    /// The total speed, once a second, for the trace.
    fn sample_trace(&mut self) {
        if self.trace_at.elapsed() < std::time::Duration::from_secs(1) {
            return;
        }
        self.trace_at = std::time::Instant::now();
        let total: f64 = self.items.iter().map(Item::rate).sum();
        self.trace.push_back(total as f32);
        while self.trace.len() > TRACE_LEN {
            self.trace.pop_front();
        }
    }

    fn header(&mut self, ui: &mut Ui, r: Rect, chosen: &mut Option<(Cmd, Option<u64>)>) {
        let p = ui.painter().clone();
        p.hline(r.x_range(), r.bottom(), Stroke::new(1.0, ink::LINE));
        p.circle_filled(pos2(r.left() + 24.0, r.center().y), 6.0, ink::AMBER);
        p.text(
            pos2(r.left() + 40.0, r.center().y),
            Align2::LEFT_CENTER,
            "Custom Download Manager",
            ink::semi(15.0),
            ink::INK,
        );
        // The search box: it filters the list, and lists the commands its words match.
        let search = Rect::from_center_size(
            r.center(),
            vec2(440.0_f32.min(r.width() - 560.0).max(200.0), 36.0),
        );
        let mut field = None;
        ui.scope_builder(egui::UiBuilder::new().max_rect(search), |ui| {
            let resp = egui::Frame::new()
                .fill(ink::PANEL)
                .stroke(Stroke::new(1.0, ink::LINE))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(egui::Margin::symmetric(12, 9))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let r = ui.add(
                            egui::TextEdit::singleline(&mut self.search)
                                .id_salt("main-search")
                                .frame(egui::Frame::NONE)
                                .font(ink::sans(14.0))
                                .text_color(ink::INK)
                                // i18n: main window: the search box's hint: it finds downloads by name and runs commands
                                .hint_text(t("Find a download or run a command"))
                                .desired_width(search.width() - 90.0),
                        );
                        ui.label(
                            egui::RichText::new("Ctrl K")
                                .font(ink::mono(11.0))
                                .color(ink::DIM),
                        );
                        r
                    })
                    .inner
                })
                .inner;
            field = Some(resp);
        });
        let field = field.expect("drawn");
        if ui.input_mut(|i| {
            i.consume_key(egui::Modifiers::COMMAND, egui::Key::K)
                || i.consume_key(egui::Modifiers::COMMAND, egui::Key::F)
        }) {
            field.request_focus();
        }
        if field.has_focus() || field.lost_focus() {
            let words = self.search.trim().to_lowercase();
            let matching: Vec<(String, Cmd)> = COMMANDS
                .iter()
                .map(|(l, c)| (t(l).to_owned(), *c))
                .filter(|(l, _)| words.is_empty() || l.to_lowercase().contains(&words))
                .collect();
            let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if enter
                && !words.is_empty()
                && let Some((_, c)) = matching.first()
            {
                *chosen = Some((*c, None));
                self.search.clear();
            }
            if field.has_focus() && !matching.is_empty() {
                egui::Area::new(egui::Id::unique("main-commands"))
                    .order(egui::Order::Foreground)
                    .fixed_pos(pos2(search.left(), search.bottom() + 6.0))
                    .show(ui.ctx(), |ui| {
                        ink::style(ui);
                        egui::Frame::new()
                            .fill(ink::RAISE)
                            .stroke(Stroke::new(1.0, ink::LINE))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(egui::Margin::same(6))
                            .show(ui, |ui| {
                                ui.set_width(search.width() - 12.0);
                                // i18n: main window: the heading over the commands the search box can run
                                ink::caps(ui, t("Commands"));
                                for (label, c) in &matching {
                                    if ink::nav(ui, label, None, false, search.width() - 12.0)
                                        .clicked()
                                    {
                                        *chosen = Some((*c, None));
                                        self.search.clear();
                                    }
                                }
                            });
                    });
            }
        }
        // The speed limiter and Options at the right.
        let right = Rect::from_min_max(
            pos2(search.right() + 16.0, r.top()),
            pos2(r.right() - 16.0, r.bottom()),
        );
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(right)
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
            |ui| {
                // i18n: plural noun: opens the Options window (settings)
                if ink::button(ui, t("Options"), Look::Plain).clicked() {
                    *chosen = Some((Cmd::Options, None));
                }
                let on = self.settings.speed_limit_on;
                let label = if on {
                    crate::i18n::fmt(
                        // i18n: main window: the speed limiter's button while it is on; {rate} = like "5 MB/s"
                        t("Limit {rate}"),
                        &[(
                            "rate",
                            &model::rate(self.settings.speed_limit_kb as f64 * 1024.0),
                        )],
                    )
                } else {
                    // i18n: main window: the speed limiter's button while it is off
                    t("No limit").to_owned()
                };
                let look = if on { Look::Accent } else { Look::Plain };
                let b = ink::button(ui, &label, look);
                if b.clicked() {
                    *chosen = Some((if on { Cmd::LimiterOff } else { Cmd::LimiterOn }, None));
                }
                if b.secondary_clicked() {
                    *chosen = Some((Cmd::LimiterSettings, None));
                }
            },
        );
    }

    fn scope(&self, ui: &mut Ui, r: Rect) {
        let p = ui.painter();
        p.rect_filled(r, 0.0, ink::SCOPE);
        p.hline(r.x_range(), r.bottom(), Stroke::new(1.0, ink::LINE));
        let total: f64 = self.items.iter().map(Item::rate).sum();
        // i18n: main window: label over all downloads' speed together
        p.text(
            pos2(r.left() + 24.0, r.top() + 22.0),
            Align2::LEFT_CENTER,
            t("Total speed").to_uppercase(),
            ink::semi(11.0),
            ink::MUTE,
        );
        p.text(
            pos2(r.left() + 24.0, r.top() + 56.0),
            Align2::LEFT_CENTER,
            model::rate(total),
            ink::mono(26.0),
            ink::INK,
        );
        // The trace, from a minute ago to now.
        let plot = Rect::from_min_max(
            pos2(r.left() + 240.0, r.top() + 14.0),
            pos2(r.right() - 320.0, r.bottom() - 22.0),
        );
        if plot.width() > 40.0 {
            for k in 1..4 {
                let y = plot.top() + plot.height() * k as f32 / 4.0;
                p.hline(
                    plot.x_range(),
                    y,
                    Stroke::new(1.0, Color32::from_white_alpha(10)),
                );
            }
            let most = self.trace.iter().copied().fold(1.0f32, f32::max);
            let n = self.trace.len();
            let pts: Vec<Pos2> = self
                .trace
                .iter()
                .enumerate()
                .map(|(i, v)| {
                    let x =
                        plot.right() - (n - 1 - i) as f32 * plot.width() / (TRACE_LEN - 1) as f32;
                    pos2(x, plot.bottom() - v / most * plot.height())
                })
                .collect();
            if pts.len() > 1 {
                let mut fill = pts.clone();
                fill.push(pos2(pts[pts.len() - 1].x, plot.bottom()));
                fill.push(pos2(pts[0].x, plot.bottom()));
                for w in pts.windows(2) {
                    let quad = vec![
                        w[0],
                        w[1],
                        pos2(w[1].x, plot.bottom()),
                        pos2(w[0].x, plot.bottom()),
                    ];
                    p.add(egui::Shape::convex_polygon(
                        quad,
                        ink::amber_a(28),
                        Stroke::NONE,
                    ));
                }
                p.add(egui::Shape::line(pts, Stroke::new(1.5, ink::AMBER)));
            }
            p.text(
                pos2(plot.left(), r.bottom() - 10.0),
                Align2::LEFT_CENTER,
                "−60 s",
                ink::mono(10.0),
                ink::DIM,
            );
            // i18n: main window: the right end of the speed trace: this moment
            p.text(
                pos2(plot.right(), r.bottom() - 10.0),
                Align2::RIGHT_CENTER,
                t("now"),
                ink::mono(10.0),
                ink::DIM,
            );
        }
        let running = self.items.iter().filter(|i| i.live.is_some()).count();
        let queued = self.queues[0]
            .items
            .iter()
            .filter(|id| {
                self.items
                    .iter()
                    .any(|i| i.id == **id && i.status != Status::Complete && i.live.is_none())
            })
            .count();
        let limit = if self.settings.speed_limit_on {
            model::rate(self.settings.speed_limit_kb as f64 * 1024.0)
        } else {
            // i18n: main window: the speed limit's value while it is off
            t("off").to_owned()
        };
        let stats = [
            // i18n: main window: how many downloads run now
            (t("Running"), running.to_string()),
            // i18n: main window: how many downloads wait in the queue
            (t("Queued"), queued.to_string()),
            // i18n: main window: the speed limit
            (t("Limit"), limit),
        ];
        for (k, (label, value)) in stats.iter().enumerate() {
            let y = r.top() + 22.0 + k as f32 * 22.0;
            p.text(
                pos2(r.right() - 280.0, y),
                Align2::LEFT_CENTER,
                label.to_uppercase(),
                ink::semi(11.0),
                ink::MUTE,
            );
            p.text(
                pos2(r.right() - 24.0, y),
                Align2::RIGHT_CENTER,
                value,
                ink::mono(13.0),
                ink::INK,
            );
        }
    }

    fn nav(&mut self, ui: &mut Ui, r: Rect, chosen: &mut Option<(Cmd, Option<u64>)>) {
        ui.painter().rect_filled(r, 0.0, ink::PANEL);
        let views = [
            // i18n: main window: a view: every download
            (View::All, t("All downloads")),
            // i18n: main window: a view: downloads not finished yet
            (View::Unfinished, t("Unfinished")),
            // i18n: main window: a view: finished downloads
            (View::Finished, t("Finished")),
            // i18n: main window: a view and its card: the downloads that wait their turn
            (View::Queue(0), t("Queue")),
        ];
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(r.shrink2(vec2(12.0, 18.0))),
            |ui| {
                ui.horizontal(|ui| {
                    ui.add_space(14.0);
                    // i18n: main window: the heading over the views
                    ink::caps(ui, t("Downloads"));
                });
                ui.add_space(6.0);
                for (v, label) in views {
                    let n = self.items.iter().filter(|i| self.in_view(v, i)).count();
                    if ink::nav(
                        ui,
                        label,
                        Some(&n.to_string()),
                        self.view == v,
                        r.width() - 24.0,
                    )
                    .clicked()
                    {
                        self.view = v;
                        self.dirty = true;
                    }
                }
                // The queue's card, at the bottom.
                let card_h = 196.0;
                let left = ui.available_height() - card_h;
                if left > 0.0 {
                    ui.add_space(left);
                }
                egui::Frame::new()
                    .fill(ink::BG)
                    .stroke(Stroke::new(1.0, ink::LINE))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(egui::Margin::same(14))
                    .show(ui, |ui| {
                        ui.set_width(r.width() - 24.0 - 28.0);
                        ink::caps(ui, t("Queue"));
                        let waiting = self.queues[0]
                            .items
                            .iter()
                            .filter(|id| {
                                self.items
                                    .iter()
                                    .any(|i| i.id == **id && i.status != Status::Complete)
                            })
                            .count() as u64;
                        ui.label(
                            egui::RichText::new(crate::i18n::tn(
                                waiting,
                                // i18n: main window: the queue's card: how many files wait in it
                                "{n} file waiting",
                                "{n} files waiting",
                            ))
                            .color(ink::INK),
                        );
                        // i18n: main window: the queue's card: what happens once every download in it is done
                        ui.label(
                            egui::RichText::new(t("When all are done"))
                                .font(ink::sans(12.0))
                                .color(ink::MUTE),
                        );
                        let sch = &self.queues[0].schedule;
                        let mut at = if sch.turn_off.is_some() {
                            2
                        } else if sch.exit_when_done {
                            1
                        } else {
                            0
                        };
                        let options = [
                            // i18n: main window: the queue's card: when all are done, do nothing
                            t("Nothing").to_owned(),
                            // i18n: main window: the queue's card: when all are done, quit the app
                            t("Exit Custom Download Manager").to_owned(),
                            // i18n: main window: the queue's card: when all are done, shut the computer down
                            t("Turn off the computer").to_owned(),
                        ];
                        if ink::select(
                            ui,
                            "queue-when-done",
                            &mut at,
                            &options,
                            r.width() - 24.0 - 44.0,
                        ) {
                            let sch = &mut self.queues[0].schedule;
                            sch.exit_when_done = at == 1;
                            sch.turn_off = (at == 2).then_some(crate::queue::TurnOff::ShutDown);
                            self.dirty = true;
                        }
                        ui.add_space(4.0);
                        let running = self.queues[0].running;
                        let (label, cmd) = if running {
                            // i18n: main window: the queue's card: stop the queue
                            (t("Stop queue"), Cmd::StopQueue(0))
                        } else {
                            // i18n: main window: the queue's card: start the queue
                            (t("Start queue"), Cmd::StartQueue(0))
                        };
                        if ink::button_sized(
                            ui,
                            label,
                            if running { Look::Plain } else { Look::Accent },
                            r.width() - 24.0 - 28.0,
                            34.0,
                        )
                        .clicked()
                        {
                            *chosen = Some((cmd, None));
                        }
                    });
            },
        );
    }

    fn list_pane(
        &mut self,
        ui: &mut Ui,
        r: Rect,
        rows: &[Shown],
        ids: &[u64],
        chosen: &mut Option<(Cmd, Option<u64>)>,
    ) {
        let title = match self.view {
            View::Unfinished => t("Unfinished"),
            View::Finished => t("Finished"),
            View::Queue(_) => t("Queue"),
            _ => t("All downloads"),
        };
        let inner = r.shrink2(vec2(24.0, 0.0));
        let top = Rect::from_min_size(inner.min, vec2(inner.width(), 64.0));
        ui.painter().text(
            pos2(top.left(), top.center().y),
            Align2::LEFT_CENTER,
            title,
            ink::semi(20.0),
            ink::INK,
        );
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(top)
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
            |ui| {
                let can_stop = self.can_stop_all();
                ui.add_enabled_ui(can_stop, |ui| {
                    // i18n: main window: stop every running download
                    if ink::button(ui, t("Stop all"), Look::Plain).clicked() {
                        *chosen = Some((Cmd::StopAll, None));
                    }
                });
                let resumable: Vec<u64> = self
                    .items
                    .iter()
                    .filter(|i| i.can_start())
                    .map(|i| i.id)
                    .collect();
                ui.add_enabled_ui(!resumable.is_empty(), |ui| {
                    // i18n: main window: start every download that can start
                    if ink::button(ui, t("Resume all"), Look::Plain).clicked() {
                        self.selection.set_many(&resumable);
                        *chosen = Some((Cmd::Resume, None));
                    }
                });
            },
        );
        // The columns' heads.
        let head = Rect::from_min_size(pos2(inner.left(), top.bottom()), vec2(inner.width(), 28.0));
        let cols = columns(head);
        let p = ui.painter();
        for (x, label, align) in [
            // i18n: main window: column head: the file's name
            (cols.name, t("File"), Align2::LEFT_CENTER),
            // i18n: main window: column head: how much is done, a percentage
            (cols.pct, t("Done"), Align2::RIGHT_CENTER),
            // i18n: main window: column head: the speed
            (cols.speed, t("Speed"), Align2::RIGHT_CENTER),
            // i18n: main window: column head: the time left
            (cols.left, t("Left"), Align2::RIGHT_CENTER),
        ] {
            p.text(
                pos2(x, head.center().y),
                align,
                label.to_uppercase(),
                ink::semi(11.0),
                ink::MUTE,
            );
        }
        p.hline(head.x_range(), head.bottom(), Stroke::new(1.0, ink::LINE));
        let body = Rect::from_min_max(pos2(r.left(), head.bottom()), r.max);
        ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
            if rows.is_empty() {
                ui.add_space(48.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        egui::RichText::new(if self.search.trim().is_empty() {
                            // i18n: main window: the list is empty
                            t("Nothing here yet. Downloads from the browser show up here.")
                        } else {
                            // i18n: main window: the search box matches no download
                            t("No download matches the search.")
                        })
                        .color(ink::MUTE),
                    );
                });
                if ui
                    .interact(body, egui::Id::unique("list-blank"), Sense::click())
                    .secondary_clicked()
                    && let Some(at) = ui.ctx().pointer_interact_pos()
                {
                    self.open_popup(Popup::Item(None), at);
                }
                return;
            }
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show_rows(ui, ROW_H, rows.len(), |ui, range| {
                    for k in range {
                        let row = &rows[k];
                        let (rect, resp) = ui.allocate_exact_size(
                            vec2(body.width(), ROW_H),
                            Sense::click_and_drag(),
                        );
                        let rect = rect.shrink2(vec2(12.0, 2.0));
                        let on = self.selection.contains(row.id);
                        paint_row(ui, rect, row, on, resp.hovered());
                        if resp.clicked() {
                            let m = ui.input(|i| i.modifiers);
                            let pick = if m.shift {
                                crate::selection::Pick::Range {
                                    to: k,
                                    add: m.command,
                                }
                            } else if m.command {
                                crate::selection::Pick::Toggle(k)
                            } else {
                                crate::selection::Pick::Only(k)
                            };
                            self.selection.apply(pick, ids);
                        }
                        if resp.double_clicked() {
                            *chosen = Some((Cmd::Open, Some(row.id)));
                        }
                        if resp.secondary_clicked() {
                            if !on {
                                self.selection.set(row.id);
                            }
                            if let Some(at) = resp.interact_pointer_pos() {
                                self.open_popup(Popup::Item(Some(row.id)), at);
                            }
                        }
                        // Rows dragged: the finished ones' files go out, as Explorer's do (#1210).
                        if resp.drag_started() {
                            if !on {
                                self.selection.set(row.id);
                            }
                            let files = super::drag_carries(&self.items, ids, |id| {
                                self.selection.contains(id)
                            });
                            if !files.is_empty() {
                                crate::dialogs::drag_downloads_out(
                                    ui.ctx(),
                                    crate::MAIN_TITLE,
                                    files,
                                    crate::dialogs::DraggedFrom::List,
                                );
                            }
                        }
                    }
                });
        });
    }

    fn inspector(
        &mut self,
        ui: &mut Ui,
        r: Rect,
        sel: Option<&Shown>,
        chosen: &mut Option<(Cmd, Option<u64>)>,
    ) {
        ui.painter().rect_filled(r, 0.0, ink::PANEL);
        let Some(s) = sel else {
            ui.painter().text(
                r.center(),
                Align2::CENTER_CENTER,
                // i18n: main window: the inspector with no download selected
                t("Select a download to see it here"),
                ink::sans(13.0),
                ink::DIM,
            );
            return;
        };
        let Some(it) = self.items.iter().find(|i| i.id == s.id) else {
            return;
        };
        let (url, page, folder) = (
            it.url.to_string(),
            it.web_page().map(str::to_owned),
            it.save_folder().display().to_string(),
        );
        let of = it.size.map(|z| {
            crate::i18n::fmt(
                // i18n: main window: the inspector: under the percentage: the whole file's size
                t("of {size}"),
                &[("size", &model::size(z))],
            )
        });
        ui.scope_builder(egui::UiBuilder::new().max_rect(r.shrink(20.0)), |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    // i18n: main window: the inspector's heading: the download chosen in the list
                    ink::caps(ui, t("Selected"));
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(&s.name)
                                .font(ink::semi(15.0))
                                .color(ink::INK),
                        )
                        .wrap(),
                    );
                    ui.label(
                        egui::RichText::new(host_of(it))
                            .font(ink::sans(12.0))
                            .color(ink::MUTE),
                    );
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        let color = if s.live { ink::AMBER } else { ink::INK };
                        ui.label(
                            egui::RichText::new(&s.pct)
                                .font(ink::mono(30.0))
                                .color(color),
                        );
                        if let Some(of) = &of {
                            ui.label(
                                egui::RichText::new(of)
                                    .font(ink::mono(12.0))
                                    .color(ink::MUTE),
                            );
                        }
                    });
                    if !s.lanes.is_empty() {
                        ui.add_space(8.0);
                        // i18n: main window: the inspector: the download's connections, each with its speed
                        ink::caps(ui, t("Connections"));
                        for (k, part) in s.parts.iter().enumerate() {
                            let (rect, _) = ui.allocate_exact_size(
                                vec2(ui.available_width(), 20.0),
                                Sense::hover(),
                            );
                            let p = ui.painter();
                            p.text(
                                pos2(rect.left(), rect.center().y),
                                Align2::LEFT_CENTER,
                                (k + 1).to_string(),
                                ink::mono(11.0),
                                ink::DIM,
                            );
                            let bar = Rect::from_min_max(
                                pos2(rect.left() + 22.0, rect.center().y - 3.0),
                                pos2(rect.right() - 86.0, rect.center().y + 3.0),
                            );
                            p.rect_filled(bar, CornerRadius::same(2), ink::RAISE);
                            p.rect_filled(
                                Rect::from_min_size(
                                    bar.min,
                                    vec2(bar.width() * part, bar.height()),
                                ),
                                CornerRadius::same(2),
                                ink::AMBER,
                            );
                            let rate = s
                                .lanes
                                .get(k)
                                .map_or("—".into(), |b| model::rate(*b as f64));
                            p.text(
                                pos2(rect.right(), rect.center().y),
                                Align2::RIGHT_CENTER,
                                rate,
                                ink::mono(11.0),
                                ink::MUTE,
                            );
                        }
                    }
                    ui.add_space(12.0);
                    let fact = |ui: &mut Ui, label: &str, value: &str, mono: bool| {
                        ui.label(
                            egui::RichText::new(label.to_uppercase())
                                .font(ink::semi(10.5))
                                .color(ink::DIM),
                        );
                        let text = egui::RichText::new(crate::i18n::ltr(value))
                            .font(if mono {
                                ink::mono(11.5)
                            } else {
                                ink::sans(13.0)
                            })
                            .color(ink::INK);
                        ui.add(egui::Label::new(text).truncate())
                            .on_hover_text(value);
                        ui.add_space(4.0);
                    };
                    // i18n: main window: the inspector: the folder the file is saved in
                    fact(ui, t("Saved to"), &folder, false);
                    // i18n: main window: the inspector: the download's address
                    fact(ui, t("Address"), &url, true);
                    if let Some(page) = &page {
                        // i18n: main window: the inspector: the page the download was started from
                        fact(ui, t("From page"), page, true);
                    }
                    ui.add_space(10.0);
                    let (label, cmd) = match s.status {
                        _ if s.live => (t("Stop"), Cmd::Stop),
                        Status::Complete => (t("Open"), Cmd::Open),
                        _ => (t("Resume"), Cmd::Resume),
                    };
                    let w = ui.available_width();
                    ui.horizontal(|ui| {
                        if ink::button_sized(ui, label, Look::Accent, (w - 8.0) / 2.0, 34.0)
                            .clicked()
                        {
                            *chosen = Some((cmd, Some(s.id)));
                        }
                        // i18n: verb: opens the folder the download is saved in
                        if ink::button_sized(
                            ui,
                            t("Open folder"),
                            Look::Plain,
                            (w - 8.0) / 2.0,
                            34.0,
                        )
                        .clicked()
                        {
                            *chosen = Some((Cmd::OpenFolder, Some(s.id)));
                        }
                    });
                    ui.horizontal(|ui| {
                        // i18n: verb: copies the download's address
                        if ink::button_sized(
                            ui,
                            t("Copy address"),
                            Look::Plain,
                            (w - 8.0) / 2.0,
                            34.0,
                        )
                        .clicked()
                        {
                            ui.ctx().copy_text(url.clone());
                        }
                        // i18n: verb: delete the selected downloads
                        if ink::button_sized(ui, t("Delete"), Look::Plain, (w - 8.0) / 2.0, 34.0)
                            .clicked()
                        {
                            *chosen = Some((Cmd::Remove, Some(s.id)));
                        }
                    });
                });
        });
    }

    fn footer_bar(&mut self, ui: &mut Ui, r: Rect, shown: usize) {
        let free = self.free_space();
        let p = ui.painter();
        p.rect_filled(r, 0.0, ink::PANEL);
        p.hline(r.x_range(), r.top(), Stroke::new(1.0, ink::LINE));
        let mut parts = vec![crate::i18n::tn(
            shown as u64,
            "{n} download",
            "{n} downloads",
        )];
        let selected = self.selection.ids().len() as u64;
        if selected > 0 {
            parts.push(crate::i18n::tn(selected, "{n} selected", "{n} selected"));
        }
        if let Some(free) = free {
            parts.push(crate::i18n::fmt(
                // i18n: main window: the footer: room left on the download folder's disk; {size} = like "612 GB"
                t("{size} free"),
                &[("size", &model::size(free))],
            ));
        }
        parts.push(if self.queues[0].running {
            // i18n: main window: the footer: the queue runs
            t("Queue running").to_owned()
        } else {
            // i18n: main window: the footer: the queue doesn't run
            t("Queue idle").to_owned()
        });
        let mut x = r.left() + 24.0;
        for part in parts {
            let g = p.layout_no_wrap(part, ink::mono(11.0), ink::MUTE);
            let w = g.size().x;
            p.galley(pos2(x, r.center().y - g.size().y / 2.0), g, ink::MUTE);
            x += w + 28.0;
        }
    }

    /// The right-click menu (Popup) in this look: its items, a submenu's under its title.
    fn context_menu(&mut self, ctx: &egui::Context, chosen: &mut Option<(Cmd, Option<u64>)>) {
        let Some((kind, at, serial)) = self.popup else {
            return;
        };
        let (entries, target) = self.popup_entries(kind);
        let mut picked = None;
        let area = egui::Area::new(egui::Id::unique(("ink-menu", serial)))
            .order(egui::Order::Foreground)
            .fixed_pos(at)
            .constrain(true)
            .show(ctx, |ui| {
                ink::style(ui);
                egui::Frame::new()
                    .fill(ink::RAISE)
                    .stroke(Stroke::new(1.0, ink::LINE))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(egui::Margin::same(6))
                    .show(ui, |ui| {
                        ui.set_min_width(240.0);
                        menu_items(ui, &entries, 0, &mut picked);
                    });
            });
        if let Some(c) = picked {
            *chosen = Some((c, target));
            self.popup = None;
        } else if ctx.input(|i| i.key_pressed(egui::Key::Escape))
            || (ctx.input(|i| i.pointer.any_pressed()) && !area.response.contains_pointer())
        {
            self.popup = None;
        }
    }

    /// The main window's keys: Delete, Shift+Delete, Enter, Ctrl+A, Ctrl+M / F2.
    fn keys(&mut self, ctx: &egui::Context, ids: &[u64], chosen: &mut Option<(Cmd, Option<u64>)>) {
        if chosen.is_some() || self.popup.is_some() || ctx.memory(|m| m.focused().is_some()) {
            return;
        }
        let (del, shift_del, enter, all, mv) = ctx.input(|i| {
            (
                i.key_pressed(egui::Key::Delete) && !i.modifiers.shift,
                // Windows reports Shift+Delete as Cut.
                i.modifiers.shift
                    && !i.modifiers.command
                    && (i.events.iter().any(|e| matches!(e, egui::Event::Cut))
                        || i.key_pressed(egui::Key::Delete)),
                i.key_pressed(egui::Key::Enter) && i.modifiers.is_none(),
                i.key_pressed(egui::Key::A) && i.modifiers.command,
                (i.key_pressed(egui::Key::M) && i.modifiers.command)
                    || i.key_pressed(egui::Key::F2),
            )
        });
        *chosen = if shift_del {
            Some((Cmd::RemoveWithFiles, None))
        } else if del {
            Some((Cmd::Remove, None))
        } else if all {
            self.selection.set_many(ids);
            None
        } else if mv {
            Some((Cmd::MoveRename, None))
        } else if enter && !crate::win32::dragging_out() {
            self.selection.one().map(|id| (Cmd::Open, Some(id)))
        } else {
            None
        };
    }
}

/// Where each column's words go in a row `r` wide.
struct Cols {
    name: f32,
    pct: f32,
    speed: f32,
    left: f32,
}

fn columns(r: Rect) -> Cols {
    Cols {
        name: r.left() + 56.0,
        pct: r.right() - 220.0,
        speed: r.right() - 90.0,
        left: r.right() - 12.0,
    }
}

fn paint_row(ui: &Ui, r: Rect, row: &Shown, on: bool, hover: bool) {
    let p = ui.painter();
    if on {
        p.rect(
            r,
            CornerRadius::same(6),
            ink::amber_bg(),
            Stroke::new(1.0, ink::amber_a(90)),
            StrokeKind::Inside,
        );
    } else if hover {
        p.rect_filled(r, CornerRadius::same(6), ink::PANEL);
    }
    let cols = columns(r);
    // The file's type, a small tile.
    let tile = Rect::from_min_size(pos2(r.left() + 10.0, r.center().y - 14.0), vec2(36.0, 28.0));
    p.rect(
        tile,
        CornerRadius::same(5),
        ink::RAISE,
        Stroke::new(1.0, ink::LINE),
        StrokeKind::Inside,
    );
    p.text(
        tile.center(),
        Align2::CENTER_CENTER,
        &row.ext,
        ink::mono(9.5),
        ink::MUTE,
    );
    let name_w = cols.pct - 70.0 - cols.name;
    let clip = Rect::from_min_max(
        pos2(cols.name, r.top()),
        pos2(cols.name + name_w, r.bottom()),
    );
    let p2 = p.with_clip_rect(clip.intersect(p.clip_rect()));
    let top = if row.live {
        r.top() + 16.0
    } else {
        r.top() + 21.0
    };
    p2.text(
        pos2(cols.name, top),
        Align2::LEFT_CENTER,
        &row.name,
        if on { ink::semi(14.0) } else { ink::sans(14.0) },
        ink::INK,
    );
    p2.text(
        pos2(cols.name, top + 19.0),
        Align2::LEFT_CENTER,
        &row.sub,
        ink::sans(12.0),
        if row.failed { ink::ERR } else { ink::MUTE },
    );
    // A strip per connection: each part of the file and how much of it is in.
    if row.live && !row.parts.is_empty() {
        let y = r.bottom() - 9.0;
        let n = row.parts.len().min(16);
        let gap = 3.0;
        let w = ((name_w - gap * (n as f32 - 1.0)) / n as f32).max(2.0);
        for (k, part) in row.parts.iter().take(n).enumerate() {
            let x = cols.name + k as f32 * (w + gap);
            let bar = Rect::from_min_size(pos2(x, y - 2.0), vec2(w, 4.0));
            p.rect_filled(bar, CornerRadius::same(2), ink::RAISE);
            p.rect_filled(
                Rect::from_min_size(bar.min, vec2(w * part, 4.0)),
                CornerRadius::same(2),
                ink::AMBER,
            );
        }
    }
    let pct_color = if row.live {
        ink::AMBER
    } else if row.status == Status::Complete {
        ink::INK
    } else {
        ink::MUTE
    };
    p.text(
        pos2(cols.pct, r.center().y),
        Align2::RIGHT_CENTER,
        &row.pct,
        ink::mono(13.0),
        pct_color,
    );
    p.text(
        pos2(cols.speed, r.center().y),
        Align2::RIGHT_CENTER,
        &row.speed,
        ink::mono(12.0),
        ink::INK,
    );
    p.text(
        pos2(cols.left, r.center().y),
        Align2::RIGHT_CENTER,
        &row.left,
        ink::mono(12.0),
        ink::MUTE,
    );
}

/// A menu's entries; a submenu's under its title, a step in.
fn menu_items(ui: &mut Ui, entries: &[MenuEntry<Cmd>], depth: usize, picked: &mut Option<Cmd>) {
    for e in entries {
        match e {
            MenuEntry::Sep => {
                ui.add_space(3.0);
                ink::rule(ui);
                ui.add_space(3.0);
            }
            MenuEntry::Item(label, c, enabled, checked)
            | MenuEntry::Radio(label, c, enabled, checked) => {
                let text = menu_label(label);
                let (rect, resp) = ui.allocate_exact_size(
                    vec2(ui.available_width(), 32.0),
                    if *enabled {
                        Sense::click()
                    } else {
                        Sense::hover()
                    },
                );
                let p = ui.painter();
                if resp.hovered() && *enabled {
                    p.rect_filled(rect, CornerRadius::same(5), ink::amber_bg());
                }
                if *checked {
                    p.circle_filled(
                        pos2(rect.left() + 12.0 + depth as f32 * 14.0, rect.center().y),
                        3.0,
                        ink::AMBER,
                    );
                }
                p.text(
                    pos2(rect.left() + 24.0 + depth as f32 * 14.0, rect.center().y),
                    Align2::LEFT_CENTER,
                    &text,
                    ink::sans(13.0),
                    if *enabled {
                        if resp.hovered() { ink::AMBER } else { ink::INK }
                    } else {
                        ink::DIM
                    },
                );
                resp.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::MenuItem, *enabled, &text)
                });
                if resp.clicked() {
                    *picked = Some(*c);
                }
            }
            MenuEntry::Sub(label, enabled, children) => {
                ui.label(
                    egui::RichText::new(menu_label(label).to_uppercase())
                        .font(ink::semi(10.5))
                        .color(ink::DIM),
                );
                if *enabled {
                    menu_items(ui, children, depth + 1, picked);
                }
            }
        }
    }
}

/// A menu label translated, its access key's `&` gone (`&&` is an `&`).
fn menu_label(label: &str) -> String {
    t(label)
        .replace("&&", "\u{1}")
        .replace('&', "")
        .replace('\u{1}', "&")
}

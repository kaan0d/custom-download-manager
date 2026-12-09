//! The main window in the instrument panel look (ink.rs): a command bar with the search box
//! (it also runs commands), the total speed's trace over the last minute, the downloads under
//! their filters (and the queue's line) with a strip per connection, the selected one in the
//! inspector on the right, and a footer.

use egui::{Align2, CornerRadius, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use super::{App, Cmd, Popup, View};
use crate::chrome::{self, MenuKind, PopupResult};
use crate::ink::{self, Look};
use crate::list;
use crate::model::{self, Item, Status};
use crate::winui::caption::{self, CaptionButton};

const HEADER_H: f32 = 44.0;
const SCOPE_H: f32 = 64.0;
const FOOTER_H: f32 = 24.0;
const INSPECTOR_W: f32 = 260.0;
const ROW_H: f32 = 48.0;
/// The narrowest list that has the two date columns.
const DATES_FROM: f32 = 700.0;
/// The seconds of total speed the trace shows.
pub(super) const TRACE_LEN: usize = 60;

/// What the search box runs when its words match, under their headings: what is done now.
/// The three-line button's menu has the app's own switches and Exit.
const COMMANDS: [(&str, &str, Cmd); 8] = [
    ("Add", "Open torrent file...", Cmd::OpenTorrentFile),
    ("Add", "Add magnet link...", Cmd::AddMagnet),
    ("Add", "Download video from a page...", Cmd::VideoPage),
    ("Downloads", "Resume all", Cmd::ResumeAll),
    ("Downloads", "Stop all", Cmd::StopAll),
    ("Downloads", "Start queue", Cmd::StartQueue(0)),
    ("Downloads", "Stop queue", Cmd::StopQueue(0)),
    ("Downloads", "Clear finished", Cmd::ClearFinished),
];

/// What happens when the queue is done, in `App::queue_end`'s order.
pub(super) const QUEUE_ENDS: [&str; 4] = ["Do nothing", "Exit", "Sleep", "Turn off the computer"];

/// A download as a row and the inspector show it, read once a frame.
struct Shown {
    id: u64,
    ext: String,
    name: String,
    sub: String,
    failed: bool,
    status: Status,
    live: bool,
    /// Finished, and its file no longer at its place.
    gone: bool,
    pct: String,
    /// How much of it is in, when its size is known.
    frac: Option<f32>,
    speed: String,
    /// It has a speed limit of its own: its speed is drawn in another colour.
    limited: bool,
    /// It waits in the queue: its row has an outline.
    queued: bool,
    left: String,
    /// When it was added and when it finished, as shown ("" when not known or not yet).
    added: String,
    finished: String,
    /// Each connection's part of the file: how much of it is in, 0..=1.
    parts: Vec<f32>,
    /// Each connection's speed, bytes a second.
    lanes: Vec<u64>,
}

fn host_of(it: &Item) -> String {
    if it.torrent.is_some() {
        return "Torrent".to_owned();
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
    // Nothing in yet and not running: no "0 Bytes", no empty bar, no dash.
    let started = live || it.downloaded > 0;
    let sub = match it.status {
        Status::Error => format!(
            "Failed: {}",
            it.error.clone().unwrap_or_else(|| it.status_text())
        ),
        Status::Complete => match &size {
            Some(s) => format!("{s} · Done"),
            None => "Done".to_owned(),
        },
        _ => {
            let got = match &size {
                Some(s) => format!(
                    "{done} of {size}",
                    done = model::size(it.downloaded),
                    size = s
                ),
                None => model::size(it.downloaded),
            };
            let state = match it.status {
                _ if live => host_of(it),
                Status::Queued => "Waiting".to_owned(),
                _ => "Paused".to_owned(),
            };
            match &size {
                _ if started => format!("{state} · {got}"),
                Some(s) => format!("{state} · {s}"),
                None => state,
            }
        }
    };
    let frac = it
        .list_fraction()
        .filter(|_| started || it.status == Status::Complete);
    Shown {
        id: it.id,
        ext: ink::file_ext(&it.file_name, it.torrent.is_some()),
        name: it.file_name.clone(),
        sub,
        failed: it.status == Status::Error,
        status: it.status,
        live,
        gone: false,
        pct: match frac {
            Some(f) => format!("{:.*}%", 0, 100.0 * f),
            None if started => "—".into(),
            None => String::new(),
        },
        frac: frac.map(|f| f.clamp(0.0, 1.0) as f32),
        speed: if live {
            model::rate(it.rate())
        } else {
            String::new()
        },
        limited: it.speed_limit.is_some(),
        queued: false,
        left: if live { it.time_left() } else { String::new() },
        added: it
            .added
            .as_deref()
            .and_then(model::stamp_time)
            .map_or(String::new(), |t| model::when(t, now())),
        finished: it.finished_at.map_or(String::new(), finished_text),
        parts,
        lanes,
    }
}

fn now() -> chrono::NaiveDateTime {
    crate::clock::now().naive_local()
}

fn finished_text(unix: i64) -> String {
    let zone = *crate::clock::now().offset();
    chrono::DateTime::from_timestamp(unix, 0).map_or(String::new(), |t| {
        model::when(t.with_timezone(&zone).naive_local(), now())
    })
}

/// What the inspector says of `it` beyond its name, size and places: how it runs (its status,
/// its speed with the limit that holds it: its own, or the one for all downloads, `limit` in
/// bytes/s, when tighter; and the time left), whether it can
/// resume, why yt-dlp downloads it, and what a torrent shared.
fn facts_of(it: &Item, limit: Option<u64>) -> Vec<(&'static str, String)> {
    let mut facts = Vec::new();
    let live = it.live.is_some() && it.status == Status::Downloading;
    if live {
        facts.push(("Status", status_word(it)));
        // Every byte in (#736): nothing comes in while the file is checked or joined.
        if !it.past_last_byte() {
            let rate = model::rate(it.rate());
            facts.push((
                "Speed",
                match (it.speed_limit, limit) {
                    (Some(own), all) if all.is_none_or(|all| own <= all) => {
                        format!("{rate} (limit: {})", model::own_limit_text(own))
                    }
                    (_, Some(l)) => {
                        format!("{rate} (limit for all downloads: {})", model::limit_rate(l))
                    }
                    _ => rate,
                },
            ));
        }
        let left = it.time_left();
        if !left.is_empty() {
            facts.push(("Time left", left));
        }
    }
    if it.status != Status::Complete
        && it.torrent.is_none()
        && let Some(resumes) = it.resumable
    {
        facts.push(("Can resume", if resumes { "Yes" } else { "No" }.to_owned()));
    }
    if let Some(why) = it.video_helper() {
        facts.push(("Downloaded by", helper_line(&why)));
    }
    if let Some(t) = &it.torrent {
        // What it sent in all its runs (#39), against what it has.
        let mut shared = format!(
            "{sent} sent · ratio {ratio}",
            sent = model::size(t.uploaded),
            ratio = crate::torrents::share_ratio_text(t.uploaded, it.downloaded)
        );
        if t.seeded_secs > 0 {
            shared.push_str(&format!(" · {}", model::time(t.seeded_secs as f64)));
        }
        facts.push(("Shared", shared));
        if live {
            facts.push(("Peers", format!("{n} connected", n = t.peers)));
        }
    }
    facts
}

/// A running download's status in words: a live stream recorded or saved, a torrent checking
/// its files, the file checked or a video joined after the last byte (#736), else whether data
/// comes in.
fn status_word(it: &Item) -> String {
    use cdm_engine::download::{ConnStatus, State};
    use cdm_tools::video::LiveState;
    match it.live_state() {
        Some(LiveState::Saving) => return "Saving...".to_owned(),
        Some(LiveState::Recording) => return "Recording...".to_owned(),
        None => {}
    }
    if let Some(checking) = it.torrent_checking() {
        return checking;
    }
    if let Some(finishing) = it.finishing(false) {
        return finishing;
    }
    let snap = it.snap.as_ref();
    let conns = |want: fn(&ConnStatus) -> bool| {
        snap.is_some_and(|s| s.connections.iter().any(|c| want(&c.status)))
    };
    // A video (yt-dlp) has no engine connections: data arriving is the sign.
    let receiving = conns(|c| matches!(c, ConnStatus::Receiving))
        || ((it.video.is_some() || it.torrent.is_some()) && it.rate() > 0.0);
    // Every byte in and none on its way: the last of it written out, the file named.
    let completing = it.torrent.is_none()
        && snap.is_some_and(|s| {
            s.state == State::Completing
                || (s.size.is_some_and(|t| t > 0 && s.downloaded >= t)
                    && !conns(|c| matches!(c, ConnStatus::Connecting)))
        });
    if completing {
        "Finishing..."
    } else if receiving {
        "Receiving data..."
    } else {
        "Connecting..."
    }
    .to_owned()
}

/// Why yt-dlp downloads a video itself rather than CDM's engine (#769), in a few words.
fn helper_line(why: &cdm_tools::streams::Helper) -> String {
    use cdm_tools::streams::Helper;
    match why {
        Helper::Live => "yt-dlp: a live stream".to_owned(),
        Helper::Pieces(_) => "yt-dlp: a stream in pieces".to_owned(),
        Helper::Protocol(protocol) => format!("yt-dlp: {}", protocol.to_ascii_uppercase()),
        Helper::Protected => "yt-dlp: protected (DRM)".to_owned(),
        Helper::NoAddress => "yt-dlp".to_owned(),
    }
}

/// `s` as a sentence of its own: its first letter a capital. A failure's reason starts in lower
/// case to follow "Failed: "; alone in a paragraph it starts as a sentence does (#701).
fn sentence_start(s: &str) -> String {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    first.to_uppercase().chain(chars).collect()
}

/// A torrent's files in the inspector: a box to tick each in or out (#39), its name and how much
/// of it is there. The choice made this frame ([`toggled`]).
fn files_list(ui: &mut Ui, files: &[crate::torrents::FileRow]) -> Option<(Vec<usize>, bool, u64)> {
    ui.add_space(4.0);
    ink::caps(ui, &format!("Files · {n}", n = files.len()));
    let mut clicked = None;
    for (k, (_, f, on, done)) in files.iter().enumerate() {
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
        let name = f.path.display().to_string();
        let tick = if *on { ink::Tick::On } else { ink::Tick::Off };
        let at = pos2(rect.left(), rect.center().y - 7.0);
        if ink::row_check(ui, ui.painter(), at, tick, &name, ("inspector-file", k)) {
            clicked = Some(k);
        }
        let pct = if !on {
            "Skipped".to_owned()
        } else if f.size == 0 {
            "100%".to_owned()
        } else {
            format!("{:.*}%", 0, 100.0 * (*done as f64 / f.size as f64).min(1.0))
        };
        let p = ui.painter();
        let pg = p.layout_no_wrap(pct, ink::num(11.0), ink::mute());
        let x = rect.left() + 20.0;
        let room = rect.right() - pg.size().x - 8.0 - x;
        let color = if *on { ink::ink() } else { ink::mute() };
        let g = ink::elide(p, &name, ink::sans(12.0), color, room);
        p.galley(pos2(x, rect.center().y - g.size().y / 2.0), g, color);
        p.galley(
            pos2(
                rect.right() - pg.size().x,
                rect.center().y - pg.size().y / 2.0,
            ),
            pg,
            ink::mute(),
        );
        resp.on_hover_text(format!("{name} · {size}", size = model::size(f.size)));
    }
    toggled(files, clicked?)
}

/// `files` with file `row` ticked or unticked: the files to download from now on, whether that
/// is every one, and their size together. None when that would leave none (a torrent of
/// nothing).
fn toggled(files: &[crate::torrents::FileRow], row: usize) -> Option<(Vec<usize>, bool, u64)> {
    let mut on: Vec<bool> = files.iter().map(|f| f.2).collect();
    on[row] = !on[row];
    if !on.iter().any(|b| *b) {
        return None;
    }
    let chosen = files.iter().zip(&on).filter(|(_, b)| **b);
    Some((
        chosen.clone().map(|(f, _)| f.0).collect(),
        on.iter().all(|b| *b),
        chosen.map(|(f, _)| f.1.size).sum(),
    ))
}

impl App {
    /// The main window, drawn in the whole of `ui`.
    pub(super) fn paint_ink(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        ink::style(ui);
        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0.0, ink::bg());
        // Smaller than the window may be (minimized, or on its way to its least size): nothing
        // fits, so nothing is laid out.
        if full.width() < 800.0 || full.height() < 460.0 {
            return;
        }
        self.sample_trace();
        self.take_paste(&ctx);
        let mut chosen: Option<(Cmd, Option<u64>)> = None;

        let header = Rect::from_min_size(full.min, vec2(full.width(), HEADER_H));
        self.header(ui, header, &mut chosen);
        let scope = Rect::from_min_size(
            pos2(full.left(), header.bottom()),
            vec2(full.width(), SCOPE_H),
        );
        self.scope(ui, scope, &mut chosen);
        let foot = Rect::from_min_max(pos2(full.left(), full.bottom() - FOOTER_H), full.max);
        let body = Rect::from_min_max(
            pos2(full.left(), scope.bottom()),
            pos2(full.right(), foot.top()),
        );
        // A narrower inspector in a narrow window, so the list keeps room for names.
        let inspector_w = if full.width() >= 1200.0 {
            INSPECTOR_W
        } else {
            236.0
        };
        let aside = Rect::from_min_max(pos2(body.right() - inspector_w, body.top()), body.max);
        let list = Rect::from_min_max(body.min, pos2(aside.left(), body.bottom()));

        let mut rows: Vec<Shown> = self.shown_items().into_iter().map(shown).collect();
        // A delayed start says when, in place of Waiting or Paused.
        let now = crate::clock::now().timestamp();
        for r in &mut rows {
            r.queued = r.status != Status::Complete && self.queues[0].items.contains(&r.id);
            if let Some(at) = self.delays.get(&r.id) {
                let rest = r.sub.split_once(" · ").map(|(_, s)| s.to_owned());
                let when = format!("Starts in {}", crate::queue::left(*at, now));
                r.sub = rest.map_or(when.clone(), |s| format!("{when} · {s}"));
            }
        }
        self.mark_gone(&ctx, &mut rows);
        let ids: Vec<u64> = rows.iter().map(|r| r.id).collect();
        self.selection.retain(&ids);

        self.list_pane(ui, list, &rows, &ids, &mut chosen);
        let sel = self
            .selection
            .one()
            .or_else(|| self.selection.ids().first().copied())
            .and_then(|id| rows.iter().find(|r| r.id == id));
        self.inspector(ui, aside, sel, &mut chosen);
        self.footer_bar(ui, foot, rows.len(), &mut chosen);
        ui.painter()
            .vline(aside.left(), body.y_range(), Stroke::new(1.0, ink::edge()));

        // Something droppable over the window: the list is where it goes.
        if self.drops.over() || ctx.input(|i| !i.raw.hovered_files.is_empty()) {
            ui.painter().rect_stroke(
                list.shrink(2.0),
                CornerRadius::same(6),
                Stroke::new(2.0, ink::amber()),
                StrokeKind::Inside,
            );
        }
        self.context_menu(&ctx, &mut chosen);
        self.keys(&ctx, &ids, &mut chosen);
        if let Some((c, target)) = chosen {
            self.run(c, target, &ctx);
        }
    }

    /// Add link's or Ctrl+V's clipboard, once it answers: its links go the way a link pasted into
    /// the search box does. None in it: nothing, or for Add link the search box to paste into.
    fn take_paste(&mut self, ctx: &egui::Context) {
        let Some(text) = self.paste.as_mut().and_then(|(p, _)| p.answer()) else {
            return;
        };
        let button = self.paste.take().is_some_and(|(_, b)| b);
        self.paste_text(text.as_deref().unwrap_or(""), button, ctx);
    }

    pub(super) fn paste_text(&mut self, text: &str, button: bool, ctx: &egui::Context) {
        let links = super::links_in(text);
        if !links.is_empty() {
            self.dropped(links, ctx);
        } else if button {
            self.focus_search = true;
        }
    }

    /// Marks the finished rows whose file was deleted or moved away, looked at beside the window.
    fn mark_gone(&self, ctx: &egui::Context, rows: &mut [Shown]) {
        let done: Vec<(usize, &Item)> = rows
            .iter()
            .enumerate()
            .filter(|(_, r)| r.status == Status::Complete)
            .filter_map(|(k, r)| self.items.iter().find(|i| i.id == r.id).map(|i| (k, i)))
            .collect();
        if done.is_empty() {
            return;
        }
        let paths: Vec<&std::path::Path> = done.iter().map(|(_, i)| i.dest.as_path()).collect();
        let there = self.on_disk.there_all(&paths, &self.rt);
        for ((k, it), there) in done.into_iter().zip(there) {
            if there == Some(false) {
                let word = if it.moved_away { "Moved" } else { "Deleted" };
                rows[k].gone = true;
                rows[k].sub = match it.size {
                    Some(z) => format!("{size} · {word}", size = model::size(z)),
                    None => word.to_owned(),
                };
            }
        }
        // A file deleted while the window sits idle shows too.
        ctx.request_repaint_after(std::time::Duration::from_secs(3));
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
        p.hline(r.x_range(), r.bottom(), Stroke::new(1.0, ink::edge()));
        // The header is the window's title bar: the menu at its start, Minimize and Close at its
        // end, the system drags and double-clicks the rest of it.
        let menu = Rect::from_center_size(pos2(r.left() + 25.0, r.center().y), vec2(34.0, 28.0));
        let b = ui
            .scope_builder(egui::UiBuilder::new().max_rect(menu), |ui| {
                ink::button_sized(ui, "", Look::Plain, 34.0, 28.0)
            })
            .inner
            .on_hover_text("Menu");
        b.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Menu"));
        for dy in [-4.5, 0.0, 4.5] {
            ui.painter().hline(
                (b.rect.center().x - 7.0)..=(b.rect.center().x + 7.0),
                b.rect.center().y + dy,
                Stroke::new(1.5, ink::ink()),
            );
        }
        if b.clicked() {
            self.open_popup(Popup::Main, b.rect.left_bottom() + vec2(0.0, 2.0));
        }
        let active = ui.input(|i| i.viewport().focused) != Some(false);
        // Under the header's line.
        let strip = Rect::from_min_max(r.min, pos2(r.right(), r.bottom() - 1.0));
        let (pressed, window_buttons) = caption::end_buttons(
            ui,
            strip,
            &[
                (CaptionButton::Close, true),
                (CaptionButton::Minimize, true),
            ],
            active,
        );
        match pressed {
            Some(CaptionButton::Close) => ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close),
            Some(CaptionButton::Minimize) => {
                if let Some(hwnd) = self.frame {
                    crate::win32::minimize(hwnd);
                }
            }
            _ => {}
        }
        // The search box: it filters the list, and lists the commands its words match.
        let search = Rect::from_center_size(
            r.center(),
            vec2(380.0_f32.min(r.width() - 520.0).max(220.0), 30.0),
        );
        brand(
            ui,
            pos2(menu.right() + 10.0, r.center().y),
            search.left() - 16.0,
        );
        // Painted here, the text box inside it: a magnifier, the words, the key that reaches it.
        let focused = ui.memory(|m| m.has_focus(ui.make_persistent_id("main-search")));
        let p = ui.painter();
        p.rect(
            search,
            CornerRadius::same(6),
            ink::panel(),
            Stroke::new(1.0, if focused { ink::amber() } else { ink::edge() }),
            StrokeKind::Inside,
        );
        let glass = pos2(search.left() + 15.0, search.center().y - 1.0);
        p.circle_stroke(glass, 4.5, Stroke::new(1.3, ink::mute()));
        p.line_segment(
            [glass + vec2(3.3, 3.3), glass + vec2(6.5, 6.5)],
            Stroke::new(1.5, ink::mute()),
        );
        let key = p.layout_no_wrap("Ctrl K".to_owned(), ink::num(10.0), ink::dim());
        let cap = Rect::from_min_size(
            pos2(
                search.right() - 6.0 - key.size().x - 10.0,
                search.center().y - 9.0,
            ),
            vec2(key.size().x + 10.0, 18.0),
        );
        p.rect(
            cap,
            CornerRadius::same(4),
            ink::raise(),
            Stroke::new(1.0, ink::edge()),
            StrokeKind::Inside,
        );
        p.galley(cap.center() - key.size() / 2.0, key, ink::dim());
        let text_rect = Rect::from_min_max(
            pos2(search.left() + 28.0, search.center().y - 8.0),
            pos2(cap.left() - 6.0, search.center().y + 9.0),
        );
        let field = ui
            .scope_builder(
                egui::UiBuilder::new()
                    .max_rect(text_rect)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
                |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.search)
                            .id(ui.make_persistent_id("main-search"))
                            .frame(egui::Frame::NONE)
                            .margin(egui::Margin::ZERO)
                            .font(ink::sans(13.0))
                            .text_color(ink::ink())
                            .hint_text(
                                egui::RichText::new(
                                    "Find a download, or type a link and press Enter",
                                )
                                .color(ink::dim()),
                            )
                            .desired_width(text_rect.width()),
                    )
                },
            )
            .inner;
        // Escape in the box clears it, and the list's filter with it (egui takes the focus away).
        if (field.has_focus() || field.lost_focus())
            && ui.input(|i| i.key_pressed(egui::Key::Escape))
        {
            self.search.clear();
        }
        // A link typed or pasted into the box, then Enter, is downloaded, not searched for. A
        // paste alone only fills the box.
        let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if entered && super::is_link(self.search.trim()) {
            let link = std::mem::take(&mut self.search).trim().to_owned();
            field.surrender_focus();
            self.dropped(vec![link], ui.ctx());
        }
        if std::mem::take(&mut self.focus_search)
            || ui.input_mut(|i| {
                i.consume_key(egui::Modifiers::COMMAND, egui::Key::K)
                    || i.consume_key(egui::Modifiers::COMMAND, egui::Key::F)
            })
        {
            field.request_focus();
        }
        // Add link, right of the box: the clipboard's links, else the box to paste into.
        let add = Rect::from_min_size(
            pos2(search.right() + 8.0, search.center().y - 14.0),
            vec2(84.0, 28.0),
        );
        let b = ui
            .scope_builder(egui::UiBuilder::new().max_rect(add), |ui| {
                ink::button_sized(ui, "Add link", Look::Accent, add.width(), add.height())
            })
            .inner
            .on_hover_text("Add the links in the clipboard");
        if b.clicked() {
            *chosen = Some((Cmd::AddLink, None));
        }
        // Open from the box's focus until a click elsewhere: a click on a command takes the
        // focus from the box before it counts as one.
        let open_key = egui::Id::unique("main-commands-open");
        let mut open =
            field.has_focus() || ui.data(|d| d.get_temp::<bool>(open_key)).unwrap_or(false);
        if open {
            let words = self.search.trim().to_lowercase();
            let queue = &self.queues[0];
            let matching: Vec<(&str, &str, Cmd)> = COMMANDS
                .into_iter()
                // Of the queue's two, the one that does something now.
                .filter(|(_, _, c)| match c {
                    Cmd::StartQueue(_) => !queue.running && !queue.items.is_empty(),
                    Cmd::StopQueue(_) => queue.running,
                    _ => true,
                })
                .filter(|(_, l, _)| words.is_empty() || l.to_lowercase().contains(&words))
                .collect();
            // Enter only searches, unless the arrows picked a command: a file's name must not
            // stop the downloads or quit the app.
            let at_key = egui::Id::unique("main-commands-at");
            let (before, mut at): (String, Option<usize>) =
                ui.data(|d| d.get_temp(at_key)).unwrap_or_default();
            if before != words {
                at = None;
            }
            let (down, up) = ui.input(|i| {
                (
                    i.key_pressed(egui::Key::ArrowDown),
                    i.key_pressed(egui::Key::ArrowUp),
                )
            });
            let last = matching.len().checked_sub(1);
            if let Some(last) = last {
                if down {
                    at = Some(at.map_or(0, |n| (n + 1).min(last)));
                } else if up {
                    at = at.and_then(|n| n.checked_sub(1));
                }
                at = at.map(|n| n.min(last));
            }
            ui.data_mut(|d| d.insert_temp(at_key, (words.clone(), at)));
            let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let mut picked = None;
            if enter {
                picked = at.and_then(|n| matching.get(n)).map(|(_, _, c)| *c);
                open = false;
            }
            let mut over = field.contains_pointer();
            if !matching.is_empty() {
                let room = ui.ctx().content_rect().bottom() - search.bottom() - 40.0;
                let area = egui::Area::new(egui::Id::unique("main-commands"))
                    .order(egui::Order::Foreground)
                    .fixed_pos(pos2(search.left(), search.bottom() + 4.0))
                    // All of the commands at once where the window is high enough.
                    .default_height(room + 40.0)
                    .show(ui.ctx(), |ui| {
                        ink::style(ui);
                        egui::Frame::new()
                            .fill(ink::raise())
                            .stroke(Stroke::new(1.0, ink::edge()))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(egui::Margin::same(4))
                            .show(ui, |ui| {
                                ui.set_width(search.width() - 8.0);
                                egui::ScrollArea::vertical()
                                    .max_height(room)
                                    .show(ui, |ui| {
                                        let mut under = "";
                                        for (n, (group, label, c)) in matching.iter().enumerate() {
                                            if *group != under {
                                                under = group;
                                                ui.add_space(4.0);
                                                ink::caps(ui, group);
                                            }
                                            let w = ui.available_width();
                                            let row = ink::nav(ui, label, w);
                                            if at == Some(n) {
                                                ui.painter().rect_stroke(
                                                    row.rect,
                                                    CornerRadius::same(6),
                                                    Stroke::new(1.0, ink::amber()),
                                                    StrokeKind::Inside,
                                                );
                                                if down || up {
                                                    row.scroll_to_me(None);
                                                }
                                            }
                                            if row.clicked() {
                                                picked = Some(*c);
                                                open = false;
                                            }
                                        }
                                    });
                            });
                    });
                over |= area.response.contains_pointer();
            }
            if let Some(c) = picked {
                *chosen = Some((c, None));
                self.search.clear();
                field.surrender_focus();
            }
            if ui.input(|i| i.key_pressed(egui::Key::Escape) || (i.pointer.any_pressed() && !over))
            {
                open = false;
            }
        }
        ui.data_mut(|d| d.insert_temp(open_key, open));
        if let Some(hwnd) = self.frame {
            let ppp = ui.ctx().pixels_per_point();
            let px = |rc: Rect| {
                [rc.left(), rc.top(), rc.right(), rc.bottom()].map(|v| (v * ppp).round() as i32)
            };
            crate::win32::set_caption_hits(
                hwnd,
                crate::win32::CaptionHits {
                    strip_h: (r.bottom() * ppp).round() as i32,
                    icon: [0; 4],
                    buttons: [menu, search, add]
                        .into_iter()
                        .chain(window_buttons)
                        .map(px)
                        .collect(),
                    max_button: None,
                },
            );
        }
    }

    fn scope(&self, ui: &mut Ui, r: Rect, chosen: &mut Option<(Cmd, Option<u64>)>) {
        let p = ui.painter().clone();
        p.rect_filled(r, 0.0, ink::scope());
        p.hline(r.x_range(), r.bottom(), Stroke::new(1.0, ink::edge()));
        let total: f64 = self.items.iter().map(Item::rate).sum();

        // The readout: the number, its unit small beside it.
        let left = r.left() + 16.0;
        let text = model::rate(total);
        let (number, unit) = text.rsplit_once(' ').unwrap_or((&text, ""));
        let number = if total > 0.0 { number } else { "0" };
        let live = self.items.iter().any(|i| i.live.is_some());
        let color = if live { ink::amber() } else { ink::ink() };
        let g = p.layout_no_wrap(number.to_owned(), ink::display(30.0), color);
        let w = g.size().x;
        let top = r.top() + 6.0;
        let base = top + g.size().y;
        p.galley(pos2(left - 1.0, top), g, color);
        p.text(
            pos2(left + w + 5.0, base - 6.0),
            Align2::LEFT_BOTTOM,
            unit,
            ink::sans(12.0),
            ink::mute(),
        );

        // The speed limit for all downloads, small under the readout: a click turns it on or
        // off, a right-click opens its settings.
        let limited = self.settings.global_limit_on;
        let (text, color) = if limited {
            (limit_text(self.settings.global_limit_kb), ink::amber())
        } else {
            ("No limit".to_owned(), ink::dim())
        };
        let hit = p.text(
            pos2(left, r.bottom() - 6.0),
            Align2::LEFT_BOTTOM,
            text,
            ink::num(10.0),
            color,
        );
        let b = ui
            .interact(
                hit.expand2(vec2(4.0, 3.0)),
                egui::Id::unique("main-limiter"),
                Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Click: speed limit on or off. Right-click: its settings.");
        b.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::CheckBox, true, limited, "Speed limit")
        });
        if b.hovered() {
            p.hline(hit.x_range(), hit.bottom() + 1.0, Stroke::new(1.0, color));
        }
        if b.clicked() {
            *chosen = Some((
                if limited {
                    Cmd::LimiterOff
                } else {
                    Cmd::LimiterOn
                },
                None,
            ));
        }
        if b.secondary_clicked() {
            *chosen = Some((Cmd::LimiterSettings, None));
        }

        // How many run and wait.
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
        let stats: Vec<(&str, usize)> = [("Running", running), ("Queued", queued)]
            .into_iter()
            .collect();
        let cell = 76.0;
        let stats_left = r.right() - 12.0 - cell * stats.len() as f32;
        for (k, (label, n)) in stats.iter().enumerate() {
            let x = stats_left + k as f32 * cell;
            p.vline(
                x,
                (r.top() + 14.0)..=(r.bottom() - 14.0),
                Stroke::new(1.0, ink::edge()),
            );
            p.text(
                pos2(x + 12.0, r.top() + 18.0),
                Align2::LEFT_CENTER,
                label.to_uppercase(),
                ink::semi(9.5),
                ink::dim(),
            );
            p.text(
                pos2(x + 12.0, r.bottom() - 10.0),
                Align2::LEFT_BOTTOM,
                n.to_string(),
                ink::display(20.0),
                ink::ink(),
            );
        }

        // The trace, from a minute ago to now, between the readout and the stats.
        let plot = Rect::from_min_max(
            pos2(r.left() + 190.0, r.top() + 10.0),
            pos2(stats_left - 16.0, r.bottom() - 10.0),
        );
        if plot.width() < 80.0 {
            return;
        }
        dashed(&p, plot.left(), plot.right(), plot.top());
        p.hline(plot.x_range(), plot.bottom(), Stroke::new(1.0, ink::edge()));
        let most = self.trace.iter().copied().fold(0.0f32, f32::max);
        let n = self.trace.len();
        let step = plot.width() / (TRACE_LEN - 1) as f32;
        let pts: Vec<Pos2> = self
            .trace
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let x = plot.right() - (n - 1 - i) as f32 * step;
                let h = if most > 0.0 { v / most } else { 0.0 };
                pos2(x, plot.bottom() - h * (plot.height() - 2.0))
            })
            .collect();
        if pts.len() > 1 {
            // Under the line, amber fading to nothing at the bottom.
            let mut mesh = egui::Mesh::default();
            for w in pts.windows(2) {
                let i = mesh.vertices.len() as u32;
                mesh.colored_vertex(w[0], ink::amber_a(60));
                mesh.colored_vertex(w[1], ink::amber_a(60));
                mesh.colored_vertex(pos2(w[1].x, plot.bottom()), ink::amber_a(0));
                mesh.colored_vertex(pos2(w[0].x, plot.bottom()), ink::amber_a(0));
                mesh.add_triangle(i, i + 1, i + 2);
                mesh.add_triangle(i, i + 2, i + 3);
            }
            p.add(egui::Shape::mesh(mesh));
            let last = *pts.last().expect("two points");
            p.add(egui::Shape::line(pts, Stroke::new(1.3, ink::amber())));
            p.circle_filled(last, 5.0, ink::amber_a(50));
            p.circle_filled(last, 2.5, ink::amber());
        }
        if most > 0.0 {
            p.text(
                pos2(plot.right() - 4.0, plot.top() + 2.0),
                Align2::RIGHT_TOP,
                format!("peak {rate}", rate = model::rate(f64::from(most))),
                ink::num(10.0),
                ink::dim(),
            );
        }
    }

    /// What the queue does when it is done ([`QUEUE_ENDS`]).
    pub(super) fn queue_end(&self) -> usize {
        let sch = &self.queues[0].schedule;
        if sch.turn_off == Some(crate::queue::TurnOff::ShutDown) {
            3
        } else if sch.turn_off.is_some() {
            2
        } else if sch.exit_when_done {
            1
        } else {
            0
        }
    }

    pub(super) fn set_queue_end(&mut self, at: usize) {
        let sch = &mut self.queues[0].schedule;
        sch.exit_when_done = at == 1;
        sch.turn_off = match at {
            2 => Some(crate::queue::TurnOff::Sleep),
            3 => Some(crate::queue::TurnOff::ShutDown),
            _ => None,
        };
        self.dirty = true;
    }

    /// The views, as filter chips from `at`; each counts the downloads of the type filter's
    /// kind.
    fn filters(&mut self, ui: &mut Ui) {
        let views = [
            (View::All, "All"),
            (View::Unfinished, "Unfinished"),
            (View::Finished, "Finished"),
            (View::Queue(0), "Queue"),
        ];
        for (v, label) in views {
            let n = self
                .items
                .iter()
                .filter(|i| self.in_view(v, i) && self.of_type(i))
                .count();
            if matches!(v, View::Queue(_)) && n == 0 && self.view != v {
                continue;
            }
            if ink::chip(ui, label, &n.to_string(), self.view == v).clicked() {
                self.view = v;
                self.dirty = true;
            }
        }
    }

    /// The queue's line in `r`: how many wait, what happens when all are done, start or stop.
    fn queue_line(&mut self, ui: &mut Ui, r: Rect, chosen: &mut Option<(Cmd, Option<u64>)>) {
        ui.painter().rect(
            r,
            CornerRadius::same(8),
            ink::panel(),
            Stroke::new(1.0, ink::edge()),
            StrokeKind::Inside,
        );
        let waiting = self.queues[0]
            .items
            .iter()
            .filter(|id| {
                self.items
                    .iter()
                    .any(|i| i.id == **id && i.status != Status::Complete)
            })
            .count();
        let inner = r.shrink2(vec2(10.0, 0.0));
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(inner)
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
            |ui| {
                let running = self.queues[0].running;
                let (label, cmd) = if running {
                    ("Stop queue", Cmd::StopQueue(0))
                } else {
                    ("Start queue", Cmd::StartQueue(0))
                };
                let look = if running { Look::Plain } else { Look::Accent };
                if ink::button(ui, label, look).clicked() {
                    *chosen = Some((cmd, None));
                }
                // Start later: a fixed delay, or what is pending with its Cancel.
                if let Some(at) = self.queue_delay {
                    if ink::button(ui, "Cancel", Look::Plain).clicked() {
                        *chosen = Some((Cmd::CancelQueueDelay, None));
                    }
                    let left = crate::queue::left(at, crate::clock::now().timestamp());
                    ink::text_line(
                        ui,
                        &format!("Starts in {left}"),
                        ink::sans(12.5),
                        ink::ink(),
                    );
                } else if !running {
                    let mut n = 0;
                    let options: Vec<String> = std::iter::once("Start in…".to_owned())
                        .chain(crate::queue::DELAYS.iter().map(|(l, _)| (*l).to_owned()))
                        .chain(["Custom…".to_owned()])
                        .collect();
                    if ink::select(ui, "queue-start-in", &mut n, &options, 130.0) && n > 0 {
                        *chosen = Some(if n > crate::queue::DELAYS.len() {
                            (Cmd::QueueInCustom, None)
                        } else {
                            (Cmd::QueueIn(n - 1), None)
                        });
                    }
                }
                // How many files the queue downloads at the same time.
                let at_once = self.queues[0].files_at_once.clamp(1, 16);
                let mut k = at_once as usize - 1;
                let counts: Vec<String> = (1..=16).map(|n| format!("{n} at a time")).collect();
                if ink::select(ui, "queue-at-once", &mut k, &counts, 120.0) {
                    *chosen = Some((Cmd::QueueAtOnce(k as u32 + 1), None));
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let s = if waiting == 1 { "file" } else { "files" };
                    ink::text_line(
                        ui,
                        &format!("Queue · {waiting} {s} waiting"),
                        ink::sans(12.5),
                        ink::mute(),
                    );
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
        let inner = r.shrink2(vec2(14.0, 0.0));
        let top = Rect::from_min_size(inner.min, vec2(inner.width(), 46.0));
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(top)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
            |ui| self.filters(ui),
        );
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(top)
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
            |ui| {
                // Short where the chips leave little room.
                let clear = if top.width() < 600.0 {
                    "Clear"
                } else {
                    "Clear finished"
                };
                let any_done = self.items.iter().any(|i| i.status == Status::Complete);
                ui.add_enabled_ui(any_done, |ui| {
                    if ink::button(ui, clear, Look::Plain)
                        .on_hover_text("Finished downloads off the list; their files stay")
                        .clicked()
                    {
                        *chosen = Some((Cmd::ClearFinished, None));
                    }
                });
                let can_stop = self.can_stop_all();
                ui.add_enabled_ui(can_stop, |ui| {
                    if ink::button(ui, "Stop all", Look::Plain).clicked() {
                        *chosen = Some((Cmd::StopAll, None));
                    }
                });
                let resumable = self.items.iter().any(|i| i.can_start());
                ui.add_enabled_ui(resumable, |ui| {
                    if ink::button(ui, "Resume all", Look::Plain).clicked() {
                        *chosen = Some((Cmd::ResumeAll, None));
                    }
                });
            },
        );
        // The queue's line, once something waits in the queue.
        let mut under = top.bottom();
        if !self.queues[0].items.is_empty() {
            let line = Rect::from_min_size(pos2(inner.left(), under), vec2(inner.width(), 38.0));
            self.queue_line(ui, line, chosen);
            under = line.bottom() + 6.0;
        }
        // The columns' heads.
        let head = Rect::from_min_size(pos2(inner.left(), under), vec2(inner.width(), 22.0));
        let cols = columns(head);
        // The columns' heads sort the list: up, down, then the order of addition again.
        let mut heads = vec![
            (0, cols.name, "File", Align2::LEFT_CENTER),
            (3, cols.pct, "Done", Align2::RIGHT_CENTER),
            (5, cols.speed, "Speed", Align2::RIGHT_CENTER),
            (4, cols.left, "Left", Align2::RIGHT_CENTER),
        ];
        if let Some((added, finished)) = cols.dates {
            heads.push((list::ADDED, added, "Added", Align2::RIGHT_CENTER));
            heads.push((list::FINISHED, finished, "Finished", Align2::RIGHT_CENTER));
        }
        // The type filter beside the File head, where the row has room at any width.
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(Rect::from_center_size(
                    pos2(cols.name + 44.0 + 56.0, head.center().y),
                    vec2(112.0, head.height() - 2.0),
                ))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
            |ui| {
                ink::style(ui);
                // Inside the head row, clear of the line under it.
                ui.spacing_mut().interact_size.y = head.height() - 4.0;
                ui.spacing_mut().button_padding.y = 1.0;
                let types = crate::fileicons::FILE_TYPES.map(str::to_owned);
                ink::select(ui, "file-type", &mut self.file_type, &types, 96.0);
            },
        );
        for (col, x, label, align) in heads {
            let asc = self.list.sort.filter(|s| s.0 == col).map(|s| s.1);
            let font = ink::semi(10.5);
            let g = ui
                .painter()
                .layout_no_wrap(label.to_uppercase(), font, ink::mute());
            let at = align.anchor_size(pos2(x, head.center().y), g.size());
            let hit = at.expand2(vec2(10.0, 5.0));
            let resp = ui
                .interact(hit, egui::Id::unique(("sort", col)), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
            let color = if asc.is_some() {
                ink::amber()
            } else if resp.hovered() {
                ink::ink()
            } else {
                ink::mute()
            };
            // The letters' own middle, not their line's; the text is drawn on a whole pixel.
            let mid = at.min.y.round() + g.mesh_bounds.center().y.round() - 0.5;
            let p = ui.painter();
            p.galley_with_override_text_color(at.min, g, color);
            if let Some(asc) = asc {
                // An arrow left of the label, pointing the way the values grow.
                let c = pos2(at.left() - 8.0, mid);
                // As tall as the letters.
                let tip = if asc { -3.5 } else { 3.5 };
                p.add(egui::Shape::convex_polygon(
                    vec![
                        c + vec2(0.0, tip),
                        c + vec2(4.0, -tip),
                        c + vec2(-4.0, -tip),
                    ],
                    color,
                    Stroke::NONE,
                ));
            }
            if resp.clicked() {
                self.list.sort = next_sort(self.list.sort, col);
                self.dirty = true;
            }
        }
        let p = ui.painter();
        p.hline(head.x_range(), head.bottom(), Stroke::new(1.0, ink::edge()));
        let body = Rect::from_min_max(pos2(r.left(), head.bottom()), r.max);
        ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
            if rows.is_empty() {
                let searching = !self.search.trim().is_empty();
                let (heading, line) = if searching {
                    ("Nothing matches", "No download's name has these words.")
                } else if self.file_type != 0 {
                    ("Nothing matches", "No download here is of this type.")
                } else {
                    (
                        "No downloads yet",
                        "Downloads you start in the browser land here.",
                    )
                };
                empty_state(ui.painter(), body, heading, line);
                if ui
                    .interact(body, egui::Id::unique("list-blank"), Sense::click())
                    .secondary_clicked()
                    && let Some(at) = ui.ctx().pointer_interact_pos()
                {
                    self.open_popup(Popup::Item(None), at);
                }
                return;
            }
            // The blank space under the rows, and between them: made before the rows, so a row
            // takes its own clicks.
            if ui
                .interact(body, egui::Id::unique("list-blank"), Sense::click())
                .secondary_clicked()
                && let Some(at) = ui.ctx().pointer_interact_pos()
            {
                self.open_popup(Popup::Item(None), at);
            }
            egui::ScrollArea::vertical()
                .id_salt("main-list")
                .auto_shrink([false, false])
                .show_rows(ui, ROW_H, rows.len(), |ui, range| {
                    for k in range {
                        let row = &rows[k];
                        let (rect, resp) = ui.allocate_exact_size(
                            vec2(ui.available_width(), ROW_H),
                            Sense::click_and_drag(),
                        );
                        // Ends where the column heads do, the scroll bar right of it.
                        let rect = Rect::from_min_max(
                            rect.min + vec2(6.0, 1.0),
                            pos2(inner.right(), rect.bottom() - 1.0),
                        );
                        let on = self.selection.contains(row.id);
                        paint_row(ui, rect, row, on, resp.hovered());
                        // The row's own menu, behind its three dots.
                        let dots = Rect::from_center_size(
                            pos2(rect.right() - 16.0, rect.center().y),
                            vec2(26.0, 26.0),
                        );
                        let more = ui.interact(
                            dots,
                            egui::Id::unique(("row-more", row.id)),
                            Sense::click(),
                        );
                        more.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::Role::Button, true, "More actions")
                        });
                        if more.hovered() {
                            ui.painter()
                                .rect_filled(dots, CornerRadius::same(6), ink::raise());
                        }
                        for dx in [-5.0, 0.0, 5.0] {
                            ui.painter().circle_filled(
                                dots.center() + vec2(dx, 0.0),
                                1.5,
                                ink::mute(),
                            );
                        }
                        if more.clicked() {
                            if !on {
                                self.selection.set(row.id);
                            }
                            self.open_popup(Popup::More(row.id), dots.left_bottom());
                        }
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
        ui.painter().rect_filled(r, 0.0, ink::panel());
        let Some(s) = sel else {
            let p = ui.painter();
            let c = r.center() - vec2(0.0, 18.0);
            p.circle_stroke(c, 16.0, Stroke::new(1.0, ink::edge()));
            p.circle_stroke(c, 9.0, Stroke::new(1.0, ink::edge()));
            p.circle_filled(c, 2.5, ink::dim());
            p.text(
                r.center() + vec2(0.0, 14.0),
                Align2::CENTER_CENTER,
                "Select a download to see it here",
                ink::sans(12.0),
                ink::dim(),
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
        let of = it.size.map(|z| format!("of {size}", size = model::size(z)));
        let facts = facts_of(it, self.limit_of(it));
        // A failure's whole reason, and what can get it going again.
        let error = s
            .failed
            .then(|| sentence_start(&it.error.clone().unwrap_or_else(|| it.status_text())));
        let (web_page, refresh) = (it.got_web_page(), it.torrent.is_none());
        let (recording, endless) = (it.live_state(), it.endless());
        // A torrent's files as the session last read them; one not in it now, from its kept
        // .torrent, read beside the window, ticked as chosen (None: not known yet).
        let files = it.torrent.as_ref().map(|t| {
            self.torrent_host
                .get()
                .and_then(|session| crate::torrents::files_of(&session, &t.hash))
                .or_else(|| {
                    let key = (
                        t.hash.clone(),
                        t.folder.clone(),
                        it.status == Status::Complete,
                    );
                    let mut rows = self
                        .torrent_disk_files
                        .get(
                            &key,
                            std::time::Duration::from_secs(30),
                            std::time::Duration::ZERO,
                            Some(ui.ctx()),
                            |(hash, folder, done)| {
                                crate::torrentfiles::rows_on_disk(hash, None, folder, *done)
                            },
                        )
                        .flatten()?;
                    for row in &mut rows {
                        row.2 = t.files.as_ref().is_none_or(|c| c.contains(&row.0));
                    }
                    Some(rows)
                })
        });
        let own_limit = it
            .speed_limit
            .map_or("No limit".to_owned(), model::own_limit_text);
        let mut limit_at = None;
        let mut choose: Option<(Vec<usize>, bool, u64)> = None;
        let bar = Rect::from_min_max(pos2(r.left(), r.bottom() - 80.0), r.max);
        let top = Rect::from_min_max(r.min, pos2(r.right(), bar.top()));
        ui.scope_builder(egui::UiBuilder::new().max_rect(top.shrink(12.0)), |ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            egui::ScrollArea::vertical()
                .id_salt("main-inspector")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(&s.name)
                                .font(ink::semi(13.5))
                                .color(ink::ink()),
                        )
                        .wrap(),
                    );
                    ui.label(
                        egui::RichText::new(host_of(it))
                            .font(ink::sans(11.5))
                            .color(ink::mute()),
                    );
                    ui.add_space(6.0);
                    let done = s.status == Status::Complete;
                    // Not started (an empty pct): its size, when known, and nothing else.
                    let unstarted = !done && s.pct.is_empty();
                    if !(unstarted && it.size.is_none()) {
                        ui.horizontal(|ui| {
                            let color = if s.live { ink::amber() } else { ink::ink() };
                            let big = match it.size {
                                Some(z) if done || unstarted => model::size(z),
                                _ => s.pct.clone(),
                            };
                            ui.label(
                                egui::RichText::new(big)
                                    .font(ink::display(28.0))
                                    .color(color),
                            );
                            if done || unstarted {
                                let word = if unstarted {
                                    "not started"
                                } else if s.gone {
                                    "deleted"
                                } else {
                                    "finished"
                                };
                                ui.label(
                                    egui::RichText::new(word)
                                        .font(ink::num(11.5))
                                        .color(ink::mute()),
                                );
                            } else if let Some(of) = &of {
                                ui.label(
                                    egui::RichText::new(of)
                                        .font(ink::num(11.5))
                                        .color(ink::mute()),
                                );
                            }
                        });
                    }
                    if s.status != Status::Complete
                        && let Some(f) = s.frac
                    {
                        let (bar, resp) =
                            ui.allocate_exact_size(vec2(ui.available_width(), 4.0), Sense::hover());
                        // The same bar for a screen reader (#1406).
                        crate::winui::expose_progress(ui, bar, resp.id, f64::from(f));
                        let p = ui.painter();
                        p.rect_filled(bar, CornerRadius::same(2), ink::raise());
                        let fill = if s.live {
                            ink::amber()
                        } else if s.failed {
                            ink::err()
                        } else {
                            ink::mute()
                        };
                        p.rect_filled(
                            Rect::from_min_size(bar.min, vec2(bar.width() * f, bar.height())),
                            CornerRadius::same(2),
                            fill,
                        );
                        ui.add_space(4.0);
                    }
                    // Its own speed limit, changed with a click: up here, in view without
                    // scrolling past the connections and facts.
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ink::caps(ui, "Speed limit");
                        let b = ink::button_sized(ui, &own_limit, Look::Plain, 0.0, 22.0)
                            .on_hover_text(
                                "This download's own speed limit, under the one for all downloads",
                            );
                        if b.clicked() {
                            limit_at = Some(b.rect.left_bottom() + vec2(0.0, 2.0));
                        }
                    });
                    if !s.lanes.is_empty() {
                        ui.add_space(6.0);
                        ink::caps(ui, "Connections");
                        for (k, part) in s.parts.iter().enumerate() {
                            let (rect, _) = ui.allocate_exact_size(
                                vec2(ui.available_width(), 14.0),
                                Sense::hover(),
                            );
                            let p = ui.painter();
                            p.text(
                                pos2(rect.left(), rect.center().y),
                                Align2::LEFT_CENTER,
                                (k + 1).to_string(),
                                ink::num(11.0),
                                ink::dim(),
                            );
                            let bar = Rect::from_min_max(
                                pos2(rect.left() + 18.0, rect.center().y - 2.0),
                                pos2(rect.right() - 72.0, rect.center().y + 2.0),
                            );
                            p.rect_filled(bar, CornerRadius::same(2), ink::raise());
                            p.rect_filled(
                                Rect::from_min_size(
                                    bar.min,
                                    vec2(bar.width() * part, bar.height()),
                                ),
                                CornerRadius::same(2),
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
                    if let Some(why) = &error {
                        ui.add_space(6.0);
                        ink::caps(ui, "Error");
                        // Whole and wrapped; it can be selected and copied.
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(why)
                                    .font(ink::sans(12.0))
                                    .color(ink::err()),
                            )
                            .wrap()
                            .selectable(true),
                        );
                        ui.add_space(4.0);
                        let w = ui.available_width();
                        // The site sent its page instead of the file (#701): the browser gets
                        // past it, and its download comes back to CDM.
                        if web_page
                            && ink::button_sized(ui, "Open in browser", Look::Plain, w, 26.0)
                                .clicked()
                        {
                            crate::launch::open_page(url.as_str());
                        }
                        if refresh
                            && ink::button_sized(ui, "Refresh address", Look::Plain, w, 26.0)
                                .clicked()
                        {
                            *chosen = Some((Cmd::RefreshAddress, Some(s.id)));
                        }
                    }
                    ui.add_space(8.0);
                    let fact = |ui: &mut Ui, label: &str, value: &str, mono: bool| {
                        ink::caps(ui, label);
                        let text = egui::RichText::new(value)
                            .font(if mono {
                                ink::mono(11.0)
                            } else {
                                ink::sans(12.0)
                            })
                            .color(ink::ink());
                        ui.add(egui::Label::new(text).truncate())
                            .on_hover_text(value);
                        ui.add_space(3.0);
                    };
                    for (label, value) in &facts {
                        fact(ui, label, value, false);
                    }
                    // Here too: a narrow list has no columns for them.
                    if !s.added.is_empty() {
                        fact(ui, "Added", &s.added, false);
                    }
                    if !s.finished.is_empty() {
                        fact(ui, "Finished", &s.finished, false);
                    }
                    fact(ui, "Saved to", &folder, false);
                    fact(ui, "Address", &url, true);
                    if let Some(page) = &page {
                        fact(ui, "From page", page, true);
                    }
                    match &files {
                        Some(Some(files)) => choose = files_list(ui, files),
                        Some(None) => {
                            ui.add_space(4.0);
                            ink::caps(ui, "Files");
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(
                                        "Not known yet: listed once the torrent has its file list.",
                                    )
                                    .font(ink::sans(11.5))
                                    .color(ink::mute()),
                                )
                                .wrap(),
                            );
                        }
                        None => {}
                    }
                });
        });
        if let Some((files, all, size)) = choose {
            self.choose_files(s.id, files, all, size);
        }
        if let Some(at) = limit_at {
            self.open_popup(Popup::Limit(s.id), at);
        }
        // The actions, always in reach at the inspector's foot.
        ui.painter()
            .hline(r.x_range(), bar.top(), Stroke::new(1.0, ink::edge()));
        ui.scope_builder(egui::UiBuilder::new().max_rect(bar.shrink(12.0)), |ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            // A live recording is saved as it stops, and waits while it is (#1780: an endless
            // stream is kept only by its own button).
            use cdm_tools::video::LiveState;
            let (label, cmd) = match s.status {
                _ if s.live && recording.is_some() => ("Stop and save", Cmd::Stop),
                _ if s.live && endless => ("Stop and keep", Cmd::Keep),
                _ if s.live => ("Stop", Cmd::Stop),
                Status::Complete => ("Open", Cmd::Open),
                Status::Error => ("Retry", Cmd::Resume),
                // Never started: nothing to resume.
                _ if self.delays.contains_key(&s.id) => ("Start now", Cmd::Resume),
                _ if s.pct.is_empty() => ("Start", Cmd::Resume),
                _ => ("Resume", Cmd::Resume),
            };
            let delayed = self.delays.contains_key(&s.id);
            let saving = s.live && recording == Some(LiveState::Saving);
            let w = ui.available_width();
            let half = (w - 6.0) / 2.0;
            // Delete pressed: this row asks, where the buttons were.
            if let Some((files, n, at)) = self.armed(ui.ctx()) {
                self.ask_buttons(ui, files, n, at, w);
                return;
            }
            ui.horizontal(|ui| {
                // Nothing to open once the file is gone.
                if s.gone {
                    ui.disable();
                }
                let main = ui.add_enabled_ui(!saving, |ui| {
                    ink::button_sized(ui, label, Look::Accent, half, 28.0).clicked()
                });
                if main.inner {
                    *chosen = Some((cmd, Some(s.id)));
                }
                if delayed {
                    if ink::button_sized(ui, "Cancel delay", Look::Plain, half, 28.0).clicked() {
                        *chosen = Some((Cmd::CancelDelay, Some(s.id)));
                    }
                } else if ink::button_sized(ui, "Open folder", Look::Plain, half, 28.0).clicked() {
                    *chosen = Some((Cmd::OpenFolder, Some(s.id)));
                }
            });
            ui.horizontal(|ui| {
                if ink::button_sized(ui, "Copy address", Look::Plain, half, 28.0).clicked() {
                    ui.ctx().copy_text(url.clone());
                }
                if ink::button_sized(ui, "Delete", Look::Plain, half, 28.0).clicked() {
                    *chosen = Some((Cmd::Remove, Some(s.id)));
                }
            });
        });
    }

    /// The delete question's answers. A file on the disk can be kept (Remove from list) only
    /// when there is a whole one; what an unfinished download left goes with it.
    fn ask_buttons(&mut self, ui: &mut Ui, files: bool, n: usize, at: std::time::Instant, w: f32) {
        let half = (w - 6.0) / 2.0;
        // A double click on Delete must not answer its own question.
        let ready = at.elapsed() > std::time::Duration::from_millis(350);
        if !files {
            let text = if n == 1 {
                "Remove from list".to_owned()
            } else {
                format!("Remove {n} from list")
            };
            let look = if self.armed_has_files() {
                Look::Accent
            } else {
                Look::Danger
            };
            if ink::button_sized(ui, &text, look, w, 28.0).clicked() && ready {
                self.delete_armed(false);
            }
        }
        ui.horizontal(|ui| {
            let offer = files || self.armed_has_files();
            let cancel = if offer { half } else { w };
            if ink::button_sized(ui, "Cancel", Look::Plain, cancel, 28.0).clicked() {
                self.armed_delete = None;
            }
            let text = match (files, n) {
                (true, 1) => "Delete file",
                (true, _) => "Delete files",
                (false, 1) => "Delete file too",
                (false, _) => "Delete files too",
            };
            if offer && ink::button_sized(ui, text, Look::Danger, half, 28.0).clicked() && ready {
                self.delete_armed(true);
            }
        });
    }

    fn footer_bar(
        &mut self,
        ui: &mut Ui,
        r: Rect,
        shown: usize,
        chosen: &mut Option<(Cmd, Option<u64>)>,
    ) {
        let free = self.free_space();
        let p = ui.painter();
        p.rect_filled(r, 0.0, ink::bg());
        p.hline(r.x_range(), r.top(), Stroke::new(1.0, ink::edge()));
        // A dot that says whether anything moves: amber and breathing while it does.
        let live = self.items.iter().any(|i| i.live.is_some());
        let dot = pos2(r.left() + 14.0, r.center().y);
        if live {
            let t = ui.input(|i| i.time) as f32;
            let a = (0.5 + 0.5 * (t * 2.4).sin()) * 70.0;
            p.circle_filled(dot, 5.0, ink::amber_a(a as u8));
            p.circle_filled(dot, 2.5, ink::amber());
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(50));
        } else {
            p.circle_filled(dot, 2.5, ink::dim());
        }
        let mut parts = vec![{
            let n = shown as u64;
            if n == 1 {
                format!("{n} download")
            } else {
                format!("{n} downloads")
            }
        }];
        let selected = self.selection.ids().len() as u64;
        if selected > 0 {
            parts.push(format!("{selected} selected"));
        }
        if self.queues[0].running {
            parts.push("Queue running".to_owned());
        }
        let mut x = dot.x + 12.0;
        for (k, part) in parts.into_iter().enumerate() {
            if k > 0 {
                p.circle_filled(pos2(x + 7.0, r.center().y), 1.2, ink::dim());
                x += 14.0;
            }
            let g = p.layout_no_wrap(part, ink::num(11.0), ink::mute());
            let w = g.size().x;
            p.galley(pos2(x, r.center().y - g.size().y / 2.0), g, ink::mute());
            x += w;
        }
        let mut right = r.right() - 14.0;
        // When all downloads finish, armed: what it will do; a click sets it back to nothing.
        let end = self.queue_end();
        if end != 0 {
            let text = format!("When all finish: {} ×", QUEUE_ENDS[end].to_lowercase());
            let hit = p.text(
                pos2(right, r.center().y),
                Align2::RIGHT_CENTER,
                text,
                ink::num(11.0),
                ink::amber(),
            );
            let b = ui
                .interact(
                    hit.expand2(vec2(4.0, 3.0)),
                    egui::Id::unique("main-all-finish"),
                    Sense::click(),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text("Click: do nothing when all downloads finish");
            b.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, true, "When all downloads finish")
            });
            if b.clicked() {
                *chosen = Some((Cmd::QueueEnd(0), None));
            }
            right = hit.left() - 16.0;
        }
        if let Some((n, left)) = self.can_undo_clear() {
            ui.ctx().request_repaint_after(left);
            let g = p.layout_no_wrap(format!("Cleared {n} · Undo"), ink::semi(11.0), ink::amber());
            let at = Rect::from_min_size(pos2(x + 16.0, r.center().y - g.size().y / 2.0), g.size());
            p.galley(at.min, g, ink::amber());
            let undo = ui
                .interact(at, ui.make_persistent_id("main-undo-clear"), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            undo.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Undo"));
            if undo.clicked() {
                self.undo_clear();
            }
        }
        if let Some(free) = free {
            let drawn = p.text(
                pos2(right, r.center().y),
                Align2::RIGHT_CENTER,
                format!("{size} free", size = model::size(free)),
                ink::num(11.0),
                ink::dim(),
            );
            right = drawn.left() - 16.0;
        }
        if let crate::update::State::Newer(v) = crate::update::state() {
            use crate::update::Install;
            // An installed copy updates itself when this is clicked; another opens the page.
            let installs = crate::update::can_install();
            let (text, color) = match crate::update::install_state() {
                Install::Downloading(Some(f)) => {
                    (format!("Downloading update {:.0}%", f * 100.0), ink::mute())
                }
                Install::Downloading(None) => ("Downloading update...".to_owned(), ink::mute()),
                Install::Started => ("Starting the setup...".to_owned(), ink::mute()),
                Install::Failed(why) => (format!("Update failed: {why}"), ink::err()),
                Install::Idle if installs => (format!("Update to version {v}"), ink::amber()),
                Install::Idle => (format!("Version {v} is available"), ink::amber()),
            };
            let g = p.layout_no_wrap(text, ink::num(11.0), color);
            let at = Rect::from_min_size(
                pos2(right - g.size().x, r.center().y - g.size().y / 2.0),
                g.size(),
            );
            p.galley(at.min, g, color);
            let link = ui
                .interact(at, ui.make_persistent_id("main-update"), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if link.clicked() {
                match crate::update::install_state() {
                    // Started and still here (the wizard cancelled): again.
                    Install::Idle | Install::Started if installs => {
                        crate::update::install(&self.rt, ui.ctx())
                    }
                    Install::Downloading(_) | Install::Started => {}
                    _ => crate::launch::open_page(&crate::update::page()),
                }
            }
        }
    }

    /// The open menu (Popup), in a window of its own so it may reach past the main one.
    fn context_menu(&mut self, ctx: &egui::Context, chosen: &mut Option<(Cmd, Option<u64>)>) {
        let Some((kind, at, serial)) = self.popup else {
            return;
        };
        let (entries, target) = self.popup_entries(kind);
        let id = format!("popup-{serial}");
        match chrome::popup(ctx, MenuKind::Context, &id, at, &entries, &|_| None) {
            PopupResult::Open => {}
            PopupResult::Chosen(c) => {
                *chosen = Some((c, target));
                self.popup = None;
            }
            PopupResult::Dismissed => self.popup = None,
        }
    }

    /// The main window's keys: Delete, Shift+Delete, Enter, Ctrl+A, Ctrl+M / F2.
    fn keys(&mut self, ctx: &egui::Context, ids: &[u64], chosen: &mut Option<(Cmd, Option<u64>)>) {
        if chosen.is_some() || self.popup.is_some() || ctx.memory(|m| m.focused().is_some()) {
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.armed_delete = None;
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

/// The sort after a click on `col`'s head: ascending, descending, none.
fn next_sort(sort: Option<(usize, bool)>, col: usize) -> Option<(usize, bool)> {
    match sort {
        Some((c, true)) if c == col => Some((col, false)),
        Some((c, false)) if c == col => None,
        _ => Some((col, true)),
    }
}

/// Where each column's words go in a row `r` wide.
struct Cols {
    name: f32,
    pct: f32,
    speed: f32,
    left: f32,
    /// Where Added and Finished end, in a row wide enough to keep the names readable.
    dates: Option<(f32, f32)>,
}

fn columns(r: Rect) -> Cols {
    Cols {
        name: r.left() + 42.0,
        pct: r.right() - 240.0,
        speed: r.right() - 142.0,
        left: r.right() - 34.0,
        dates: (r.width() >= DATES_FROM).then(|| (r.right() - 394.0, r.right() - 298.0)),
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
        p.rect_filled(r, CornerRadius::same(6), ink::panel());
    }
    // In the queue: an outline in its own colour, over the selection's.
    if row.queued {
        p.rect_stroke(
            r,
            CornerRadius::same(6),
            Stroke::new(1.5, ink::queue()),
            StrokeKind::Inside,
        );
    }
    let cols = columns(r);
    ink::file_tile(p, pos2(r.left() + 20.0, r.center().y), &row.ext);
    let name_w = cols.dates.map_or(cols.pct - 50.0, |d| d.0 - 80.0) - cols.name;
    if let Some((added, finished)) = cols.dates {
        for (x, text) in [(added, &row.added), (finished, &row.finished)] {
            p.text(
                pos2(x, r.center().y),
                Align2::RIGHT_CENTER,
                text,
                ink::num(11.5),
                ink::mute(),
            );
        }
    }
    let barred =
        row.live && !row.parts.is_empty() || (row.status != Status::Complete && row.frac.is_some());
    let top = if barred {
        r.top() + 12.0
    } else {
        r.top() + 15.0
    };
    let name_color = if row.gone { ink::dim() } else { ink::ink() };
    let g = ink::elide(p, &row.name, ink::semi(13.0), name_color, name_w);
    let wide = g.size().x;
    p.galley(pos2(cols.name, top - g.size().y / 2.0), g, name_color);
    // A file that is gone: its name struck through.
    if row.gone {
        p.hline(
            cols.name..=cols.name + wide,
            top + 1.0,
            Stroke::new(1.0, name_color),
        );
    }
    let color = if row.failed || row.gone {
        ink::err()
    } else if row.status == Status::Complete {
        ink::ok()
    } else {
        ink::mute()
    };
    let g = ink::elide(p, &row.sub, ink::sans(11.5), color, name_w);
    p.galley(pos2(cols.name, top + 16.0 - g.size().y / 2.0), g, color);
    // A strip per connection: each part of the file and how much of it is in.
    if row.live && !row.parts.is_empty() {
        let y = r.bottom() - 4.0;
        let n = row.parts.len().min(16);
        let gap = 2.0;
        let w = ((name_w - gap * (n as f32 - 1.0)) / n as f32).max(2.0);
        for (k, part) in row.parts.iter().take(n).enumerate() {
            let x = cols.name + k as f32 * (w + gap);
            let bar = Rect::from_min_size(pos2(x, y - 1.5), vec2(w, 3.0));
            p.rect_filled(bar, CornerRadius::same(2), ink::raise());
            p.rect_filled(
                Rect::from_min_size(bar.min, vec2(w * part, 3.0)),
                CornerRadius::same(2),
                ink::amber(),
            );
        }
    }
    // Paused, waiting or failed: one thin bar of how much is in.
    if !row.live
        && row.status != Status::Complete
        && let Some(f) = row.frac
    {
        let bar = Rect::from_min_size(pos2(cols.name, r.bottom() - 6.0), vec2(name_w, 2.0));
        p.rect_filled(bar, CornerRadius::same(2), ink::raise());
        p.rect_filled(
            Rect::from_min_size(bar.min, vec2(name_w * f, 2.0)),
            CornerRadius::same(2),
            if row.failed { ink::err() } else { ink::dim() },
        );
    }
    let pct_color = if row.live { ink::amber() } else { ink::mute() };
    if row.gone {
    } else if row.status == Status::Complete {
        // Finished: a check, not a percentage.
        let c = pos2(cols.pct - 6.0, r.center().y);
        p.add(egui::Shape::line(
            vec![
                c + vec2(-4.5, 0.0),
                c + vec2(-1.5, 3.0),
                c + vec2(4.5, -3.5),
            ],
            Stroke::new(1.5, ink::dim()),
        ));
    } else {
        p.text(
            pos2(cols.pct, r.center().y),
            Align2::RIGHT_CENTER,
            &row.pct,
            ink::num(12.0),
            pct_color,
        );
    }
    p.text(
        pos2(cols.speed, r.center().y),
        Align2::RIGHT_CENTER,
        &row.speed,
        ink::num(12.0),
        if row.limited {
            ink::amber()
        } else {
            ink::ink()
        },
    );
    p.text(
        pos2(cols.left, r.center().y),
        Align2::RIGHT_CENTER,
        &row.left,
        ink::num(12.0),
        ink::mute(),
    );
}

/// The app's mark and name: the logo, the name beside it while it ends before `end` (the
/// search box), else the short name, else the logo alone.
fn brand(ui: &Ui, at: Pos2, end: f32) {
    let logo = Rect::from_min_size(at - vec2(0.0, 11.0), vec2(22.0, 22.0));
    egui::Image::new(egui::include_image!("../../assets/icons/app/cdm-48.png")).paint_at(ui, logo);
    let p = ui.painter();
    let left = logo.right() + 9.0;
    let name = ["Custom Download Manager", "CDM"]
        .into_iter()
        .map(|n| p.layout_no_wrap(n.to_owned(), ink::semi(14.0), ink::ink()))
        .find(|g| left + g.size().x <= end);
    if let Some(g) = name {
        p.galley(pos2(left, at.y - g.size().y / 2.0), g, ink::ink());
    }
}

/// The speed limit's words, as typed: "Limit 500 KB/s".
fn limit_text(kb: u64) -> String {
    format!("Limit {}", model::limit_rate(kb.max(1) * 1024))
}

/// A dashed line across a trace, faint.
fn dashed(p: &egui::Painter, from: f32, to: f32, y: f32) {
    let mut x = from;
    while x < to {
        p.hline(
            x..=(x + 3.0).min(to),
            y,
            Stroke::new(1.0, ink::ink().gamma_multiply(0.06)),
        );
        x += 7.0;
    }
}

/// An empty list: a ringed download arrow, its heading and a line under it, in the middle of `r`.
fn empty_state(p: &egui::Painter, r: Rect, heading: &str, line: &str) {
    let c = pos2(r.center().x, r.top() + r.height() * 0.38);
    let radius = 28.0;
    p.circle(c, radius, ink::panel(), Stroke::new(1.0, ink::edge()));
    let arrow = Stroke::new(1.6, ink::mute());
    p.line_segment([c + vec2(0.0, -10.0), c + vec2(0.0, 4.0)], arrow);
    p.add(egui::Shape::line(
        vec![
            c + vec2(-6.0, -2.0),
            c + vec2(0.0, 4.0),
            c + vec2(6.0, -2.0),
        ],
        arrow,
    ));
    p.line_segment([c + vec2(-9.0, 10.0), c + vec2(9.0, 10.0)], arrow);
    p.text(
        pos2(c.x, c.y + radius + 20.0),
        Align2::CENTER_CENTER,
        heading,
        ink::semi(15.0),
        ink::ink(),
    );
    p.text(
        pos2(c.x, c.y + radius + 40.0),
        Align2::CENTER_CENTER,
        line,
        ink::sans(12.5),
        ink::mute(),
    );
}

#[cfg(test)]
mod tests {
    use super::{next_sort, sentence_start, shown, toggled};
    use crate::model::{Item, Status};

    /// A queued download that never started: "Waiting" (with its size when known), no
    /// "0 Bytes", no percentage and no bar; once data came in, both.
    #[test]
    fn an_unstarted_download_says_waiting_and_nothing_more() {
        let url = url::Url::parse("http://127.0.0.1:9/a.zip").unwrap();
        let mut it = Item::new(1, url, std::path::PathBuf::from("a.zip"));
        it.status = Status::Queued;
        let s = shown(&it);
        assert_eq!(
            (s.sub.as_str(), s.pct.as_str(), s.frac),
            ("Waiting", "", None)
        );
        it.size = Some(2048);
        assert_eq!(shown(&it).sub, "Waiting · 2.00 KB");
        it.downloaded = 1024;
        let s = shown(&it);
        assert!(s.sub.starts_with("Waiting · 1"), "{}", s.sub);
        assert_eq!((s.pct.as_str(), s.frac), ("50%", Some(0.5)));
    }

    /// A file ticked out or back in: the files left, whether that is all, their size; the last
    /// one can't go (#39).
    #[test]
    fn a_files_tick_chooses_the_rest_but_never_none() {
        let file = |i: usize, size: u64, on: bool| {
            let entry = cdm_torrent::FileEntry {
                path: format!("{i}.bin").into(),
                size,
                padding: false,
            };
            (i, entry, on, 0)
        };
        let files = [file(0, 10, true), file(2, 20, true), file(3, 40, false)];
        assert_eq!(toggled(&files, 0), Some((vec![2], false, 20)));
        assert_eq!(toggled(&files, 2), Some((vec![0, 2, 3], true, 70)));
        let one = [file(0, 10, true), file(1, 5, false)];
        assert_eq!(toggled(&one, 0), None);
    }

    #[test]
    fn a_reason_starts_as_a_sentence() {
        assert_eq!(sentence_start("the server said 404"), "The server said 404");
        assert_eq!(sentence_start(""), "");
    }

    #[test]
    fn a_head_goes_up_down_then_back() {
        let up = next_sort(None, 0);
        assert_eq!(up, Some((0, true)));
        let down = next_sort(up, 0);
        assert_eq!(down, Some((0, false)));
        assert_eq!(next_sort(down, 0), None);
        assert_eq!(next_sort(down, 5), Some((5, true)));
    }
}

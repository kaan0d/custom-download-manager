//! The main window in the instrument panel look (ink.rs): a menu bar with the search box
//! (it also runs commands), a toolbar with the total speed's trace over the last minute, the
//! downloads as a table under their filters (and the queue's line), and a footer. A download's
//! own window opens on a double-click.

use crate::dialogs;
use egui::{Align2, CornerRadius, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use super::{App, Cmd, Popup, View};
use crate::chrome::{self, MenuKind, PopupResult};
use crate::ink::{self, Look};
use crate::list;
use crate::model::{self, Item, Status};
use crate::winui::caption::{self, CaptionButton};

const HEADER_H: f32 = 40.0;
const TOOLBAR_H: f32 = 42.0;
/// The row under the toolbar that asks for a custom delay or speed limit.
const QUICK_H: f32 = 36.0;
/// The menu bar's menus, in the order of `App::bar_entries`.
/// Options is no menu: it opens its window.
pub(super) const BAR: [&str; 5] = ["File", "Tasks", "Tools", "Options", "Help"];
const OPTIONS_AT: usize = 3;
const FOOTER_H: f32 = 30.0;
const ROW_H: f32 = 38.0;
/// The column titles' height.
const HEAD_H: f32 = 34.0;
/// The narrowest list that has the Added column.
const DATES_FROM: f32 = 820.0;
/// The seconds of total speed the trace shows.
pub(super) const TRACE_LEN: usize = 60;

const ADD_LINK: ink::Glyph = ink::glyph!(
    "link",
    r#"<path d="m11 6 1.5-1.5a5 5 0 0 1 8.415 3.51A5 5 0 0 1 19.5 11.5L18 13"/><path d="m13 18-1.5 1.5a5 5 0 0 1-8.415-3.51A5 5 0 0 1 4.5 12.5L6 11"/><path d="m9 15 6-6"/>"#
);
const RESUME: ink::Glyph = ink::glyph!(
    "play",
    r#"<path d="M5 5a2 2 0 0 1 3.008-1.728l11.997 6.998a2 2 0 0 1 .003 3.458l-12 7A2 2 0 0 1 5 19z"/>"#
);
const STOP: ink::Glyph = ink::glyph!(
    "square",
    r#"<rect width="18" height="18" x="3" y="3" rx="2"/>"#
);
const START_QUEUE: ink::Glyph = ink::glyph!(
    "list-start",
    r#"<path d="M3 5h6"/><path d="M3 12h13"/><path d="M3 19h13"/><path d="m16 8-3-3 3-3"/><path d="M21 19V7a2 2 0 0 0-2-2h-6"/>"#
);
const STOP_QUEUE: ink::Glyph = ink::glyph!(
    "list-x",
    r#"<path d="M16 5H3"/><path d="M11 12H3"/><path d="M16 19H3"/><path d="m15.5 9.5 5 5"/><path d="m20.5 9.5-5 5"/>"#
);

/// What the search box runs when its words match, under their headings: what is done now.
/// The menu bar has the app's own switches and Exit.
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

/// A download as a row and the download window show it, read once a frame.
pub(super) struct Shown {
    pub(super) id: u64,
    ext: String,
    pub(super) name: String,
    sub: String,
    pub(super) failed: bool,
    pub(super) status: Status,
    pub(super) live: bool,
    /// Finished, and its file no longer at its place.
    pub(super) gone: bool,
    pub(super) pct: String,
    /// Its host (a torrent: "Torrent"), its size as the Size column shows it, and its state in
    /// a word for the Status column.
    host: String,
    size_text: String,
    state: String,
    /// How much of it is in, when its size is known.
    pub(super) frac: Option<f32>,
    speed: String,
    /// It has a speed limit of its own: its speed is drawn in another colour.
    limited: bool,
    /// It waits in the queue: its row has an outline.
    queued: bool,
    left: String,
    /// When it was added and when it finished, as shown ("" when not known or not yet).
    pub(super) added: String,
    pub(super) finished: String,
    /// Each connection's part of the file: how much of it is in, 0..=1.
    pub(super) parts: Vec<f32>,
    /// Each connection's speed, bytes a second.
    pub(super) lanes: Vec<u64>,
}

fn host_of(it: &Item) -> String {
    if it.torrent.is_some() {
        return "Torrent".to_owned();
    }
    it.url.host_str().unwrap_or_default().to_owned()
}

pub(super) fn shown(it: &Item) -> Shown {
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
        host: host_of(it),
        size_text: it.size.map_or(String::new(), model::size),
        state: match it.status {
            _ if live => "Downloading",
            Status::Complete => "Finished",
            Status::Error => "Failed",
            Status::Queued => "Waiting",
            _ => "Paused",
        }
        .to_owned(),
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

/// What the download window says of `it` beyond its name, size and places: how it runs (its status,
/// its speed with the limit that holds it: its own, or the one for all downloads, `limit` in
/// bytes/s, when tighter; and the time left), whether it can
/// resume, why yt-dlp downloads it, and what a torrent shared.
pub(super) fn facts_of(it: &Item, limit: Option<u64>) -> Vec<(&'static str, String)> {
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
pub(super) fn sentence_start(s: &str) -> String {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    first.to_uppercase().chain(chars).collect()
}

/// A torrent's files in the download window: a box to tick each in or out (#39), its name and how much
/// of it is there. The choice made this frame ([`toggled`]).
pub(super) fn files_list(
    ui: &mut Ui,
    files: &[crate::torrents::FileRow],
) -> Option<(Vec<usize>, bool, u64)> {
    ui.add_space(4.0);
    ink::caps(ui, &format!("Files · {n}", n = files.len()));
    let mut clicked = None;
    for (k, (_, f, on, done)) in files.iter().enumerate() {
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
        let name = f.path.display().to_string();
        let tick = if *on { ink::Tick::On } else { ink::Tick::Off };
        let at = pos2(rect.left(), rect.center().y - 7.0);
        if ink::row_check(ui, ui.painter(), at, tick, &name, ("download-file", k)) {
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
        let toolbar = Rect::from_min_size(
            pos2(full.left(), header.bottom()),
            vec2(full.width(), TOOLBAR_H),
        );
        self.toolbar(ui, toolbar, &mut chosen);
        let foot = Rect::from_min_max(pos2(full.left(), full.bottom() - FOOTER_H), full.max);
        // A custom speed limit or start time is asked for in a row under the toolbar.
        let quick = self.quick_kind();
        let quick_h = if quick.is_some() { QUICK_H } else { 0.0 };
        let body = Rect::from_min_max(
            pos2(full.left(), toolbar.bottom() + quick_h),
            pos2(full.right(), foot.top()),
        );
        if let Some(start_in) = quick {
            let strip = Rect::from_min_size(
                pos2(full.left(), toolbar.bottom()),
                vec2(full.width(), quick_h),
            );
            self.quick_bar(ui, strip, start_in);
        }
        let list = body;

        let mut rows: Vec<Shown> = self.shown_items().into_iter().map(shown).collect();
        // A delayed start says when, in place of Waiting or Paused.
        let now = crate::clock::now().timestamp();
        for r in &mut rows {
            r.queued = r.status != Status::Complete && self.queues[0].items.contains(&r.id);
            if let Some(at) = self.delays.get(&r.id) {
                let rest = r.sub.split_once(" · ").map(|(_, s)| s.to_owned());
                let when = format!("Starts in {}", crate::queue::left(*at, now));
                r.sub = rest.map_or(when.clone(), |s| format!("{when} · {s}"));
                r.state = when;
            }
        }
        self.mark_gone(&ctx, &mut rows);
        let ids: Vec<u64> = rows.iter().map(|r| r.id).collect();
        self.selection.retain(&ids);

        self.list_pane(ui, list, &rows, &ids, &mut chosen);
        self.footer_bar(ui, foot, &mut chosen);

        // Something droppable over the window: the list is where it goes.
        if self.drops.over() || ctx.input(|i| !i.raw.hovered_files.is_empty()) {
            ui.painter().rect_stroke(
                list.shrink(2.0),
                CornerRadius::ZERO,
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

    /// The row of boxes under the toolbar, if one is asked for: true for Start in's custom
    /// delay, false for a custom speed limit (not the one a download's own window shows).
    fn quick_kind(&self) -> Option<bool> {
        if self.start_later.is_some() {
            Some(true)
        } else if self
            .own_limit
            .as_ref()
            .is_some_and(|o| !matches!(o.ids.as_slice(), [id] if self.details.contains(id)))
        {
            Some(false)
        } else {
            None
        }
    }

    /// The custom delay or speed limit's boxes in `strip`.
    fn quick_bar(&mut self, ui: &mut Ui, strip: Rect, start_in: bool) {
        ui.painter().rect_filled(strip, 0.0, ink::panel());
        ui.painter().hline(
            strip.x_range(),
            strip.bottom(),
            Stroke::new(1.0, ink::edge()),
        );
        let mut delay = dialogs::Outcome::Open;
        let mut limit = dialogs::Outcome::Open;
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(strip.shrink2(vec2(16.0, 6.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
            |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let say = |ui: &mut Ui, text: &str| {
                    ui.label(
                        egui::RichText::new(text)
                            .font(ink::sans(12.5))
                            .color(ink::ink()),
                    );
                };
                if start_in && let Some(d) = &mut self.start_later {
                    say(ui, d.prompt());
                    delay = d.bar(ui);
                } else if let Some(d) = &mut self.own_limit {
                    say(ui, &d.prompt());
                    limit = d.bar(ui);
                }
            },
        );
        match delay {
            dialogs::Outcome::Open => {}
            dialogs::Outcome::Closed => self.start_later = None,
            dialogs::Outcome::Done(secs) => {
                let ids = self.start_later.take().map(|d| d.ids).unwrap_or_default();
                self.delay_secs(ids.is_empty(), &ids, secs);
            }
        }
        match limit {
            dialogs::Outcome::Open => {}
            dialogs::Outcome::Closed => self.own_limit = None,
            dialogs::Outcome::Done(rate) => {
                let ids = self.own_limit.take().map(|d| d.ids).unwrap_or_default();
                self.set_own_limit(&ids, Some(rate));
            }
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
                rows[k].state = word.to_owned();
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
        // The header is the window's title bar: the logo and the menus at its start, the search
        // box, Minimize and Close at its end, the system drags and double-clicks the rest of it.
        let logo =
            Rect::from_min_size(pos2(r.left() + 12.0, r.center().y - 11.0), vec2(22.0, 22.0));
        egui::Image::new(egui::include_image!("../../assets/icons/app/cdm-48.png"))
            .paint_at(ui, logo);
        let mut bar = Vec::new();
        let mut x = logo.right() + 10.0;
        for (n, label) in BAR.into_iter().enumerate() {
            let g = p.layout_no_wrap(label.to_owned(), ink::sans(13.0), ink::ink());
            let rect =
                Rect::from_min_size(pos2(x, r.center().y - 14.0), vec2(g.size().x + 20.0, 28.0));
            let resp = ui.interact(rect, egui::Id::unique(("bar", n)), Sense::click());
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
            let open = matches!(self.popup, Some((Popup::Bar(k), ..)) if k == n);
            let at = rect.center() - g.size() / 2.0;
            if open || resp.hovered() {
                // Flat: an amber line under the word.
                p.hline(
                    at.x..=(at.x + g.size().x),
                    at.y + g.size().y + 1.0,
                    Stroke::new(1.0, ink::amber()),
                );
            }
            p.galley(at, g, ink::ink());
            // Another menu is open: the pointer over this one moves it here.
            let other = matches!(self.popup, Some((Popup::Bar(k), ..)) if k != n);
            if n == OPTIONS_AT {
                if resp.clicked() {
                    *chosen = Some((Cmd::Options, None));
                }
            } else if resp.clicked() && !open || resp.hovered() && other {
                self.open_popup(Popup::Bar(n), rect.left_bottom() + vec2(0.0, 2.0));
            }
            x = rect.right() + 2.0;
            bar.push(rect);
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
        // The search box, right of the menus: it filters the list, and lists the commands its
        // words match.
        let end = window_buttons
            .iter()
            .map(|b| b.left())
            .fold(r.right(), f32::min)
            - 12.0;
        let width = 300.0_f32.min(end - x - 16.0).max(160.0);
        let search = Rect::from_min_size(pos2(end - width, r.center().y - 14.0), vec2(width, 28.0));
        // Painted here, the text box inside it: a magnifier, the words, the key that reaches it.
        let focused = ui.memory(|m| m.has_focus(ui.make_persistent_id("main-search")));
        let p = ui.painter();
        p.hline(
            search.x_range(),
            search.bottom(),
            Stroke::new(1.0, if focused { ink::amber() } else { ink::edge() }),
        );
        let glass = pos2(search.left() + 15.0, search.center().y - 1.0);
        p.circle_stroke(glass, 4.5, Stroke::new(1.3, ink::mute()));
        p.line_segment(
            [glass + vec2(3.3, 3.3), glass + vec2(6.5, 6.5)],
            Stroke::new(1.5, ink::mute()),
        );
        let key = p.layout_no_wrap("Ctrl K".to_owned(), ink::num(10.0), ink::dim());
        let cap = Rect::from_min_size(
            pos2(search.right() - 6.0 - key.size().x, search.center().y - 9.0),
            vec2(key.size().x, 18.0),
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
                            .hint_text(egui::RichText::new("Search").color(ink::dim()))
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
                            .corner_radius(CornerRadius::ZERO)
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
                                                    CornerRadius::ZERO,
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
                    buttons: bar
                        .into_iter()
                        .chain([search])
                        .chain(window_buttons)
                        .map(px)
                        .collect(),
                    max_button: None,
                },
            );
        }
    }

    /// The commands that act on the whole list, as buttons, and the total speed at the end.
    fn toolbar(&mut self, ui: &mut Ui, r: Rect, chosen: &mut Option<(Cmd, Option<u64>)>) {
        let p = ui.painter().clone();
        p.hline(r.x_range(), r.bottom(), Stroke::new(1.0, ink::edge()));
        let y = r.center().y - 15.0;
        let mut x = r.left() + 10.0;
        let resumable = self.items.iter().any(|i| i.can_start());
        let can_stop = self.can_stop_all();
        let queue = &self.queues[0];
        let (queue_icon, queue_label, queue_cmd) = if queue.running {
            (STOP_QUEUE, "Stop queue", Cmd::StopQueue(0))
        } else {
            (START_QUEUE, "Start queue", Cmd::StartQueue(0))
        };
        let queue_on = queue.running || !queue.items.is_empty();
        let buttons = [
            (ADD_LINK, "Add link", true, true, Cmd::AddLink),
            (RESUME, "Resume all", resumable, false, Cmd::ResumeAll),
            (STOP, "Stop all", can_stop, false, Cmd::StopAll),
            (queue_icon, queue_label, queue_on, false, queue_cmd),
        ];
        for (n, (icon, label, enabled, accent, cmd)) in buttons.into_iter().enumerate() {
            if n == 1 {
                p.vline(
                    x + 4.0,
                    (r.top() + 12.0)..=(r.bottom() - 12.0),
                    Stroke::new(1.0, ink::edge()),
                );
                x += 9.0;
            }
            let (b, w) = ink::tool_button(ui, pos2(x, y), icon, label, enabled, accent);
            if b.clicked() {
                *chosen = Some((cmd, None));
            }
            x += w + 2.0;
        }
        // The total speed, as wide as it needs, when the buttons leave room for it.
        let width = 280.0_f32;
        if r.right() - x > width + 16.0 {
            let at =
                Rect::from_min_max(pos2(r.left(), r.top()), pos2(r.right() - 16.0, r.bottom()));
            self.scope(ui, at, chosen);
        }
    }

    /// The total speed, flat, in `r` ending at its right: the number with its unit, a small trace
    /// of the last minute, and the speed limit for all downloads.
    fn scope(&self, ui: &mut Ui, r: Rect, chosen: &mut Option<(Cmd, Option<u64>)>) {
        let p = ui.painter().clone();
        let total: f64 = self.items.iter().map(Item::rate).sum();
        let text = model::rate(total);
        let (number, unit) = text.rsplit_once(' ').unwrap_or((&text, ""));
        let number = if total > 0.0 { number } else { "0" };
        let live = self.items.iter().any(|i| i.live.is_some());
        let color = if live { ink::amber() } else { ink::ink() };
        let limited = self.settings.global_limit_on;
        let (limit, limit_color) = if limited {
            (limit_text(self.settings.global_limit_kb), ink::amber())
        } else {
            ("No limit".to_owned(), ink::dim())
        };
        let num = p.layout_no_wrap(number.to_owned(), ink::display(20.0), color);
        let unit = p.layout_no_wrap(unit.to_owned(), ink::sans(12.0), ink::mute());
        let lim = p.layout_no_wrap(limit, ink::num(11.0), limit_color);
        let plot_w = 96.0;
        let width = num.size().x + 5.0 + unit.size().x + 14.0 + plot_w + 14.0 + lim.size().x;
        let cy = r.center().y;
        let mut x = r.right() - width;
        let num_h = num.size().y;
        let base = cy + num_h / 2.0;
        let unit_h = unit.size().y;
        p.galley(pos2(x, cy - num_h / 2.0), num.clone(), color);
        x += num.size().x + 5.0;
        p.galley(pos2(x, base - unit_h - 4.0), unit.clone(), ink::mute());
        x += unit.size().x + 14.0;

        // The trace, from a minute ago to now.
        let plot = Rect::from_min_size(pos2(x, cy - 9.0), vec2(plot_w, 18.0));
        x += plot_w + 14.0;
        dashed(&p, plot.left(), plot.right(), plot.bottom());
        let most = self.trace.iter().copied().fold(0.0f32, f32::max);
        let n = self.trace.len();
        let step = plot.width() / (TRACE_LEN - 1) as f32;
        let pts: Vec<Pos2> = self
            .trace
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let at = plot.right() - (n - 1 - i) as f32 * step;
                let h = if most > 0.0 { v / most } else { 0.0 };
                pos2(at, plot.bottom() - h * (plot.height() - 2.0))
            })
            .collect();
        if pts.len() > 1 {
            let last = *pts.last().expect("two points");
            p.add(egui::Shape::line(pts, Stroke::new(1.3, ink::amber())));
            p.rect_filled(
                Rect::from_center_size(last, vec2(4.0, 4.0)),
                CornerRadius::ZERO,
                ink::amber(),
            );
        }

        // The speed limit for all downloads: a click turns it on or off, a right-click opens
        // its settings.
        let hit = Rect::from_min_size(pos2(x, cy - lim.size().y / 2.0), lim.size());
        p.galley(hit.min, lim, limit_color);
        let b = ui
            .interact(
                hit.expand2(vec2(4.0, 6.0)),
                egui::Id::unique("main-limiter"),
                Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Click: speed limit on or off. Right-click: its settings.");
        b.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::CheckBox, true, limited, "Speed limit")
        });
        if b.hovered() {
            p.hline(
                hit.x_range(),
                hit.bottom() + 1.0,
                Stroke::new(1.0, limit_color),
            );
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
    /// The queue's line in `r`: how many wait, what happens when all are done, start or stop.
    fn queue_line(&mut self, ui: &mut Ui, r: Rect, chosen: &mut Option<(Cmd, Option<u64>)>) {
        // Flat: a line under it and a bar in the queue's colour at its start.
        ui.painter()
            .hline(r.x_range(), r.bottom(), Stroke::new(1.0, ink::edge()));
        ui.painter().rect_filled(
            Rect::from_min_size(r.min, vec2(3.0, r.height())),
            CornerRadius::ZERO,
            ink::queue(),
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
                if ink::button(ui, label, Look::Plain).clicked() {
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
        // The queue's line, once something waits in the queue.
        let mut under = inner.top() + 6.0;
        if !self.queues[0].items.is_empty() {
            let line = Rect::from_min_size(pos2(inner.left(), under), vec2(inner.width(), 36.0));
            self.queue_line(ui, line, chosen);
            under = line.bottom();
        }
        // The columns' titles, over the rows' own width: they sort the list (up, down, then
        // the order of addition again), and the tick box before them picks all or none.
        let head = Rect::from_min_max(
            pos2(inner.left() + 6.0, under),
            pos2(inner.right(), under + HEAD_H),
        );
        ui.painter()
            .hline(head.x_range(), head.top(), Stroke::new(1.0, ink::edge2()));
        let cols = columns(head);
        // Each title: its key, where it starts (right: where it ends) and its words.
        let mut heads = vec![
            (0, cols.name, false, "Name"),
            (2, cols.size, true, "Size"),
            (3, cols.status, false, "Status"),
            (5, cols.speed, true, "Speed"),
            (4, cols.left, true, "Time left"),
        ];
        if let Some(added) = cols.added {
            heads.push((list::ADDED, added, false, "Added"));
        }
        let picked = !ids.is_empty() && self.selection.ids().len() == ids.len();
        let all = ui.interact(
            Rect::from_center_size(pos2(cols.check, head.center().y), vec2(24.0, 24.0)),
            egui::Id::unique("select-all-ticks"),
            Sense::click(),
        );
        all.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::CheckBox, true, picked, "Select all")
        });
        check_box(
            ui.painter(),
            pos2(cols.check, head.center().y),
            picked,
            all.hovered(),
        );
        if all.clicked() {
            if picked {
                self.selection.retain(&Vec::new());
            } else {
                self.selection.apply(crate::selection::Pick::All, ids);
            }
        }
        for (col, x, right, label) in heads {
            let asc = self.list.sort.filter(|s| s.0 == col).map(|s| s.1);
            let font = ink::semi(11.5);
            let g = ui
                .painter()
                .layout_no_wrap(label.to_owned(), font, ink::mute());
            let side = if right {
                Align2::RIGHT_CENTER
            } else {
                Align2::LEFT_CENTER
            };
            let at = side.anchor_size(pos2(x, head.center().y), g.size());
            let hit = at.expand2(vec2(10.0, 5.0));
            let resp = ui
                .interact(hit, egui::Id::unique(("sort", col)), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
            let color = if asc.is_some() || resp.hovered() {
                ink::ink()
            } else {
                ink::mute()
            };
            // The letters' own middle, not their line's; the text is drawn on a whole pixel.
            let mid = at.min.y.round() + g.mesh_bounds.center().y.round() - 0.5;
            let p = ui.painter();
            p.galley_with_override_text_color(at.min, g, color);
            if let Some(asc) = asc {
                // An arrow right of the label, pointing the way the values grow.
                let c = pos2(at.right() + 9.0, mid);
                let tip = if asc { -3.0 } else { 3.0 };
                p.add(egui::Shape::convex_polygon(
                    vec![
                        c + vec2(0.0, tip),
                        c + vec2(3.5, -tip),
                        c + vec2(-3.5, -tip),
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
                    ("No matches", "No download has these words in its name.")
                } else if self.file_type != 0 {
                    ("No matches", "No download of this type.")
                } else {
                    (
                        "No downloads yet",
                        "Downloads from your browser and links you add appear here.",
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
                        // Ends where the column titles do, the scroll bar right of it.
                        let rect = Rect::from_min_max(
                            pos2(head.left(), rect.top() + 1.0),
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
                        for dx in [-5.0, 0.0, 5.0] {
                            ui.painter().rect_filled(
                                Rect::from_center_size(
                                    dots.center() + vec2(dx, 0.0),
                                    vec2(3.0, 3.0),
                                ),
                                CornerRadius::ZERO,
                                if more.hovered() {
                                    ink::amber()
                                } else {
                                    ink::mute()
                                },
                            );
                        }
                        if more.clicked() {
                            if !on {
                                self.selection.set(row.id);
                            }
                            self.open_popup(Popup::More(row.id), dots.left_bottom());
                        }
                        // The tick box: this row in or out of the selection, the others as they are.
                        let tick = ui.interact(
                            Rect::from_center_size(
                                pos2(columns(rect).check, rect.center().y),
                                vec2(24.0, 24.0),
                            ),
                            egui::Id::unique(("row-tick", row.id)),
                            Sense::click(),
                        );
                        tick.widget_info(|| {
                            egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, "Select")
                        });
                        if tick.hovered() {
                            check_box(
                                ui.painter(),
                                pos2(columns(rect).check, rect.center().y),
                                on,
                                true,
                            );
                        }
                        if tick.clicked() {
                            self.selection.apply(crate::selection::Pick::Toggle(k), ids);
                        } else if resp.clicked() {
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

    /// A torrent's files as the session last read them; one not in it now, from its kept
    /// .torrent, read beside the window, ticked as chosen (None: not a torrent; Some(None): not
    /// known yet).
    pub(super) fn torrent_rows(
        &mut self,
        id: u64,
        ctx: &egui::Context,
    ) -> Option<Option<Vec<crate::torrents::FileRow>>> {
        let it = self.items.iter().find(|i| i.id == id)?;
        let t = it.torrent.as_ref()?;
        Some(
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
                            Some(ctx),
                            |(hash, folder, done)| {
                                crate::torrentfiles::rows_on_disk(hash, None, folder, *done)
                            },
                        )
                        .flatten()?;
                    for row in &mut rows {
                        row.2 = t.files.as_ref().is_none_or(|c| c.contains(&row.0));
                    }
                    Some(rows)
                }),
        )
    }

    fn footer_bar(&mut self, ui: &mut Ui, r: Rect, chosen: &mut Option<(Cmd, Option<u64>)>) {
        let free = self.free_space();
        let p = &ui.painter().clone();
        p.rect_filled(r, 0.0, ink::bg());
        p.hline(r.x_range(), r.top(), Stroke::new(1.0, ink::edge()));
        // A dot that says whether anything moves: amber and breathing while it does.
        let live = self.items.iter().any(|i| i.live.is_some());
        let dot = pos2(r.left() + 14.0, r.center().y);
        if live {
            let t = ui.input(|i| i.time) as f32;
            let a = (0.5 + 0.5 * (t * 2.4).sin()) * 70.0;
            p.rect_filled(
                Rect::from_center_size(dot, vec2(10.0, 10.0)),
                CornerRadius::ZERO,
                ink::amber_a(a as u8),
            );
            p.rect_filled(
                Rect::from_center_size(dot, vec2(5.0, 5.0)),
                CornerRadius::ZERO,
                ink::amber(),
            );
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(50));
        } else {
            p.rect_filled(
                Rect::from_center_size(dot, vec2(5.0, 5.0)),
                CornerRadius::ZERO,
                ink::dim(),
            );
        }
        let mut parts: Vec<String> = Vec::new();
        let selected = self.selection.ids().len() as u64;
        if selected > 0 {
            parts.push(format!("{selected} selected"));
        }
        let running = self.items.iter().filter(|i| i.live.is_some()).count();
        if running > 0 {
            parts.push(format!("{running} running"));
        }
        if self.queues[0].running {
            parts.push("Queue running".to_owned());
        }
        let mut x = dot.x + 14.0;
        // The views, each with how many it holds: they filter the list.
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
            let on = self.view == v;
            let word = p.layout_no_wrap(
                label.to_owned(),
                if on { ink::semi(12.0) } else { ink::sans(12.0) },
                if on { ink::ink() } else { ink::mute() },
            );
            let count = p.layout_no_wrap(n.to_string(), ink::num(11.0), ink::dim());
            let w = word.size().x + 5.0 + count.size().x;
            let at = Rect::from_min_size(pos2(x, r.top()), vec2(w, r.height()));
            let resp = ui
                .interact(
                    at.expand2(vec2(6.0, 0.0)),
                    egui::Id::unique(("view", label)),
                    Sense::click(),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, label));
            let p = ui.painter();
            let color = if on { ink::ink() } else { ink::mute() };
            p.galley_with_override_text_color(
                pos2(x, r.center().y - word.size().y / 2.0),
                word,
                color,
            );
            p.galley(
                pos2(x + w - count.size().x, r.center().y - count.size().y / 2.0),
                count,
                ink::dim(),
            );
            if on {
                p.hline(
                    at.x_range(),
                    r.bottom() - 1.0,
                    Stroke::new(2.0, ink::amber()),
                );
            }
            if resp.clicked() {
                self.view = v;
                self.dirty = true;
            }
            x += w + 18.0;
        }
        let p = &ui.painter().clone();
        for (k, part) in parts.into_iter().enumerate() {
            if k == 0 {
                x += 4.0;
            }
            if k > 0 {
                p.rect_filled(
                    Rect::from_center_size(pos2(x + 7.0, r.center().y), vec2(2.0, 2.0)),
                    CornerRadius::ZERO,
                    ink::dim(),
                );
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
            let g = p.layout_no_wrap(format!("Removed {n} · Undo"), ink::semi(11.0), ink::amber());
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
        // Clear finished: plain words, dim while nothing is finished.
        {
            let any_done = self.items.iter().any(|i| i.status == Status::Complete);
            let color = if any_done { ink::ink() } else { ink::dim() };
            let drawn = ui.painter().text(
                pos2(right, r.center().y),
                Align2::RIGHT_CENTER,
                "Clear finished",
                ink::sans(12.0),
                color,
            );
            if any_done {
                let b = ui
                    .interact(
                        drawn.expand2(vec2(4.0, 6.0)),
                        egui::Id::unique("main-clear-finished"),
                        Sense::click(),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text("Finished downloads off the list; their files stay");
                b.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::Button, true, "Clear finished")
                });
                if b.hovered() {
                    ui.painter().hline(
                        drawn.x_range(),
                        drawn.bottom() + 1.0,
                        Stroke::new(1.0, color),
                    );
                }
                if b.clicked() {
                    *chosen = Some((Cmd::ClearFinished, None));
                }
            }
            right = drawn.left() - 16.0;
        }
        // The list's type, a plain drop-down.
        {
            let types = crate::fileicons::FILE_TYPES.map(str::to_owned);
            let at =
                Rect::from_min_max(pos2(right - 110.0, r.top()), pos2(right, r.bottom() - 1.0));
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(at)
                    .layout(egui::Layout::right_to_left(egui::Align::Center)),
                |ui| {
                    ink::flat(ui);
                    ink::select(ui, "file-type", &mut self.file_type, &types, 96.0);
                },
            );
            right = at.left() - 8.0;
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
        let (del, enter, all, mv) = ctx.input(|i| {
            (
                i.key_pressed(egui::Key::Delete),
                i.key_pressed(egui::Key::Enter) && i.modifiers.is_none(),
                i.key_pressed(egui::Key::A) && i.modifiers.command,
                (i.key_pressed(egui::Key::M) && i.modifiers.command)
                    || i.key_pressed(egui::Key::F2),
            )
        });
        *chosen = if del {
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

/// Where each column goes in a row `r` wide: the tick, the file's tile, then the words'
/// left edges.
struct Cols {
    check: f32,
    tile: f32,
    name: f32,
    /// Where the name has to end.
    name_end: f32,
    size: f32,
    status: f32,
    speed: f32,
    left: f32,
    added: Option<f32>,
}

fn columns(r: Rect) -> Cols {
    let mut x = r.right() - 34.0;
    let added = (r.width() >= DATES_FROM).then(|| {
        x -= 92.0;
        x
    });
    x -= 80.0;
    let left = x;
    x -= 80.0;
    let speed = x;
    x -= 132.0;
    let status = x;
    x -= 88.0;
    Cols {
        check: r.left() + 16.0,
        tile: r.left() + 44.0,
        name: r.left() + 62.0,
        name_end: x - 16.0,
        // The numbers end at one line each.
        size: x + 48.0,
        status,
        speed: speed + 64.0,
        left: left + 64.0,
        added,
    }
}

/// A tick box centred at `c`: filled when `on`.
fn check_box(p: &egui::Painter, c: Pos2, on: bool, hover: bool) {
    let rc = Rect::from_center_size(c, vec2(16.0, 16.0));
    p.rect(
        rc,
        CornerRadius::ZERO,
        if on {
            ink::amber()
        } else {
            egui::Color32::TRANSPARENT
        },
        Stroke::new(
            1.0,
            if on {
                ink::amber()
            } else if hover {
                ink::mute()
            } else {
                ink::dim()
            },
        ),
        StrokeKind::Inside,
    );
    if on {
        p.add(egui::Shape::line(
            vec![
                c + vec2(-3.5, 0.0),
                c + vec2(-1.0, 2.5),
                c + vec2(3.5, -2.5),
            ],
            Stroke::new(1.7, ink::bg()),
        ));
    }
}

fn paint_row(ui: &Ui, r: Rect, row: &Shown, on: bool, hover: bool) {
    let p = ui.painter();
    // Selected: an amber bar at the row's edge, no fill. Hover: the line under it a tick lighter.
    p.hline(
        r.x_range(),
        r.bottom() - 0.5,
        Stroke::new(1.0, if hover { ink::edge2() } else { ink::edge() }),
    );
    if on {
        p.rect_filled(
            Rect::from_min_size(r.min, vec2(3.0, r.height())),
            CornerRadius::ZERO,
            ink::amber(),
        );
    }
    // In the queue: an outline in its own colour, over the selection's.
    if row.queued {
        p.rect_stroke(
            r,
            CornerRadius::ZERO,
            Stroke::new(1.5, ink::queue()),
            StrokeKind::Inside,
        );
    }
    let cols = columns(r);
    let mid = r.center().y;
    check_box(p, pos2(cols.check, mid), on, false);
    ink::file_tile(p, pos2(cols.tile, mid), &row.ext);
    let name_w = cols.name_end - cols.name;
    let name_color = if row.gone {
        ink::dim()
    } else if on {
        ink::amber()
    } else {
        ink::ink()
    };
    let g = ink::elide(p, &row.name, ink::semi(13.0), name_color, name_w);
    let wide = g.size().x;
    p.galley(pos2(cols.name, mid - 7.0 - g.size().y / 2.0), g, name_color);
    // A file that is gone: its name struck through.
    if row.gone {
        p.hline(
            cols.name..=cols.name + wide,
            mid - 6.0,
            Stroke::new(1.0, name_color),
        );
    }
    // Under the name: why it failed or where its file went, else where it comes from.
    let (under, color) = if row.failed || row.gone {
        (&row.sub, ink::err())
    } else {
        (&row.host, ink::mute())
    };
    let g = ink::elide(p, under, ink::sans(11.0), color, name_w);
    p.galley(pos2(cols.name, mid + 8.0 - g.size().y / 2.0), g, color);

    let size = if row.size_text.is_empty() {
        ("Unknown", ink::dim())
    } else {
        (row.size_text.as_str(), ink::mute())
    };
    p.text(
        pos2(cols.size, mid),
        Align2::RIGHT_CENTER,
        size.0,
        ink::num(12.0),
        size.1,
    );
    // The state, with how much is in and a thin bar under it.
    let bar = row.status != Status::Complete && row.frac.is_some();
    let y = if bar { mid - 6.0 } else { mid };
    let mut x = cols.status;
    if !row.pct.is_empty() && row.status != Status::Complete {
        let color = if row.live { ink::ink() } else { ink::mute() };
        let w = p
            .text(
                pos2(x, y),
                Align2::LEFT_CENTER,
                &row.pct,
                ink::num(12.0),
                color,
            )
            .width();
        x += w + 6.0;
    }
    let color = if row.failed {
        ink::err()
    } else if row.live {
        ink::ink()
    } else {
        ink::mute()
    };
    p.text(
        pos2(x, y),
        Align2::LEFT_CENTER,
        &row.state,
        ink::sans(12.0),
        color,
    );
    if bar && let Some(f) = row.frac {
        let track = Rect::from_min_size(pos2(cols.status, mid + 6.0), vec2(120.0, 3.0));
        p.rect_filled(track, CornerRadius::ZERO, ink::raise());
        p.rect_filled(
            Rect::from_min_size(track.min, vec2(track.width() * f, 3.0)),
            CornerRadius::ZERO,
            if row.failed {
                ink::err()
            } else if row.live {
                ink::amber()
            } else {
                ink::dim()
            },
        );
    }
    p.text(
        pos2(cols.speed, mid),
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
        pos2(cols.left, mid),
        Align2::RIGHT_CENTER,
        &row.left,
        ink::num(12.0),
        ink::mute(),
    );
    if let Some(x) = cols.added {
        p.text(
            pos2(x, mid),
            Align2::LEFT_CENTER,
            &row.added,
            ink::num(11.5),
            ink::mute(),
        );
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

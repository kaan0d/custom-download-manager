//! The per-download progress dialog, painted to IDM 6.42's pixels
//! (notes/ui-spec/progress-dialog.md). Coordinates are client pixels from the spec.

use egui::{
    Align2, Color32, CornerRadius, Pos2, Rect, Stroke, StrokeKind, Ui, ViewportId, pos2, vec2,
};
use mdm_engine::Snapshot;
use mdm_engine::download::ConnStatus;

use crate::i18n::{mark, t};
use crate::ink::{self, Look};
use crate::model::{self, Item, Status, size3};
// Laid out in English pixels: `fill` and `px` make each one where it is on screen (bars fill
// from the right in a right-to-left interface), `text` starts at an English pen.
use crate::winui::{self, ButtonKind, fill_l as fill, r, text};

use crate::winui::caption::CaptionButton;

/// The drawn title bar's height (#63): Windows only, where the frame is ours
/// (win32::progress_frame); Linux and macOS keep the system's decorations, which take no buttons
/// of ours (Wayland even places them itself), so the hide button sits in the tab row there.
const TITLE_H: f32 = crate::winui::caption::CAPTION_H;

/// The window's room round its content, and what a row of the status or the connections takes.
const PAD: f32 = 16.0;
const TOP: f32 = 12.0;
const FIGURE_H: f32 = 20.0;
const CONN_ROWS: usize = 6;

/// The client's size: a download's is as wide as its figures need; a torrent's, the width its
/// details (the files and pieces tables below the status) are laid out for. Details add the
/// connections, or the torrent's tables.
fn body_size(item: &Item, details: bool) -> [f32; 2] {
    // Name, address, bar, (segment strip,) four rows of figures, Rename, buttons.
    let strip = if item.torrent.is_some() { 0.0 } else { 12.0 };
    let top = TOP
        + 22.0
        + 16.0
        + 6.0
        + 6.0
        + strip
        + 10.0
        + 4.0 * FIGURE_H
        + 6.0
        + 28.0
        + 8.0
        + 28.0
        + TOP;
    if item.torrent.is_some() {
        [548.0, if details { 424.0 } else { top }]
    } else {
        // The connections: a header and a few rows.
        let conns = 8.0 + 22.0 + CONN_ROWS as f32 * 20.0 + 4.0;
        [480.0, if details { top + conns } else { top }]
    }
}

/// The frame applied to a progress window (Windows): its client size, pixels per point × 1000
/// and its system menu's "Hide to the notification area" (translated, when there is one).
type Framed = ([f32; 2], u32, Option<String>);

/// The window's title: IDM truncates the percentage in it (44.51 % → "44%"); without a size to
/// take a share of, only the name. The name keeps its own direction (an Arabic one doesn't pull
/// the percentage after it).
fn window_title(frac: Option<f64>, name: &str) -> String {
    let name = crate::i18n::isolate(name);
    match frac {
        Some(f) => format!("{}% {name}", (f * 100.0).floor() as u32),
        None => name,
    }
}

/// The title bar's buttons, from the window's end: Close, Maximize (greyed: a fixed size, as
/// IDM's), Minimize, and with a tray our "hide to the notification area". None where the system
/// draws the title bar.
fn caption_buttons(tray: bool) -> Vec<(CaptionButton, bool)> {
    if !true {
        return Vec::new();
    }
    let mut b = vec![
        (CaptionButton::Close, true),
        (CaptionButton::Maximize, false),
        (CaptionButton::Minimize, true),
    ];
    if tray {
        b.push((CaptionButton::ToTray, true));
    }
    b
}

/// The title bar where it's ours (Windows), `width` points wide at `o`; the button pressed. Where
/// its buttons and icon are goes to the window's hit test (win32::set_caption_hits), in client
/// pixels, each frame (`hwnd`: the window, once its frame is applied).
fn draw_caption(
    ui: &mut Ui,
    o: Pos2,
    width: f32,
    title: &str,
    buttons: &[(CaptionButton, bool)],
    hwnd: Option<isize>,
) -> Option<CaptionButton> {
    if !true {
        return None;
    }
    // The one drawn title bar of every window (dialogs.rs), with its hit test.
    crate::dialogs::drawn_title(ui, o, width, title, buttons, hwnd)
}

/// The segment / piece bar's 13 rows, top to bottom: (not here yet, here, a connection's
/// start), from the theme (IDM's gradients in the classic look; its dark variant dims the
/// "not here yet" rows, a bright white strip in the dark window).
fn seg_rows() -> impl Iterator<Item = (Color32, Color32, Color32)> {
    let s = &crate::theme::colors().segments;
    (0..13).map(|i| (s.missing[i], s.done[i], s.start[i]))
}

impl Progress {
    /// Open a torrent's details tab by its English name in lower case ("peers"; /show
    /// progress:peers, for the docs' screenshots and the fit audit); any other name leaves it as
    /// it is.
    pub fn show_tab(&mut self, name: &str) {
        let tab = match name {
            "files" => TTab::Files,
            "peers" => TTab::Peers,
            "trackers" => TTab::Trackers,
            "pieces" => TTab::Pieces,
            "general" => TTab::General,
            _ => return,
        };
        self.ttab = tab;
        self.details = true;
    }
}

/// A torrent's details tabs (M15, D-014), in the place of the connections table.
#[derive(Clone, Copy, PartialEq, Eq)]
enum TTab {
    Files,
    Peers,
    Trackers,
    Pieces,
    General,
}

/// The window's frames while its bar glides ([`Glide`]): as often as the bar moves a pixel, 25 a
/// second at most, only while its download runs and its figures move ([`glide_frame`]).
const GLIDE_FRAME: std::time::Duration = std::time::Duration::from_millis(40);
/// The same while MDM's main window is shown: each frame draws it again too, about three times a
/// progress window's work (measured: 25 a second then took 5 % of a core more, 12.5 half that).
const GLIDE_FRAME_MAIN: std::time::Duration = std::time::Duration::from_millis(80);
/// The app's own frames while a download runs (app.rs): a bar slower than a pixel in this long
/// needs no frames of its own.
const APP_FRAME: f64 = 0.25;
/// The bar's width (513 points less its frame) and the segment map's (511).
const BAR_WIDTH: f64 = 511.0;
/// A figure reached in about the time the last one took to come, a quarter more (seconds): the
/// next one comes before the bar has stopped, so it never halts between figures that keep
/// coming. Within these bounds (a figure after a long pause glides in half a second).
const GLIDE_SLACK: f64 = 1.25;
const GLIDE_MIN: f64 = 0.05;
const GLIDE_MAX: f64 = 0.5;
/// Figures that moved this recently (seconds) keep the frames coming, so the next one is drawn
/// as it comes, not at the app's next quarter second.
const GLIDE_HOLD: f64 = 1.0;
/// How long a finished download's window shows it whole before it gives way to Download
/// complete (app.rs): its bar, a glide behind the figures, would otherwise close short of the
/// end.
pub const SHOWN_WHOLE: std::time::Duration = std::time::Duration::from_millis(300);

/// The bar's fill and the segment map between the download's figures, which come about four
/// times a second: each part moves from where it was drawn to its new figure over about the
/// time between figures, so the bar glides where it jumped (the text keeps the figures as they
/// are). Never past a figure, never back: a figure lower than what is drawn (a download started
/// over) is drawn at once. The bar and the map move on the same clock, so they agree as their
/// figures do (a video's map is its bar; a file's map counts what is written, its bar also what
/// has come and waits to be, as before).
#[derive(Default)]
struct Glide {
    /// The figures last read: bytes done, each segment's start and bytes done.
    done: u64,
    segments: Vec<(u64, u64)>,
    /// Where the drawing set off from towards them (the same segments, in order).
    from_done: f64,
    from_segments: Vec<f64>,
    /// When they were read (egui's clock, seconds) and how long it takes to reach them.
    at: f64,
    span: f64,
    seen: bool,
    /// The bar's speed on its way to them (bytes a second).
    rate: f64,
}

/// What a frame draws ([`Glide::step`]).
struct Drawn {
    done: f64,
    segments: Vec<(u64, f64)>,
    /// How fast the bar moves (bytes a second), while it is on its way to the figures or they
    /// moved lately; else 0: no frames of its own wanted.
    rate: f64,
}

/// When the progress window wants its next frame while its bar moves at `rate` bytes a second
/// of `total`, on a screen of `ppp` pixels a point: when the bar has moved a pixel, 25 frames a
/// second at most (12.5 while the main window is shown, `main`); none when it moves less than a
/// pixel between the app's own frames (a slow download, an unknown size, a bar standing still).
fn glide_frame(rate: f64, total: Option<u64>, ppp: f32, main: bool) -> Option<std::time::Duration> {
    let total = total.filter(|t| *t > 0)? as f64;
    let pixels = rate / total * BAR_WIDTH * f64::from(ppp);
    let every = 1.0 / pixels;
    let cap = if main { GLIDE_FRAME_MAIN } else { GLIDE_FRAME };
    (pixels > 0.0 && every < APP_FRAME).then(|| std::time::Duration::from_secs_f64(every).max(cap))
}

impl Glide {
    /// How far the drawing is from `from` to the figures at `now` (0 to 1).
    fn part(&self, now: f64) -> f64 {
        if self.span <= 0.0 {
            1.0
        } else {
            ((now - self.at) / self.span).clamp(0.0, 1.0)
        }
    }

    /// The figures read at `now` (`done` bytes; the segments' starts and bytes done): what to
    /// draw. `finished`: the download is done, its figures drawn as they are at once (the
    /// window shows it whole before it gives way to Download complete, not a glide behind).
    fn step(&mut self, now: f64, done: u64, segments: &[(u64, u64)], finished: bool) -> Drawn {
        if !self.seen || finished {
            self.seen = true;
            self.at = now;
            self.span = 0.0;
            self.rate = 0.0;
            self.from_done = done as f64;
            self.from_segments = segments.iter().map(|&(_, d)| d as f64).collect();
            self.done = done;
            self.segments = segments.to_vec();
        } else if done != self.done || segments != self.segments.as_slice() {
            // Off from where it is drawn now; a part whose figure went below that, at once.
            let u = self.part(now);
            let at = |from: f64, to: u64| from + (to as f64 - from) * u;
            let drawn = at(self.from_done, self.done);
            let drawn_segments: Vec<(u64, f64)> = self
                .segments
                .iter()
                .zip(&self.from_segments)
                .map(|(&(start, d), &from)| (start, at(from, d)))
                .collect();
            // A segment that comes (a connection split one) grows from nothing, as the bar's
            // part of it does: the map's segments together stay what the bar shows.
            self.from_segments = segments
                .iter()
                .map(|&(start, d)| {
                    drawn_segments
                        .iter()
                        .find(|(s, _)| *s == start)
                        .map_or(0.0, |&(_, x)| x.min(d as f64))
                })
                .collect();
            let done_f = done as f64;
            self.from_done = drawn.min(done_f);
            self.span = ((now - self.at) * GLIDE_SLACK).clamp(GLIDE_MIN, GLIDE_MAX);
            self.rate = (done_f - self.from_done) / self.span;
            self.at = now;
            self.done = done;
            self.segments = segments.to_vec();
        }
        let u = self.part(now);
        let at = |from: f64, to: u64| from + (to as f64 - from) * u;
        let busy = u < 1.0 || now - self.at < GLIDE_HOLD;
        Drawn {
            done: at(self.from_done, self.done),
            segments: self
                .segments
                .iter()
                .zip(&self.from_segments)
                .map(|(&(start, d), &from)| (start, at(from, d)))
                .collect(),
            rate: if busy { self.rate } else { 0.0 },
        }
    }
}

/// A stopped, failed or finished transfer must not leave a green indicator behind.
fn taskbar_fraction(item: &Item) -> Option<f64> {
    (item.status == Status::Downloading)
        .then(|| item.fraction())
        .flatten()
}

pub struct Progress {
    pub id: u64,
    taskbar: crate::win32::TaskbarProgress,
    details: bool,
    ttab: TTab,
    /// Files ticked or unticked in a torrent's Files tab, to report (`Action::Choose`).
    pending_choose: Option<Action>,
    /// Torrent settings' "Keep sharing torrents after they finish" (the General tab says so).
    pub keep_sharing: bool,
    /// The torrent session (the app's), for a finished torrent still shared without a `Run`:
    /// its tabs read the session directly.
    pub host: Option<crate::torrents::Host>,
    /// Hidden in the notification area (#63): not shown, its tab and choices kept for when it
    /// comes back (the tray's "Downloads in progress", or the download double-clicked).
    pub hidden: bool,
    /// A tray shows MDM's icon, so the window can be hidden there (set by the app each frame).
    pub tray: bool,
    /// Options → Downloads → Customize "Download progress" dialog → **Show minimized**
    /// (#1966): the window waits on the taskbar, and its minimize isn't a hide to the
    /// notification area. Cleared once it is opened again.
    pub minimized: bool,
    /// The minimize asked for once the window is revealed; a platform without it never says.
    minimized_sent: bool,
    /// Options → General → "Minimize to the notification area": Minimize hides it there too.
    pub minimize_to_tray: bool,
    /// MDM's main window is shown (set by the app each frame): the glide's frames draw it too.
    pub main_shown: bool,
    /// The speed limit holding the download back (set by the app each frame, #1191): its
    /// Transfer rate names it.
    pub limit: Option<crate::model::Limit>,
    /// The bar and the segment map between figures.
    glide: Glide,
    /// Deferred rename on Download status: initialised from `Item::rename_on_complete`, saved
    /// by clicking Confirm, pressing Enter, or leaving the box idle for 3 seconds.
    rename_init: bool,
    rename_text: String,
    rename_saved: Option<String>,
    rename_edited_at: Option<std::time::Instant>,
    rename_show_saved: bool,
    pending_rename: Option<Option<String>>,
    /// Translated reason key when deferred rename is unavailable for this download (shared or
    /// save folder, split archive volume, or single-file torrent).
    pub rename_disabled_reason: Option<&'static str>,
    /// In-memory state stamp for `rename_disabled_reason`, so disk checks run only when the
    /// window opens, when a download completes, or when list/folder settings change.
    pub rename_guard_stamp: Option<u64>,
    /// Those disk checks, under way off the window's thread for a newer stamp (#743): a folder
    /// on a sleeping drive or a network share can take seconds to answer. The reason shown
    /// stays the last one meanwhile (the rename is checked again when it is carried out).
    pub rename_guard: Option<(u64, crate::launch::Asked<u64, Option<&'static str>>)>,
    /// A live stream's window, once seen as one: its Pause button is laid out for "Stop and
    /// save" too, and keeps that size when the label changes back.
    live_stream: bool,
    /// An endless stream's window (#1780), once seen as one: its Pause button is laid out for
    /// "Stop and keep" too, as `live_stream`'s for "Stop and save".
    endless: bool,
}

pub enum Action {
    None,
    Pause,
    /// Stop and keep (#1780): an endless stream's button ends it and keeps what arrived as its
    /// finished file (`App::keep_by_hand`). The only way to keep one: every other stop keeps
    /// nothing, as for any download a server can't resume.
    Keep,
    Resume,
    /// Stop the download and close the dialog.
    Cancel,
    /// A torrent's files to download from now on (#39, its Files tab): indexes into its list,
    /// whether that is every file, and their size together.
    Choose {
        files: Vec<usize>,
        all: bool,
        size: u64,
    },
    /// Set or clear the deferred rename (`Item::rename_on_complete`).
    Rename(Option<String>),
    /// Close the dialog, keep downloading.
    Close,
    /// Hide the dialog in the notification area, keep downloading (#63).
    Hide,
}

impl Progress {
    pub fn new(id: u64) -> Self {
        Progress {
            id,
            taskbar: crate::win32::TaskbarProgress::new(),
            details: true,
            ttab: TTab::Files,
            pending_choose: None,
            keep_sharing: false,
            host: None,
            hidden: false,
            tray: false,
            minimized: false,
            minimized_sent: false,
            minimize_to_tray: false,
            main_shown: true,
            limit: None,
            glide: Glide::default(),
            rename_init: false,
            rename_text: String::new(),
            rename_saved: None,
            rename_edited_at: None,
            rename_show_saved: false,
            pending_rename: None,
            rename_disabled_reason: None,
            rename_guard_stamp: None,
            rename_guard: None,
            live_stream: false,
            endless: false,
        }
    }

    /// Updated by the clock too, while the main window is minimized and draws no UI.
    pub fn update_taskbar(&mut self, item: Option<&Item>) {
        self.taskbar.update(item.and_then(taskbar_fraction));
    }

    fn needs_frame(&self, ctx: &egui::Context, key: egui::Id, want: &Framed) -> bool {
        // Completion can remove a Progress without a closing UI pass. A fresh controller must
        // bind its new HWND even if egui still holds the preceding window's frame settings.
        self.taskbar.window().is_none()
            || ctx
                .data(|d| d.get_temp::<Framed>(key.with("framed")))
                .as_ref()
                != Some(want)
    }

    /// Synchronise the Rename box from `item.rename_on_complete` on first display and whenever
    /// `item` changes while idle.
    pub fn sync_rename_from_item(&mut self, item: &Item) {
        let idle = self.rename_edited_at.is_none() && self.pending_rename.is_none();
        if !self.rename_init || (idle && self.rename_saved != item.rename_on_complete) {
            self.rename_init = true;
            self.rename_saved = item.rename_on_complete.clone();
            self.rename_text = item.rename_on_complete.clone().unwrap_or_default();
            self.rename_show_saved = self.rename_saved.is_some();
        }
    }

    fn commit_rename(&mut self, norm: Option<String>) {
        self.rename_saved = norm.clone();
        self.rename_edited_at = None;
        self.rename_show_saved = norm.is_some();
        self.pending_rename = Some(norm);
    }

    fn on_rename_text_changed(&mut self, now: std::time::Instant) {
        match crate::deferred_rename::validate_name(&self.rename_text) {
            Ok(norm) => {
                if norm == self.rename_saved {
                    self.rename_edited_at = None;
                    self.rename_show_saved = self.rename_saved.is_some();
                } else {
                    self.rename_show_saved = false;
                    self.rename_edited_at = Some(now);
                }
            }
            Err(_) => {
                self.rename_show_saved = false;
                self.rename_edited_at = None;
            }
        }
    }

    /// Check whether the 3-second idle auto-save timer has elapsed; returns the remaining wait if
    /// still counting down so the UI schedules a repaint.
    fn poll_rename_autosave(&mut self, now: std::time::Instant) -> Option<std::time::Duration> {
        let edited_at = self.rename_edited_at?;
        let Ok(norm) = crate::deferred_rename::validate_name(&self.rename_text) else {
            self.rename_edited_at = None;
            return None;
        };
        if norm == self.rename_saved {
            self.rename_edited_at = None;
            self.rename_show_saved = self.rename_saved.is_some();
            return None;
        }
        let elapsed = now.saturating_duration_since(edited_at);
        if elapsed >= crate::deferred_rename::AUTOSAVE_DELAY {
            self.commit_rename(norm);
            None
        } else {
            Some(crate::deferred_rename::AUTOSAVE_DELAY - elapsed)
        }
    }

    /// Flush any rename that was already confirmed (Confirm, Enter, assistive input, or the
    /// 3-second idle auto-save); half-typed unconfirmed text is never applied.
    pub fn take_confirmed_rename(&mut self) -> Option<Option<String>> {
        self.pending_rename.take()
    }

    pub fn show(&mut self, ctx: &egui::Context, item: &Item, snap: Option<&Snapshot>) -> Action {
        crate::crash::window("progress");
        let frac = item.fraction();
        let title = window_title(frac, &item.file_name);
        // The bar and the segment map glide between the figures (the text shows them as they
        // are): frames come faster for that only while the download runs and its figures move.
        let segments: Vec<(u64, u64)> = match snap {
            Some(s) if !s.segments.is_empty() => s
                .segments
                .iter()
                .map(|g| (g.start, g.cursor.saturating_sub(g.start)))
                .collect(),
            _ => vec![(0, item.downloaded)],
        };
        let drawn = self.glide.step(
            ctx.input(|i| i.time),
            item.downloaded,
            &segments,
            item.status == Status::Complete,
        );
        // Never past the fraction: a video's bar holds short of the end until it is finished,
        // as its percentage does ([`Item::fraction`]); no size, no fill.
        let bar = match (frac, item.size.filter(|t| *t > 0)) {
            (Some(f), Some(t)) => (drawn.done / t as f64).clamp(0.0, 1.0).min(f),
            _ => 0.0,
        };
        let body = body_size(item, self.details);
        // Windows: the title bar is ours (#63), drawn in the client above IDM's layout, so the
        // hide button sits in it, left of Minimize, as in IDM. Elsewhere the system draws it.
        let client = [body[0], body[1] + TITLE_H];
        // As large as the screen allows at the interface size (#262): the rest scrolls.
        let shown = crate::dialogs::shown_size(ctx, client);
        let vid = ViewportId::from_hash_of(("progress", self.id));
        let buttons = caption_buttons(self.tray);
        let key = egui::Id::unique(("progress-pos", self.id));
        if crate::dialogs::window_was_gone(ctx, key.with("binding-pass")) {
            // The same lifecycle as keep_theme: a viewport can disappear without a close
            // action. Forget its HWND before choosing the new window's discovery title.
            self.taskbar.window_gone();
            ctx.data_mut(|d| d.remove::<Framed>(key.with("framed")));
        }
        let title_now = title.clone();
        // Hidden windows need a unique native title until their HWND is bound: two downloads
        // can have the same filename and percentage. The displayed title is set before reveal.
        let hwnd = self.taskbar.window();
        let native_title = if true && hwnd.is_none() {
            format!("mdm-progress-{}", self.id)
        } else {
            title
        };
        // Hidden until dialogs::keep_theme has given it its theme.
        let mut builder = crate::quiet(crate::window_builder())
            .with_visible(false)
            // The taskbar shows it: without isolates (#919).
            .with_title(crate::i18n::os_text(&native_title))
            .with_inner_size(shown)
            // IDM's progress window has 2 px borders and a fixed size. On Windows the sizing
            // frame is asked for and win32::progress_frame trims its borders, disables resizing
            // and gives the caption to the client, which draws it; elsewhere the window is simply
            // not resizable (its contents are laid out for one size: Show/Hide details switches
            // between two).
            .with_resizable(true)
            .with_icon(crate::app_icon())
            .with_maximize_button(false);
        if let Some(p) = crate::dialogs::place(ctx, key, body_size(item, true)) {
            builder = builder.with_position(p);
        }
        // Minimize hides it in the notification area when asked (and a tray can bring it back).
        let minimize_hides = self.tray && self.minimize_to_tray;
        // The window, once its frame is applied (Windows: its caption parts go to its hit test).
        let action = ctx.show_viewport_immediate(vid, builder, |ui, _| {
            crate::dialogs::keyboard_to_click(ui.ctx());
            winui::name_window(ui, &title_now);
            // Painted in the pass that closes it too (see dialogs::close_requested).
            let close = crate::dialogs::close_requested(ui);
            if !close
                && !self.minimized
                && minimize_hides
                && ui.ctx().input(|i| i.viewport().minimized == Some(true))
            {
                return Action::Hide;
            }
            let action = egui::CentralPanel::no_frame()
                .frame(egui::Frame::new().fill(ink::BG))
                .show(ui, |ui| {
                    let o = ui.max_rect().min;
                    // The window's width, laid out from the right in a right-to-left
                    // interface (the title bar; the layout under it has its own).
                    let _surface = winui::Surface::enter(o.x, o.x + shown[0]);
                    let caption = draw_caption(ui, o, shown[0], &title_now, &buttons, hwnd);
                    // The layout under the title bar, scrolled when the window is smaller.
                    let below = egui::Rect::from_min_max(o + vec2(0.0, TITLE_H), ui.max_rect().max);
                    let mut rest = ui.new_child(egui::UiBuilder::new().max_rect(below));
                    let action = crate::dialogs::scroll(&mut rest, key, body, |ui, o| {
                        let _surface = winui::Surface::enter(o.x, o.x + body[0]);
                        self.body(ui, o, item, snap, frac, (bar, &drawn.segments))
                    });
                    // The system menu's "Hide to the notification area" (Alt+Space).
                    if let Some(h) = hwnd
                        && crate::win32::take_hide_asked(h)
                    {
                        return Action::Hide;
                    }
                    match caption {
                        Some(CaptionButton::Close) => Action::Close,
                        Some(CaptionButton::ToTray) => Action::Hide,
                        Some(CaptionButton::Minimize) if minimize_hides => Action::Hide,
                        Some(CaptionButton::Minimize) => {
                            crate::dialogs::minimize(ui.ctx(), hwnd);
                            action
                        }
                        _ => action,
                    }
                })
                .inner;
            // Its menu opened from the keyboard, said to screen readers (#328).
            crate::chrome::tell_screen_readers(ui.ctx());
            if close {
                return Action::Close;
            }
            // Escape hides the window (the download goes on), as the × does.
            if matches!(action, Action::None) && winui::escape_pressed(ui) {
                Action::Close
            } else {
                action
            }
        });
        // Elsewhere the window manager is asked for its size at a new interface size (#262).
        crate::dialogs::follow_scale(ctx, vid, key, shown);
        // The glide's frames: while the download runs, its figures move and the window can be
        // seen (minimized, or hidden in the tray where it isn't drawn at all, it waits).
        let minimized = ctx.input_for(vid, |i| i.viewport().minimized) == Some(true);
        let ppp = ctx.input_for(vid, |i| i.pixels_per_point);
        if item.live.is_some()
            && !minimized
            && let Some(every) = glide_frame(drawn.rate, item.size, ppp, self.main_shown)
        {
            ctx.request_repaint_after(every);
        }
        // Apply the frame while the window is still hidden, and again whenever the client size
        // (details), the scale (another display, the interface size) or the system menu's item
        // changes.
        {
            let scale = ctx.input_for(vid, |i| i.pixels_per_point);
            let hide = buttons
                .iter()
                .any(|(b, _)| *b == CaptionButton::ToTray)
                .then(|| crate::i18n::t("Hide to the notification area").to_owned());
            let want: Framed = (shown, (scale * 1000.0).round() as u32, hide);
            if self.needs_frame(ctx, key, &want)
                && let Some(h) = hwnd.map_or_else(
                    || crate::win32::thin_frame(&native_title, shown, scale, want.2.as_deref()),
                    |h| crate::win32::thin_frame_on(h, shown, scale, want.2.as_deref()),
                )
            {
                ctx.data_mut(|d| {
                    d.insert_temp(key.with("framed"), want);
                });
                self.taskbar.set_window(h);
                ctx.send_viewport_cmd_to(
                    vid,
                    egui::ViewportCommand::Title(crate::i18n::os_text(&title_now)),
                );
            }
        }
        let closing = matches!(action, Action::Close | Action::Cancel | Action::Hide);
        if closing {
            self.taskbar.set_window(0);
        }
        crate::dialogs::keep_theme(
            ctx,
            vid,
            key,
            &title_now,
            crate::theme::dark_surface(),
            !closing,
            !self.minimized,
        );
        if self.minimized && !self.minimized_sent {
            // Asked for after the reveal, in the same frame: showing a hidden minimized window
            // puts it back on the screen, so the minimize must have the last word.
            let shown = ctx.data(|d| d.get_temp::<bool>(key.with("shown")).unwrap_or(false));
            if shown {
                ctx.send_viewport_cmd_to(vid, egui::ViewportCommand::Minimized(true));
                self.minimized_sent = true;
                ctx.request_repaint();
            }
        } else if self.minimized_sent
            && ctx.input_for(vid, |i| i.viewport().minimized) == Some(false)
        {
            // Opened again: from now on, Minimize follows "Minimize to the notification area".
            self.minimized = false;
            self.minimized_sent = false;
        }
        let action = match action {
            Action::None => self.pending_choose.take().unwrap_or(Action::None),
            a => a,
        };
        let action = match action {
            Action::None => self
                .pending_rename
                .take()
                .map_or(Action::None, Action::Rename),
            a => a,
        };
        if matches!(action, Action::Close | Action::Cancel) {
            crate::dialogs::forget_place(ctx, key);
        }
        // Gone (hidden keeps its place): the next window gets its thin frame again.
        if closing {
            if let Some(h) = hwnd {
                crate::win32::forget_caption(h);
            }
            ctx.data_mut(|d| {
                d.remove::<Framed>(key.with("framed"));
            });
        }
        action
    }

    /// `frac`: the download's fraction as it is (the text); `drawn`: the bar's fill and the
    /// segments as they glide ([`Glide`]).
    fn body(
        &mut self,
        ui: &mut Ui,
        o: Pos2,
        item: &Item,
        snap: Option<&Snapshot>,
        frac: Option<f64>,
        drawn: (f64, &[(u64, f64)]),
    ) -> Action {
        self.sync_rename_from_item(item);
        if let Some(wait) = self.poll_rename_autosave(std::time::Instant::now()) {
            ui.ctx()
                .request_repaint_after(wait + std::time::Duration::from_millis(15));
        }
        ink::style(ui);
        let size = body_size(item, self.details);
        let area = Rect::from_min_size(o, size.into());
        ui.painter().rect_filled(area, 0.0, ink::BG);
        let inner = Rect::from_min_max(area.min + vec2(PAD, TOP), area.max - vec2(PAD, 0.0));
        let mut action = Action::None;
        ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
            action = self.status(ui, item, snap, frac, drawn);
            if self.details && item.torrent.is_none() {
                ui.add_space(8.0);
                connections(ui, snap);
            }
        });
        if self.details && item.torrent.is_some() {
            let p = ui.painter().clone();
            self.torrent_details(ui, &p, o + vec2(0.0, torrent_drop(item)), item);
        }
        action
    }

    /// The window's top: the file, its address, how far it is, the figures, Rename and the
    /// buttons.
    fn status(
        &mut self,
        ui: &mut Ui,
        item: &Item,
        snap: Option<&Snapshot>,
        frac: Option<f64>,
        drawn: (f64, &[(u64, f64)]),
    ) -> Action {
        let w = ui.available_width();
        let finishing = finishing_fraction(snap);

        // The name, and how far it is on the right.
        let (row, resp) = ui.allocate_exact_size(vec2(w, 22.0), egui::Sense::hover());
        winui::expose(&resp, egui::Role::Label, &item.file_name, true, None);
        let pct = finishing
            .or(frac)
            .map_or_else(String::new, |f| crate::i18n::percent(f, 0));
        let p = ui.painter().clone();
        let pct_g = p.layout_no_wrap(pct, ink::num(15.0), ink::AMBER);
        let room = w - pct_g.size().x - 12.0;
        let name = ink::elide(&p, &item.file_name, ink::semi(15.0), ink::INK, room);
        p.galley(
            pos2(row.left(), row.center().y - name.size().y / 2.0),
            name,
            ink::INK,
        );
        p.galley(
            pos2(
                row.right() - pct_g.size().x,
                row.center().y - pct_g.size().y / 2.0,
            ),
            pct_g,
            ink::AMBER,
        );

        // Its address (a video's stream, not its page, #795).
        let address = crate::i18n::ltr(item.file_address().as_str());
        let (row, resp) = ui.allocate_exact_size(vec2(w, 16.0), egui::Sense::hover());
        let g = ink::elide(&p, &address, ink::num(11.5), ink::MUTE, w);
        let cut = g.size().x >= w - 1.0;
        p.galley(
            pos2(row.left(), row.center().y - g.size().y / 2.0),
            g,
            ink::MUTE,
        );
        winui::expose(
            &resp,
            egui::Role::Label,
            &spoken_name(t("Address"), &address),
            true,
            None,
        );
        if cut {
            resp.on_hover_text(&address);
        }
        ui.add_space(6.0);

        // The bar: after the last byte, while the file is checked or a video joined (#736), it
        // starts again and shows how far that is.
        let (bar, resp) = ui.allocate_exact_size(vec2(w, 6.0), egui::Sense::hover());
        let fill = finishing
            .map_or(drawn.0 as f32, |f| f as f32)
            .clamp(0.0, 1.0);
        p.rect_filled(bar, CornerRadius::same(3), ink::RAISE);
        p.rect_filled(
            Rect::from_min_size(bar.min, vec2(bar.width() * fill, bar.height())),
            CornerRadius::same(3),
            ink::AMBER,
        );
        // The same bar for a screen reader (#1406): the value it fills towards; none when its size
        // isn't known or it is finished.
        if let Some(f) = finishing.or(frac) {
            winui::expose_progress(ui, bar, resp.id, f);
        }
        if item.torrent.is_none() {
            ui.add_space(4.0);
            segment_strip(ui, item, drawn.1);
        }
        ui.add_space(10.0);

        self.figures_grid(ui, item, snap, frac);
        ui.add_space(6.0);
        self.rename_row(ui, item);
        ui.add_space(8.0);
        self.buttons(ui, item)
    }

    /// Status, size, Downloaded, Transfer rate, Time left, Resume capability and where the
    /// server is, in two columns; a failure's explanation takes the place of all but Status.
    fn figures_grid(&self, ui: &mut Ui, item: &Item, snap: Option<&Snapshot>, frac: Option<f64>) {
        let w = ui.available_width();
        let (area, _) = ui.allocate_exact_size(vec2(w, 4.0 * FIGURE_H), egui::Sense::hover());
        let (mut figures, explained) = self.figures(item, snap, frac);
        // Where its server is (#140), as the running download sees it, else as its last run did;
        // a video yt-dlp downloads itself (#769) says why instead. A torrent has no one server.
        let seen = snap
            .and_then(|s| s.server.as_ref())
            .map(crate::whereis::Seen::from)
            .or_else(|| item.server.clone());
        let mut tip = String::new();
        if let Some(why) = item.video_helper() {
            figures.push((mark("Server"), helper_line(&why)));
        } else if item.torrent.is_none() && (item.video.is_none() || seen.is_some()) {
            let (line, hover) = crate::whereis::summary(seen.as_ref());
            if seen.is_some() && line == "..." {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(100));
            }
            tip = hover;
            figures.push((mark("Server"), line));
        }
        let col = w / 2.0;
        let cell = |k: usize| {
            let (c, r) = if explained { (0, 0) } else { (k / 4, k % 4) };
            Rect::from_min_size(
                area.min + vec2(c as f32 * col, r as f32 * FIGURE_H),
                vec2(if explained { w } else { col - 8.0 }, FIGURE_H),
            )
        };
        let p = ui.painter().clone();
        for (k, (label, value)) in figures.iter().enumerate() {
            if explained && k > 0 {
                break;
            }
            let rc = cell(k);
            let label = t(label);
            let lg = p.layout_no_wrap(label.to_owned(), ink::sans(12.0), ink::MUTE);
            let at = (lg.size().x + 10.0)
                .max(if explained { 0.0 } else { 100.0 })
                .min(rc.width() / 2.0);
            p.galley(
                pos2(rc.left(), rc.center().y - lg.size().y / 2.0),
                lg,
                ink::MUTE,
            );
            let color = match (k, item.status) {
                (0, Status::Error) => ink::ERR,
                (0, Status::Downloading) => ink::AMBER,
                _ => ink::INK,
            };
            let g = ink::elide(&p, value, ink::num(12.5), color, rc.width() - at);
            let cut = g.size().x >= rc.width() - at - 1.0;
            p.galley(
                pos2(rc.left() + at, rc.center().y - g.size().y / 2.0),
                g,
                color,
            );
            let resp = ui.interact(
                rc,
                egui::Id::unique(("status-row", item.id, label)),
                egui::Sense::hover(),
            );
            winui::expose(
                &resp,
                egui::Role::Label,
                &spoken_name(label, value),
                true,
                None,
            );
            if cut {
                resp.on_hover_text(value);
            } else if label == t("Server") && !tip.is_empty() {
                resp.on_hover_text(&tip);
            }
        }
        if explained {
            let reason = crate::i18n::sentence_start(item.error.as_deref().unwrap_or_default());
            let g = p.layout(reason, ink::sans(12.0), ink::INK, w);
            p.galley(area.min + vec2(0.0, FIGURE_H + 4.0), g, ink::INK);
        }
    }

    /// The deferred Rename (`Item::rename_on_complete`): a name for the file once it is whole,
    /// saved by Confirm, Enter or a moment without typing.
    fn rename_row(&mut self, ui: &mut Ui, item: &Item) {
        // i18n: noun: label before the deferred new file or folder name in the progress window
        let label = t("Rename");
        // i18n: verb: button that saves the deferred rename in the progress window
        let confirm = t("Confirm");
        // i18n: status shown beside the Rename box once the new name is saved
        let saved_text = t("Saved");
        let disabled_reason = (item.status != Status::Complete)
            .then_some(self.rename_disabled_reason)
            .flatten();
        let enabled = item.status != Status::Complete && disabled_reason.is_none();
        let validated =
            crate::deferred_rename::validate_name(&self.rename_text).and_then(|n| match &n {
                Some(name) if crate::deferred_rename::too_long_for(item, name) => {
                    Err(crate::deferred_rename::RenameError::TooLongForFolder)
                }
                _ => Ok(n),
            });
        let error_reason = if enabled {
            validated.as_ref().err().copied().map(rename_error_message)
        } else {
            None
        };
        // A name too long for the folder is never saved by the idle auto-save either.
        if validated.is_err() {
            self.rename_edited_at = None;
        }
        let dirty = matches!(&validated, Ok(norm) if *norm != self.rename_saved);
        let can_confirm = enabled
            && validated.is_ok()
            && (dirty || (!self.rename_text.trim().is_empty() && !self.rename_show_saved));

        let w = ui.available_width();
        let mut clicked = false;
        let mut edit = None;
        ui.allocate_ui_with_layout(
            vec2(w, 28.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.label(
                    egui::RichText::new(label)
                        .font(ink::sans(12.0))
                        .color(ink::MUTE),
                );
                let button_w = (text_w(ui, confirm) + 22.0).max(64.0);
                let saved_w = if self.rename_show_saved && enabled {
                    text_w(ui, saved_text) + 8.0
                } else {
                    0.0
                };
                let box_w = (ui.available_width() - button_w - saved_w - 16.0).max(80.0);
                ui.add_enabled_ui(enabled, |ui| {
                    edit = Some(ink::field(ui, &mut self.rename_text, box_w, false, label));
                });
                ui.add_enabled_ui(can_confirm, |ui| {
                    clicked = ink::button_sized(ui, confirm, Look::Plain, button_w, 28.0).clicked();
                });
                if enabled && self.rename_show_saved {
                    ui.label(
                        egui::RichText::new(saved_text)
                            .font(ink::sans(12.0))
                            .color(ink::AMBER),
                    );
                }
            },
        );
        let Some(edit) = edit else { return };
        if edit.changed() {
            self.on_rename_text_changed(std::time::Instant::now());
            if let Some(wait) = self.poll_rename_autosave(std::time::Instant::now()) {
                ui.ctx()
                    .request_repaint_after(wait + std::time::Duration::from_millis(15));
            }
        }
        if error_reason.is_some() {
            ui.painter().rect_stroke(
                edit.rect,
                CornerRadius::same(6),
                Stroke::new(1.0, ink::ERR),
                StrokeKind::Inside,
            );
        }
        if let Some(reason) = error_reason.or(disabled_reason) {
            edit.clone()
                .on_hover_text(t(reason))
                .on_disabled_hover_text(t(reason));
        }
        let enter = edit.has_focus() && winui::take_key(ui, egui::Key::Enter);
        let assistive = winui::value_set_by_assistive(&edit);
        if enabled
            && (clicked || enter || assistive)
            && let Ok(norm) = validated
            && (dirty || norm.is_some())
        {
            self.commit_rename(norm);
        }
    }

    /// Pause or Resume, Cancel and, when the site sent a page, Open in browser; Show or Hide
    /// details at the right.
    fn buttons(&mut self, ui: &mut Ui, item: &Item) -> Action {
        let mut action = Action::None;
        // The site sent its page instead of the file (#701): a button opens the link in the
        // browser, which gets past the page (its download then comes back to MDM).
        let web_page = item.got_web_page();
        let live = item.live_state();
        self.live_stream |=
            live.is_some() || matches!(item.video_helper(), Some(mdm_tools::streams::Helper::Live));
        let endless = item.endless();
        self.endless |= endless;
        let running = item.status == Status::Downloading;
        let (label, kind) = pause_button(item.status, live, endless);
        let w = ui.available_width();
        ui.allocate_ui_with_layout(
            vec2(w, 28.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.add_enabled_ui(kind != ButtonKind::Disabled, |ui| {
                    if ink::button_sized(ui, t(label), Look::Accent, 84.0, 28.0).clicked() {
                        action = pause_action(running, live, endless);
                    }
                });
                if ink::button_sized(ui, t("Cancel"), Look::Plain, 72.0, 28.0).clicked() {
                    action = Action::Cancel;
                }
                // i18n: button in a download's progress window when the site sent a web page (a waiting page, a captcha) instead of the file: opens the download's link in the web browser
                if web_page
                    && ink::button_sized(ui, t("Open in browser"), Look::Plain, 0.0, 28.0).clicked()
                {
                    crate::launch::open_page(item.url.as_str());
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let label = if self.details {
                        mark("<< Hide details")
                    } else {
                        mark("Show details >>")
                    };
                    if ink::button_sized(ui, t(label), Look::Plain, 0.0, 28.0).clicked() {
                        self.details = !self.details;
                    }
                });
            },
        );
        action
    }
}

/// Where each connection's part of the file is: the bar's second line, from each part's start
/// as far as it has come.
fn segment_strip(ui: &mut Ui, item: &Item, segments: &[(u64, f64)]) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, 8.0), egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(2), ink::RAISE);
    let Some(total) = item.size.filter(|t| *t > 0) else {
        return;
    };
    let p = p.with_clip_rect(rect);
    for &(start, done) in segments {
        if let Some((a, b)) = segment_columns(start, done, total, f64::from(w)) {
            p.rect_filled(
                Rect::from_x_y_ranges(rect.left() + a..=rect.left() + b, rect.y_range()),
                0.0,
                ink::amber_a(210),
            );
        }
        let at = rect.left() + (start as f64 / total as f64 * f64::from(w)) as f32;
        p.vline(at, rect.y_range(), Stroke::new(1.0, ink::INK));
    }
}

impl Progress {
    /// The status page's figures (its Status, File size, Downloaded, Transfer rate, Time left and
    /// Resume capability rows: label and value), for the desktop's page and the phone's sheet;
    /// and whether a failure's explanation takes the place of all but Status.
    fn figures(
        &self,
        item: &Item,
        snap: Option<&Snapshot>,
        frac: Option<f64>,
    ) -> (Vec<(&'static str, String)>, bool) {
        let web_page = item.got_web_page();
        // A failure that takes a paragraph to explain: the reason under "Error", in the rows of
        // the sizes and times, which say nothing then (a site's page, #701; an answer far smaller
        // than the browser's file, #1460; a video's failed merge, what stays for Resume).
        let explained = web_page || item.got_other_answer() || item.merge_failed();
        let status = match item.status {
            // A live stream being recorded or saved shows no progress of its own: said first.
            _ if let Some(live) = live_status(item.live_state()) => live.to_owned(),
            // A torrent reading and checking its files says so, not "Receiving data" (#39).
            _ if let Some(checking) = item.torrent_checking() => checking,
            // After the last byte: the file checked, a video's streams joined (#736), as the
            // list says, not "Connecting...".
            _ if let Some(finishing) = item.finishing(false) => finishing,
            Status::Downloading => {
                // A video (yt-dlp) has no engine connections: data arriving is the sign.
                let receiving = snap.is_some_and(|s| {
                    s.connections
                        .iter()
                        .any(|c| matches!(c.status, ConnStatus::Receiving))
                }) || ((item.video.is_some() || item.torrent.is_some())
                    && item.rate() > 0.0);
                // Every byte in and none on its way (#736): the last of it written out, the
                // file named; nothing is connecting.
                let completing = item.torrent.is_none()
                    && snap.is_some_and(|s| {
                        s.state == mdm_engine::download::State::Completing
                            || (s.size.is_some_and(|t| t > 0 && s.downloaded >= t)
                                && !s
                                    .connections
                                    .iter()
                                    .any(|c| matches!(c.status, ConnStatus::Connecting)))
                    });
                if completing {
                    // i18n: a download's status: every byte is in, the file is being written out and given its name
                    crate::i18n::t("Finishing...")
                } else if receiving {
                    crate::i18n::t("Receiving data...")
                } else {
                    crate::i18n::t("Connecting...")
                }
                .to_owned()
            }
            // i18n: a download's status (state it is in, not a command): finished
            Status::Complete => crate::i18n::t("Complete").to_owned(),
            // i18n: a download's status (state it is in, not a command): stopped for now
            Status::Stopped => crate::i18n::t("Paused").to_owned(),
            // i18n: a download's status (state it is in, not a command): waiting in a queue
            Status::Queued => crate::i18n::t("Waiting").to_owned(),
            // The site's page instead of the file (#701): why, and what to do, under it.
            Status::Error if explained => crate::i18n::t("Error").to_owned(),
            Status::Error => crate::i18n::fmt(
                // i18n: a download's status: it failed, with the reason
                crate::i18n::t("Error: {error}"),
                &[(
                    "error",
                    // i18n: the reason a download failed is not known
                    item.error.as_deref().unwrap_or(crate::i18n::t("unknown")),
                )],
            ),
        };
        let rows = vec![
            // i18n: noun: label before the download's state
            (crate::i18n::mark("Status"), status),
            (
                crate::i18n::mark("File size"),
                item.size.map_or(String::new(), size3),
            ),
            (
                // i18n: label before the amount received so far
                crate::i18n::mark("Downloaded"),
                match frac {
                    // No size: only how much has come, no 0 % that never moves.
                    None => size3(item.downloaded),
                    Some(frac) if crate::i18n::code() == "en" => {
                        format!("{} ( {:.2} % )", size3(item.downloaded), frac * 100.0) // not translated: English path (IDM's spacing)
                    }
                    Some(frac) => format!(
                        "{} ( {} )",
                        size3(item.downloaded),
                        crate::i18n::percent(frac, 2)
                    ),
                },
            ),
            (
                crate::i18n::mark("Transfer rate"),
                // Every byte in (#736): nothing comes in while the file is checked or joined.
                if item.status == Status::Downloading && !item.past_last_byte() {
                    // The limit holding it back beside the speed (#1191).
                    let rate = model::rate(item.rate());
                    match self.limit {
                        Some(limit) => limit.after(&rate),
                        None => rate,
                    }
                } else {
                    String::new()
                },
            ),
            (crate::i18n::mark("Time left"), item.time_left()),
            (
                // i18n: label: whether the server lets a stopped download continue (Yes / No)
                crate::i18n::mark("Resume capability"),
                match item.resumable {
                    Some(true) => crate::i18n::t("Yes"),
                    Some(false) => crate::i18n::t("No"),
                    None => "",
                }
                .to_owned(),
            ),
        ];
        (rows, explained)
    }
}

fn rename_error_message(err: crate::deferred_rename::RenameError) -> &'static str {
    use crate::deferred_rename::RenameError;
    match err {
        // i18n: reason shown on the Rename box when the entered name ends with a period
        RenameError::TrailingDot => crate::i18n::mark("A file name cannot end with a dot"),
        // i18n: reason shown on the Rename box when the entered name exceeds the length limit
        RenameError::TooLong => crate::i18n::mark("The name is too long"),
        // i18n: reason shown on the Rename box when the entered name is too long for the download's folder (the system's limit, counting the temporary files saved beside the file while it downloads)
        RenameError::TooLongForFolder => crate::i18n::mark("The name is too long for this folder"),
        // i18n: reason shown on the Rename box when the entered name has a forbidden character
        RenameError::InvalidChar => {
            crate::i18n::mark("This character is not allowed in a file name")
        }
        // i18n: reason shown on the Rename box when the entered name is a reserved device name on Windows (CON, NUL, COM1…)
        RenameError::ReservedDevice => crate::i18n::mark("This name is reserved by Windows"),
    }
}

/// How much lower a torrent's details sit than a download's (and how much taller its window
/// is): its tab strip, where the connections caption is, would touch the buttons above.
fn torrent_drop(item: &Item) -> f32 {
    if item.torrent.is_some() { 6.0 } else { 0.0 }
}

impl Progress {
    /// A torrent's details: a tab strip where the connections caption is, the piece map in
    /// the segment bar, and the tab's table below.
    fn torrent_details(&mut self, ui: &mut Ui, p: &egui::Painter, o: Pos2, item: &Item) {
        let d = match item.live.as_ref().map(|l| &*l.dl) {
            Some(crate::model::Job::Torrent(run)) => Some(run.details()),
            // Finished and still shared (no Run): the session has it all the same, so the
            // tabs stay, the General tab's share ratio included.
            _ => self
                .host
                .as_ref()
                .and_then(|h| h.get())
                .zip(item.torrent.as_ref())
                .and_then(|(t, spec)| crate::torrents::details_of(&t, &spec.hash)),
        };
        let tabs = [
            // i18n: tab title: the torrent's files
            (TTab::Files, crate::i18n::mark("Files")),
            // i18n: tab title: the other computers sharing the torrent
            (TTab::Peers, crate::i18n::mark("Peers")),
            // i18n: tab title: the servers that list the peers
            (TTab::Trackers, crate::i18n::mark("Trackers")),
            // i18n: tab title: the parts the torrent is made of
            (TTab::Pieces, crate::i18n::mark("Pieces")),
            // i18n: tab title: general information
            (TTab::General, crate::i18n::mark("General")),
        ];
        // The usual tab control (the Scheduler's and Options' look): tabs sized to their
        // labels from the leading edge, the page under them holding the piece map and the
        // table.
        let english: Vec<&str> = tabs.iter().map(|t| t.1).collect();
        let light: Vec<winui::LightTab> = winui::tab_row(p, &english, 16.0, 530.0, 2.0, 8.0)
            .into_iter()
            .zip(tabs.iter())
            .map(|((x0, x1, _), (_, label))| winui::LightTab {
                label,
                sel: (x0 - 2.0, x1 + 2.0),
                unsel: (x0, x1),
            })
            .collect();
        let current = tabs.iter().position(|t| t.0 == self.ttab).unwrap_or(0);
        if let Some(i) = winui::tabs_light(ui, o, r(o, 14.0, 226.0, 521.0, 180.0), &light, current)
        {
            self.ttab = tabs[i].0;
        }
        let pieces = d.as_ref().map(|d| d.pieces.as_slice()).unwrap_or(&[]);
        piece_bar(p, o, pieces);
        let Some(d) = &d else {
            table(ui, p, o, "t-none", &[(25.0, "")], &[], &[], false, None);
            text(
                p,
                o.x + 25.0,
                o.y + 312.0,
                crate::i18n::t("Shown while the torrent is downloading."),
                winui::TEXT(),
            );
            return;
        };
        match self.ttab {
            TTab::Files => {
                let rows: Vec<Vec<String>> = d
                    .files
                    .iter()
                    .map(|(_, f, on, done)| {
                        let pct = if !on {
                            // i18n: a torrent file the user chose not to download
                            crate::i18n::t("Skipped").to_owned()
                        } else if f.size == 0 {
                            crate::i18n::percent(1.0, 0)
                        } else {
                            crate::i18n::percent(*done as f64 / f.size as f64, 1)
                        };
                        vec![f.path.display().to_string(), model::size(f.size), pct]
                    })
                    .collect();
                let ticks: Vec<bool> = d.files.iter().map(|f| f.2).collect();
                let clicked = files_table(ui, p, o, "t-files", &rows, &ticks, 6);
                // A box ticked or unticked (#39): the torrent downloads those files from now
                // on; the last one ticked can't be unticked (a torrent of nothing).
                if let Some(row) = clicked {
                    let mut on: Vec<bool> = ticks.clone();
                    on[row] = !on[row];
                    if on.iter().any(|b| *b) {
                        let chosen = d.files.iter().zip(&on).filter(|(_, b)| **b);
                        self.pending_choose = Some(Action::Choose {
                            files: chosen.clone().map(|(f, _)| f.0).collect(),
                            all: on.iter().all(|b| *b),
                            size: chosen.map(|(f, _)| f.1.size).sum(),
                        });
                    }
                }
            }
            TTab::Peers => {
                let rows: Vec<Vec<String>> = d
                    .peers
                    .iter()
                    .map(|q| {
                        vec![
                            q.addr.clone(),
                            q.client.clone().unwrap_or_default(),
                            model::size(q.fetched),
                            model::size(q.uploaded),
                        ]
                    })
                    .collect();
                table(
                    ui,
                    p,
                    o,
                    "t-peers",
                    &[
                        // i18n: column title: the web address (URL)
                        (25.0, crate::i18n::mark("Address")),
                        // i18n: column title: the peer's torrent program
                        (190.0, crate::i18n::mark("Client")),
                        // i18n: column title: how much came from the peer
                        (340.0, crate::i18n::mark("Received")),
                        // i18n: column title: how much went to the peer
                        (425.0, crate::i18n::mark("Sent")),
                    ],
                    &[185.0, 335.0, 420.0],
                    &rows,
                    false,
                    None,
                );
            }
            TTab::Trackers => {
                let rows: Vec<Vec<String>> = if d.trackers.is_empty() {
                    vec![vec![
                        crate::i18n::t("None: peers come from the DHT and other peers").into(),
                    ]]
                } else {
                    d.trackers.iter().map(|t| vec![t.clone()]).collect()
                };
                // i18n: column title: a server that lists the peers
                let head = [(25.0, crate::i18n::mark("Tracker"))];
                table(ui, p, o, "t-trackers", &head, &[], &rows, false, None);
            }
            TTab::Pieces => {
                let have = pieces.iter().filter(|b| **b).count();
                let head = crate::i18n::fmt(
                    // i18n: {have} and {total} = numbers of pieces; {size} = one piece's size
                    crate::i18n::t("{have} of {total} pieces ({size} each)"),
                    &[
                        ("have", &crate::i18n::integer(have as u64)),
                        ("total", &crate::i18n::integer(pieces.len() as u64)),
                        ("size", &model::size(u64::from(d.piece_length))),
                    ],
                );
                table(
                    ui,
                    p,
                    o,
                    "t-pieces",
                    &[(25.0, head.as_str())],
                    &[],
                    &[],
                    false,
                    None,
                );
                piece_legend(p, o);
                piece_grid(p, o, pieces);
            }
            TTab::General => {
                let st = d.stats.as_ref();
                let have = pieces.iter().filter(|b| **b).count();
                // What it sent in all its runs (#39; librqbit counts only this one), against what
                // it has: the same after a pause or a restart.
                let spec = item.torrent.as_ref();
                let sent = spec.map_or(0, |t| t.uploaded);
                let done = st.map_or(item.downloaded, |s| s.done);
                let ratio = crate::torrents::share_ratio_text(sent, done);
                let shared = spec.map_or(0, |t| t.seeded_secs);
                let hash = item
                    .torrent
                    .as_ref()
                    .map_or(String::new(), |t| t.hash.clone());
                let folder = item
                    .torrent
                    .as_ref()
                    .map_or(String::new(), |t| t.folder.display().to_string());
                let t = |s: &str| crate::i18n::t(s).to_owned();
                let rows = vec![
                    // i18n: the torrent's identifier
                    vec![t("Info hash"), hash],
                    vec![
                        t("Pieces"),
                        crate::i18n::fmt(
                            // i18n: {have} and {total} = numbers of pieces; {size} = one piece's size
                            crate::i18n::t("{have} of {total} ({size} each)"),
                            &[
                                ("have", &crate::i18n::integer(have as u64)),
                                ("total", &crate::i18n::integer(pieces.len() as u64)),
                                ("size", &model::size(u64::from(d.piece_length))),
                            ],
                        ),
                    ],
                    vec![
                        t("Peers"),
                        st.map_or(String::new(), |s| {
                            crate::i18n::fmt(
                                // i18n: {live} = peers connected now; {known} = peers heard of
                                crate::i18n::t("{live} connected, {known} known"),
                                &[
                                    ("live", &crate::i18n::integer(s.peers_live as u64)),
                                    ("known", &crate::i18n::integer(s.peers_seen as u64)),
                                ],
                            )
                        }),
                    ],
                    vec![
                        // i18n: how much was sent to other peers
                        t("Sent"),
                        model::size(sent),
                    ],
                    // i18n: sent divided by received
                    vec![t("Share ratio"), ratio],
                    vec![
                        // i18n: a torrent's General tab: how long it has been shared once finished, in all
                        t("Shared for"),
                        model::time(shared as f64),
                    ],
                    // i18n: label before the folder the torrent is saved in
                    vec![t("Saved in"), folder],
                    vec![
                        // i18n: noun: sharing the torrent with others after it is downloaded
                        t("Sharing"),
                        if self.keep_sharing {
                            // i18n: a torrent's sharing, when Torrent settings keep it on
                            t("Goes on after the download finishes")
                        } else {
                            t("Stops when the download finishes")
                        },
                    ],
                ];
                table(
                    ui,
                    p,
                    o,
                    "t-general",
                    &[
                        (25.0, crate::i18n::mark("Property")),
                        (130.0, crate::i18n::mark("Value")),
                    ],
                    &[125.0],
                    &rows,
                    false,
                    None,
                );
            }
        }
    }
}

/// The segment bar as a piece map: a column is filled when the pieces under it are there.
fn piece_bar(p: &egui::Painter, o: Pos2, pieces: &[bool]) {
    let (x0, y0) = (o.x + 17.0, o.y + 249.0);
    let border = crate::theme::colors().segment_border;
    fill(p, x0, y0, x0 + 512.0, y0, border);
    fill(p, x0, y0 + 14.0, x0 + 512.0, y0 + 14.0, border);
    fill(p, x0, y0, x0, y0 + 14.0, border);
    fill(p, x0 + 512.0, y0, x0 + 512.0, y0 + 14.0, border);
    let ix = o.x + 18.0;
    // Runs of equal columns, painted as one rectangle per row.
    let have = |c: usize| {
        if pieces.is_empty() {
            return false;
        }
        let a = c * pieces.len() / 511;
        let b = ((c + 1) * pieces.len() / 511).max(a + 1).min(pieces.len());
        pieces[a..b].iter().all(|x| *x)
    };
    let mut c = 0usize;
    while c < 511 {
        let on = have(c);
        let mut e = c;
        while e + 1 < 511 && have(e + 1) == on {
            e += 1;
        }
        for (row, cols) in seg_rows().enumerate() {
            let v = if on { cols.1 } else { cols.0 };
            let y = y0 + 1.0 + row as f32;
            fill(p, ix + c as f32, y, ix + e as f32, y, v);
        }
        c = e + 1;
    }
}

/// The Pieces tab's key, at the header's right: have / some / missing.
fn piece_legend(p: &egui::Painter, o: Pos2) {
    let (done, partial, missing) = piece_colors();
    let mut x = o.x + 505.0;
    for (c, label) in [
        // i18n: legend: pieces not downloaded yet
        (missing, crate::i18n::mark("Missing")),
        // i18n: legend: pieces partly downloaded
        (partial, crate::i18n::mark("Some")),
        // i18n: legend: pieces downloaded
        (done, crate::i18n::mark("Have")),
    ] {
        let label = crate::i18n::t(label);
        x -= winui::text_width(p, label);
        text(p, x, o.y + 290.0, label, winui::TEXT());
        x -= 10.0;
        p.rect_filled(
            winui::rect(egui::Rect::from_min_size(
                egui::pos2(x, o.y + 282.0),
                egui::vec2(7.0, 7.0),
            )),
            1.0,
            c,
        );
        x -= 14.0;
    }
}

/// Pieces there, partly there (a square standing for several), missing.
fn piece_colors() -> (Color32, Color32, Color32) {
    let c = crate::theme::colors();
    (c.piece, c.piece_partial, c.piece_missing)
}

/// The Pieces tab: one square per piece (or per group of pieces when there are many).
fn piece_grid(p: &egui::Painter, o: Pos2, pieces: &[bool]) {
    if pieces.is_empty() {
        return;
    }
    let (left, top, w, h) = (o.x + 22.0, o.y + 302.0, 498.0, 94.0);
    let cols = (w / 7.0) as usize;
    let rows = (h / 7.0) as usize;
    let cells = (cols * rows).min(pieces.len());
    let (done, partial, missing) = piece_colors();
    for k in 0..cells {
        let a = k * pieces.len() / cells;
        let b = ((k + 1) * pieces.len() / cells)
            .max(a + 1)
            .min(pieces.len());
        let got = pieces[a..b].iter().filter(|x| **x).count();
        let c = if got == b - a {
            done
        } else if got > 0 {
            partial
        } else {
            missing
        };
        let (x, y) = (
            left + (k % cols) as f32 * 7.0,
            top + (k / cols) as f32 * 7.0,
        );
        p.rect_filled(
            winui::rect(egui::Rect::from_min_size(
                egui::pos2(x, y),
                egui::vec2(6.0, 6.0),
            )),
            1.0,
            c,
        );
    }
}

/// The Files tab's table of a torrent's files, ticked or not: the progress window's (`shown`: 6
/// rows) and the Files window's (torrentfiles.rs, taller). The row whose box was clicked.
pub(crate) fn files_table(
    ui: &mut Ui,
    p: &egui::Painter,
    o: Pos2,
    id: &str,
    rows: &[Vec<String>],
    checks: &[bool],
    shown: usize,
) -> Option<usize> {
    table_sized(
        ui,
        p,
        o,
        id,
        &[
            (25.0, crate::i18n::mark("File")),
            (335.0, crate::i18n::mark("Size")),
            (430.0, crate::i18n::mark("Done")),
        ],
        &[330.0, 425.0],
        rows,
        true,
        Some(checks),
        shown,
    )
}

/// The height of a [`table_sized`] of `shown` rows' body (the progress window's 6: 100 px).
pub(crate) fn table_body_height(shown: usize) -> f32 {
    17.0 * shown as f32 - 2.0
}

/// A table in the connections table's frame: headers at x, column lines at `seps`, rows of
/// text cut to their column (whole on hover), scrolled by the wheel. `checks`: a check box
/// before each row's icon, ticked or not (the Files tab); the row whose box was clicked.
#[allow(clippy::too_many_arguments)]
fn table(
    ui: &mut Ui,
    p: &egui::Painter,
    o: Pos2,
    id: &str,
    heads: &[(f32, &str)],
    seps: &[f32],
    rows: &[Vec<String>],
    icons: bool,
    checks: Option<&[bool]>,
) -> Option<usize> {
    table_sized(ui, p, o, id, heads, seps, rows, icons, checks, 6)
}

/// A table cell's display text: file names and paths in column 0 are isolated as left-to-right
/// runs so leading or trailing punctuation such as `_CON.txt` isn't reordered in right-to-left
/// layouts (#2197).
fn table_cell_text(icons: bool, col: usize, cell: &str) -> std::borrow::Cow<'_, str> {
    if icons && col == 0 {
        std::borrow::Cow::Owned(crate::i18n::ltr(cell))
    } else {
        std::borrow::Cow::Borrowed(cell)
    }
}

/// [`table`] showing `shown` rows: it grows down from the same top.
#[allow(clippy::too_many_arguments)]
fn table_sized(
    ui: &mut Ui,
    p: &egui::Painter,
    o: Pos2,
    id: &str,
    heads: &[(f32, &str)],
    seps: &[f32],
    rows: &[Vec<String>],
    icons: bool,
    checks: Option<&[bool]>,
    shown: usize,
) -> Option<usize> {
    let mut clicked = None;
    let body_h = table_body_height(shown);
    let outer = r(o, 17.0, 273.0, 513.0, body_h + 28.0);
    winui::solid(p, outer, winui::FIELD_EDGE());
    let (bg, head, line) = (
        winui::FIELD(),
        winui::LIST_HEADER(),
        crate::theme::colors().header_sep,
    );
    fill(
        p,
        o.x + 18.0,
        o.y + 274.0,
        o.x + 528.0,
        o.y + 299.0 + body_h,
        bg,
    );
    fill(p, o.x + 19.0, o.y + 275.0, o.x + 527.0, o.y + 298.0, head);
    for x in seps {
        winui::header_divider(p, o.x + x, o.y + 275.0, o.y + 298.0, line);
    }
    for (x, h) in heads {
        text(p, o.x + x, o.y + 290.0, crate::i18n::t(h), winui::TEXT());
    }
    let visible = shown;
    // Per window: each progress window scrolls its own tables.
    let key = egui::Id::unique(("torrent-table", id, ui.ctx().viewport_id()));
    let body = r(o, 19.0, 299.0, 508.0, body_h);
    let first = first_row(ui, key, body, rows.len(), visible);
    let clip = p.with_clip_rect(body);
    let right_of = |c: usize| seps.get(c).map_or(o.x + 520.0, |x| o.x + x - 4.0);
    for (k, row) in rows.iter().skip(first).take(visible + 1).enumerate() {
        let top = o.y + 299.0 + 17.0 * k as f32;
        for (c, cell) in row.iter().enumerate() {
            let mut x = heads.get(c).map_or(o.x + 25.0, |h| o.x + h.0);
            // A table of files (the Files tab): each name after its type's icon, and its
            // check box first when files can be chosen (#39). Only rows wholly shown take a
            // click (the one cut off under the frame doesn't).
            if icons
                && c == 0
                && let Some(&ticked) = checks.and_then(|t| t.get(first + k))
            {
                let mut on = ticked;
                let at = egui::pos2(x - 4.0, top + 2.0);
                if k < visible && winui::row_check(ui, &clip, at, &mut on, cell, (id, first + k)) {
                    clicked = Some(first + k);
                }
                x += 17.0;
            }
            if icons && c == 0 {
                crate::fileicons::paint_at(
                    ui,
                    &clip,
                    crate::fileicons::Kind::File(cell),
                    egui::pos2(x - 4.0, top),
                    16.0,
                );
                x += crate::fileicons::INDENT - 4.0;
            }
            let shown = table_cell_text(icons, c, cell);
            let (rect, cut) =
                winui::text_fit(&clip, x, top + 12.0, &shown, winui::TEXT(), right_of(c));
            // Cells hold info hashes, folders, trackers, peers: copyable (whole on hover).
            winui::copyable(ui, rect.intersect(body), (id, first + k, c), cell, cut);
        }
    }
    let track = r(o, 511.0, 275.0, 17.0, body_h + 24.0);
    rows_bar(ui, key, track, rows.len(), visible, first);
    clicked
}

/// The first row a table of `rows` rows showing `visible` at once can start at: the last ones
/// fill its body (#1101: 16 connections in 6 rows scroll to the 11th, 32 to the 27th).
fn last_first_row(rows: usize, visible: usize) -> usize {
    rows.saturating_sub(visible)
}

/// The first row a table (`key`, the window's own) shows: where it was left, moved by the wheel
/// over its `body`, never past the last rows. The header stays where it is: only the rows below
/// it scroll.
fn first_row(ui: &Ui, key: egui::Id, body: egui::Rect, rows: usize, visible: usize) -> usize {
    let last = last_first_row(rows, visible);
    let mut first = ui
        .ctx()
        .data(|d| d.get_temp::<usize>(key))
        .unwrap_or(0)
        .min(last);
    if ui.rect_contains_pointer(body) {
        let step = winui::wheel_steps(ui, key, body.height() / visible as f32, visible as f32);
        first = first.saturating_add_signed(step).min(last);
        ui.ctx().data_mut(|d| d.insert_temp(key, first));
    }
    first
}

/// A table's scroll bar over `track` (the main list's, `scrollbar::bar`) when its rows don't
/// all fit: dragged, clicked or its arrows pressed, it moves the table's first row
/// ([`first_row`]).
fn rows_bar(
    ui: &mut Ui,
    key: egui::Id,
    track: egui::Rect,
    rows: usize,
    visible: usize,
    first: usize,
) {
    if rows <= visible {
        return;
    }
    let mut pos = first as f32;
    if crate::scrollbar::bar(
        ui,
        key.with("bar"),
        track,
        true,
        rows as f32,
        visible as f32,
        1.0,
        &mut pos,
    ) {
        let first = (pos.round().max(0.0) as usize).min(last_first_row(rows, visible));
        ui.ctx().data_mut(|d| d.insert_temp(key, first));
    }
}

/// How far the check or the merge after the last byte has come (#736), when it is under way
/// and that is known.
fn finishing_fraction(snap: Option<&Snapshot>) -> Option<f64> {
    use mdm_engine::download::State;
    let s = snap.filter(|s| matches!(s.state, State::Verifying | State::Merging))?;
    s.finishing.map(|f| f.clamp(0.0, 1.0))
}

/// The columns a segment fills in the segment bar, from its start column's right to its end's
/// left, `total` bytes across `width` columns: a finished segment reaches the next one's start
/// column, so a finished download leaves no gap (#736). None when it fills none.
fn segment_columns(start: u64, done: f64, total: u64, width: f64) -> Option<(f32, f32)> {
    let col = |v: f64| (v / total as f64 * width).floor();
    let first = col(start as f64);
    let end = col((start as f64 + done).min(total as f64));
    let last = (end - 1.0).min(width - 1.0);
    (last > first).then_some(((first + 1.0) as f32, last as f32))
}

/// What the Pause button does (`pause_button` says it): resume a stopped download, keep an
/// endless stream (#1780, its only way to be kept), else pause (a live recording is saved by
/// the app's `halt`).
fn pause_action(running: bool, live: Option<mdm_tools::video::LiveState>, endless: bool) -> Action {
    if !running {
        Action::Resume
    } else if endless && live.is_none() {
        Action::Keep
    } else {
        Action::Pause
    }
}

/// The Pause button's label and kind: a live stream being recorded is stopped and saved (still
/// `Action::Pause`, the app's `halt` saves it), and while it is saved the button waits. An
/// endless stream (`Item::endless`, #1780) is stopped and kept (`Action::Keep`): only by this
/// button, its other stops keep nothing.
pub(crate) fn pause_button(
    status: Status,
    live: Option<mdm_tools::video::LiveState>,
    endless: bool,
) -> (&'static str, ButtonKind) {
    use mdm_tools::video::LiveState;
    match live {
        // i18n: button in a live stream's progress window: stop recording it and keep what was recorded as a video file
        Some(LiveState::Recording) => (crate::i18n::mark("Stop and save"), ButtonKind::Normal),
        Some(LiveState::Saving) => (crate::i18n::mark("Stop and save"), ButtonKind::Disabled),
        None if endless && status == Status::Downloading => {
            // i18n: button in the progress window of a download that never ends by itself (an internet radio, a camera feed: no size, can't be resumed): stop it and keep what has arrived as the finished file
            (crate::i18n::mark("Stop and keep"), ButtonKind::Normal)
        }
        None => match status {
            // i18n: verb: pause the download
            Status::Downloading => (crate::i18n::mark("Pause"), ButtonKind::Normal),
            // i18n: verb: continue the download
            Status::Stopped | Status::Error => (crate::i18n::mark("Resume"), ButtonKind::Normal),
            _ => (crate::i18n::mark("Pause"), ButtonKind::Disabled),
        },
    }
}

/// The labels the Pause button can show for one download, its width the widest's: "Stop and
/// save" only in a live stream's window, "Stop and keep" only in an endless stream's (#1780), so
/// no other's buttons move.
pub(crate) fn pause_labels(live_stream: bool, endless: bool) -> &'static [&'static str] {
    match (live_stream, endless) {
        (true, false) => &["Pause", "Resume", "Stop and save"],
        (false, true) => &["Pause", "Resume", "Stop and keep"],
        (true, true) => &["Pause", "Resume", "Stop and save", "Stop and keep"],
        (false, false) => &["Pause", "Resume"],
    }
}

/// A live stream's status (yt-dlp says no progress as it records): being saved, or recording;
/// before what any other download's says ("Receiving data...", "Connecting...").
fn live_status(live: Option<mdm_tools::video::LiveState>) -> Option<&'static str> {
    use mdm_tools::video::LiveState;
    match live? {
        // i18n: a live stream's status: stopped, and what was recorded being made into the video file kept
        LiveState::Saving => Some(crate::i18n::t("Saving...")),
        // i18n: a live stream's status: yt-dlp records it (it shows no progress, only the size so far)
        LiveState::Recording => Some(crate::i18n::t("Recording...")),
    }
}

/// Why yt-dlp downloads a video itself rather than MDM's engine (#769), as one short line.
fn helper_line(why: &mdm_tools::streams::Helper) -> String {
    use mdm_tools::streams::Helper;
    match why {
        // i18n: progress window, a video's line: MDM's own downloader can't take a live broadcast, so the helper program yt-dlp records it
        Helper::Live => crate::i18n::t("yt-dlp downloads it itself: a live stream").to_owned(),
        Helper::Pieces(_) => {
            // i18n: progress window, a video's line: a stream sent in many small pieces of a rare kind (Adobe HDS, Smooth Streaming), which the helper program yt-dlp downloads itself
            crate::i18n::t("yt-dlp downloads it itself: a stream in pieces").to_owned()
        }
        Helper::Protocol(protocol) => crate::i18n::fmt(
            // i18n: progress window, a video's line: {protocol} = a streaming protocol's short name (rtmp, rtsp, mms); MDM's own downloader doesn't speak it, so the helper program yt-dlp downloads it
            crate::i18n::t("yt-dlp downloads it itself: {protocol}"),
            &[("protocol", &protocol.to_ascii_uppercase())],
        ),
        Helper::Protected => {
            // i18n: progress window, a video's line: the stream is copy-protected (DRM), left to the helper program yt-dlp, which refuses it
            crate::i18n::t("yt-dlp downloads it itself: protected (DRM)").to_owned()
        }
        // i18n: progress window, a video's line: the helper program yt-dlp gave no address MDM's own downloader could use
        Helper::NoAddress => crate::i18n::t("yt-dlp downloads it itself").to_owned(),
    }
}

/// What a connection is doing, in words: the connections table's Info.
fn conn_info(status: &ConnStatus) -> String {
    match status {
        ConnStatus::Connecting => crate::i18n::t("Connecting...").to_owned(),
        ConnStatus::Receiving => crate::i18n::t("Receiving data...").to_owned(),
        ConnStatus::Retrying(e) => crate::i18n::fmt(
            // i18n: a connection's state: it failed and tries again, with the reason
            crate::i18n::t("Retrying: {error}"),
            &[("error", &crate::errors::describe(e))],
        ),
        ConnStatus::Finished => String::new(),
        ConnStatus::Failed(e) => crate::i18n::fmt(
            crate::i18n::t("Error: {error}"),
            &[("error", &crate::errors::describe(e))],
        ),
        ConnStatus::Retired { host, cap } => crate::i18n::fmt(
            // i18n: a connection closed because the server allows only that many
            &crate::i18n::tn(
                u64::from(*cap),
                "{host} allows {n} connection",
                "{host} allows {n} connections",
            ),
            &[("host", &crate::i18n::ltr(host))],
        ),
    }
}

/// The connections: N., Downloaded and Info, a few rows at a time.
fn connections(ui: &mut Ui, snap: Option<&Snapshot>) {
    let w = ui.available_width();
    let (area, _) = ui.allocate_exact_size(
        vec2(w, 22.0 + CONN_ROWS as f32 * 20.0),
        egui::Sense::hover(),
    );
    let p = ui.painter().clone();
    p.rect(
        area,
        CornerRadius::same(6),
        ink::PANEL,
        Stroke::new(1.0, ink::LINE),
        StrokeKind::Inside,
    );
    // Listed by connection number (the engine reports them in arrival order).
    let mut conns: Vec<_> = snap
        .map(|s| s.connections.iter().collect())
        .unwrap_or_default();
    conns.sort_by_key(|c| c.id);
    let cols = [10.0, 48.0, 150.0].map(|x| area.left() + x);
    for (x, title) in cols.into_iter().zip([
        // i18n: column title: connection number (abbreviation of Number)
        t("N."),
        // i18n: column title: bytes this connection received
        t("Downloaded"),
        // i18n: column title: what the connection is doing
        t("Info"),
    ]) {
        p.text(
            pos2(x, area.top() + 11.0),
            Align2::LEFT_CENTER,
            title.to_uppercase(),
            ink::sans(10.5),
            ink::DIM,
        );
    }
    let list = Rect::from_min_max(area.min + vec2(0.0, 22.0), area.max);
    p.hline(area.x_range(), list.top(), Stroke::new(1.0, ink::LINE));
    ui.scope_builder(egui::UiBuilder::new().max_rect(list), |ui| {
        egui::ScrollArea::vertical()
            .id_salt(("conn-scroll", ui.ctx().viewport_id()))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for c in conns {
                    let (row, resp) = ui
                        .allocate_exact_size(vec2(list.width() - 8.0, 20.0), egui::Sense::hover());
                    let p = ui.painter();
                    let y = row.center().y;
                    p.text(
                        pos2(cols[0], y),
                        Align2::LEFT_CENTER,
                        (c.id + 1).to_string(),
                        ink::num(12.0),
                        ink::MUTE,
                    );
                    p.text(
                        pos2(cols[1], y),
                        Align2::LEFT_CENTER,
                        size3(c.downloaded),
                        ink::num(12.0),
                        ink::INK,
                    );
                    let info = conn_info(&c.status);
                    let g = ink::elide(p, &info, ink::num(12.0), ink::MUTE, row.right() - cols[2]);
                    let cut = g.size().x >= row.right() - cols[2] - 1.0;
                    p.galley(pos2(cols[2], y - g.size().y / 2.0), g, ink::MUTE);
                    if cut {
                        resp.on_hover_text(&info);
                    }
                }
            });
    });
}

/// The width of `s` in the window's own face.
fn text_w(ui: &Ui, s: &str) -> f32 {
    ui.painter()
        .layout_no_wrap(s.to_owned(), ink::sans(12.5), ink::INK)
        .size()
        .x
}

/// A status row's name for a screen reader: its caption, then its whole value, with every `&`
/// doubled. [`winui::expose`] reads a single `&` as a keyboard mnemonic and drops it — right for a
/// button's own label, and wrong here, where the row draws its caption and its value as they are:
/// an address with a query string (`?seed=1406&rate=24K`) has to be read whole, and a file name
/// with one too (#1406, the review's fix: `expose` turns `&&` back into one `&`).
fn spoken_name(caption: &str, value: &str) -> String {
    let name = if value.is_empty() {
        caption.to_owned()
    } else {
        format!("{caption}: {value}")
    };
    name.replace('&', "&&")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The name a row is said with: caption, then value, and the value's own `&` doubled so that
    /// `winui::expose` (which reads `&&` as one `&`) says the address whole.
    #[test]
    fn a_row_with_a_query_string_is_said_whole() {
        assert_eq!(
            spoken_name(
                "Address",
                "http://127.0.0.1:8099/gen/2G/a.bin?seed=1406&rate=24K&Expires=7"
            ),
            "Address: http://127.0.0.1:8099/gen/2G/a.bin?seed=1406&&rate=24K&&Expires=7"
        );
        // A file name with one, in any row's value (and the caption as it is drawn: no `&` there).
        assert_eq!(
            spoken_name("File size", "2.000 GB & more"),
            "File size: 2.000 GB && more"
        );
    }

    #[test]
    fn a_row_without_a_value_is_its_caption_alone() {
        assert_eq!(spoken_name("Time left", ""), "Time left");
    }

    /// A live stream being recorded: its Pause button stops and saves it; while it is saved
    /// the button waits; every other download's is Pause or Resume as before. Only a live
    /// stream's window lays the button out for "Stop and save".
    #[test]
    fn a_recording_live_streams_pause_button_stops_and_saves_it() {
        use mdm_tools::video::LiveState;
        let label = |status, live| pause_button(status, live, false).0;
        let enabled = |status, live| pause_button(status, live, false).1 != ButtonKind::Disabled;
        let recording = Some(LiveState::Recording);
        let saving = Some(LiveState::Saving);
        assert_eq!(label(Status::Downloading, recording), "Stop and save");
        assert!(enabled(Status::Downloading, recording));
        assert_eq!(label(Status::Downloading, saving), "Stop and save");
        assert!(!enabled(Status::Downloading, saving));
        assert_eq!(label(Status::Downloading, None), "Pause");
        assert!(enabled(Status::Downloading, None));
        for status in [Status::Stopped, Status::Error] {
            assert_eq!(label(status, None), "Resume");
            assert!(enabled(status, None));
        }
        for status in [Status::Queued, Status::Complete] {
            assert_eq!(label(status, None), "Pause");
            assert!(!enabled(status, None));
        }
        for status in [
            Status::Downloading,
            Status::Stopped,
            Status::Error,
            Status::Queued,
        ] {
            for live in [None, recording, saving] {
                assert!(pause_labels(true, false).contains(&label(status, live)));
            }
            assert!(pause_labels(false, false).contains(&label(status, None)));
        }
        assert!(!pause_labels(false, false).contains(&"Stop and save"));
    }

    /// An endless stream (#1780) running: its Pause button stops and keeps it; stopped (by
    /// Cancel) it resumes as any other; only its window lays the button out for "Stop and keep".
    #[test]
    fn an_endless_streams_pause_button_stops_and_keeps_it() {
        let label = |status| pause_button(status, None, true).0;
        assert_eq!(label(Status::Downloading), "Stop and keep");
        assert!(pause_button(Status::Downloading, None, true).1 == ButtonKind::Normal);
        for status in [Status::Stopped, Status::Error] {
            assert_eq!(label(status), "Resume");
        }
        for status in [Status::Queued, Status::Complete] {
            assert_eq!(label(status), "Pause");
            assert!(pause_button(status, None, true).1 == ButtonKind::Disabled);
        }
        for status in [
            Status::Downloading,
            Status::Stopped,
            Status::Error,
            Status::Queued,
            Status::Complete,
        ] {
            assert!(pause_labels(false, true).contains(&label(status)));
            assert!(pause_labels(true, true).contains(&label(status)));
        }
        assert!(!pause_labels(false, false).contains(&"Stop and keep"));
        assert!(!pause_labels(true, false).contains(&"Stop and keep"));
    }

    /// The button keeps only an endless stream it shows "Stop and keep" for (the app's
    /// `keep_by_hand`); every other running download pauses (a recording saves), a stopped one
    /// resumes.
    #[test]
    fn only_an_endless_streams_button_keeps_it() {
        use mdm_tools::video::LiveState;
        assert!(matches!(pause_action(true, None, true), Action::Keep));
        assert!(matches!(pause_action(true, None, false), Action::Pause));
        let recording = Some(LiveState::Recording);
        assert!(matches!(
            pause_action(true, recording, false),
            Action::Pause
        ));
        for endless in [false, true] {
            assert!(matches!(pause_action(false, None, endless), Action::Resume));
        }
    }

    /// A live stream's status says it is saved, else that it records, before anything else
    /// would ("Receiving data...", "Connecting..."); any other download has none of its own.
    #[test]
    fn a_live_stream_says_it_is_saved_or_recorded_first() {
        use mdm_tools::video::LiveState;
        assert_eq!(live_status(Some(LiveState::Saving)), Some("Saving..."));
        assert_eq!(
            live_status(Some(LiveState::Recording)),
            Some("Recording...")
        );
        assert_eq!(live_status(None), None);
    }

    #[test]
    fn reopening_after_completion_ignores_the_previous_windows_frame_cache() {
        let ctx = egui::Context::default();
        let key = egui::Id::unique(("progress-pos", 7_u64));
        let want: Framed = ([548.0, 472.0], 1000, None);
        ctx.data_mut(|d| d.insert_temp(key.with("framed"), want.clone()));
        let reopened = Progress::new(7);
        assert!(
            reopened.needs_frame(&ctx, key, &want),
            "an equal cached size is not evidence that this new window has a frame or HWND"
        );
    }

    #[test]
    fn taskbar_follows_only_a_running_download_with_a_known_size() {
        let mut item = Item::new(
            7,
            "https://example.com/a".parse().unwrap(),
            std::path::PathBuf::from("a"),
        );
        item.size = Some(100);
        item.downloaded = 25;
        item.status = Status::Downloading;
        assert_eq!(taskbar_fraction(&item), Some(0.25));
        for status in [
            Status::Queued,
            Status::Stopped,
            Status::Error,
            Status::Complete,
        ] {
            item.status = status;
            assert_eq!(taskbar_fraction(&item), None, "{status:?}");
        }
        item.status = Status::Downloading;
        item.size = None;
        assert_eq!(taskbar_fraction(&item), None);
        item.size = Some(0);
        assert_eq!(taskbar_fraction(&item), None);
        item.size = Some(100);
        assert_eq!(taskbar_fraction(&item), Some(0.25), "resumed");
    }

    /// #1101: 16 or 32 connections in the table's 6 rows scroll as far as their last; fewer
    /// than fit don't scroll.
    #[test]
    fn a_table_scrolls_to_its_last_rows() {
        assert_eq!(last_first_row(1, 6), 0);
        assert_eq!(last_first_row(6, 6), 0);
        assert_eq!(last_first_row(8, 6), 2);
        assert_eq!(last_first_row(16, 6), 10);
        assert_eq!(last_first_row(32, 6), 26);
        assert_eq!(last_first_row(0, 6), 0);
    }

    /// A download of unknown size has no percentage in its title (from #384).
    #[test]
    fn the_title_has_a_percentage_only_with_a_size() {
        assert!(!window_title(None, "clip.mp4").contains('%'));
        assert!(window_title(Some(0.445), "clip.mp4").starts_with("44% "));
    }

    #[test]
    fn syncs_saved_rename_autosaves_and_ignores_unconfirmed_typing() {
        let mut item = Item::new(
            7,
            "https://example.com/unknown".parse().unwrap(),
            std::path::PathBuf::from("/tmp/unknown"),
        );
        item.rename_on_complete = Some("ArchivePack".into());

        let mut p = Progress::new(7);
        p.sync_rename_from_item(&item);
        assert_eq!(p.rename_text, "ArchivePack");
        assert!(p.rename_show_saved, "saved rename shows Saved");

        let t0 = std::time::Instant::now();
        p.rename_text = "Episode 02".into();
        p.on_rename_text_changed(t0);
        assert!(!p.rename_show_saved, "editing hides Saved until confirmed");
        assert_eq!(
            p.take_confirmed_rename(),
            None,
            "half-typed unconfirmed text before 3s is never promoted"
        );
        assert!(
            p.poll_rename_autosave(t0 + std::time::Duration::from_secs(2))
                .is_some(),
            "still waiting before 3 seconds"
        );
        assert!(
            p.poll_rename_autosave(t0 + std::time::Duration::from_secs(3))
                .is_none(),
            "3 seconds elapsed: auto-saves"
        );
        assert!(p.rename_show_saved, "Saved turns green after 3s idle");
        assert_eq!(p.take_confirmed_rename(), Some(Some("Episode 02".into())));

        p.rename_text = "bad/name".into();
        p.on_rename_text_changed(t0);
        assert_eq!(
            p.poll_rename_autosave(t0 + std::time::Duration::from_secs(5)),
            None
        );
        assert_eq!(p.take_confirmed_rename(), None);
    }

    #[test]
    fn file_table_cells_keep_left_to_right_order_in_rtl() {
        fn shown_rtl(text: &str) -> String {
            use unicode_bidi::{BidiInfo, Level};
            let info = BidiInfo::new(text, Some(Level::rtl()));
            let para = &info.paragraphs[0];
            info.reorder_line(para, para.range.clone())
                .chars()
                .filter(|c| !matches!(*c, '\u{2066}'..='\u{2069}'))
                .collect()
        }

        assert_eq!(shown_rtl("_CON.txt"), "CON.txt_");

        let isolated = table_cell_text(true, 0, "_CON.txt");
        assert_eq!(isolated.as_ref(), "\u{2066}_CON.txt\u{2069}");
        assert_eq!(shown_rtl(&isolated), "_CON.txt");

        for case in [
            "_file_.bin",
            "What_ Why_.txt",
            r"Season 1\x_y\f.bin",
            "123_456.txt",
            "(1) name.mkv",
        ] {
            let shown = table_cell_text(true, 0, case);
            assert_eq!(shown_rtl(&shown), case, "{case:?}");
        }

        let arabic = shown_rtl(&table_cell_text(true, 0, "_ملف.txt"));
        assert!(
            arabic.starts_with('_') && arabic.ends_with(".txt"),
            "{arabic:?}"
        );

        let cut = table_cell_text(true, 0, "_CON_long.txt")
            .chars()
            .take(5)
            .collect::<String>()
            + "...";
        assert_eq!(shown_rtl(&cut), "_CON...");

        let size_cell = table_cell_text(true, 1, "1.2 MB");
        assert!(matches!(size_cell, std::borrow::Cow::Borrowed("1.2 MB")));
        let plain_cell = table_cell_text(false, 0, "_CON.txt");
        assert!(matches!(plain_cell, std::borrow::Cow::Borrowed("_CON.txt")));
    }
}

#[cfg(test)]
mod segment_tests {
    use super::segment_columns;

    /// #736: two finished halves fill every column up to the next one's start, and the last one
    /// to the bar's end: no gap at 100 %.
    #[test]
    fn finished_segments_leave_no_gap() {
        let (total, width) = (1000, 511.0);
        assert_eq!(segment_columns(0, 500.0, total, width), Some((1.0, 254.0)));
        // The second one's start column is 255 (drawn red), its fill runs to the end.
        assert_eq!(
            segment_columns(500, 500.0, total, width),
            Some((256.0, 510.0))
        );
        // Under way: up to where it has come.
        assert_eq!(segment_columns(0, 100.0, total, width), Some((1.0, 50.0)));
        // Nothing yet, or less than a column: no fill.
        assert_eq!(segment_columns(0, 0.0, total, width), None);
        assert_eq!(segment_columns(500, 1.0, total, width), None);
    }
}

#[cfg(test)]
mod glide_tests {
    use super::{GLIDE_HOLD, GLIDE_MAX, Glide, glide_frame};

    /// Figures every quarter second (`delta` bytes more each), read by frames every 40 ms that
    /// don't fall on them, as the app reads them: (time, the figure, what is drawn) a frame.
    fn run(frames: usize, delta: u64) -> Vec<(f64, u64, f64)> {
        let mut g = Glide::default();
        (0..frames)
            .map(|k| {
                let now = k as f64 * 0.04;
                let real = (now / 0.25).floor() as u64 * delta;
                (now, real, g.step(now, real, &[(0, real)], false).done)
            })
            .collect()
    }

    /// The first figures are drawn as they are.
    #[test]
    fn the_first_figures_are_drawn_as_they_are() {
        let mut g = Glide::default();
        let d = g.step(3.0, 700, &[(0, 300), (1000, 400)], false);
        assert_eq!(d.done, 700.0);
        assert_eq!(d.segments, [(0, 300.0), (1000, 400.0)]);
    }

    /// Between figures that keep coming the bar never stops, never goes back and never passes
    /// the figure read; it stays less than two figures behind.
    #[test]
    fn steady_figures_glide_without_a_stop() {
        let frames = run(200, 500_000);
        let mut last = 0.0;
        for (k, &(now, real, drawn)) in frames.iter().enumerate() {
            assert!(drawn <= real as f64 + 1e-6, "past the figure at {now}");
            assert!(drawn >= last - 1e-6, "back at {now}");
            if now > 0.3 {
                assert!(drawn > last, "stopped at frame {k} ({now:.2} s)");
                assert!(drawn >= real as f64 - 2.0 * 500_000.0, "behind at {now}");
            }
            last = drawn;
        }
    }

    /// A figure below what is drawn (the download started over) is drawn at once.
    #[test]
    fn a_figure_that_goes_back_is_drawn_at_once() {
        let mut g = Glide::default();
        g.step(0.0, 0, &[(0, 0)], false);
        g.step(0.25, 1000, &[(0, 1000)], false);
        let d = g.step(0.40, 1000, &[(0, 1000)], false);
        assert!(d.done > 0.0 && d.done < 1000.0);
        let d = g.step(0.41, 10, &[(0, 10)], false);
        assert_eq!(d.done, 10.0);
        assert_eq!(d.segments, [(0, 10.0)]);
    }

    /// A finished download is drawn whole at once, not a glide behind its last figures: its
    /// window shows it whole before it gives way to Download complete; no frames of its own.
    #[test]
    fn a_finished_download_is_drawn_whole_at_once() {
        let mut g = Glide::default();
        g.step(0.0, 0, &[(0, 0)], false);
        g.step(0.25, 999, &[(0, 999)], false);
        let d = g.step(0.30, 999, &[(0, 999)], false);
        assert!(d.done < 999.0, "{}", d.done);
        let d = g.step(0.31, 1000, &[(0, 1000)], true);
        assert_eq!(d.done, 1000.0);
        assert_eq!(d.segments, [(0, 1000.0)]);
        assert_eq!(d.rate, 0.0);
        let d = g.step(0.35, 1000, &[(0, 1000)], true);
        assert_eq!(d.done, 1000.0);
    }

    /// A file's bar counts what has come before it is written (the engine's map moves later):
    /// it glides on its own figure all the same.
    #[test]
    fn the_bar_glides_on_its_own_figure() {
        let mut g = Glide::default();
        g.step(0.0, 0, &[(0, 0)], false);
        let d = g.step(0.25, 1000, &[(0, 0)], false);
        assert!(d.rate > 0.0);
        let d = g.step(0.40, 1000, &[(0, 0)], false);
        assert!(d.done > 0.0 && d.done < 1000.0, "{}", d.done);
        assert_eq!(d.segments, [(0, 0.0)]);
    }

    /// The segment map moves with the bar: together its segments are always what the bar shows,
    /// and a segment that comes (a connection split one) grows from nothing.
    #[test]
    fn the_segment_map_moves_with_the_bar() {
        let mut g = Glide::default();
        let mut now = 0.0;
        let mut segs = vec![(0u64, 0u64), (5_000, 0)];
        for k in 0..60 {
            if k % 6 == 0 {
                segs[0].1 += 300;
                segs[1].1 += 100;
                if k == 30 {
                    segs.push((8_000, 50));
                }
            }
            let done: u64 = segs.iter().map(|s| s.1).sum();
            let d = g.step(now, done, &segs, false);
            let sum: f64 = d.segments.iter().map(|s| s.1).sum();
            assert!(
                (sum - d.done).abs() < 1e-6,
                "map {sum} vs bar {} at {now}",
                d.done
            );
            for ((_, shown), (_, real)) in d.segments.iter().zip(&segs) {
                assert!(*shown <= *real as f64 + 1e-6);
            }
            now += 0.04;
        }
    }

    /// Once the figures stop moving the bar reaches them and the frames stop being asked for.
    #[test]
    fn frames_are_asked_for_only_while_the_figures_move() {
        let mut g = Glide::default();
        assert_eq!(g.step(0.0, 0, &[(0, 0)], false).rate, 0.0);
        let d = g.step(0.25, 100, &[(0, 100)], false);
        assert!((d.rate - 100.0 / (0.25 * 1.25)).abs() < 1e-9, "{}", d.rate);
        let d = g.step(0.25 + GLIDE_MAX, 100, &[(0, 100)], false);
        assert_eq!(d.done, 100.0);
        assert!(d.rate > 0.0, "moved lately");
        let d = g.step(0.25 + GLIDE_HOLD + 0.01, 100, &[(0, 100)], false);
        assert_eq!(d.done, 100.0);
        assert_eq!(d.rate, 0.0, "still: the app's own pace");
    }

    /// The window is drawn as often as its bar moves a pixel, 25 times a second at most (12.5
    /// while the main window is shown); a bar that moves less than a pixel between the app's own
    /// frames asks for none.
    #[test]
    fn frames_come_as_often_as_the_bar_moves_a_pixel() {
        use std::time::Duration;
        let mb = 1024.0 * 1024.0;
        let total = Some(100 * 1024 * 1024);
        // 100 MB at 10 MB/s: 51 pixels a second, at the cap.
        assert_eq!(
            glide_frame(10.0 * mb, total, 1.0, false),
            Some(Duration::from_millis(40))
        );
        assert_eq!(
            glide_frame(10.0 * mb, total, 1.0, true),
            Some(Duration::from_millis(80))
        );
        // At 2 MB/s: 10 pixels a second (15 at 150 %).
        let every = glide_frame(2.0 * mb, total, 1.0, false).unwrap();
        assert!((every.as_secs_f64() - 1.0 / (0.02 * 511.0)).abs() < 1e-3);
        assert_eq!(glide_frame(2.0 * mb, total, 1.0, true), Some(every));
        let every = glide_frame(2.0 * mb, total, 1.5, false).unwrap();
        assert!((every.as_secs_f64() - 1.0 / (0.03 * 511.0)).abs() < 1e-3);
        // At 0.5 MB/s: 2.6 pixels a second, the app's 4 frames do.
        for main in [false, true] {
            assert_eq!(glide_frame(0.5 * mb, total, 1.0, main), None);
            assert_eq!(glide_frame(0.0, total, 1.0, main), None);
            assert_eq!(glide_frame(10.0 * mb, None, 1.0, main), None);
            assert_eq!(glide_frame(10.0 * mb, Some(0), 1.0, main), None);
        }
    }
}

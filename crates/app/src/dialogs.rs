//! IDM's small dialogs as separate OS windows, laid out to the pixel from
//! notes/ui-spec/dialogs.md: "Enter new address to download", "Download File Info",
//! "Download complete". All coordinates below are client pixels from the spec.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use egui::{Pos2, Ui, ViewportId, pos2, vec2};

use crate::model;
use crate::winui;

pub enum Outcome<T> {
    Open,
    Done(T),
    Closed,
}

/// The small ink dialogs: their width, their side margin and their bottom bar.
pub(crate) const DIALOG_W: f32 = 400.0;
pub(crate) const DIALOG_PAD: f32 = 16.0;
pub(crate) const DIALOG_FOOT: f32 = 52.0;

/// The bottom bar of an ink dialog `w` × `height` whose client origin is `o`.
pub(crate) fn foot_of(o: Pos2, w: f32, height: f32) -> egui::Rect {
    egui::Rect::from_min_size(
        o + vec2(DIALOG_PAD, height - DIALOG_FOOT),
        vec2(w - 2.0 * DIALOG_PAD, DIALOG_FOOT),
    )
}
const MAIN_RECT: &str = "cdm-main-rect";
const MAIN_RECT_PX: &str = "cdm-main-rect-px";

thread_local! {
    /// The windows drawn in this frame and in the last one ([`saw_window`]).
    static WINDOWS: std::cell::RefCell<(BTreeSet<String>, BTreeSet<String>)> = Default::default();
}

/// The window `id` is drawn in this frame.
pub fn saw_window(id: &str) {
    WINDOWS.with(|w| w.borrow_mut().0.insert(id.to_owned()));
}

/// Logs the windows opened and closed since the last frame (the log, and the window tests).
pub fn log_windows() {
    WINDOWS.with(|w| {
        let (now, last) = &mut *w.borrow_mut();
        for opened in now.difference(last) {
            tracing::info!("window opened: {opened}");
        }
        for closed in last.difference(now) {
            tracing::info!("window closed: {closed}");
        }
        *last = std::mem::take(now);
    });
}

/// The main window publishes where it is each frame, for the dialogs to centre on: in points
/// with the zoom they are measured at, and in screen pixels (#1311).
pub fn publish_main_rect(ctx: &egui::Context) {
    let (rc, minimized) = ctx.input(|i| (i.viewport().outer_rect, i.viewport().minimized));
    if let Some(rc) = rc.filter(|_| minimized != Some(true)) {
        let zoom = ctx.zoom_factor();
        let px = rc * ctx.pixels_per_point();
        ctx.data_mut(|d| {
            d.insert_temp(egui::Id::unique(MAIN_RECT), (rc, zoom));
            d.insert_temp(egui::Id::unique(MAIN_RECT_PX), px);
        });
    }
}

/// The main window's outer rect as last published, in screen pixels.
fn main_rect_px(ctx: &egui::Context) -> Option<egui::Rect> {
    ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::unique(MAIN_RECT_PX)))
}

/// The main window's outer rect as last published, in points at the zoom drawn now (#262: the
/// same place on the screen is fewer points at a larger interface size).
fn main_rect(ctx: &egui::Context) -> Option<egui::Rect> {
    let (rc, zoom) = ctx.data(|d| d.get_temp::<(egui::Rect, f32)>(egui::Id::unique(MAIN_RECT)))?;
    let k = zoom / ctx.zoom_factor();
    Some(egui::Rect::from_min_max(
        (rc.min.to_vec2() * k).to_pos2(),
        (rc.max.to_vec2() * k).to_pos2(),
    ))
}

/// Where a dialog opens: centred over the main window (as IDM's are), inside the screen's work
/// area (its title bar first, for one larger than the screen), decided once when the dialog
/// first shows and kept until `forget_place` — so the user can still move it. Placed again when
/// the interface size changes (#262): the place is in points, which that changes.
///
/// The place in points goes to the new window's builder. On Windows the window is then put
/// where it belongs in screen pixels (`keep_placed`): winit reads the points at the scale of the
/// screen a new window opens on (the primary), not the main window's, which put a dialog of a
/// main window on a screen of another scale out of sight (#1311).
pub fn place(ctx: &egui::Context, key: egui::Id, client: [f32; 2]) -> Option<Pos2> {
    let zoom = ctx.zoom_factor();
    if let Some((p, z)) = ctx.data(|d| d.get_temp::<(Pos2, f32)>(key))
        && z == zoom
    {
        return Some(p);
    }
    // Where the main window is as the dialog opens, for keep_placed.
    if let Some(px) = main_rect_px(ctx) {
        ctx.data_mut(|d| d.insert_temp(key.with("main-px"), px));
    }
    let main = main_rect(ctx)?;
    // A fixed-frame dialog's outer size is client + (6, 29) (spec "Conventions").
    let outer = vec2(client[0] + 6.0, client[1] + 29.0);
    // The second of a kind and the ones after it a step further each (#1741).
    let mut p = (main.center() + cascade_offset(ctx, key) - outer / 2.0).round();
    if let Some(area) = crate::scale::work_area(ctx, main.center()) {
        let whole = vec2(client[0], client[1]) + crate::scale::frame(ctx);
        p = crate::scale::keep_inside(p, whole, area).round();
    }
    ctx.data_mut(|d| d.insert_temp(key, (p, zoom)));
    Some(p)
}

pub fn forget_place(ctx: &egui::Context, key: egui::Id) {
    ctx.data_mut(|d| {
        d.remove::<(Pos2, f32)>(key);
        d.remove::<egui::Rect>(key.with("main-px"));
    });
}

/// How far each window of a kind opens from the one numbered before it ([`Nth`]), in points: a
/// title bar and its frame, down and to the right, as the system cascades windows. Never fully over the one before.
const CASCADE_STEP: f32 = 28.0;

/// Where window `key` opens from the centre of the main window: its cascade step ([`Nth`],
/// given by `dialog_window` before it is placed) times [`CASCADE_STEP`]; nothing for the first.
fn cascade_offset(ctx: &egui::Context, key: egui::Id) -> egui::Vec2 {
    let k = ctx.data(|d| d.get_temp::<usize>(key.with("cascade")).unwrap_or(0)) as f32;
    vec2(CASCADE_STEP * k, CASCADE_STEP * k)
}

/// One of several windows of a kind open at once (#1741: a Download File Info for each link),
/// numbered from 1. The first is the window as it always was, its id and title its own; each
/// other one's id and title carry its number ("Download File Info (2)"), so that Windows finds
/// each by its title (`win32::find_own_window`) and a screen reader names them apart. Each opens
/// [`CASCADE_STEP`] further than the one numbered before it, so that none opens fully over
/// another. The questions a window asks (Create folder...) carry its number too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Nth(pub usize);

impl Nth {
    pub const FIRST: Nth = Nth(1);

    /// The window's id: `base` for the first, `base-n` for the others.
    pub fn id(self, base: &str) -> String {
        if self.0 <= 1 {
            base.to_owned()
        } else {
            format!("{base}-{}", self.0)
        }
    }

    /// `title` in the interface language, with the number for all but the first.
    pub fn title(self, title: &str) -> String {
        if self.0 <= 1 {
            return title.to_owned();
        }
        format!("{title} ({n})", n = (self.0 as u64))
    }

    /// Its steps from the first one's place ([`cascade_offset`]).
    fn cascade(self) -> usize {
        self.0.saturating_sub(1)
    }
}

/// How many passes after it is shown a window is still kept where [`place`] put it: its new
/// screen's scale, given as it is shown, resizes it (follow_scale), and it is centred again.
const PLACED_AFTER_SHOWN: u32 = 4;

/// Windows: the window `title` (opened at `key`'s [`place`]) put there in screen pixels, centred
/// on the main window at its actual size, on the main window's screen, whatever the scales of
/// the screens (#1311): before it is shown, and in its first passes when a new scale resized it.
/// The safety net under it: a window on no screen is brought onto the main window's.
fn keep_placed(ctx: &egui::Context, key: egui::Id, title: &str, shown: bool) {
    // Off-screen test runs keep their windows off the screens.
    if crate::offscreen() {
        return;
    }
    let after_key = key.with("placed-after");
    let size_key = key.with("placed-size");
    let after = ctx.data(|d| d.get_temp::<u32>(after_key).unwrap_or(0));
    if after >= PLACED_AFTER_SHOWN {
        return;
    }
    if shown {
        ctx.data_mut(|d| d.insert_temp(after_key, after + 1));
        ctx.request_repaint();
    }
    let Some(([l, t, r, b], visible)) = crate::win32::window_rect(title) else {
        return;
    };
    let at = egui::Rect::from_min_max(
        egui::pos2(l as f32, t as f32),
        egui::pos2(r as f32, b as f32),
    );
    let placed = ctx.data(|d| d.get_temp::<egui::Vec2>(size_key));
    // Not shown yet, the window found by the title is ours only while hidden (a progress window
    // may share its title with one on the screen). Shown, it is moved again only when a new
    // scale resized it; not when the user moved it.
    if (!shown && visible) || (shown && placed.is_some_and(|s| s == at.size())) {
        return;
    }
    let screens: Vec<crate::scale::Screen> = crate::win32::screens()
        .into_iter()
        .map(|(s, w)| crate::scale::Screen {
            rect: egui::Rect::from_min_max(
                egui::pos2(s[0] as f32, s[1] as f32),
                egui::pos2(s[2] as f32, s[3] as f32),
            ),
            work: egui::Rect::from_min_max(
                egui::pos2(w[0] as f32, w[1] as f32),
                egui::pos2(w[2] as f32, w[3] as f32),
            ),
        })
        .collect();
    let main = ctx.data(|d| d.get_temp::<egui::Rect>(key.with("main-px")));
    // Its cascade step (#1741), in pixels at the main window's scale.
    let step = cascade_offset(ctx, key) * ctx.pixels_per_point();
    let want = main.map_or(at.min, |m| {
        crate::scale::centred_on(m.translate(step), at.size(), &screens)
    });
    let want =
        crate::scale::onto_screens(egui::Rect::from_min_size(want, at.size()), main, &screens)
            .unwrap_or(want);
    ctx.data_mut(|d| d.insert_temp(size_key, at.size()));
    if (want - at.min).length() < 1.0 {
        return;
    }
    // Far from where the builder's place put it: what the screens were, for a report.
    if (want - at.min).length() > 64.0 {
        tracing::info!(
            "window {title:?} at {:?} put at {want:?} (main window {main:?}, screens {:?})",
            at.min,
            screens.iter().map(|s| s.rect).collect::<Vec<_>>()
        );
    }
    crate::win32::move_window(title, want.x as i32, want.y as i32);
}

/// A fixed-size window's client of `size` points as it can be shown on the screen around the
/// main window: no larger than the work area at the interface size (#262), [`scroll`]ed where
/// it is smaller.
pub fn shown_size(ctx: &egui::Context, size: [f32; 2]) -> [f32; 2] {
    let at = main_rect(ctx).map_or(Pos2::ZERO, |m| m.center());
    let fit = crate::scale::shown(vec2(size[0], size[1]), crate::scale::room(ctx, at));
    [fit.x, fit.y]
}

/// A window's whole client, `size` points laid out from the origin `body` gets, drawn in what
/// the window has: scrolled when that is smaller ([`shown_size`]; scale::pane). Interface size
/// keys (Ctrl + / Ctrl − / Ctrl 0) pressed in the window are taken here too.
pub fn scroll<R>(
    ui: &mut Ui,
    id: egui::Id,
    size: [f32; 2],
    body: impl FnOnce(&mut Ui, Pos2) -> R,
) -> R {
    crate::scale::pane(ui, id, vec2(size[0], size[1]), body)
}

/// The interface size changed while window `vid` is open (#262): true when it changed since the
/// last call (the caller frames it again, `dialog_frame`, `thin_frame`).
pub fn follow_scale(ctx: &egui::Context, vid: ViewportId, key: egui::Id) -> bool {
    let scale = ctx.input_for(vid, |i| i.pixels_per_point);
    let k = key.with("scale-seen");
    let seen = ctx.data(|d| d.get_temp::<f32>(k));
    ctx.data_mut(|d| d.insert_temp(k, scale));
    seen.is_some_and(|s| s != scale)
}

/// Window chrome shared by every dialog and the progress window: the caption's theme, and when
/// the window may be seen. winit gives a new window the *system* theme, so windows are created
/// hidden (`hidden_builder`), get their theme on the first frame and are shown on the next,
/// already right — no dark flash. The theme is re-sent whenever the wish changes. Call every
/// frame with `open` = false once the window is gone.
pub fn keep_theme(
    ctx: &egui::Context,
    vid: ViewportId,
    key: egui::Id,
    title: &str,
    dark: bool,
    open: bool,
) {
    let theme_key = key.with("theme");
    let shown_key = key.with("shown");
    let front_key = key.with("front");
    let caption_key = key.with("caption");
    // Not drawn in the last pass, the window is gone and this is a new one, hidden until it is
    // told otherwise, whatever the last one was told (#440).
    if !open || window_was_gone(ctx, key.with("theme-pass")) {
        ctx.data_mut(|d| {
            d.remove::<bool>(theme_key);
            d.remove::<bool>(shown_key);
            d.remove::<u32>(front_key);
            d.remove::<bool>(caption_key);
            d.remove::<u32>(key.with("placed-after"));
            d.remove::<egui::Vec2>(key.with("placed-size"));
        });
    }
    if !open {
        return;
    }
    let sent = ctx.data(|d| d.get_temp::<bool>(theme_key));
    if sent != Some(dark) {
        ctx.send_viewport_cmd_to(
            vid,
            egui::ViewportCommand::SetTheme(crate::theme::system_theme(dark)),
        );
        ctx.data_mut(|d| d.insert_temp(theme_key, dark));
        // The window is revealed on the next frame: make sure there is one.
        ctx.request_repaint();
    }
    // The theme went out in an earlier frame: show the window now.
    let shown = ctx.data(|d| d.get_temp::<bool>(shown_key).unwrap_or(false));
    // Where it belongs on the screens before it is seen (#1311).
    keep_placed(ctx, key, title, shown);
    if sent.is_some() && !shown {
        ctx.send_viewport_cmd_to(vid, egui::ViewportCommand::Visible(true));
        ctx.data_mut(|d| d.insert_temp(shown_key, true));
        // The next frame sees where it went (below).
        ctx.request_repaint();
    }
    // Shown (in an earlier frame), once: in front of the other programs' windows, where Windows
    // didn't give it the foreground (#208: Download File Info behind the browser that asked for
    // it). Not in off-screen test runs, whose windows stay out of the way,
    // and never for passive notices (Download complete). Elsewhere the window manager places a
    // new window and decides on its focus; an app has no say there.
    // Looked for in a few frames at most (its title may change meanwhile: a progress window's).
    {
        const TRIES: u32 = 30;
        let tries = ctx.data(|d| d.get_temp::<u32>(front_key).unwrap_or(0));
        if shown && !crate::offscreen() && tries < TRIES {
            let tries = match crate::win32::come_forward(title) {
                Some(lifted) => {
                    if lifted {
                        tracing::info!("window {title:?} shown behind another program's: lifted");
                    }
                    TRIES
                }
                None => {
                    ctx.request_repaint();
                    tries + 1
                }
            };
            ctx.data_mut(|d| d.insert_temp(front_key, tries));
        }
    }
    // Belt and braces, once per window and theme (until the window is found): asked every frame,
    // the window's thread waited on DWM, or on a busy window of this process while looking for
    // its own, in a stalled system (#633, #583).
    if ctx.data(|d| d.get_temp::<bool>(caption_key)) != Some(dark)
        && crate::win32::caption_dark(title, dark)
    {
        ctx.data_mut(|d| d.insert_temp(caption_key, dark));
    }
}

/// Whether the window `key` is drawn again after a pass that didn't draw it: egui destroys a
/// viewport a pass doesn't draw, so what was kept about its window went with it (a dialog that
/// ended without a closing pass, as Download File Info behind the Create folder question, #440).
/// False while it is drawn pass after pass, whatever the time between them (a minimized main
/// window runs its passes seconds apart). `key` is this caller's alone.
pub(crate) fn window_was_gone(ctx: &egui::Context, key: egui::Id) -> bool {
    let pass = ctx.cumulative_pass_nr();
    let last = ctx.data(|d| d.get_temp::<u64>(key));
    ctx.data_mut(|d| d.insert_temp(key, pass));
    last.is_none_or(|l| pass.saturating_sub(l) > 1)
}

/// The dialogs later downloads wait behind (the duplicate question): they
/// must be on the screen, even while the main window is minimized (Windows hides a window's owned
/// windows with it, leaving the downloads waiting behind one nobody can see, #440).
const QUEUE_GATES: [&str; 1] = ["duplicate"];

/// A window that must be on the screen and isn't (hidden, not minimized): shown again after a
/// moment, however it got that way, directly: winit believes it is still visible and ignores
/// `Visible(true)`. The other platforms have nothing to ask: CDM's windows have no owner there,
/// and the window manager doesn't say whether it shows a window.
fn keep_on_screen(ctx: &egui::Context, key: egui::Id, title: &str) {
    const AFTER_SECONDS: f64 = 1.5;
    let since_key = key.with("hidden-since");
    let shown = ctx.data(|d| d.get_temp::<bool>(key.with("shown")).unwrap_or(false));
    if !shown || !crate::win32::window_hidden(title) {
        ctx.data_mut(|d| d.remove::<f64>(since_key));
        return;
    }
    let now = ctx.input(|i| i.time);
    let since = ctx.data(|d| d.get_temp::<f64>(since_key));
    if since.is_some_and(|s| now - s >= AFTER_SECONDS) {
        tracing::warn!("window {title:?} was hidden: shown again");
        crate::win32::show_hidden(title);
        ctx.data_mut(|d| d.remove::<f64>(since_key));
    } else if since.is_none() {
        ctx.data_mut(|d| d.insert_temp(since_key, now));
    }
    ctx.request_repaint_after(std::time::Duration::from_millis(500));
}

/// A fixed-size dialog window whose client area is exactly `client` pixels; `body` gets the
/// client origin and paints at absolute spec coordinates.
pub(crate) fn window<T>(
    ctx: &egui::Context,
    id: &str,
    title: &str,
    client: [f32; 2],
    minimize: bool,
    bg: egui::Color32,
    mut body: impl FnMut(&mut Ui, Pos2) -> Outcome<T>,
) -> Outcome<T> {
    dialog_window(
        ctx,
        id,
        title,
        client,
        None,
        minimize,
        bg,
        Kind::Plain,
        Nth::FIRST,
        |ui, o, _| body(ui, o),
    )
}

/// A [`window`] that belongs to the main window, as a dialog to its program (the first start's
/// setup, #1839): the main window owns it, so it stays over the main window,
/// centred on it, out of the taskbar and the window switcher, as Windows does with the dialogs
/// the main window owns (`owned_by_main`).
pub(crate) fn window_of_main<T>(
    ctx: &egui::Context,
    id: &str,
    title: &str,
    client: [f32; 2],
    minimize: bool,
    bg: egui::Color32,
    mut body: impl FnMut(&mut Ui, Pos2) -> Outcome<T>,
) -> Outcome<T> {
    dialog_window(
        ctx,
        id,
        title,
        client,
        None,
        minimize,
        bg,
        Kind::OfMain,
        Nth::FIRST,
        |ui, o, _| body(ui, o),
    )
}

/// A question that must be answered (Yes / No, a countdown): a `window` that stays above the
/// app's other windows and takes the focus when it opens, so a click on the dialog that asked
/// it, or on the main window, never hides it behind them (on Windows it is also owned by the
/// main window).
pub(crate) fn question<T>(
    ctx: &egui::Context,
    id: &str,
    title: &str,
    client: [f32; 2],
    minimize: bool,
    bg: egui::Color32,
    mut body: impl FnMut(&mut Ui, Pos2) -> Outcome<T>,
) -> Outcome<T> {
    dialog_window(
        ctx,
        id,
        title,
        client,
        None,
        minimize,
        bg,
        Kind::Question,
        Nth::FIRST,
        |ui, o, _| body(ui, o),
    )
}

/// [`question`] asked by window number `nth` of its kind (#1741): numbered as it is.
#[allow(clippy::too_many_arguments)]
pub(crate) fn question_nth<T>(
    ctx: &egui::Context,
    id: &str,
    title: &str,
    client: [f32; 2],
    minimize: bool,
    bg: egui::Color32,
    nth: Nth,
    mut body: impl FnMut(&mut Ui, Pos2) -> Outcome<T>,
) -> Outcome<T> {
    dialog_window(
        ctx,
        id,
        title,
        client,
        None,
        minimize,
        bg,
        Kind::Question,
        nth,
        |ui, o, _| body(ui, o),
    )
}

/// How a dialog's window behaves towards the others.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Plain,
    /// A plain window that belongs to the main window ([`window_of_main`]).
    OfMain,
    /// Above the app's windows, taking the focus when it opens (`question`).
    Question,
}

#[allow(clippy::too_many_arguments)]
fn dialog_window<T>(
    ctx: &egui::Context,
    id: &str,
    title: &str,
    client: [f32; 2],
    // The least client of a dialog the user resizes ([`sizable_window`]); `client` is then the
    // one it opens with.
    least: Option<[f32; 2]>,
    minimize: bool,
    bg: egui::Color32,
    kind: Kind,
    nth: Nth,
    mut body: impl FnMut(&mut Ui, Pos2, [f32; 2]) -> Outcome<T>,
) -> Outcome<T> {
    let sizable = least.is_some();
    let modal = kind == Kind::Question;
    // The window's own id, numbered when it isn't the first of its kind (#1741).
    let id = nth.id(id);
    let id = id.as_str();
    saw_window(id);
    let key = egui::Id::unique(("dialog-pos", id));
    // The title in the interface language, numbered as the id (Win32 finds the window by it, so
    // it is used as is from here on).
    let title = nth.title(title);
    let title = title.as_str();
    let vid = ViewportId::from_hash_of(id);
    // A new window: nothing kept about the last one applies to it (#440).
    if window_was_gone(ctx, key.with("window-pass")) {
        forget_window(ctx, vid, key);
    }
    // As large as the screen allows at the interface size (#262): the rest scrolls. A window the
    // user resizes keeps asking for the size it opened with: the builder asking for another one
    // would size it again.
    let shown = if sizable {
        let start = key.with("start-size");
        ctx.data(|d| d.get_temp::<[f32; 2]>(start))
            .unwrap_or_else(|| {
                let s = shown_size(ctx, client);
                ctx.data_mut(|d| d.insert_temp(start, s));
                s
            })
    } else {
        shown_size(ctx, client)
    };
    // The window holds our title bar over the dialog's own layout.
    let cap = crate::winui::caption::CAPTION_H;
    let tall = |s: [f32; 2]| [s[0], s[1] + cap];
    // Its size now (resized by the user), as the last pass drew it.
    let now_key = key.with("size-now");
    let now = if sizable {
        ctx.data(|d| d.get_temp::<[f32; 2]>(now_key))
            .unwrap_or(shown)
    } else {
        shown
    };
    // Hidden until `keep_theme` has given it its theme (see there).
    let mut builder = crate::window_builder()
        .with_visible(false)
        .with_title(title)
        .with_inner_size(tall(shown))
        // The thin frame trims the sizing borders and keeps the size fixed; one the user
        // resizes keeps them.
        .with_resizable(sizable)
        .with_minimize_button(minimize)
        // One the user resizes can fill the screen too.
        .with_maximize_button(sizable);
    if let Some(least) = least {
        builder = builder.with_min_inner_size(tall(least));
    }
    // Every dialog carries the app icon: without one Windows draws its generic placeholder.
    builder = crate::quiet(builder.with_icon(crate::app_icon()));
    if modal {
        builder = builder.with_always_on_top();
    }
    // Its place in the cascade (#1741), for `place` and `keep_placed`.
    ctx.data_mut(|d| d.insert_temp(key.with("cascade"), nth.cascade()));
    if let Some(p) = place(ctx, key, tall(shown)) {
        builder = builder.with_position(p);
    }
    let out = ctx.show_viewport_immediate(vid, builder, |ui, _| {
        keyboard_to_click(ui.ctx());
        crate::winui::name_window(ui, title);
        // Painted in the pass that closes it too (see close_requested).
        let mut close = close_requested(ui);
        let out = egui::CentralPanel::no_frame()
            .frame(egui::Frame::new().fill(bg))
            .show(ui, |ui| {
                use crate::winui::caption::CaptionButton;
                let full = ui.max_rect();
                let mut buttons = vec![(CaptionButton::Close, true)];
                if sizable {
                    buttons.push((CaptionButton::Maximize, true));
                }
                if minimize {
                    buttons.push((CaptionButton::Minimize, true));
                }
                let hwnd = ui.ctx().data(|d| d.get_temp::<isize>(key.with("hwnd")));
                match drawn_title(ui, full.min, full.width(), title, &buttons, hwnd) {
                    Some(CaptionButton::Close) => close = true,
                    Some(CaptionButton::Minimize) => {
                        if let Some(hwnd) = hwnd {
                            crate::win32::minimize(hwnd);
                        }
                    }
                    _ => {}
                }
                let under = egui::Rect::from_min_max(full.min + vec2(0.0, cap), full.max);
                // A window the user resizes is laid out at the size it has, never under its least.
                let client = match least {
                    Some(least) => {
                        let has = under.size();
                        let shown = [has.x.max(least[0]), has.y.max(least[1])];
                        ui.ctx().data_mut(|d| d.insert_temp(now_key, shown));
                        shown
                    }
                    None => client,
                };
                // The layout, scrolled when the window is smaller.
                let mut rest = ui.new_child(egui::UiBuilder::new().max_rect(under));
                scroll(&mut rest, key, client, |ui, o| body(ui, o, client))
            })
            .inner;
        // A drop-down list opened from the keyboard, said to screen readers (#328).
        crate::chrome::tell_screen_readers(ui.ctx());
        if close { Outcome::Closed } else { out }
    });
    // A new scale keeps the size the user gave it.
    let rescaled = follow_scale(ctx, vid, key);
    // Give the window IDM's modal-dialog frame (3 px borders, 26 px caption) once it exists,
    // and again at a new size (a dialog that grows: the frame is sized from the client).
    {
        let framed = key.with("framed");
        let scale = ctx.input_for(vid, |i| i.pixels_per_point);
        // The size changing frames it again, as does a new scale (the interface size, #262;
        // another monitor's). A window the user resizes: the size it opened with (`shown` stays
        // that), framed again at the size it has now.
        let want = shown;
        if (rescaled || ctx.data(|d| d.get_temp::<[f32; 2]>(framed)) != Some(want))
            && crate::win32::dialog_frame(
                title,
                tall(now),
                !crate::theme::dark(),
                scale,
                owned_by_main(ctx, key, crate::win32::main_in_front),
                sizable,
            )
            // Then the system's caption off: the title bar is ours.
            && let Some(hwnd) = if sizable {
                crate::win32::resizable_frame(title, [bg.r(), bg.g(), bg.b()])
            } else {
                crate::win32::thin_frame(title, tall(now), scale)
            }
        {
            ctx.data_mut(|d| {
                d.insert_temp(framed, want);
                d.insert_temp(key.with("hwnd"), hwnd);
            });
        }
    }
    keep_theme(
        ctx,
        ViewportId::from_hash_of(id),
        key,
        title,
        // Every dialog follows the mode (the light dialogs too), its caption the theme's surface.
        crate::theme::dark(),
        matches!(out, Outcome::Open),
    );
    // A question takes the focus once it is shown (not while hidden for its theme). Windows
    // lifts and focuses in `keep_theme` once visible.
    let focused = key.with("focus-sent");
    if modal && matches!(out, Outcome::Open) && !crate::offscreen() {
        let shown = ctx.data(|d| d.get_temp::<bool>(key.with("shown")).unwrap_or(false));
        if shown && !ctx.data(|d| d.get_temp::<bool>(focused).unwrap_or(false)) {
            focus(ctx, ViewportId::from_hash_of(id));
            ctx.data_mut(|d| d.insert_temp(focused, true));
        }
    }
    if matches!(out, Outcome::Open) && QUEUE_GATES.contains(&id) {
        keep_on_screen(ctx, key, title);
    }
    if !matches!(out, Outcome::Open) {
        // #1852: a dialog of the main window's, brought back from the taskbar's button, closes
        // leaving the focus on the taskbar: Windows doesn't hand it to the owner there, and the
        // main window behind it stays without the keyboard. Brought forward while the dialog
        // still has the focus (Windows allows it then), the main window is where the person's
        // click leaves them. Not while another program is in front, and never for a dialog
        // opened over one (its own window, not the main window's).
        if !crate::offscreen()
            && crate::win32::owned_by_main_window(title)
            && crate::win32::main_should_come_back()
        {
            let _ = crate::win32::bring_own_forward(crate::MAIN_TITLE);
        }
        if let Some(hwnd) = ctx.data(|d| d.get_temp::<isize>(key.with("hwnd"))) {
            crate::win32::forget_caption(hwnd);
        }
        forget_window(ctx, vid, key);
    }
    out
}

/// What a dialog's window keeps while it is open, forgotten: the next opening is a new one (its
/// text boxes start afresh).
fn forget_window(ctx: &egui::Context, vid: ViewportId, key: egui::Id) {
    let opened = opening_key_of(vid);
    ctx.data_mut(|d| {
        let n = d.get_temp::<u64>(opened).unwrap_or(0);
        d.insert_temp(opened, n + 1);
        d.remove::<bool>(key.with("focus-sent"));
        d.remove::<[f32; 2]>(key.with("start-size"));
        d.remove::<[f32; 2]>(key.with("size-now"));
        d.remove::<bool>(key.with("of-main"));
        d.remove::<u32>(key.with("of-main-tries"));
    });
    forget_place(ctx, key);
    ctx.data_mut(|d| {
        d.remove::<[f32; 2]>(key.with("framed"));
        d.remove::<isize>(key.with("hwnd"));
        d.remove::<bool>(key.with("owned"));
    });
}

/// Whether this opening of a dialog is owned by the main window (Windows, `win32::dialog_frame`):
/// when it opens while the user works in the main window (`main_in_front`: it, or a dialog it
/// owns, in front), as IDM's dialogs are. One that opens over another program (Download File
/// Info or the duplicate question the browser asked for, a notice) or over a window of ours that
/// stands on its own (a progress window's question) stands on its own too: activating an owned
/// window brings its owner forward with it, so the main window came up behind it. Asked once per
/// opening, while the window is still hidden (before it takes the focus itself); a frame applied
/// again (a new size, another monitor's scale) keeps the answer.
fn owned_by_main(ctx: &egui::Context, key: egui::Id, main_in_front: impl FnOnce() -> bool) -> bool {
    let owned = key.with("owned");
    if let Some(known) = ctx.data(|d| d.get_temp::<bool>(owned)) {
        return known;
    }
    let answer = main_in_front();
    ctx.data_mut(|d| d.insert_temp(owned, answer));
    answer
}

/// A title bar we draw (where the window's frame is ours: win32::thin_frame), `width` points
/// wide at `o`, with `buttons` from the window's end; the button pressed. Where its buttons and
/// icon are goes to the window's hit test (win32::set_caption_hits), in client pixels, each
/// frame (`hwnd`: the window, once its frame is applied).
pub fn drawn_title(
    ui: &mut Ui,
    o: Pos2,
    width: f32,
    title: &str,
    buttons: &[(crate::winui::caption::CaptionButton, bool)],
    hwnd: Option<isize>,
) -> Option<crate::winui::caption::CaptionButton> {
    use crate::winui::caption::{CAPTION_H, CaptionButton};
    let rect = egui::Rect::from_min_size(o, egui::vec2(width, CAPTION_H));
    // A Maximize button is the frame's (Windows 11's Snap Layouts open over it): the system
    // hovers and presses it, and the bar draws what it says (as the main window's).
    let max_at = buttons
        .iter()
        .position(|(b, _)| *b == CaptionButton::Maximize);
    if let (Some(_), Some(h)) = (max_at, hwnd) {
        let m = crate::win32::max_button_state(h);
        crate::winui::caption::frame_maximize(m.hot, m.pressed);
    }
    let bar = crate::winui::caption::title_bar(ui, rect, title, buttons);
    if let Some(hwnd) = hwnd {
        let ppp = ui.ctx().pixels_per_point();
        let px = |r: egui::Rect| {
            let (a, b) = ((r.min - o) * ppp, (r.max - o) * ppp);
            [
                a.x.round() as i32,
                a.y.round() as i32,
                b.x.round() as i32,
                b.y.round() as i32,
            ]
        };
        crate::win32::set_caption_hits(
            hwnd,
            crate::win32::CaptionHits {
                strip_h: (CAPTION_H * ppp).round() as i32,
                icon: px(bar.icon),
                buttons: bar.buttons.iter().map(|r| px(*r)).collect(),
                max_button: max_at,
            },
        );
    }
    bar.pressed
}

/// Whether the window manager asked this window to close (its title bar's ×, Alt+F4, a
/// `WM_DELETE_WINDOW`). The window must still be painted in that pass, and the request honoured
/// after it: egui clears a dialog's window to transparent black before each pass, so a pass that
/// paints nothing leaves a black window on screen until the window is destroyed (#207: one to
/// several seconds).
pub(crate) fn close_requested(ui: &Ui) -> bool {
    ui.ctx().input(|i| i.viewport().close_requested())
}

/// Bring dialog `id` to the front with the keyboard focus once it shows (a window that opens by
/// itself with news, such as a new version found at start, as apps announce theirs). Call every
/// frame while it should; true once done. Off-screen test runs never take the focus.
pub fn focus_when_shown(ctx: &egui::Context, id: &str) -> bool {
    let key = egui::Id::unique(("dialog-pos", id));
    let shown = ctx.data(|d| d.get_temp::<bool>(key.with("shown")).unwrap_or(false));
    if !shown {
        return false;
    }
    if !crate::offscreen() {
        raise(ctx, ViewportId::from_hash_of(id));
    }
    true
}

fn opening_key_of(viewport: ViewportId) -> egui::Id {
    egui::Id::unique(("dialog-opening", viewport))
}

/// The inverse of `display_path`: relative paths are under the user profile.
pub fn resolve_path(s: &str) -> PathBuf {
    let p = PathBuf::from(s.trim());
    if p.is_absolute() {
        p
    } else {
        dirs::home_dir().map_or(p.clone(), |h| h.join(p))
    }
}

/// IDM's dialog size text, e.g. `60.00  MB` (two spaces, as measured).
pub fn dialog_size(b: u64) -> String {
    model::size(b).replacen(' ', "  ", 1)
}

/// User's decision when a server's certificate is refused (#1964).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CertChoice {
    Once,
    Always,
    Cancel,
}

/// Format a 64-char hex SHA-256 fingerprint into uppercase colon-separated pairs.
pub fn format_fingerprint(hex: &str) -> String {
    let upper = hex.to_ascii_uppercase();
    let mut out = String::with_capacity(upper.len() + upper.len() / 2);
    for (i, b) in upper.as_bytes().iter().enumerate() {
        if i > 0 && i % 2 == 0 {
            out.push(':');
        }
        out.push(*b as char);
    }
    out
}

/// Format `host` and `port` as a site label (omitting `:443`).
pub fn site_label(host: &str, port: u16) -> String {
    if port == 443 {
        host.to_owned()
    } else {
        format!("{host}:{port}")
    }
}

/// Lines of certificate details (Issuer, CN, SAN, Validity) and their text colors
/// for the Security Alert dialog, highlighting the problem field in red.
/// Untrusted server inputs (issuer, CN, SAN) are sanitized against control and
/// bidirectional formatting characters and capped in length before display.
pub(crate) fn cert_detail_lines(info: &cdm_engine::CertInfo) -> Vec<(String, egui::Color32)> {
    use crate::ink;
    let mut lines = Vec::new();
    let issuer_color = if info.problem == cdm_engine::CertProblem::Untrusted {
        ink::err()
    } else {
        ink::ink()
    };
    let name_color = if info.problem == cdm_engine::CertProblem::WrongName {
        ink::err()
    } else {
        ink::ink()
    };
    let validity_color = if matches!(
        info.problem,
        cdm_engine::CertProblem::Expired | cdm_engine::CertProblem::NotYetValid
    ) {
        ink::err()
    } else {
        ink::ink()
    };

    if let Some(issuer) = info.issuer.as_deref() {
        let cleaned = cdm_engine::naming::clean_display_text(issuer.trim(), 100);
        if !cleaned.is_empty() {
            let issuer_line = format!("Issuer: {issuer}", issuer = cleaned);
            lines.push((issuer_line, issuer_color));
        }
    }
    if let Some(cn) = info.subject_cn.as_deref() {
        let cleaned = cdm_engine::naming::clean_display_text(cn.trim(), 100);
        if !cleaned.is_empty() {
            let cn_line = format!("CN: {cn}", cn = cleaned);
            lines.push((cn_line, name_color));
        }
    }
    let clean_sans: Vec<String> = info
        .san
        .iter()
        .map(|s| cdm_engine::naming::clean_display_text(s.trim(), 100))
        .filter(|s| !s.is_empty())
        .collect();
    if !clean_sans.is_empty() {
        const MAX_SANS: usize = 6;
        let san_list = if clean_sans.len() > MAX_SANS {
            let shown = clean_sans[..MAX_SANS].join(", ");
            let more = format!("(+{n} more)", n = ((clean_sans.len() - MAX_SANS) as u64),);
            format!("{shown} {more}")
        } else {
            clean_sans.join(", ")
        };
        let san_line = format!("SAN: {san}", san = san_list);
        lines.push((san_line, name_color));
    }
    if let Some(validity) = match (info.not_before.as_deref(), info.not_after.as_deref()) {
        (Some(from), Some(to)) => Some(format!("Validity: {from} – {to}")),
        (None, Some(to)) => Some(format!("Validity: until {to}")),
        (Some(from), None) => Some(format!("Validity: from {from}")),
        (None, None) => None,
    } {
        lines.push((validity, validity_color));
    }

    lines
}

/// Modal prompt when an HTTPS server's certificate is refused (#1964): explains why and offers
/// **Continue once**, **Always for this site**, or **Cancel**.
pub fn cert_warning(
    ctx: &egui::Context,
    info: &cdm_engine::CertInfo,
    reason: &str,
    nth: Option<Nth>,
) -> Outcome<CertChoice> {
    use crate::ink::{self, Look};
    let base_id = "cert-warning";
    let grow = nth.map_or_else(|| base_id.to_owned(), |n| n.id(base_id));
    let extra = grow_extra(ctx, &grow);
    let site = site_label(&info.host, info.port);
    let fp = format_fingerprint(&info.sha256);
    let title = "Certificate not trusted";
    // The words take what they take: the window is as tall as they are, from the frame before.
    let (w, planned) = (460.0, 150.0);
    let inner = w - 2.0 * DIALOG_PAD;
    let height = 16.0 + planned + 16.0 + DIALOG_FOOT + extra;
    let body = |ui: &mut Ui, o: Pos2| {
        ink::style(ui);
        let left = o.x + DIALOG_PAD;
        let mut y = o.y + 16.0;
        let site_line = format!("Site: {site}", site = site);
        y += ink::paragraph(
            ui,
            pos2(left, y),
            inner,
            &site_line,
            ink::semi(13.0),
            ink::ink(),
        ) + 4.0;
        y += ink::paragraph(
            ui,
            pos2(left, y),
            inner,
            reason,
            ink::sans(13.0),
            ink::ink(),
        ) + 8.0;
        for (line, color) in cert_detail_lines(info) {
            y += ink::paragraph(ui, pos2(left, y), inner, &line, ink::sans(12.0), color) + 2.0;
        }
        let fp_line = format!("Certificate (SHA-256): {fingerprint}", fingerprint = fp);
        y += 4.0;
        let fp_h = ink::paragraph(
            ui,
            pos2(left, y),
            inner,
            &fp_line,
            ink::mono(11.0),
            ink::mute(),
        );
        let fp_rect = egui::Rect::from_min_size(pos2(left, y), vec2(inner, fp_h));
        winui::copyable(ui, fp_rect, egui::Id::unique((&grow, "fp")), &fp, true);
        y += fp_h + 10.0;
        let ask = "Continue anyway?";
        y += ink::paragraph(ui, pos2(left, y), inner, ask, ink::semi(13.0), ink::ink());
        grow_px(ctx, &grow, y - o.y - 16.0 - planned);

        let (once, always, cancel) = ink::footer(ui, foot_of(o, w, height), |ui| {
            let cancel = ink::button_sized(ui, "Cancel", Look::Solid, 72.0, 28.0).clicked();
            ui.add_space(2.0);
            let always =
                ink::button_sized(ui, "Always for this site", Look::Plain, 0.0, 28.0).clicked();
            ui.add_space(2.0);
            let once = ink::button_sized(ui, "Continue once", Look::Plain, 0.0, 28.0).clicked();
            (once, always, cancel)
        });

        if cancel || winui::escape_pressed(ui) {
            Outcome::Done(CertChoice::Cancel)
        } else if once {
            Outcome::Done(CertChoice::Once)
        } else if always {
            Outcome::Done(CertChoice::Always)
        } else {
            Outcome::Open
        }
    };
    if let Some(n) = nth {
        question_nth(ctx, base_id, title, [w, height], false, ink::bg(), n, body)
    } else {
        question(ctx, base_id, title, [w, height], false, ink::bg(), body)
    }
}

// ---- Speed Limiter's boxes (Options → Speed limit) ----------------------------------------

/// The most KB/s a speed box takes.
pub(crate) const MAX_KB: u64 = 9_999_999;

/// A speed box: digits only, brought back into range when it loses the focus, red while out of it.
pub(crate) fn speed_box(ui: &mut Ui, text: &mut String, on: bool, name: &str) {
    use crate::ink;
    let bad = on && !text.parse::<u64>().is_ok_and(|n| (1..=MAX_KB).contains(&n));
    ui.add_enabled_ui(on, |ui| {
        let resp = ink::field_marked(ui, text, 90.0, true, name, bad);
        text.retain(|c| c.is_ascii_digit());
        text.truncate(MAX_KB.to_string().len());
        if resp.lost_focus() {
            *text = winui::number_in(text, 1, MAX_KB).to_string();
        }
    });
}

/// Speed limit → Custom...: one speed limit for the downloads `ids`, a number in KB/s or MB/s.
pub struct OwnLimit {
    pub ids: Vec<u64>,
    what: String,
    text: String,
    mb: bool,
    focused: bool,
}

impl OwnLimit {
    /// For `ids` (`what` names them), starting from the limit they have now (bytes/s), if any.
    pub fn new(ids: Vec<u64>, what: String, now: Option<u64>) -> Self {
        let now = now.unwrap_or(500 << 10);
        let mb = now >= 1 << 20 && now.is_multiple_of(1 << 20);
        let text = if mb { now >> 20 } else { (now >> 10).max(1) }.to_string();
        OwnLimit {
            ids,
            what,
            text,
            mb,
            focused: false,
        }
    }

    /// The limit typed, bytes/s (None while the box is empty or out of range).
    fn rate(&self) -> Option<u64> {
        let n = self.text.parse::<u64>().ok()?;
        let kb = if self.mb { n.checked_mul(1024)? } else { n };
        (1..=MAX_KB).contains(&kb).then_some(kb << 10)
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Outcome<u64> {
        use crate::ink::{self, Look};
        let (w, height) = (DIALOG_W, 16.0 + 18.0 + 8.0 + 28.0 + 16.0 + DIALOG_FOOT);
        window(
            ctx,
            "own-limit",
            "Speed limit",
            [w, height],
            false,
            ink::bg(),
            |ui, o| {
                ink::style(ui);
                ink::paragraph(
                    ui,
                    o + vec2(DIALOG_PAD, 16.0),
                    w - 2.0 * DIALOG_PAD,
                    &format!("Speed limit for {}:", self.what),
                    ink::sans(13.0),
                    ink::ink(),
                );
                let row = egui::Rect::from_min_size(
                    o + vec2(DIALOG_PAD, 16.0 + 18.0 + 8.0),
                    vec2(w - 2.0 * DIALOG_PAD, 28.0),
                );
                ui.scope_builder(egui::UiBuilder::new().max_rect(row), |ui| {
                    ui.horizontal(|ui| {
                        let bad = self.rate().is_none();
                        let field = ink::field_marked(ui, &mut self.text, 90.0, true, "Limit", bad);
                        self.text.retain(|c| c.is_ascii_digit());
                        self.text.truncate(MAX_KB.to_string().len());
                        if !std::mem::replace(&mut self.focused, true) {
                            field.request_focus();
                        }
                        ui.add_space(8.0);
                        if ink::radio(ui, !self.mb, "KB/s", true).clicked() {
                            self.mb = false;
                        }
                        if ink::radio(ui, self.mb, "MB/s", true).clicked() {
                            self.mb = true;
                        }
                    });
                });
                let (ok, cancel) = ink::footer(ui, foot_of(o, w, height), |ui| {
                    let ok = ui
                        .add_enabled_ui(self.rate().is_some(), |ui| {
                            ink::button_sized(ui, "OK", Look::Solid, 80.0, 28.0).clicked()
                        })
                        .inner;
                    ui.add_space(2.0);
                    let cancel = ink::button_sized(ui, "Cancel", Look::Plain, 80.0, 28.0).clicked();
                    (ok, cancel)
                });
                match self.rate() {
                    _ if cancel || winui::escape_pressed(ui) => Outcome::Closed,
                    Some(rate) if ok || winui::enter_pressed(ui) => Outcome::Done(rate),
                    _ => Outcome::Open,
                }
            },
        )
    }
}

#[cfg(test)]
mod own_limit_tests {
    use super::OwnLimit;

    #[test]
    fn custom_limits_read_in_kb_or_mb() {
        let mut d = OwnLimit::new(vec![1], "x".into(), Some(3 << 20));
        assert_eq!((d.text.as_str(), d.mb), ("3", true));
        assert_eq!(d.rate(), Some(3 << 20));
        d.mb = false;
        assert_eq!(d.rate(), Some(3 << 10));
        d.text = "0".into();
        assert_eq!(d.rate(), None, "0 is no limit: not typed here");
        d.text = String::new();
        assert_eq!(d.rate(), None);
        let d = OwnLimit::new(vec![1], "x".into(), None);
        assert_eq!(
            (d.text.as_str(), d.mb, d.rate()),
            ("500", false, Some(500 << 10))
        );
        let d = OwnLimit::new(vec![1], "x".into(), Some(1536 << 10));
        assert_eq!((d.text.as_str(), d.mb), ("1536", false));
    }
}

/// Start in → Custom...: how long until the queue (no `ids`) or the downloads `ids` start, a
/// number of minutes or hours.
pub struct StartLater {
    pub ids: Vec<u64>,
    text: String,
    hours: bool,
    focused: bool,
}

impl StartLater {
    pub fn new(ids: Vec<u64>) -> Self {
        StartLater {
            ids,
            text: "45".into(),
            hours: false,
            focused: false,
        }
    }

    /// The delay typed, in seconds (None while the box is empty or out of range: at most a week).
    fn secs(&self) -> Option<i64> {
        let n = self.text.parse::<i64>().ok()?;
        let secs = n.checked_mul(if self.hours { 3600 } else { 60 })?;
        (60..=7 * 24 * 3600).contains(&secs).then_some(secs)
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Outcome<i64> {
        use crate::ink::{self, Look};
        let (w, height) = (DIALOG_W, 16.0 + 18.0 + 8.0 + 28.0 + 16.0 + DIALOG_FOOT);
        window(
            ctx,
            "start-later",
            "Start in",
            [w, height],
            false,
            ink::bg(),
            |ui, o| {
                ink::style(ui);
                let what = if self.ids.is_empty() {
                    "Start the queue in:"
                } else {
                    "Start the downloads in:"
                };
                ink::paragraph(
                    ui,
                    o + vec2(DIALOG_PAD, 16.0),
                    w - 2.0 * DIALOG_PAD,
                    what,
                    ink::sans(13.0),
                    ink::ink(),
                );
                let row = egui::Rect::from_min_size(
                    o + vec2(DIALOG_PAD, 16.0 + 18.0 + 8.0),
                    vec2(w - 2.0 * DIALOG_PAD, 28.0),
                );
                ui.scope_builder(egui::UiBuilder::new().max_rect(row), |ui| {
                    ui.horizontal(|ui| {
                        let bad = self.secs().is_none();
                        let field = ink::field_marked(ui, &mut self.text, 90.0, true, "Time", bad);
                        self.text.retain(|c| c.is_ascii_digit());
                        self.text.truncate(5);
                        if !std::mem::replace(&mut self.focused, true) {
                            field.request_focus();
                        }
                        ui.add_space(8.0);
                        if ink::radio(ui, !self.hours, "minutes", true).clicked() {
                            self.hours = false;
                        }
                        if ink::radio(ui, self.hours, "hours", true).clicked() {
                            self.hours = true;
                        }
                    });
                });
                let (ok, cancel) = ink::footer(ui, foot_of(o, w, height), |ui| {
                    let ok = ui
                        .add_enabled_ui(self.secs().is_some(), |ui| {
                            ink::button_sized(ui, "OK", Look::Solid, 80.0, 28.0).clicked()
                        })
                        .inner;
                    ui.add_space(2.0);
                    let cancel = ink::button_sized(ui, "Cancel", Look::Plain, 80.0, 28.0).clicked();
                    (ok, cancel)
                });
                match self.secs() {
                    _ if cancel || winui::escape_pressed(ui) => Outcome::Closed,
                    Some(secs) if ok || winui::enter_pressed(ui) => Outcome::Done(secs),
                    _ => Outcome::Open,
                }
            },
        )
    }
}

#[cfg(test)]
mod start_later_tests {
    use super::StartLater;

    #[test]
    fn a_custom_delay_reads_in_minutes_or_hours() {
        let mut d = StartLater::new(vec![]);
        assert_eq!(d.secs(), Some(45 * 60));
        d.hours = true;
        assert_eq!(d.secs(), Some(45 * 3600));
        d.text = "0".into();
        assert_eq!(d.secs(), None, "less than a minute is no delay");
        d.text = "200".into();
        assert_eq!(d.secs(), None, "more than a week is out of range");
        d.text = String::new();
        assert_eq!(d.secs(), None);
    }
}

// ---- Paragraphs that grow their dialog -------------------------------------------------------

/// The height a dialog adds for its paragraph `key` (13 px a line beyond the lines its layout
/// planned), as the paragraph measured it last frame ([`grow_to`]): a long text or name
/// moves what is under it down and the window grows, instead of running over the controls.
pub fn grow_extra(ctx: &egui::Context, key: &str) -> f32 {
    ctx.data(|d| d.get_temp::<f32>(egui::Id::unique(("grow", key))))
        .unwrap_or(0.0)
}

/// Records that dialog `key` needs `extra` px more than its layout planned ([`grow_extra`]):
/// for what grows by other steps than whole lines (a row of links that wraps).
pub fn grow_px(ctx: &egui::Context, key: &str, extra: f32) {
    let extra = extra.max(0.0).ceil();
    if extra != grow_extra(ctx, key) {
        ctx.data_mut(|d| d.insert_temp(egui::Id::unique(("grow", key)), extra));
        ctx.request_repaint();
    }
}

/// The height of content that lays itself out: what it took last frame (recorded with
/// [`grow_px`]), `planned` before the first.
pub(crate) fn content_h(ctx: &egui::Context, key: &str, planned: f32) -> f32 {
    match grow_extra(ctx, key) {
        h if h > 0.0 => h,
        _ => planned,
    }
}

// ---- Message (ink) --------------------------------------------------------------------------

/// A notice with OK, sized to its text ("Cannot find …"): one line when it
/// fits, wrapped and taller when it doesn't (a long path or reason is never cut off).
pub fn message(ctx: &egui::Context, id: &str, title: &str, text: &str) -> Outcome<()> {
    use crate::ink::{self, Look};
    let (w, planned) = (DIALOG_W, 17.0);
    let extra = grow_extra(ctx, id);
    let height = 16.0 + planned + 16.0 + DIALOG_FOOT + extra;
    window(ctx, id, title, [w, height], false, ink::bg(), |ui, o| {
        ink::style(ui);
        let shown = ink::paragraph(
            ui,
            o + vec2(DIALOG_PAD, 16.0),
            w - 2.0 * DIALOG_PAD,
            text,
            ink::sans(13.0),
            ink::ink(),
        );
        grow_px(ui.ctx(), id, shown - planned);
        let ok = ink::footer(ui, foot_of(o, w, height), |ui| {
            ink::button_sized(ui, "OK", Look::Solid, 72.0, 28.0).clicked()
        });
        let keys =
            ui.input(|i| i.key_pressed(egui::Key::Enter) || i.key_pressed(egui::Key::Escape));
        if ok || keys {
            Outcome::Closed
        } else {
            Outcome::Open
        }
    })
}

// ---- Turn off computer countdown (ink) ---------------------------------------------------

/// When all downloads finish with Sleep or Turn off the computer: a 30 s countdown that can be cancelled
/// (or skipped) before the computer shuts down or sleeps. IDM's own prompt is
/// [unknown] (lab); turning a computer off unannounced is not acceptable.
pub struct TurnOffCountdown {
    mode: crate::queue::TurnOff,
    deadline: std::time::Instant,
}

impl TurnOffCountdown {
    pub const SECONDS: u64 = 30;

    pub fn new(mode: crate::queue::TurnOff) -> Self {
        TurnOffCountdown {
            mode,
            deadline: std::time::Instant::now() + std::time::Duration::from_secs(Self::SECONDS),
        }
    }

    /// `Done` when the time is up or "Turn off now" / "Sleep now" was pressed; `Closed` on Cancel.
    pub fn show(&mut self, ctx: &egui::Context) -> Outcome<()> {
        use crate::ink::{self, Look};
        use crate::queue::TurnOff;
        let left = self
            .deadline
            .saturating_duration_since(std::time::Instant::now());
        ctx.request_repaint_after(std::time::Duration::from_millis(250));
        // Whole sentences: the verb's form and place differ between languages.
        let n = left.as_secs() + u64::from(left.subsec_millis() > 0);
        let line = match self.mode {
            TurnOff::ShutDown => format!("The computer will shut down in {n} seconds."),
            TurnOff::Sleep => format!("The computer will go to sleep in {n} seconds."),
        };
        let key = "turn-off";
        let (w, planned) = (DIALOG_W, 34.0);
        let extra = grow_extra(ctx, key);
        let height = 16.0 + planned + 16.0 + DIALOG_FOOT + extra;
        question(
            ctx,
            key,
            "Custom Download Manager",
            [w, height],
            false,
            ink::bg(),
            |ui, o| {
                ink::style(ui);
                let text = format!("{}\n{line}", "The download queue is done.");
                let shown = ink::paragraph(
                    ui,
                    o + vec2(DIALOG_PAD, 16.0),
                    w - 2.0 * DIALOG_PAD,
                    &text,
                    ink::sans(13.0),
                    ink::ink(),
                );
                grow_px(ui.ctx(), key, shown - planned);
                // Enter: Cancel, the default button.
                let (cancel, now) = ink::footer(ui, foot_of(o, w, height), |ui| {
                    let cancel = ink::button_sized(ui, "Cancel", Look::Solid, 72.0, 28.0).clicked();
                    ui.add_space(2.0);
                    let label = match self.mode {
                        TurnOff::Sleep => "Sleep now",
                        _ => "Turn off now",
                    };
                    let now = ink::button_sized(ui, label, Look::Plain, 72.0, 28.0).clicked();
                    (cancel, now)
                });
                if cancel || winui::escape_pressed(ui) || winui::enter_pressed(ui) {
                    Outcome::Closed
                } else if now || left.is_zero() {
                    Outcome::Done(())
                } else {
                    Outcome::Open
                }
            },
        )
    }

    /// Shut down or sleep now.
    pub fn execute(&self) {
        use crate::queue::TurnOff;
        // An off-screen test copy never turns the computer off or puts it to sleep.
        if crate::offscreen() {
            tracing::info!(
                "turn off: {:?} (an off-screen test copy only logs it)",
                self.mode
            );
            return;
        }
        {
            use std::os::windows::process::CommandExt;
            let mut cmd = std::process::Command::new("shutdown");
            match self.mode {
                TurnOff::ShutDown => cmd.args(["/s", "/t", "0"]),
                TurnOff::Sleep => {
                    if !crate::win32::sleep() {
                        tell_turn_off_failed("Windows refused".to_owned());
                    }
                    return;
                }
            };
            // No console window flashing up (CREATE_NO_WINDOW).
            cmd.creation_flags(0x0800_0000);
            run_or_tell(cmd);
        }
    }
}

// ---- Confirm deletion of downloads (ink) ----------------------------------------------------

/// Minimize a window as its title bar's Minimize asks (`hwnd`: the window, once known). On
/// Windows by the system's own command, as the system's title bar sends it, so a window whose
/// title bar is ours animates down to the taskbar like any other (#874).
pub fn minimize(ctx: &egui::Context, hwnd: Option<isize>) {
    if let Some(h) = hwnd {
        crate::win32::minimize(h);
        return;
    }
    let _ = hwnd;
    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
}

/// Select the file in Explorer. A file that is gone: its
/// folder, if that is still there.
/// Bring an open window to the front (and back from the taskbar): asked for again, it came
/// to nothing while it sat behind the main window.
pub fn raise(ctx: &egui::Context, viewport: ViewportId) {
    ctx.send_viewport_cmd_to(viewport, egui::ViewportCommand::Minimized(false));
    // Off-screen test runs never take the focus (lib.rs `offscreen`), as the other paths here.
    if !crate::offscreen() {
        focus(ctx, viewport);
    }
}

/// Bring `viewport`'s window to the front with the keyboard: every window of CDM comes forward
/// through here (a test holds the line), never by egui's `Focus` command. On Windows winit
/// carries that command out with a made-up Left Alt press and release (`SendInput`, to get past
/// Windows' foreground lock), and every program listening for Alt across the system heard it:
/// a push-to-talk key went off when the browser asked CDM for a window (#1645). There the
/// window comes forward CDM's own way once it shows ([`focus_pending`], each frame), with the
/// right to the foreground the browser's native host or a second launch passed on, else joined
/// to the input of the window in front; a refusal even then flashes its taskbar button, as
/// Windows means a program in the background to ask.
/// Off-screen test runs never take the focus (lib.rs `offscreen`).
pub fn focus(ctx: &egui::Context, viewport: ViewportId) {
    if crate::offscreen() {
        return;
    }
    {
        let until = std::time::Instant::now() + FOCUS_WAIT;
        ctx.data_mut(|d| {
            let asked = d.get_temp_mut_or_default::<Vec<(ViewportId, std::time::Instant)>>(
                egui::Id::unique(FOCUS_ASKED),
            );
            if !asked.iter().any(|(v, _)| *v == viewport) {
                asked.push((viewport, until));
            }
        });
        // The window is looked for in the next frame, once the commands of this one (shown,
        // restored) are carried out.
        ctx.request_repaint();
    }
}

/// Where [`focus`] keeps the windows it was asked to bring forward (Windows), each with when to
/// give up on it.
const FOCUS_ASKED: &str = "dialogs-focus-asked";

/// How long [`focus`] waits for a window to show (a dialog is shown a frame or two after it is
/// made, once it has its theme; the main window once it is back from the tray).
const FOCUS_WAIT: std::time::Duration = std::time::Duration::from_secs(3);

/// The windows [`focus`] was asked for that show now, brought forward; the others asked again
/// in the next frame until their time is up. Called at every frame (`App::logic`).
pub fn focus_pending(ctx: &egui::Context) {
    let key = egui::Id::unique(FOCUS_ASKED);
    let asked = ctx.data(|d| d.get_temp::<Vec<(ViewportId, std::time::Instant)>>(key));
    let Some(asked) = asked.filter(|a| !a.is_empty()) else {
        return;
    };
    let now = std::time::Instant::now();
    let mut left = Vec::new();
    for (viewport, until) in asked {
        // The main window by its handle, the others by the title they have now (a progress
        // window's changes as it goes).
        let title = if viewport == ViewportId::ROOT {
            Some(crate::MAIN_TITLE.to_owned())
        } else {
            ctx.input(|i| i.raw.viewports.get(&viewport).and_then(|v| v.title.clone()))
        };
        let front = title.and_then(|t| crate::win32::bring_own_forward(&t));
        match front {
            Some(true) => {}
            Some(false) => tracing::info!(
                "a window asked to the front stays behind (Windows refused it): its button flashes"
            ),
            None if now < until => left.push((viewport, until)),
            None => tracing::info!("a window asked to the front didn't show in time"),
        }
    }
    if !left.is_empty() {
        ctx.request_repaint();
    }
    ctx.data_mut(|d| d.insert_temp(key, left));
}

/// A click in the window this pass draws (the main window, a dialog, a progress window; never a
/// menu's, which leaves the keyboard with the window it opened from) while it hasn't the keyboard
/// gives it the keyboard.
pub fn keyboard_to_click(ctx: &egui::Context) {
    let _ = ctx;
}

/// A dialog's window ([`window`], [`question`]) by its id.
pub fn dialog_viewport(id: &str) -> ViewportId {
    ViewportId::from_hash_of(id)
}

/// Run a shut down command and say when it fails (a program holding it up): it did nothing, silently.
fn run_or_tell(mut cmd: std::process::Command) {
    std::thread::spawn(move || match cmd.output() {
        Ok(out) if out.status.success() => {}
        Ok(out) => {
            let why = String::from_utf8_lossy(&out.stderr).trim().to_owned();
            tell_turn_off_failed(if why.is_empty() {
                out.status.to_string()
            } else {
                why
            });
        }
        Err(e) => tell_turn_off_failed(e.to_string()),
    });
}

fn tell_turn_off_failed(why: String) {
    tell(
        "Turn off computer",
        format!("The computer could not be turned off: {error}", error = why),
    );
}

/// What became of a file dragged out of Download complete (#869) or the list (#1210), when the
/// drop target moved it (a copy or a link leaves it where it was: nothing to say).
#[derive(Clone, Debug, PartialEq, Eq)]
// Made by Windows' drag only (see drag_downloads_out).
pub enum DraggedOut {
    /// Moved there (the shell said where).
    Moved(PathBuf),
    /// Gone from its place, to somewhere CDM couldn't learn (a program that took it, the
    /// Recycle Bin).
    MovedAway,
}

/// Where downloads' files were dragged out from: the download's note says so.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DraggedFrom {
    /// Download complete's grip (#869).
    Complete,
    /// The main window's list (#1210).
    List,
}

/// A download's file dragged out and moved.
pub struct Followed {
    pub id: u64,
    /// The path it was dragged from (the download follows only while it still points there).
    pub from: PathBuf,
    pub out: DraggedOut,
    pub dragged_from: DraggedFrom,
}

/// Files dragged out and moved, for the app to update their downloads.
static DRAGGED_OUT: Mutex<Vec<Followed>> = Mutex::new(Vec::new());

/// What [`DRAGGED_OUT`] was given since the last call (the app updates its downloads).
pub fn dragged_out() -> Vec<Followed> {
    std::mem::take(&mut *DRAGGED_OUT.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Drag downloads' files (download, its file) out of our window titled `title` (in the
/// interface language), as Explorer drags files: Download complete's grip and the list's rows
/// share it. The files are looked for beside the window, with the drag (#743): those not there
/// are left out. Where a move took each one comes back to the app (`dragged_out`), however late.
/// Dragging files out to another program goes through OLE.
pub fn drag_downloads_out(
    ctx: &egui::Context,
    title: &str,
    files: Vec<(u64, PathBuf)>,
    dragged_from: DraggedFrom,
) {
    // One file for downloads that share it, in the order given.
    let mut paths: Vec<PathBuf> = Vec::new();
    for (_, f) in &files {
        if !paths.contains(f) {
            paths.push(f.clone());
        }
    }
    let wake = ctx.clone();
    let followed = move |from: PathBuf, out: DraggedOut| {
        let mut told = DRAGGED_OUT.lock().unwrap_or_else(|e| e.into_inner());
        for (id, _) in files.iter().filter(|(_, f)| *f == from) {
            told.push(Followed {
                id: *id,
                from: from.clone(),
                out: out.clone(),
                dragged_from,
            });
        }
        wake.request_repaint();
    };
    if let Err(e) = crate::win32::drag_files_out(title, paths, followed) {
        tracing::warn!("drag out: {e}");
    }
}

/// Something that failed, to tell the user (the app shows it in its notice): from any window,
/// without a handle on the app.
static TOLD: std::sync::Mutex<Vec<(&'static str, String)>> = std::sync::Mutex::new(Vec::new());

pub struct Confirmation {
    title: &'static str,
    text: String,
    answer: tokio::sync::oneshot::Sender<bool>,
}
impl Confirmation {
    pub fn answer(self, yes: bool) {
        let _ = self.answer.send(yes);
    }
}
static QUESTIONS: Mutex<std::collections::VecDeque<Confirmation>> =
    Mutex::new(std::collections::VecDeque::new());

/// Ask from a worker without blocking the UI or treating a closed question as consent.
pub async fn confirm(title: &'static str, text: String) -> bool {
    let (answer, reply) = tokio::sync::oneshot::channel();
    QUESTIONS.lock().unwrap().push_back(Confirmation {
        title,
        text,
        answer,
    });
    reply.await.unwrap_or(false)
}
pub fn next_confirmation() -> Option<Confirmation> {
    QUESTIONS.lock().unwrap().pop_front()
}
pub fn show_confirmation(ctx: &egui::Context, ask: &Confirmation) -> Outcome<bool> {
    use crate::ink::{self, Look};
    let id = "torrent-file-permission";
    let (w, planned) = (DIALOG_W, 51.0);
    let extra = grow_extra(ctx, id);
    let height = 16.0 + planned + 16.0 + DIALOG_FOOT + extra;
    question(
        ctx,
        id,
        ask.title,
        [w, height],
        false,
        ink::bg(),
        |ui, o| {
            ink::style(ui);
            let shown = ink::paragraph(
                ui,
                o + vec2(DIALOG_PAD, 16.0),
                w - 2.0 * DIALOG_PAD,
                &ask.text,
                ink::sans(13.0),
                ink::ink(),
            );
            grow_px(ui.ctx(), id, shown - planned);
            // No is the default.
            let (yes, no) = ink::footer(ui, foot_of(o, w, height), |ui| {
                let no = ink::button_sized(ui, "No", Look::Solid, 72.0, 28.0).clicked();
                ui.add_space(2.0);
                let yes = ink::button_sized(ui, "Yes", Look::Plain, 72.0, 28.0).clicked();
                (yes, no)
            });
            if yes {
                Outcome::Done(true)
            } else if no || winui::escape_pressed(ui) || winui::enter_pressed(ui) {
                Outcome::Done(false)
            } else {
                Outcome::Open
            }
        },
    )
}

/// Tell the user `text` under the window title `title` (English).
pub fn tell(title: &'static str, text: String) {
    TOLD.lock().unwrap().push((title, text));
}

/// What [`tell`] was given since the last call (the app shows it).
pub fn told() -> Vec<(&'static str, String)> {
    std::mem::take(&mut *TOLD.lock().unwrap())
}

/// Open a downloaded file with its program, or say why not (moved or deleted since, no
/// program for it): on a thread of its own, as the file may be on a drive slow to answer
/// (#743). Returns at once.
pub fn open_file(path: &Path) {
    open_download(path, false);
}

/// [`open_file`] for a download: `moved_away`, its file was dragged out of Download complete to
/// a place CDM couldn't learn (#869), which is said when it isn't there.
pub fn open_download(path: &Path, moved_away: bool) {
    let path = path.to_owned();
    crate::launch::spawn("open file", move || {
        open_download_now(&path, moved_away);
    });
}

/// Open a file with the system default application. On Windows, uses Win32 ShellExecuteW
/// to respect user associations (such as 7-Zip for .zip archives) without explorer.exe failures (#811).
fn open_file_platform(path: &Path) -> Result<(), std::io::Error> {
    crate::win32::open_file_shell(path)
}

/// [`open_download`] for the browser popup's list (#1496): on Windows, the window showing the
/// file is brought in front of the browser (`win32::open_file_in_front`); elsewhere as
/// [`open_download`].
pub fn open_download_in_front(path: &Path, moved_away: bool) {
    let path = path.to_owned();
    crate::launch::spawn("open file", move || {
        hand_over(&path, moved_away, |p| {
            let opened = crate::win32::open_file_in_front(p);
            opened.map_err(|e| e.to_string())
        });
    });
}

/// [`open_download`], waited for: true when the file was handed to the system. For a thread
/// other than the window's (Download complete asks it through `launch::Asked`: whether it
/// failed decides whether the box stays open).
pub fn open_download_now(path: &Path, moved_away: bool) -> bool {
    hand_over(path, moved_away, |p| {
        open_file_platform(p).map_err(|e| e.to_string())
    })
}

/// Why a download's file isn't where CDM saved it, when it was dragged out of Download complete
/// (#869) or the list (#1210) to a place CDM couldn't learn.
fn moved_away_text(path: &Path) -> String {
    let name = &path.file_name().unwrap_or_default().to_string_lossy();
    format!(
        "{file} was moved elsewhere by dragging it out of CDM, and CDM couldn't learn where. Look for it where you dropped it.",
        file = name
    )
}

/// Hand the downloaded file `path` to `hand` (which opens it, or shows a chooser for it), or say
/// why not: moved or deleted since (`moved_away`: dragged out to a place CDM couldn't learn,
/// #869), or `hand`'s error. True when it was handed over. Waits for `hand`, so it runs on a
/// thread other than the window's.
fn hand_over(
    path: &Path,
    moved_away: bool,
    hand: impl FnOnce(&Path) -> Result<(), String>,
) -> bool {
    let name = &path.file_name().unwrap_or_default().to_string_lossy();
    let failed = if !path.exists() && moved_away {
        moved_away_text(path)
    } else if !path.exists() {
        format!(
            "{file} is no longer where it was saved (moved or deleted). Redownload, in its right-click menu, gets it again.",
            file = name
        )
    } else if let Err(e) = hand(path) {
        format!(
            "{file} could not be opened: {error}",
            file = name,
            error = e
        )
    } else {
        return true;
    };
    tell("Open", failed);
    false
}

/// Show the file selected in the file manager (its folder, when the file is gone). Returns at
/// once: whether the file and its folder are there is looked at on a thread of its own, as a
/// sleeping hard disk, a USB drive or a network folder can take seconds to answer (#751: 8 s,
/// on the window's thread, froze it).
pub fn show_in_folder(path: &Path) {
    show_download_in_folder(path, false);
}

/// [`show_in_folder`] for a download: `moved_away`, its file was dragged out of Download
/// complete to a place CDM couldn't learn (#869): when it isn't there, that is said instead of
/// opening the folder it left.
pub fn show_download_in_folder(path: &Path, moved_away: bool) {
    let path = path.to_owned();
    crate::launch::spawn("show in folder", move || {
        if moved_away && !path.exists() {
            tell("Open folder", moved_away_text(&path));
            return;
        }
        show_in_folder_now(&path)
    });
}

/// [`show_in_folder`], on the thread it runs on.
fn show_in_folder_now(path: &Path) {
    {
        use std::os::windows::process::CommandExt;
        if !path.exists() {
            if let Some(dir) = path.parent().filter(|d| d.is_dir()) {
                crate::launch::open(dir);
            }
            return;
        }
        // Another file manager set up to open folders (#446): Explorer's `/select` would start
        // Explorer anyway. The folder goes to the system, which runs that one; it can't be told
        // which file to select in a way every file manager reads.
        if let Some(opener) = crate::win32::folder_opener() {
            tracing::info!("show in folder: folders open with {opener}");
            if let Some(dir) = path.parent().filter(|d| d.is_dir()) {
                crate::launch::open(dir);
                return;
            }
        }
        // Explorer reads `/select,"C:\a b\c.mp4"` — quoted after the comma. Rust's own quoting
        // would wrap the whole argument ("/select,C:\a b\c.mp4"), which Explorer doesn't
        // understand: it opened its default folder for any path with a space (user report
        // 2026-10-29, a user folder with a space in its name). Windows paths can't contain a
        // quote.
        let _ = std::process::Command::new("explorer")
            .raw_arg(format!("/select,\"{}\"", path.display()))
            .spawn();
    }
}

/// "Open with": the system's chooser of programs for the downloaded file `path`, or a message
/// saying why not (moved or deleted since). Returns at once: the chooser is shown, and waited
/// for, on a thread of its own, as is the look at the file (#743, #751).
/// `moved_away`: see [`open_download`].
pub fn open_download_with(path: &Path, moved_away: bool) {
    let path = path.to_owned();
    crate::launch::spawn("open with", move || {
        hand_over(&path, moved_away, |p| {
            // Windows' own "How do you want to open this file?", as Explorer shows it (#720).
            {
                crate::win32::open_with_dialog(p).map_err(|hr| {
                    tracing::warn!("open with: SHOpenWithDialog failed, {hr:#010x}");
                    std::io::Error::from_raw_os_error(hr).to_string()
                })
            }
        });
    });
}

/// The hidden folder of Preview's links, beside the downloads.
const PREVIEW_DIR: &str = ".cdm-preview";

/// Remove `file`, a preview's leftover (its link, or a part file a player kept from being
/// renamed), and the preview folder once it is empty (only an empty one goes). True while it
/// is still there: a program holds it open (Windows), and it is tried again later. Only a name
/// Preview makes is ever removed (a file in a `.cdm-preview` folder, or a `.cdm.part`), whatever
/// the list says.
pub fn clear_preview_leftover(file: &Path) -> bool {
    let preview_dir = file
        .parent()
        .filter(|d| d.file_name().is_some_and(|n| n == PREVIEW_DIR));
    let part = file
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.ends_with(".cdm.part"));
    if preview_dir.is_none() && !part {
        return false;
    }
    let held = std::fs::remove_file(file).is_err_and(|e| e.kind() != std::io::ErrorKind::NotFound);
    if let Some(dir) = preview_dir {
        let _ = std::fs::remove_dir(dir);
    }
    held
}

/// A question with Yes / No (deleting a queue…). `Done` on Yes.
pub struct Confirm {
    title: &'static str,
    text: String,
    /// The words of the two buttons, and whether the first one is the dangerous one.
    yes: &'static str,
    no: &'static str,
    danger: bool,
}

impl Confirm {
    pub fn new(title: &'static str, text: String) -> Self {
        Confirm {
            title,
            text,
            yes: "Yes",
            no: "No",
            danger: false,
        }
    }

    /// A question whose buttons say what they do, the first one in the warning colour.
    pub fn danger(title: &'static str, text: String, yes: &'static str) -> Self {
        Confirm {
            yes,
            no: "Cancel",
            danger: true,
            ..Self::new(title, text)
        }
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Outcome<()> {
        use crate::ink::{self, Look};
        let key = format!("confirm-{}", self.title);
        // The words are laid out at their width: more lines than planned grow the window.
        let (w, planned) = (DIALOG_W, 34.0);
        let extra = grow_extra(ctx, &key);
        let height = 16.0 + planned + 16.0 + DIALOG_FOOT + extra;
        question(
            ctx,
            &key,
            self.title,
            [w, height],
            false,
            ink::bg(),
            |ui, o| {
                ink::style(ui);
                let inner = w - 2.0 * DIALOG_PAD;
                let shown = ink::paragraph(
                    ui,
                    o + vec2(DIALOG_PAD, 16.0),
                    inner,
                    &self.text,
                    ink::sans(13.0),
                    ink::ink(),
                );
                grow_px(ui.ctx(), &key, shown - planned);
                let foot = egui::Rect::from_min_size(
                    o + vec2(DIALOG_PAD, height - DIALOG_FOOT),
                    vec2(inner, DIALOG_FOOT),
                );
                let (yes, no) = ink::footer(ui, foot, |ui| {
                    let look = if self.danger {
                        Look::Danger
                    } else {
                        Look::Solid
                    };
                    let yes = ink::button_sized(ui, self.yes, look, 88.0, 28.0).clicked();
                    ui.add_space(2.0);
                    let no = ink::button_sized(ui, self.no, Look::Plain, 88.0, 28.0).clicked();
                    (yes, no)
                });
                if no || winui::escape_pressed(ui) {
                    Outcome::Closed
                } else if yes || (!self.danger && winui::enter_pressed(ui)) {
                    Outcome::Done(())
                } else {
                    Outcome::Open
                }
            },
        )
    }
}

/// "This folder does not exist … Do you want to create it?" — asked when a download is about to
/// be added to a folder that isn't there (Windows' question, Yes / No). Yes creates it.
pub struct CreateFolder {
    folder: PathBuf,
    error: Option<String>,
    /// Yes was pressed: the folder is made off the window's thread (#743), its answer to come.
    making: Option<crate::launch::Asked<PathBuf, Result<(), String>>>,
    /// The window that asks, when several of its kind are open (#1741): numbered as it is.
    nth: Nth,
}

impl CreateFolder {
    pub fn new(folder: PathBuf) -> Self {
        CreateFolder {
            folder,
            error: None,
            making: None,
            nth: Nth::FIRST,
        }
    }

    /// `Done` once the folder exists (created on Yes); `Closed` on No, Escape or the close box.
    pub fn show(&mut self, ctx: &egui::Context) -> Outcome<()> {
        use crate::ink::{self, Look};
        let folder = self.folder.display().to_string();
        let (w, inner) = (DIALOG_W, DIALOG_W - 2.0 * DIALOG_PAD);
        let height = 16.0
            + 17.0
            + 24.0
            + 17.0
            + if self.error.is_some() { 22.0 } else { 0.0 }
            + 16.0
            + DIALOG_FOOT;
        question_nth(
            ctx,
            "create-folder",
            "Create folder",
            [w, height],
            false,
            ink::bg(),
            self.nth,
            |ui, o| {
                ink::style(ui);
                let p = ui.painter().clone();
                let left = o.x + DIALOG_PAD;
                let _ = ink::paragraph(
                    ui,
                    pos2(left, o.y + 16.0),
                    inner,
                    "This folder does not exist:",
                    ink::sans(13.0),
                    ink::ink(),
                );
                ink::row_text(
                    ui,
                    &p,
                    pos2(left, o.y + 16.0 + 17.0 + 12.0),
                    inner,
                    &folder,
                    ink::mono(12.0),
                    ink::mute(),
                    "create-folder-path",
                );
                let _ = ink::paragraph(
                    ui,
                    pos2(left, o.y + 16.0 + 17.0 + 24.0),
                    inner,
                    "Do you want to create it?",
                    ink::sans(13.0),
                    ink::ink(),
                );
                if let Some(e) = &self.error {
                    ink::row_text(
                        ui,
                        &p,
                        pos2(left, o.y + 16.0 + 17.0 + 24.0 + 17.0 + 12.0),
                        inner,
                        e,
                        ink::sans(12.0),
                        ink::err(),
                        "create-folder-error",
                    );
                }
                let (yes, no) = ink::footer(ui, foot_of(o, w, height), |ui| {
                    let yes = ink::button_sized(ui, "Yes", Look::Solid, 72.0, 28.0).clicked();
                    ui.add_space(2.0);
                    let no = ink::button_sized(ui, "No", Look::Plain, 72.0, 28.0).clicked();
                    (yes, no)
                });
                self.answer(ui, yes || winui::enter_pressed(ui), no)
            },
        )
    }

    /// Yes (`yes`) makes the folder beside the window (#743: a drive slow to answer doesn't
    /// hold it); `Done` once it is made, its error shown if it can't be; `Closed` on No (`no`)
    /// or Escape.
    fn answer(&mut self, ui: &Ui, yes: bool, no: bool) -> Outcome<()> {
        let made = self.making.as_ref().and_then(|m| m.answer(&self.folder));
        if made.is_some() {
            self.making = None;
        }
        if let Some(Err(e)) = &made {
            self.error = Some(format!(
                "The folder could not be created: {error}",
                error = e
            ));
        }
        if no || winui::escape_pressed(ui) {
            Outcome::Closed
        } else if made == Some(Ok(())) {
            Outcome::Done(())
        } else {
            if yes && self.making.is_none() {
                let making = crate::launch::Asked::default();
                let _ = making.get(
                    &self.folder,
                    std::time::Duration::MAX,
                    std::time::Duration::ZERO,
                    Some(ui.ctx()),
                    |f| std::fs::create_dir_all(f).map_err(|e| e.to_string()),
                );
                self.making = Some(making);
            }
            Outcome::Open
        }
    }
}

/// "Some of the torrent's files are already in this folder … Use them?" — asked before a torrent
/// is added where files of its names exist (#40: librqbit writes into a file that is there, so
/// an unrelated file of the same name would be overwritten). Yes keeps them for the torrent:
/// what matches it is kept, the rest replaced (how data from elsewhere is resumed or shared).
pub struct ExistingFiles {
    /// The first file found (its full path), and how many in all.
    first: String,
    count: usize,
}

impl ExistingFiles {
    pub fn new(found: &[PathBuf]) -> Self {
        ExistingFiles {
            first: found
                .first()
                .map(|p| p.display().to_string())
                .unwrap_or_default(),
            count: found.len(),
        }
    }

    /// `Done` on Yes; `Closed` on No, Escape or the close box.
    pub fn show(&mut self, ctx: &egui::Context) -> Outcome<()> {
        use crate::ink::{self, Look};
        let first = &self.first;
        // On its own line under the path, so a long path never cuts it off.
        let more = (self.count > 1).then(|| {
            let n = (self.count - 1) as u64;
            if n == 1 {
                format!("and {n} other file")
            } else {
                format!("and {n} other files")
            }
        });
        // What the words take beyond one line each grows the window.
        let key = "existing-files";
        let extra = grow_extra(ctx, key);
        let planned = 17.0 + 24.0 + if more.is_some() { 17.0 } else { 0.0 } + 8.0 + 34.0 + 17.0;
        let (w, inner) = (DIALOG_W, DIALOG_W - 2.0 * DIALOG_PAD);
        let height = 16.0 + planned + 16.0 + DIALOG_FOOT + extra;
        question(
            ctx,
            key,
            "Files already there",
            [w, height],
            false,
            ink::bg(),
            |ui, o| {
                ink::style(ui);
                let p = ui.painter().clone();
                let left = o.x + DIALOG_PAD;
                let mut y = o.y + 16.0;
                y += ink::paragraph(
                    ui,
                    pos2(left, y),
                    inner,
                    "Some of the torrent's files are already in this folder:",
                    ink::sans(13.0),
                    ink::ink(),
                );
                y += 8.0;
                crate::fileicons::paint_at(
                    ui,
                    &p,
                    crate::fileicons::Kind::File(&self.first),
                    pos2(left, y + 2.0),
                    16.0,
                );
                ink::row_text(
                    ui,
                    &p,
                    pos2(left + crate::fileicons::INDENT, y + 10.0),
                    inner - crate::fileicons::INDENT,
                    first,
                    ink::mono(12.0),
                    ink::ink(),
                    "existing-files-path",
                );
                y += 20.0;
                if let Some(more) = &more {
                    y += 2.0;
                    y += ink::paragraph(
                        ui,
                        pos2(left + crate::fileicons::INDENT, y),
                        inner,
                        more,
                        ink::sans(12.0),
                        ink::mute(),
                    );
                }
                y += 10.0;
                // The two sentences wrap above the buttons.
                y += ink::paragraph(
                    ui,
                    pos2(left, y),
                    inner,
                    "Use them for this torrent? What matches it is kept, the rest replaced.",
                    ink::sans(13.0),
                    ink::ink(),
                );
                y += ink::paragraph(
                    ui,
                    pos2(left, y + 2.0),
                    inner,
                    "No goes back, to choose another folder.",
                    ink::sans(12.0),
                    ink::mute(),
                );
                grow_px(ui.ctx(), key, y - o.y - 16.0 - planned);
                // No is the default: a file the user didn't mean to give up stays as it is.
                let (yes, no) = ink::footer(ui, foot_of(o, w, height), |ui| {
                    let no = ink::button_sized(ui, "No", Look::Solid, 72.0, 28.0).clicked();
                    ui.add_space(2.0);
                    let yes = ink::button_sized(ui, "Yes", Look::Plain, 72.0, 28.0).clicked();
                    (yes, no)
                });
                if yes {
                    Outcome::Done(())
                } else if no || winui::escape_pressed(ui) || winui::enter_pressed(ui) {
                    Outcome::Closed
                } else {
                    Outcome::Open
                }
            },
        )
    }
}

/// A dialog's "start" (`T`) held while what it would start into is looked at on the disk, off
/// the window's thread (#743: a sleeping hard disk, a USB drive or a network folder can take
/// seconds to answer, and the window waited for it; the dialog stays as it is meanwhile), then
/// while a question about it (`Q`) is up. Lives in the dialog, across frames.
pub struct Gate<T, A, Q> {
    held: Option<T>,
    /// Where it was looked at, and the answer (`A`) to come.
    look: Option<(PathBuf, crate::launch::Asked<PathBuf, A>)>,
    question: Option<Q>,
}

/// [`ensure_folder`]'s: whether the folder is there; Create folder.
pub type FolderGate<T> = Gate<T, FolderLook, CreateFolder>;

/// What [`ensure_folder`] found of a folder: whether it is there (or was made without asking),
/// and why it couldn't be made when that was tried.
#[derive(Clone, Debug, PartialEq)]
pub struct FolderLook {
    there: bool,
    error: Option<String>,
}

/// [`ensure_files_free`]'s: the torrent's files found there; Existing files.
pub type FilesGate<T> = Gate<T, Vec<PathBuf>, ExistingFiles>;

impl<T, A, Q> Default for Gate<T, A, Q> {
    fn default() -> Self {
        Gate {
            held: None,
            look: None,
            question: None,
        }
    }
}

impl<T, A: Clone + PartialEq + Send + 'static, Q> Gate<T, A, Q> {
    /// The dialog's "start", let go with the question's answer (None: nothing was asked): the
    /// gate starts over.
    fn release<R>(&mut self, answer: Option<R>) -> Outcome<(T, Option<R>)> {
        let held = self.held.take();
        *self = Gate::default();
        held.map_or(Outcome::Open, |v| Outcome::Done((v, answer)))
    }

    /// `out` held until `at` has been looked at with `look` (made only when asked; it runs on
    /// a thread of its own) and the question `ask` makes of the answer (None: nothing to ask)
    /// was answered by `show` (its `Done`, given back with the "start"). No (the question's
    /// `Closed`) goes back to the dialog.
    fn pass<R, L: FnOnce(&PathBuf) -> A + Send + 'static>(
        &mut self,
        ctx: &egui::Context,
        out: Outcome<T>,
        at: &Path,
        look: impl FnOnce() -> L,
        ask: impl FnOnce(A) -> Option<Q>,
        show: impl FnOnce(&mut Q, &egui::Context) -> Outcome<R>,
    ) -> Outcome<(T, Option<R>)> {
        match out {
            Outcome::Closed => {
                *self = Gate::default();
                return Outcome::Closed;
            }
            Outcome::Done(v) if self.held.is_none() => self.held = Some(v),
            // While it is looked at, or the question is up, the dialog's own "start" waits.
            _ => {}
        }
        if self.held.is_none() {
            return Outcome::Open;
        }
        if self.question.is_none() {
            // Asked once for each place (the dialog's folder may change meanwhile); never waited.
            if self.look.as_ref().is_none_or(|(p, _)| p != at) {
                let asked = crate::launch::Asked::default();
                let _ = asked.get(
                    &at.to_owned(),
                    std::time::Duration::MAX,
                    std::time::Duration::ZERO,
                    Some(ctx),
                    look(),
                );
                self.look = Some((at.to_owned(), asked));
            }
            let found = self.look.as_ref().and_then(|(p, a)| a.answer(p));
            match found.map(ask) {
                None => return Outcome::Open,
                Some(None) => return self.release(None),
                Some(question) => self.question = question,
            }
        }
        let Some(question) = self.question.as_mut() else {
            return Outcome::Open;
        };
        match show(question, ctx) {
            Outcome::Open => Outcome::Open,
            Outcome::Closed => {
                *self = Gate::default();
                Outcome::Open
            }
            Outcome::Done(answer) => self.release(Some(answer)),
        }
    }
}

impl<T> Outcome<T> {
    /// The dialog's answer made into another (`Open` and `Closed` stay as they are).
    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> Outcome<U> {
        match self {
            Outcome::Open => Outcome::Open,
            Outcome::Done(v) => Outcome::Done(f(v)),
            Outcome::Closed => Outcome::Closed,
        }
    }
}

/// Holds a dialog's "start" (`out`) while files the torrent would write into already exist in
/// `folder` (looked for when the dialog says start, off the window's thread, by what `found`
/// makes): asks [`ExistingFiles`] and keeps the result meanwhile; No goes back to the dialog.
/// `gate` lives in the dialog, across frames.
pub fn ensure_files_free<T, F: FnOnce() -> Vec<PathBuf> + Send + 'static>(
    ctx: &egui::Context,
    gate: &mut FilesGate<T>,
    out: Outcome<T>,
    folder: &Path,
    found: impl FnOnce() -> F,
) -> Outcome<T> {
    gate.pass(
        ctx,
        out,
        folder,
        || {
            let found = found();
            move |_: &PathBuf| found()
        },
        |found| (!found.is_empty()).then(|| ExistingFiles::new(&found)),
        ExistingFiles::show,
    )
    .map(|(v, _)| v)
}

/// Holds a dialog's "start" (`out`) until `folder` exists: looked at off the window's thread,
/// and when it is missing, asks to create it ([`CreateFolder`]); No goes back to the dialog.
/// `gate` lives in the dialog, across frames.
pub fn ensure_folder<T>(
    ctx: &egui::Context,
    gate: &mut FolderGate<T>,
    out: Outcome<T>,
    folder: &Path,
) -> Outcome<T> {
    ensure_folder_with(ctx, gate, out, folder, Nth::FIRST, |f| f.is_dir())
}

/// [`ensure_folder`], the folder looked at with `is_dir` (a test's).
fn ensure_folder_with<T>(
    ctx: &egui::Context,
    gate: &mut FolderGate<T>,
    out: Outcome<T>,
    folder: &Path,
    nth: Nth,
    is_dir: impl FnOnce(&Path) -> bool + Send + 'static,
) -> Outcome<T> {
    gate.pass(
        ctx,
        out,
        folder,
        || {
            move |f: &PathBuf| {
                if f.as_os_str().is_empty() || is_dir(f.as_path()) {
                    return FolderLook {
                        there: true,
                        error: None,
                    };
                }
                FolderLook {
                    there: false,
                    error: None,
                }
            }
        },
        |look| {
            (!look.there).then(|| CreateFolder {
                nth,
                // Making it was tried: the question says why it failed from the start.
                error: look
                    .error
                    .map(|e| format!("The folder could not be created: {error}", error = e)),
                ..CreateFolder::new(folder.to_owned())
            })
        },
        CreateFolder::show,
    )
    .map(|(v, _)| v)
}

#[cfg(test)]
#[path = "dialogs/tests/tests.rs"]
mod tests;

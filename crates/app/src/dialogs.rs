//! IDM's small dialogs as separate OS windows, laid out to the pixel from
//! notes/ui-spec/dialogs.md: "Enter new address to download", "Download File Info",
//! "Download complete". All coordinates below are client pixels from the spec.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use egui::{Pos2, Ui, ViewportId, vec2};

use crate::model;
use crate::winui::{self, ButtonKind, r};

pub enum Outcome<T> {
    Open,
    Done(T),
    Closed,
}

const MAIN_RECT: &str = "mdm-main-rect";
const MAIN_RECT_PX: &str = "mdm-main-rect-px";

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
/// title bar and its frame, down and towards the window's far side (left in a right-to-left
/// interface), as the system cascades windows. Never fully over the one before.
const CASCADE_STEP: f32 = 28.0;

/// Where window `key` opens from the centre of the main window: its cascade step ([`Nth`],
/// given by `dialog_window` before it is placed) times [`CASCADE_STEP`]; nothing for the first.
fn cascade_offset(ctx: &egui::Context, key: egui::Id) -> egui::Vec2 {
    let k = ctx.data(|d| d.get_temp::<usize>(key.with("cascade")).unwrap_or(0)) as f32;
    let along = if crate::i18n::rtl() { -1.0 } else { 1.0 };
    vec2(along * CASCADE_STEP * k, CASCADE_STEP * k)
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
        let title = crate::i18n::t(title);
        if self.0 <= 1 {
            return title.to_owned();
        }
        crate::i18n::fmt(
            // i18n: the title of another window of a kind while the first is open (several Download File Info windows, one per link): {title} the window's own title, {n} its number, "Download File Info (2)"
            crate::i18n::t("{title} ({n})"),
            &[
                ("title", title),
                ("n", &crate::i18n::integer(self.0 as u64)),
            ],
        )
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
///
/// Elsewhere the builder's place is kept: macOS has one coordinate space in points for every
/// screen; a Wayland compositor places windows itself; X11 has mostly one scale for every screen
/// (Xft.dpi).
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

/// The interface size changed while window `vid` is open (#262): its size, `shown` points, at
/// the new scale. Windows' fixed frames are sized again by their owner from the new scale
/// (`dialog_frame`, `thin_frame`); elsewhere the window manager is asked. True when it changed
/// since the last call (the caller frames it again).
pub fn follow_scale(ctx: &egui::Context, vid: ViewportId, key: egui::Id, shown: [f32; 2]) -> bool {
    let scale = ctx.input_for(vid, |i| i.pixels_per_point);
    let k = key.with("scale-seen");
    let seen = ctx.data(|d| d.get_temp::<f32>(k));
    ctx.data_mut(|d| d.insert_temp(k, scale));
    let changed = seen.is_some_and(|s| s != scale);
    if changed && !true {
        ctx.send_viewport_cmd_to(
            vid,
            egui::ViewportCommand::InnerSize(vec2(shown[0], shown[1])),
        );
    }
    changed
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
    activate: bool,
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
    // it), or on macOS where `makeKeyAndOrderFront:` alone never activates the app behind the
    // browser or another program. Not in off-screen test runs, whose windows stay out of the way,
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
    let _ = activate;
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
/// `Visible(true)`. The other platforms have nothing to ask: MDM's windows have no owner there,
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
/// setup, #1839): on Linux under X11 (XWayland too) it is the main window's transient
/// (WM_TRANSIENT_FOR, a dialog's type), so the window manager keeps it over the main window,
/// centred on it, out of the taskbar and the window switcher, as Windows does with the dialogs
/// the main window owns (`owned_by_main`). KDE Plasma had shown the first start's windows as
/// programs of their own, each with its taskbar button. Wayland gives a program no say (winit
/// has no parent for a window there); macOS and Windows: [`window`].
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
/// main window; macOS and Linux have no owner to keep it in front).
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
        .with_title(crate::i18n::os_text(title))
        .with_inner_size(shown)
        // The thin frame trims the sizing borders and keeps the size fixed; one the user
        // resizes keeps them.
        .with_resizable(sizable)
        .with_minimize_button(minimize)
        // One the user resizes can fill the screen too.
        .with_maximize_button(sizable);
    if let Some(least) = least {
        builder = builder.with_min_inner_size([least[0], least[1]]);
    }
    // Every dialog carries the app icon: without one Windows draws its generic placeholder.
    builder = crate::quiet(builder.with_icon(crate::app_icon()));
    if modal {
        builder = builder.with_always_on_top();
    }
    // Its place in the cascade (#1741), for `place` and `keep_placed`.
    ctx.data_mut(|d| d.insert_temp(key.with("cascade"), nth.cascade()));
    if let Some(p) = place(ctx, key, shown) {
        builder = builder.with_position(p);
    }
    crate::crash::window(id);
    let out = ctx.show_viewport_immediate(vid, builder, |ui, _| {
        keyboard_to_click(ui.ctx());
        crate::winui::name_window(ui, title);
        // Painted in the pass that closes it too (see close_requested).
        let close = close_requested(ui);
        let out = egui::CentralPanel::no_frame()
            .frame(egui::Frame::new().fill(bg))
            .show(ui, |ui| {
                let origin = ui.max_rect().min;
                // A window the user resizes is laid out at the size it has, never under its least.
                let (shown, client) = match least {
                    Some(least) => {
                        let has = ui.max_rect().size();
                        let shown = [has.x.max(least[0]), has.y.max(least[1])];
                        ui.ctx().data_mut(|d| d.insert_temp(now_key, shown));
                        (shown, shown)
                    }
                    None => (shown, client),
                };
                // The window's width, laid out from the right in a right-to-left interface (the
                // title bar; the layout under it has its own, scrolled with it).
                let _surface = winui::Surface::enter(origin.x, origin.x + shown[0]);
                // The layout, scrolled when the window is smaller.
                let mut rest = ui.new_child(egui::UiBuilder::new().max_rect(ui.max_rect()));
                scroll(&mut rest, key, client, |ui, o| {
                    let _surface = winui::Surface::enter(o.x, o.x + client[0]);
                    body(ui, o, client)
                })
            })
            .inner;
        // A drop-down list opened from the keyboard, said to screen readers (#328).
        crate::chrome::tell_screen_readers(ui.ctx());
        if close { Outcome::Closed } else { out }
    });
    // A new scale keeps the size the user gave it.
    let rescaled = follow_scale(ctx, vid, key, now);
    // Give the window IDM's modal-dialog frame (3 px borders, 26 px caption) once it exists,
    // and again at a new size (a dialog that grows: the frame is sized from the client).
    {
        let framed = key.with("framed");
        let scale = ctx.input_for(vid, |i| i.pixels_per_point);
        // The size changing frames it again, as does a new scale (the interface size, #262;
        // another monitor's). A window the user resizes: the size it opened with (`shown` stays
        // that), framed again at the size it has now.
        let want = shown;
        if rescaled || ctx.data(|d| d.get_temp::<[f32; 2]>(framed)) != Some(want) {
            if crate::win32::dialog_frame(
                title,
                now,
                !crate::theme::dark_surface(),
                scale,
                owned_by_main(ctx, key, crate::win32::main_in_front),
                sizable,
            ) {
                ctx.data_mut(|d| d.insert_temp(framed, want));
            }
        }
    }
    let activate = true;
    keep_theme(
        ctx,
        ViewportId::from_hash_of(id),
        key,
        title,
        // Every dialog follows the mode (the light dialogs too), its caption the theme's surface.
        crate::theme::dark_surface(),
        matches!(out, Outcome::Open),
        activate,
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
/// several seconds on Linux).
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

/// How many times the current window has closed (its text boxes' ids include it).
pub fn opening_key(ctx: &egui::Context) -> egui::Id {
    opening_key_of(ctx.viewport_id())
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

/// IDM's dialog size text, e.g. `60.00  MB` (two spaces, as measured). A phone's screens,
/// which share it, write it as everywhere else on the phone: one space (`60.00 MB`).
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
pub(crate) fn cert_detail_lines(info: &mdm_engine::CertInfo) -> Vec<(String, egui::Color32)> {
    let mut lines = Vec::new();
    let issuer_color = if info.problem == mdm_engine::CertProblem::Untrusted {
        winui::ERROR()
    } else {
        winui::TEXT()
    };
    let name_color = if info.problem == mdm_engine::CertProblem::WrongName {
        winui::ERROR()
    } else {
        winui::TEXT()
    };
    let validity_color = if matches!(
        info.problem,
        mdm_engine::CertProblem::Expired | mdm_engine::CertProblem::NotYetValid
    ) {
        winui::ERROR()
    } else {
        winui::TEXT()
    };

    if let Some(issuer) = info.issuer.as_deref() {
        let cleaned = mdm_engine::naming::clean_display_text(issuer.trim(), 100);
        if !cleaned.is_empty() {
            let issuer_line = crate::i18n::fmt(
                // i18n: Certificate warning: the certificate's issuer (CA or signer)
                crate::i18n::t("Issuer: {issuer}"),
                &[("issuer", &crate::i18n::ltr(&cleaned))],
            );
            lines.push((issuer_line, issuer_color));
        }
    }
    if let Some(cn) = info.subject_cn.as_deref() {
        let cleaned = mdm_engine::naming::clean_display_text(cn.trim(), 100);
        if !cleaned.is_empty() {
            let cn_line = crate::i18n::fmt(
                // i18n: Certificate warning: the certificate's subject Common Name (CN)
                crate::i18n::t("CN: {cn}"),
                &[("cn", &crate::i18n::ltr(&cleaned))],
            );
            lines.push((cn_line, name_color));
        }
    }
    let clean_sans: Vec<String> = info
        .san
        .iter()
        .map(|s| mdm_engine::naming::clean_display_text(s.trim(), 100))
        .filter(|s| !s.is_empty())
        .collect();
    if !clean_sans.is_empty() {
        const MAX_SANS: usize = 6;
        let san_list = if clean_sans.len() > MAX_SANS {
            let shown = clean_sans[..MAX_SANS].join(", ");
            let more = crate::i18n::fmt(
                // i18n: Certificate warning: appended to truncated SAN list; {n} = remaining names count
                crate::i18n::t("(+{n} more)"),
                &[(
                    "n",
                    &crate::i18n::integer((clean_sans.len() - MAX_SANS) as u64),
                )],
            );
            format!("{shown} {more}")
        } else {
            clean_sans.join(", ")
        };
        let san_line = crate::i18n::fmt(
            // i18n: Certificate warning: Subject Alternative Names (SAN) on the certificate
            crate::i18n::t("SAN: {san}"),
            &[("san", &crate::i18n::ltr(&san_list))],
        );
        lines.push((san_line, name_color));
    }
    if let Some(validity) = match (info.not_before.as_deref(), info.not_after.as_deref()) {
        (Some(from), Some(to)) => Some(crate::i18n::fmt(
            // i18n: Certificate warning: certificate validity date range; {from} and {to} are YYYY-MM-DD
            crate::i18n::t("Validity: {from} – {to}"),
            &[("from", from), ("to", to)],
        )),
        (None, Some(to)) => Some(crate::i18n::fmt(
            // i18n: Certificate warning: certificate expiry date when start date is unavailable; {to} is YYYY-MM-DD
            crate::i18n::t("Validity: until {to}"),
            &[("to", to)],
        )),
        (Some(from), None) => Some(crate::i18n::fmt(
            // i18n: Certificate warning: certificate start date when end date is unavailable; {from} is YYYY-MM-DD
            crate::i18n::t("Validity: from {from}"),
            &[("from", from)],
        )),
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
    info: &mdm_engine::CertInfo,
    reason: &str,
    nth: Option<Nth>,
) -> Outcome<CertChoice> {
    let base_id = "cert-warning";
    let grow = nth.map_or_else(|| base_id.to_owned(), |n| n.id(base_id));
    let extra = grow_extra(ctx, &grow);
    let site = site_label(&info.host, info.port);
    let fp = format_fingerprint(&info.sha256);
    // i18n: window title when a server's HTTPS certificate is refused
    let title = crate::i18n::t("Security Alert");
    let body = |ui: &mut Ui, o: Pos2| {
        let p = ui.painter().clone();
        let mut y = o.y + 18.0;
        let site_line = crate::i18n::fmt(
            // i18n: Certificate warning: the site whose certificate was refused; {site} = host or host:port
            crate::i18n::t("Site: {site}"),
            &[("site", &crate::i18n::ltr(&site))],
        );
        let site_lines = winui::paragraph(
            &p,
            o.x + 14.0,
            y,
            &site_line,
            winui::TEXT(),
            o.x + 446.0,
            14.0,
        );
        y += site_lines as f32 * 15.0 + 6.0;
        let reason_lines =
            winui::paragraph(&p, o.x + 14.0, y, reason, winui::TEXT(), o.x + 446.0, 14.0);
        y += reason_lines as f32 * 15.0 + 8.0;
        let detail_lines = cert_detail_lines(info);
        let has_details = !detail_lines.is_empty();
        for (line, color) in detail_lines {
            let lines = winui::paragraph(&p, o.x + 14.0, y, &line, color, o.x + 446.0, 13.0);
            y += lines as f32 * 14.0 + 3.0;
        }
        if has_details {
            y += 2.0;
        }
        let fp_line = crate::i18n::fmt(
            // i18n: Certificate warning: the certificate's SHA-256 fingerprint
            crate::i18n::t("Certificate (SHA-256): {fingerprint}"),
            &[("fingerprint", &fp)],
        );
        let fp_lines = winui::paragraph(
            &p,
            o.x + 14.0,
            y,
            &fp_line,
            winui::TEXT(),
            o.x + 446.0,
            13.0,
        );
        let fp_rect = egui::Rect::from_min_max(
            egui::pos2(o.x + 14.0, y - 12.0),
            egui::pos2(o.x + 446.0, y + fp_lines as f32 * 14.0),
        );
        winui::copyable(ui, fp_rect, egui::Id::unique((&grow, "fp")), &fp, true);
        y += fp_lines as f32 * 14.0 + 10.0;
        let ask = crate::i18n::t(
            // i18n: Certificate warning: question before Continue once / Always for this site / Cancel
            "Continue anyway?",
        );
        winui::paragraph(&p, o.x + 14.0, y, ask, winui::TEXT(), o.x + 446.0, 14.0);
        let needed_extra = (y + 20.0 - (o.y + 130.0)).max(0.0);
        grow_px(ctx, &grow, needed_extra);

        let buttons = winui::button_row_from_left(
            &p,
            &[
                // i18n: Certificate warning button: allow this certificate for this download only
                ("Continue once", 14.0, 118.0),
                // i18n: Certificate warning button: remember this certificate's fingerprint for this site
                ("Always for this site", 140.0, 150.0),
                // i18n: Cancel button
                ("Cancel", 368.0, 78.0),
            ],
            14.0,
            446.0,
            190.0,
        );
        let once = winui::button(
            ui,
            r(o, buttons[0].0, 138.0 + extra, buttons[0].1, 22.0),
            "Continue once",
            ButtonKind::Normal,
            false,
            None,
        )
        .clicked();
        let always = winui::button(
            ui,
            r(o, buttons[1].0, 138.0 + extra, buttons[1].1, 22.0),
            "Always for this site",
            ButtonKind::Normal,
            false,
            None,
        )
        .clicked();
        let cancel = winui::button(
            ui,
            r(o, buttons[2].0, 138.0 + extra, buttons[2].1, 22.0),
            "Cancel",
            ButtonKind::Default,
            false,
            None,
        )
        .clicked();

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
        question_nth(
            ctx,
            base_id,
            title,
            [460.0, 174.0 + extra],
            false,
            winui::BG(),
            n,
            body,
        )
    } else {
        question(
            ctx,
            base_id,
            title,
            [460.0, 174.0 + extra],
            false,
            winui::BG(),
            body,
        )
    }
}

// ---- Speed Limiter settings (client 453 × 145, light) --------------------------------------

/// Downloads → Speed Limiter → Settings... (notes/ui-spec/scheduler-and-misc.md §2).
pub struct SpeedSettings {
    pub kb: String,
    pub on_startup: bool,
    /// Beyond IDM (D-012): one limit for all downloads together.
    pub global_on: bool,
    pub global_kb: String,
    pub only_active: bool,
    /// How much taller the note is than IDM's three lines (a longer translation): the rows
    /// below it and the window move down by this much (from the frame before).
    note_extra: f32,
}

/// What Speed Limiter settings → OK sets.
pub struct SpeedChoice {
    pub kb: u64,
    pub on_startup: bool,
    pub global_on: bool,
    pub global_kb: u64,
    pub only_active: bool,
}

impl SpeedSettings {
    pub fn new(s: &crate::settings::Settings) -> Self {
        SpeedSettings {
            kb: s.speed_limit_kb.to_string(),
            on_startup: s.limiter_on_startup,
            global_on: s.global_limit_on,
            global_kb: s.global_limit_kb.to_string(),
            only_active: s.global_only_active,
            note_extra: 0.0,
        }
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Outcome<SpeedChoice> {
        let extra = self.note_extra;
        window(
            ctx,
            "speed-settings",
            "Speed Limiter settings",
            [453.0, 197.0 + extra],
            false,
            winui::LIGHT_BG(),
            |ui, o| {
                let p = ui.painter().clone();
                let black = winui::LIGHT_TEXT();
                // The label ends where `text_right(265)` ended it: at 266.
                let kb_box = winui::sentence(
                    ui,
                    &p,
                    // i18n: {kb} is an input box (kilobytes per second), drawn where it stands in the translation
                    crate::i18n::t("Maximum download speed for one file {kb} KBytes/sec"),
                    &[winui::SentenceLine {
                        lead: winui::Lead::Right(o.x + 266.0),
                        lead_baseline: o.y + 21.0,
                        boxes: o + vec2(275.0, 7.0),
                        gap: 11.0,
                        baseline: o.y + 21.0,
                    }],
                    &[("kb", vec2(50.0, 23.0))],
                    |p, x, baseline, s| {
                        winui::text(p, x, baseline, s, black);
                    },
                );
                // The sentence's words are painted, not exposed: the box is named as its part
                // of it reads (#1407).
                let names = winui::sentence_names(
                    crate::i18n::t("Maximum download speed for one file {kb} KBytes/sec"),
                    &["kb"],
                );
                let kb = winui::number_field(
                    ui,
                    kb_box[0],
                    &mut self.kb,
                    1,
                    9_999_999,
                    true,
                    winui::LIGHT_BG(),
                );
                winui::name(&kb, &names[0]);
                let note = crate::i18n::t(
                    "Note: Internet servers may break connection when the speed is too limited! Thus it's not\nrecommended to use Speed Limiter to download from servers that do not support\n\"resume\" feature.",
                );
                // Wrapped inside the window (IDM's English runs to x 440); a translation longer than three
                // lines pushes the rest down and the window grows.
                let lines =
                    winui::paragraph(&p, o.x + 11.0, o.y + 47.0, note, black, o.x + 449.0, 13.0);
                self.note_extra = lines.saturating_sub(3) as f32 * 13.0;
                let o = o + vec2(0.0, self.note_extra);
                winui::checkbox_light(
                    ui,
                    o + vec2(11.0, 86.0),
                    &mut self.on_startup,
                    "Always turn on Speed Limiter on Custom Download Manager startup",
                    true,
                );
                // Beyond IDM: a limit for all downloads together.
                winui::etched_h(&p, o.x + 11.0, o.y + 108.0, 431.0);
                winui::checkbox_light_until(
                    ui,
                    o + vec2(11.0, 121.0),
                    &mut self.global_on,
                    "Limit all downloads together to",
                    true,
                    Some(o.x + 196.0),
                );
                let on = self.global_on;
                winui::number_field(
                    ui,
                    r(o, 196.0, 116.0, 60.0, 23.0),
                    &mut self.global_kb,
                    1,
                    9_999_999,
                    on,
                    winui::LIGHT_BG(),
                );
                let c = if on { black } else { winui::LIGHT_DISABLED() };
                // i18n: unit after an input box: kilobytes per second
                winui::text(
                    &p,
                    o.x + 264.0,
                    o.y + 131.0,
                    crate::i18n::t("KBytes/sec"),
                    c,
                );
                winui::checkbox_light(
                    ui,
                    o + vec2(29.0, 143.0),
                    &mut self.only_active,
                    "Only while I'm using the computer",
                    on,
                );
                let ok = winui::button_light(
                    ui,
                    r(o, 285.0, 164.0, 73.0, 21.0),
                    "OK",
                    ButtonKind::Default,
                    true,
                )
                .clicked();
                let cancel = winui::button_light(
                    ui,
                    r(o, 369.0, 164.0, 73.0, 21.0),
                    "Cancel",
                    ButtonKind::Normal,
                    false,
                )
                .clicked();
                if cancel || winui::escape_pressed(ui) {
                    Outcome::Closed
                } else if ok || winui::enter_pressed(ui) {
                    Outcome::Done(SpeedChoice {
                        kb: winui::number_in(&self.kb, 1, 9_999_999),
                        on_startup: self.on_startup,
                        global_on: self.global_on,
                        global_kb: winui::number_in(&self.global_kb, 1, 9_999_999),
                        only_active: self.only_active,
                    })
                } else {
                    Outcome::Open
                }
            },
        )
    }
}

// ---- Paragraphs that grow their dialog -------------------------------------------------------

/// The height a dialog adds for its paragraph `key` (13 px a line beyond the lines its layout
/// planned), as the paragraph measured it last frame ([`grow_to`]): a long translation or name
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

/// Records that paragraph `key` took `lines` lines where `planned` fit (see [`grow_extra`]); a
/// change draws again at once, at the new size.
pub fn grow_to(ctx: &egui::Context, key: &str, lines: usize, planned: usize) {
    let extra = lines.saturating_sub(planned) as f32 * 13.0;
    if extra != grow_extra(ctx, key) {
        ctx.data_mut(|d| d.insert_temp(egui::Id::unique(("grow", key)), extra));
        ctx.request_repaint();
    }
}

// ---- Message (light) --------------------------------------------------------------------------

/// A notice with OK, sized to its text (crate::i18n::t("Cannot find …")): one line when it
/// fits, wrapped and taller when it doesn't (a long path or reason is never cut off).
pub fn message(ctx: &egui::Context, id: &str, title: &str, text: &str) -> Outcome<()> {
    // Tahoma −11 averages about 5.5 px a character; the box is kept between 260 and 480 px.
    let width = (text.chars().count() as f32 * 5.6 + 40.0).clamp(260.0, 480.0);
    let extra = grow_extra(ctx, id);
    window(
        ctx,
        id,
        title,
        [width, 80.0 + extra],
        false,
        winui::LIGHT_BG(),
        |ui, o| {
            let p = ui.painter().clone();
            let lines = winui::paragraph(
                &p,
                o.x + 16.0,
                o.y + 24.0,
                text,
                winui::LIGHT_TEXT(),
                o.x + width - 16.0,
                13.0,
            );
            grow_to(ui.ctx(), id, lines, 1);
            let ok = winui::button_light(
                ui,
                r(o, (width - 73.0) / 2.0, 47.0 + extra, 73.0, 21.0),
                "OK",
                ButtonKind::Default,
                false,
            )
            .clicked();
            let keys =
                ui.input(|i| i.key_pressed(egui::Key::Enter) || i.key_pressed(egui::Key::Escape));
            if ok || keys {
                Outcome::Closed
            } else {
                Outcome::Open
            }
        },
    )
}

// ---- Download limit reached (light) ---------------------------------------------------------

// ---- Turn off computer countdown (light) ---------------------------------------------------

/// After a queue with "Turn off computer when done": a 30 s countdown that can be cancelled
/// (or skipped) before the computer shuts down, sleeps or hibernates. IDM's own prompt is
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

    /// `Done` when the time is up or "Turn off now" was pressed; `Closed` on Cancel.
    pub fn show(&mut self, ctx: &egui::Context) -> Outcome<()> {
        use crate::queue::TurnOff;
        let left = self
            .deadline
            .saturating_duration_since(std::time::Instant::now());
        ctx.request_repaint_after(std::time::Duration::from_millis(250));
        // Whole sentences: the verb's form and place differ between languages.
        let sentence = match self.mode {
            TurnOff::ShutDown => crate::i18n::t("The computer will shut down in {n} seconds."),
            TurnOff::Sleep => crate::i18n::t("The computer will go to sleep in {n} seconds."),
            TurnOff::Hibernate => crate::i18n::t("The computer will hibernate in {n} seconds."),
        };
        question(
            ctx,
            "turn-off",
            "Custom Download Manager",
            [374.0, 100.0],
            false,
            winui::LIGHT_BG(),
            |ui, o| {
                let p = ui.painter().clone();
                let black = winui::LIGHT_TEXT();
                winui::text(
                    &p,
                    o.x + 11.0,
                    o.y + 21.0,
                    crate::i18n::t("The download queue is done."),
                    black,
                );
                let line = crate::i18n::fmt(
                    sentence,
                    &[(
                        "n",
                        &crate::i18n::integer(left.as_secs() + u64::from(left.subsec_millis() > 0)),
                    )],
                );
                winui::text(&p, o.x + 11.0, o.y + 34.0, &line, black);
                // As wide as their labels in this language (#192): a longer one pushes Cancel
                // right.
                let [now_at, cancel_at] = winui::button_row_from_left(
                    &p,
                    &[("Turn off now", 94.0, 90.0), ("Cancel", 194.0, 73.0)],
                    10.0,
                    363.0,
                    200.0,
                )[..] else {
                    unreachable!("two buttons")
                };
                let now = winui::button_light(
                    ui,
                    r(o, now_at.0, 63.0, now_at.1, 21.0),
                    "Turn off now",
                    ButtonKind::Normal,
                    false,
                )
                .clicked();
                let cancel = winui::button_light(
                    ui,
                    r(o, cancel_at.0, 63.0, cancel_at.1, 21.0),
                    "Cancel",
                    ButtonKind::Default,
                    false,
                )
                .clicked();
                // Enter: Cancel, the default button.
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

    /// Shut down, sleep or hibernate now.
    pub fn execute(&self) {
        use crate::queue::TurnOff;
        {
            use std::os::windows::process::CommandExt;
            let mut cmd = std::process::Command::new("shutdown");
            match self.mode {
                TurnOff::ShutDown => cmd.args(["/s", "/t", "0"]),
                TurnOff::Hibernate => cmd.arg("/h"),
                TurnOff::Sleep => {
                    if !crate::win32::sleep() {
                        // i18n: why the computer could not be put to sleep (fills {error})
                        tell_turn_off_failed(crate::i18n::t("Windows refused").to_owned());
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

// ---- Confirm deletion of downloads (client 374 × 120, light) ----------------------------------

/// "Confirm deletion of downloads": Delete / Remove / Delete All Completed. Asks whether the
/// files go too (user, 2026-10-29: IDM's checkbox; for an unfinished download its data so far),
/// for one download or several. `Done((files, dont_show_again))` on Yes. A selection containing
/// finished downloads starts unticked unless opened with Shift+Delete (#1563).
pub struct ConfirmDelete {
    pub ids: Vec<u64>,
    /// The file name when there is one download.
    name: String,
    /// All selected downloads were unfinished when the question opened.
    unfinished: bool,
    /// An ordinary Delete of only unfinished downloads can remember the answer.
    pub remember_unfinished: bool,
    /// "Also delete the files from disk".
    pub files: bool,
    /// How many of the downloads are finished: their files go too when `files` is ticked.
    pub finished: u64,
    dont_show: bool,
}

impl ConfirmDelete {
    pub fn new(
        ids: Vec<u64>,
        name: String,
        unfinished_choice: Option<bool>,
        with_files: bool,
        finished: u64,
    ) -> Self {
        ConfirmDelete {
            ids,
            name,
            unfinished: unfinished_choice.is_some(),
            remember_unfinished: unfinished_choice.is_some() && !with_files,
            files: with_files || unfinished_choice.unwrap_or(false),
            finished,
            dont_show: false,
        }
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Outcome<(bool, bool)> {
        let n = self.ids.len() as u64;
        let extra = grow_extra(ctx, "confirm-delete");
        // The finished files' line under the box, while it is ticked (#1563).
        let warned = grow_extra(ctx, "confirm-delete-finished");
        // A phone (phone.rs): the page's width, Yes and No side by side and finger-sized under
        // "Don't show this dialog again".
        let wide = 374.0;
        let tall = 146.0;
        question(
            ctx,
            "confirm-delete",
            "Confirm deletion of downloads",
            [wide, tall + extra + warned],
            false,
            winui::LIGHT_BG(),
            |ui, o| {
                let p = ui.painter().clone();
                let black = winui::LIGHT_TEXT();
                let text = if n == 1 && self.unfinished {
                    crate::i18n::t(
                        "The selected download is not complete. Are you sure you want to delete
it from Custom Download Manager list of downloads?",
                    )
                    .to_owned()
                } else if n == 1 {
                    // The whole name (two similar names must stay apart): the box grows.
                    let name = self.name.clone();
                    crate::i18n::fmt(
                        crate::i18n::t(
                            "Are you sure you want to delete \"{name}\" from Custom Download Manager list of downloads?",
                        ),
                        // A file name keeps its own direction (an Arabic one reads right to left).
                        &[("name", &crate::i18n::isolate(&name))],
                    )
                } else {
                    // Two or more (one download has its own sentences above); the singular form
                    // is for languages whose "one" form also counts 21, 31…
                    crate::i18n::fmt(
                        // i18n: never shown for a single download
                        &crate::i18n::tn(
                            n,
                            "Are you sure you want to delete {n} download from Custom Download Manager list of downloads?",
                            "Are you sure you want to delete these {n} downloads from Custom Download Manager list of downloads?",
                        ),
                        &[("n", &crate::i18n::integer(n))],
                    )
                };
                let right = o.x + wide - 12.0;
                let lines = winui::paragraph(&p, o.x + 11.0, o.y + 21.0, &text, black, right, 13.0);
                grow_to(ui.ctx(), "confirm-delete", lines, 3);
                let o = o + vec2(0.0, extra);
                let files = if n == 1 {
                    crate::i18n::t("Also delete the file from disk").to_owned()
                } else {
                    crate::i18n::fmt(
                        // i18n: never shown for a single file
                        &crate::i18n::tn(
                            n,
                            "Also delete the {n} file from disk",
                            "Also delete the {n} files from disk",
                        ),
                        &[("n", &crate::i18n::integer(n))],
                    )
                };
                winui::checkbox_light(ui, o + vec2(24.0, 60.0), &mut self.files, &files, true);
                // Ticked, the finished downloads' files go too: said, so none is lost by
                // surprise (#1563); under the box, beside its caption.
                let warn = if self.files && self.finished > 0 {
                    let text = crate::i18n::fmt(
                        // i18n: under "Also delete the files from disk", while it is ticked: how many of the downloads being deleted are finished, whose complete files are deleted from the disk too
                        &crate::i18n::tn(
                            self.finished,
                            "This also deletes {n} finished file.",
                            "This also deletes {n} finished files.",
                        ),
                        &[("n", &crate::i18n::integer(self.finished))],
                    );
                    let lines = winui::paragraph(
                        &p,
                        o.x + 40.0,
                        o.y + 88.0,
                        &text,
                        winui::ERROR(),
                        right,
                        13.0,
                    );
                    lines as f32 * 13.0 + 6.0
                } else {
                    0.0
                };
                grow_px(ui.ctx(), "confirm-delete-finished", warn);
                let o = o + vec2(0.0, warn);
                // Where Yes and No are, and the "Don't show" box's top.
                let (yes_at, no_at, dont_y) = (
                    r(o, 94.0, 86.0, 73.0, 21.0),
                    r(o, 207.0, 86.0, 73.0, 21.0),
                    120.0,
                );
                let yes =
                    winui::button_light(ui, yes_at, "Yes", ButtonKind::Default, false).clicked();
                let no = winui::button_light(ui, no_at, "No", ButtonKind::Normal, false).clicked();
                winui::checkbox_light(
                    ui,
                    o + vec2(24.0, dont_y),
                    &mut self.dont_show,
                    "Don't show this dialog again",
                    true,
                );
                if no || winui::escape_pressed(ui) {
                    Outcome::Closed
                } else if yes || winui::enter_pressed(ui) {
                    Outcome::Done((self.files, self.dont_show))
                } else {
                    Outcome::Open
                }
            },
        )
    }
}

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

/// Select the file in Explorer (Finder, the Linux file manager). A file that is gone: its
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

/// Bring `viewport`'s window to the front with the keyboard: every window of MDM comes forward
/// through here (a test holds the line), never by egui's `Focus` command. On Windows winit
/// carries that command out with a made-up Left Alt press and release (`SendInput`, to get past
/// Windows' foreground lock), and every program listening for Alt across the system heard it:
/// a push-to-talk key went off when the browser asked MDM for a window (#1645). There the
/// window comes forward MDM's own way once it shows ([`focus_pending`], each frame), with the
/// right to the foreground the browser's native host or a second launch passed on, else joined
/// to the input of the window in front; a refusal even then flashes its taskbar button, as
/// Windows means a program in the background to ask. Linux and macOS: winit's focus, which sends
/// no input (X11 `_NET_ACTIVE_WINDOW`, macOS `activateIgnoringOtherApps`, nothing on Wayland).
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
/// gives it the keyboard: on X11 the window manager may have left the X input focus elsewhere
/// (unix::take_keyboard_on_click). Windows and macOS: the system gives a clicked window the
/// keyboard itself.
pub fn keyboard_to_click(ctx: &egui::Context) {
    let _ = ctx;
}

/// A dialog's window ([`window`], [`question`]) by its id.
pub fn dialog_viewport(id: &str) -> ViewportId {
    ViewportId::from_hash_of(id)
}

/// Run a shut down / sleep command and say when it fails (hibernation off, a program
/// holding it up): it did nothing, silently.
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
        // i18n: title of the message when shutting down / sleep / hibernate failed
        crate::i18n::mark("Turn off computer"),
        crate::i18n::fmt(
            crate::i18n::t("The computer could not be turned off: {error}"),
            &[("error", &why)],
        ),
    );
}

/// What became of a file dragged out of Download complete (#869) or the list (#1210), when the
/// drop target moved it (a copy or a link leaves it where it was: nothing to say).
#[derive(Clone, Debug, PartialEq, Eq)]
// Made by Windows' drag only (see drag_downloads_out).
pub enum DraggedOut {
    /// Moved there (the shell said where).
    Moved(PathBuf),
    /// Gone from its place, to somewhere MDM couldn't learn (a program that took it, the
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
/// Windows only: dragging files out to another program goes through OLE there; Linux and macOS
/// have no such drag yet (their window library has no drag source), so nothing starts one there.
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
    let id = "torrent-file-permission";
    let extra = grow_extra(ctx, id);
    question(
        ctx,
        id,
        ask.title,
        [540.0, 112.0 + extra],
        false,
        winui::BG(),
        |ui, o| {
            let lines = winui::paragraph(
                &ui.painter().clone(),
                o.x + 16.0,
                o.y + 20.0,
                &ask.text,
                winui::TEXT(),
                o.x + 524.0,
                13.0,
            );
            grow_to(ui.ctx(), id, lines, 4);
            let yes = winui::button(
                ui,
                r(o, 176.0, 77.0 + extra, 73.0, 21.0),
                "Yes",
                ButtonKind::Normal,
                false,
                None,
            )
            .clicked();
            let no = winui::button(
                ui,
                r(o, 268.0, 77.0 + extra, 73.0, 21.0),
                "No",
                ButtonKind::Default,
                false,
                None,
            )
            .clicked();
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

/// Tell the user `text` under the window title `title` (English, marked; the text translated).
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
/// a place MDM couldn't learn (#869), which is said when it isn't there.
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

/// Why a download's file isn't where MDM saved it, when it was dragged out of Download complete
/// (#869) or the list (#1210) to a place MDM couldn't learn.
fn moved_away_text(path: &Path) -> String {
    let name = crate::i18n::isolate(&path.file_name().unwrap_or_default().to_string_lossy());
    crate::i18n::fmt(
        crate::i18n::t(
            "{file} was moved elsewhere by dragging it out of MDM, and MDM couldn't learn where. Look for it where you dropped it.",
        ),
        &[("file", &name)],
    )
}

/// Hand the downloaded file `path` to `hand` (which opens it, or shows a chooser for it), or say
/// why not: moved or deleted since (`moved_away`: dragged out to a place MDM couldn't learn,
/// #869), or `hand`'s error. True when it was handed over. Waits for `hand`, so it runs on a
/// thread other than the window's.
/// The file no app could open, last (the phone's "Open" message offers Share and Open folder).
static OPEN_FAILED: Mutex<Option<PathBuf>> = Mutex::new(None);

fn hand_over(
    path: &Path,
    moved_away: bool,
    hand: impl FnOnce(&Path) -> Result<(), String>,
) -> bool {
    let name = crate::i18n::isolate(&path.file_name().unwrap_or_default().to_string_lossy());
    let failed = if !path.exists() && moved_away {
        moved_away_text(path)
    } else if !path.exists() {
        crate::i18n::fmt(
            crate::i18n::t(
                "{file} is no longer where it was saved (moved or deleted). Redownload, in its right-click menu, gets it again.",
            ),
            &[("file", &name)],
        )
    } else if let Err(e) = hand(path) {
        // The phone's message offers Share and Open folder for it instead (minor 24).
        *OPEN_FAILED.lock().unwrap_or_else(|e| e.into_inner()) = Some(path.to_owned());
        crate::i18n::fmt(
            crate::i18n::t("{file} could not be opened: {error}"),
            &[("file", &name), ("error", &e)],
        )
    } else {
        return true;
    };
    // i18n: title of the message when a downloaded file can't be opened
    tell(crate::i18n::mark("Open"), failed);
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
/// complete to a place MDM couldn't learn (#869): when it isn't there, that is said instead of
/// opening the folder it left.
pub fn show_download_in_folder(path: &Path, moved_away: bool) {
    let path = path.to_owned();
    crate::launch::spawn("show in folder", move || {
        if moved_away && !path.exists() {
            // i18n: title of the message when the folder of a downloaded file can't be shown
            tell(crate::i18n::mark("Open folder"), moved_away_text(&path));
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
const PREVIEW_DIR: &str = ".mdm-preview";

/// Remove `file`, a preview's leftover (its link, or a part file a player kept from being
/// renamed), and the preview folder once it is empty (only an empty one goes). True while it
/// is still there: a program holds it open (Windows), and it is tried again later. Only a name
/// Preview makes is ever removed (a file in a `.mdm-preview` folder, or a `.mdm.part`), whatever
/// the list says.
pub fn clear_preview_leftover(file: &Path) -> bool {
    let preview_dir = file
        .parent()
        .filter(|d| d.file_name().is_some_and(|n| n == PREVIEW_DIR));
    let part = file
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.ends_with(".mdm.part"));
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
}

impl Confirm {
    pub fn new(title: &'static str, text: String) -> Self {
        Confirm { title, text }
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Outcome<()> {
        let text = self.text.clone();
        let key = format!("confirm-{}", self.title);
        let extra = grow_extra(ctx, &key);
        question(
            ctx,
            &key,
            self.title,
            [400.0, 96.0 + extra + 0.0],
            false,
            winui::BG(),
            |ui, o| {
                let p = ui.painter().clone();
                let lines = winui::paragraph(
                    &p,
                    o.x + 11.0,
                    o.y + 22.0,
                    &text,
                    winui::TEXT(),
                    o.x + 389.0,
                    13.0,
                );
                grow_to(ui.ctx(), &key, lines, 3);
                let o = o + vec2(0.0, extra);
                // A phone: the two big across the page.
                let (yes_at, no_at) =
                    (r(o, 234.0, 64.0, 73.0, 21.0), r(o, 316.0, 64.0, 73.0, 21.0));
                let yes =
                    winui::button(ui, yes_at, "Yes", ButtonKind::Default, false, None).clicked();
                let no = winui::button(ui, no_at, "No", ButtonKind::Normal, false, None).clicked();
                if no || winui::escape_pressed(ui) {
                    Outcome::Closed
                } else if yes || winui::enter_pressed(ui) {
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
        let folder = self.folder.display().to_string();
        question_nth(
            ctx,
            "create-folder",
            "Create folder",
            [420.0, 128.0],
            false,
            winui::BG(),
            self.nth,
            |ui, o| {
                let p = ui.painter().clone();
                let ink = winui::TEXT();
                winui::text(
                    &p,
                    o.x + 11.0,
                    o.y + 21.0,
                    crate::i18n::t("This folder does not exist:"),
                    ink,
                );
                let (rect, cut) =
                    winui::text_fit(&p, o.x + 11.0, o.y + 39.0, &folder, ink, o.x + 409.0);
                if cut {
                    winui::full_on_hover(ui, rect, "create-folder-path", &folder);
                }
                winui::text(
                    &p,
                    o.x + 11.0,
                    o.y + 57.0,
                    crate::i18n::t("Do you want to create it?"),
                    ink,
                );
                if let Some(e) = &self.error {
                    let (rect, cut) =
                        winui::text_fit(&p, o.x + 11.0, o.y + 75.0, e, winui::ERROR(), o.x + 409.0);
                    if cut {
                        winui::full_on_hover(ui, rect, "create-folder-error", e);
                    }
                }
                let yes = winui::button(
                    ui,
                    r(o, 254.0, 94.0, 73.0, 21.0),
                    "Yes",
                    ButtonKind::Default,
                    false,
                    None,
                )
                .clicked();
                let no = winui::button(
                    ui,
                    r(o, 336.0, 94.0, 73.0, 21.0),
                    "No",
                    ButtonKind::Normal,
                    false,
                    None,
                )
                .clicked();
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
            self.error = Some(crate::i18n::fmt(
                crate::i18n::t("The folder could not be created: {error}"),
                &[("error", e)],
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
        let first = crate::i18n::ltr(&self.first);
        // On its own line under the path, so a long path never cuts it off.
        let more = (self.count > 1).then(|| {
            // i18n: "files already there" question, under the first path: {n} = how many more
            crate::i18n::tn(
                (self.count - 1) as u64,
                "and {n} other file",
                "and {n} other files",
            )
        });
        question(
            ctx,
            "existing-files",
            "Files already there",
            [460.0, 206.0 + 0.0],
            false,
            winui::BG(),
            |ui, o| {
                let p = ui.painter().clone();
                let ink = winui::TEXT();
                let (left, right) = (o.x + 11.0, o.x + 449.0);
                let lines = winui::paragraph(
                    &p,
                    left,
                    o.y + 21.0,
                    crate::i18n::t("Some of the torrent's files are already in this folder:"),
                    ink,
                    right,
                    18.0,
                );
                let path_y = o.y + 21.0 + lines as f32 * 18.0;
                crate::fileicons::paint_at(
                    ui,
                    &p,
                    crate::fileicons::Kind::File(&self.first),
                    egui::pos2(left, path_y - 12.0),
                    16.0,
                );
                let (rect, cut) = winui::text_fit(
                    &p,
                    left + crate::fileicons::INDENT,
                    path_y,
                    &first,
                    ink,
                    right,
                );
                if cut {
                    winui::full_on_hover(ui, rect, "existing-files-path", &first);
                }
                let mut ask_y = path_y + 24.0;
                if let Some(more) = &more {
                    winui::text(&p, left, path_y + 18.0, more, winui::MUTED());
                    ask_y += 18.0;
                }
                // The two sentences wrap (translations run longer), above the buttons.
                let asked = winui::paragraph(
                    &p,
                    left,
                    ask_y,
                    crate::i18n::t(
                        "Use them for this torrent? What matches it is kept, the rest replaced.",
                    ),
                    ink,
                    right,
                    18.0,
                );
                winui::paragraph(
                    &p,
                    left,
                    ask_y + asked as f32 * 18.0,
                    crate::i18n::t("No goes back, to choose another folder."),
                    winui::MUTED(),
                    right,
                    18.0,
                );
                // A phone: the two big across the page.
                let (yes_at, no_at) = (
                    r(o, 294.0, 172.0, 73.0, 21.0),
                    r(o, 376.0, 172.0, 73.0, 21.0),
                );
                let yes =
                    winui::button(ui, yes_at, "Yes", ButtonKind::Normal, false, None).clicked();
                // No is the default: a file the user didn't mean to give up stays as it is.
                let no = winui::button(ui, no_at, "No", ButtonKind::Default, false, None).clicked();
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
                match made_without_asking(f) {
                    Some(Ok(())) => FolderLook {
                        there: true,
                        error: None,
                    },
                    Some(Err(e)) => FolderLook {
                        there: false,
                        error: Some(e),
                    },
                    None => FolderLook {
                        there: false,
                        error: None,
                    },
                }
            }
        },
        |look| {
            (!look.there).then(|| CreateFolder {
                nth,
                // Making it was tried: the question says why it failed from the start.
                error: look.error.map(|e| {
                    crate::i18n::fmt(
                        crate::i18n::t("The folder could not be created: {error}"),
                        &[("error", &e)],
                    )
                }),
                ..CreateFolder::new(folder.to_owned())
            })
        },
        CreateFolder::show,
    )
    .map(|(v, _)| v)
}

/// A missing download folder made at once, without the Create folder question, when it is MDM's
/// own: on Android, a folder in MDM's own `Download/MisterDownloadManager` (its category folders,
/// made the first time one is used). Any other (a path typed in the desktop's layout on a tablet,
/// a picked folder gone since) is asked about. None: not tried; Some(Err): tried, and why it
/// failed (the question shows it).
fn made_without_asking(folder: &Path) -> Option<Result<(), String>> {
    if !mdm_own_folder(folder) {
        return None;
    }
    Some(match std::fs::create_dir_all(folder) {
        Ok(()) => {
            tracing::info!("made the download folder {}", folder.display());
            Ok(())
        }
        Err(e) => {
            tracing::warn!("the download folder {} not made: {e}", folder.display());
            Err(e.to_string())
        }
    })
}

/// The desktop's: every missing folder is asked about.
fn mdm_own_folder(_: &Path) -> bool {
    false
}

// ---- the phone's own questions (agent B) ---------------------------------------------------------
//
// Each window above, on a phone: a bottom sheet of phonekit's parts (its lines wrapped, never
// cut; its answers as rows or full-width buttons a finger hits), the same answer handed back.
// Back, a tap above it or dragging it down is the window's Cancel / No / Close.

impl ConfirmDelete {}

impl ExistingFiles {}

impl CreateFolder {}

#[cfg(test)]
mod tests {
    use super::*;

    /// #1964: certificate detail lines sanitize bidi override characters, C0/C1 controls,
    /// and cap long fields before showing them in the Security Alert dialog.
    #[test]
    fn cert_detail_lines_sanitizes_bidi_and_caps_long_values() {
        let mut ca_params = rcgen::CertificateParams::new(Vec::new()).unwrap();
        ca_params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        ca_params
            .distinguished_name
            .push(rcgen::DnType::CommonName, "Evil\u{202A}CA\0");
        let ca_key = rcgen::KeyPair::generate().unwrap();
        let issuer = rcgen::Issuer::new(ca_params, &ca_key);

        let long_san = format!("{}.example.com", "a".repeat(120));
        let mut leaf_params = rcgen::CertificateParams::new(vec![long_san.clone()]).unwrap();
        leaf_params
            .distinguished_name
            .push(rcgen::DnType::CommonName, "bad\u{202E}domain.com");
        leaf_params.not_before = rcgen::date_time_ymd(2025, 1, 1);
        leaf_params.not_after = rcgen::date_time_ymd(2026, 1, 1);
        let leaf_key = rcgen::KeyPair::generate().unwrap();
        let leaf = leaf_params.signed_by(&leaf_key, &issuer).unwrap();

        let details = mdm_engine::tls::inspect_cert(leaf.der().as_ref());
        let info = mdm_engine::CertInfo {
            host: "bad.example.com".into(),
            port: 443,
            sha256: "00".repeat(32),
            problem: mdm_engine::CertProblem::WrongName,
            expired_since: None,
            self_signed: details.self_signed,
            issuer: details.issuer,
            subject_cn: details.subject_cn,
            san: details.san,
            not_before: details.not_before,
            not_after: details.not_after,
        };

        let lines = cert_detail_lines(&info);
        // Issuer: "EvilCA" without bidi chars or NULs, wrapped in ltr
        assert!(lines.iter().any(|(l, c)| l.contains("EvilCA")
            && !l.contains('\u{202A}')
            && !l.contains('\0')
            && *c == winui::TEXT()));
        // CN: "baddomain.com" without \u{202E}, highlighted red for WrongName
        assert!(lines.iter().any(|(l, c)| l.contains("baddomain.com")
            && !l.contains('\u{202E}')
            && *c == winui::ERROR()));
        // SAN: capped at 100 characters with ellipsis, highlighted red for WrongName
        assert!(
            lines
                .iter()
                .any(|(l, c)| l.contains('…') && !l.contains(&long_san) && *c == winui::ERROR())
        );
        // Validity: present with normal text color
        assert!(
            lines
                .iter()
                .any(|(l, c)| l.contains("2025-01-01 – 2026-01-01") && *c == winui::TEXT())
        );

        // Also test Untrusted problem highlights Issuer
        let mut untrusted_info = info.clone();
        untrusted_info.problem = mdm_engine::CertProblem::Untrusted;
        let untrusted_lines = cert_detail_lines(&untrusted_info);
        assert!(
            untrusted_lines
                .iter()
                .any(|(l, c)| l.contains("EvilCA") && *c == winui::ERROR())
        );

        // Also test Expired problem highlights Validity
        let mut expired_info = info;
        expired_info.problem = mdm_engine::CertProblem::Expired;
        let expired_lines = cert_detail_lines(&expired_info);
        assert!(
            expired_lines
                .iter()
                .any(|(l, c)| l.contains("Validity:") && *c == winui::ERROR())
        );
    }

    /// #1741: the first Download File Info is the window it always was; the others are
    /// numbered (their ids and titles, which Windows finds them by), each a cascade step
    /// further, and a closed one's number goes to the next.
    #[test]
    fn several_windows_of_a_kind_are_numbered() {
        assert_eq!(Nth::FIRST.id("duplicate"), "duplicate");
        assert_eq!(Nth(3).id("duplicate"), "duplicate-3");
        // (Not a literal in the call: the catalog's extractor would take it for a text.)
        let title = ["Du", "plicate"].concat();
        assert_eq!(Nth::FIRST.title(&title), "Duplicate");
        assert_eq!(Nth(2).title(&title), "Duplicate (2)");
        let ctx = egui::Context::default();
        let key = egui::Id::unique("cascade-test");
        assert_eq!(cascade_offset(&ctx, key), egui::Vec2::ZERO, "the first");
        ctx.data_mut(|d| d.insert_temp(key.with("cascade"), Nth(3).cascade()));
        let step = cascade_offset(&ctx, key);
        assert_eq!(step.y, 2.0 * CASCADE_STEP);
        assert_eq!(step.x.abs(), 2.0 * CASCADE_STEP);
    }

    /// Every window comes to the front through `focus` (#1645): egui's `Focus` command, which
    /// winit carries out on Windows with a made-up Alt key press heard by the whole system, is
    /// sent from nowhere else in the app's sources.
    #[test]
    fn windows_come_forward_only_through_focus() {
        // Split, so this test's own line isn't one.
        let command = ["ViewportCommand", "::Focus"].concat();
        let mut found = Vec::new();
        let mut dirs = vec![std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src")];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    dirs.push(path);
                    continue;
                }
                let Ok(src) = std::fs::read_to_string(&path) else {
                    continue;
                };
                for (n, line) in src.lines().enumerate() {
                    let code = line.split("//").next().unwrap_or_default();
                    if code.contains(&command) {
                        found.push(format!("{}:{}", path.display(), n + 1));
                    }
                }
            }
        }
        assert!(
            found.is_empty(),
            "Focus sent outside dialogs::focus: {found:?}"
        );
    }

    /// Asked to bring a window forward (Windows), `focus` keeps it once, however often it is
    /// asked before the window shows, and lets it go once its time is up.
    #[test]
    fn focus_keeps_each_window_once_until_its_time_is_up() {
        let ctx = egui::Context::default();
        let vid = ViewportId::from_hash_of("focus-test");
        let asked = |ctx: &egui::Context| {
            ctx.data(|d| {
                d.get_temp::<Vec<(ViewportId, std::time::Instant)>>(egui::Id::unique(FOCUS_ASKED))
            })
            .unwrap_or_default()
        };
        focus(&ctx, vid);
        focus(&ctx, vid);
        assert_eq!(asked(&ctx).len(), 1);
        // No such window: still asked while there is time.
        focus_pending(&ctx);
        assert_eq!(asked(&ctx).len(), 1);
        ctx.data_mut(|d| {
            d.insert_temp(
                egui::Id::unique(FOCUS_ASKED),
                vec![(vid, std::time::Instant::now())],
            )
        });
        focus_pending(&ctx);
        assert!(asked(&ctx).is_empty());
    }

    /// A dialog that opened over the browser stays on its own for as long as it is open, even
    /// once it is the window in front (its frame applied again at a new size); the next opening
    /// asks again.
    #[test]
    fn a_dialog_is_owned_or_not_once_per_opening() {
        let ctx = egui::Context::default();
        let key = egui::Id::unique("owned-test");
        assert!(
            !owned_by_main(&ctx, key, || false),
            "over the browser: on its own"
        );
        assert!(
            !owned_by_main(&ctx, key, || true),
            "in front now, still on its own"
        );
        forget_window(&ctx, ViewportId::from_hash_of("owned-test"), key);
        assert!(owned_by_main(&ctx, key, || true), "opened from MDM: owned");
        assert!(owned_by_main(&ctx, key, || panic!("asked again")));
    }

    /// #440: Download File Info behind the Create folder question ended without a closing pass,
    /// and the next one opened as a new, hidden window that was never told to show: later
    /// downloads waited behind it for good.
    #[test]
    fn a_dialog_gone_without_a_closing_pass_shows_when_it_opens_again() {
        egui::Context::set_immediate_viewport_renderer(move |ctx, viewport| {
            let input = egui::RawInput {
                viewport_id: viewport.ids.this,
                viewports: std::iter::once((viewport.ids.this, egui::ViewportInfo::default()))
                    .collect(),
                screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, vec2(300.0, 200.0))),
                ..Default::default()
            };
            let mut ui_cb = viewport.viewport_ui_cb;
            let mut out = ctx.run_ui(input, |ui| ui_cb(ui));
            out.textures_delta.clear();
        });
        // A test-only title, kept out of the catalog (extract.py reads literal titles).
        let title = String::from("test window 440");
        let title = title.as_str();
        let id = "test-440";
        let ctx = egui::Context::default();
        ctx.set_embed_viewports(false);
        // A pass of the main window with the dialog (or not); whether it was told to show.
        let pass = |open: bool| {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                if open {
                    let _ = window(
                        ui.ctx(),
                        id,
                        title,
                        [300.0, 200.0],
                        false,
                        egui::Color32::LIGHT_GRAY,
                        |_, _| Outcome::<()>::Open,
                    );
                }
            });
            out.textures_delta.clear();
            out.viewport_output
                .get(&ViewportId::from_hash_of(id))
                .is_some_and(|o| {
                    o.commands
                        .iter()
                        .any(|c| matches!(c, egui::ViewportCommand::Visible(true)))
                })
        };
        assert!(
            !pass(true),
            "the first frame only gives the window its theme"
        );
        assert!(pass(true), "the second frame shows it");
        assert!(!pass(true));
        // The dialog ended while its window was open (no pass with the Outcome that closes it),
        // and a pass without it: egui destroys that window.
        assert!(!pass(false));
        // Opened again: a new window.
        assert!(!pass(true), "again, first its theme");
        assert!(pass(true), "and then it is shown");
        assert!(!pass(true));
    }

    /// #207: a dialog closed by the window manager (its title bar's ×) is painted in the pass
    /// that closes it. The dialog's window is rendered as eframe renders it: its own pass, after
    /// the window was cleared to transparent black. A pass that painted nothing left the window
    /// black on screen until it was destroyed (seconds, on Linux).
    #[test]
    fn a_dialog_closed_by_the_window_manager_is_painted_in_its_last_pass() {
        use std::cell::{Cell, RefCell};
        use std::rc::Rc;

        let close = Rc::new(Cell::new(false));
        // How many shapes each pass of the dialog's window painted.
        let painted = Rc::new(RefCell::new(Vec::new()));
        {
            let (close, painted) = (close.clone(), painted.clone());
            egui::Context::set_immediate_viewport_renderer(move |ctx, viewport| {
                let mut info = egui::ViewportInfo::default();
                if close.get() {
                    info.events.push(egui::ViewportEvent::Close);
                }
                let input = egui::RawInput {
                    viewport_id: viewport.ids.this,
                    viewports: std::iter::once((viewport.ids.this, info)).collect(),
                    screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, vec2(300.0, 200.0))),
                    ..Default::default()
                };
                let mut ui_cb = viewport.viewport_ui_cb;
                let mut out = ctx.run_ui(input, |ui| ui_cb(ui));
                out.textures_delta.clear();
                painted.borrow_mut().push(out.shapes.len());
            });
        }
        // A test-only title, kept out of the catalog (extract.py reads literal titles).
        let title = String::from("test window");
        let title = title.as_str();
        let ctx = egui::Context::default();
        ctx.set_embed_viewports(false);
        let pass = |closing: bool| {
            close.set(closing);
            let mut outcome = None;
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                outcome = Some(window(
                    ui.ctx(),
                    "test-207",
                    title,
                    [300.0, 200.0],
                    false,
                    egui::Color32::LIGHT_GRAY,
                    |ui, origin| {
                        ui.painter().text(
                            origin + vec2(10.0, 10.0),
                            egui::Align2::LEFT_TOP,
                            "Custom Download Manager",
                            egui::FontId::proportional(12.0),
                            egui::Color32::BLACK,
                        );
                        Outcome::<()>::Open
                    },
                ));
            });
            out.textures_delta.clear();
            outcome.unwrap()
        };
        assert!(matches!(pass(false), Outcome::Open));
        assert!(matches!(pass(true), Outcome::Closed));
        let painted = painted.borrow();
        assert_eq!(
            painted.len(),
            2,
            "the dialog's window rendered once per pass"
        );
        assert!(painted[0] > 0, "the open dialog painted nothing");
        assert_eq!(
            painted[1], painted[0],
            "the pass that closes the dialog paints it as the one before"
        );
    }

    /// #743: Start in a dialog whose folder is on a disk slow to answer holds up no frame: the
    /// dialog stays as it is until the answer comes, then goes on with what Start said.
    #[test]
    fn start_waits_for_the_folder_without_holding_up_a_frame() {
        let ctx = egui::Context::default();
        let (release, stuck) = std::sync::mpsc::channel::<()>();
        let mut gate = FolderGate::<u32>::default();
        let folder = std::env::temp_dir().join("mdm-743-gate");
        let started = std::time::Instant::now();
        let is_dir = move |_: &Path| {
            let _ = stuck.recv();
            true
        };
        let first = ensure_folder_with(
            &ctx,
            &mut gate,
            Outcome::Done(7),
            &folder,
            Nth::FIRST,
            is_dir,
        );
        assert!(matches!(first, Outcome::Open));
        for _ in 0..1000 {
            // A second Start meanwhile changes nothing; nor does a frame without one.
            let again = ensure_folder_with(
                &ctx,
                &mut gate,
                Outcome::Done(8),
                &folder,
                Nth::FIRST,
                |_| unreachable!("looked at once"),
            );
            assert!(matches!(again, Outcome::Open));
        }
        assert!(
            started.elapsed() < std::time::Duration::from_millis(500),
            "{:?}",
            started.elapsed()
        );
        drop(release);
        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let done = loop {
            match ensure_folder_with(&ctx, &mut gate, Outcome::Open, &folder, Nth::FIRST, |_| {
                unreachable!("looked at once")
            }) {
                Outcome::Done(v) => break Some(v),
                _ if std::time::Instant::now() > until => break None,
                _ => std::thread::sleep(std::time::Duration::from_millis(2)),
            }
        };
        assert_eq!(done, Some(7), "the first Start's");
        // Let go: the next Start is looked at afresh.
        let next = ensure_folder_with(
            &ctx,
            &mut gate,
            Outcome::Done(9),
            &folder,
            Nth::FIRST,
            |_| true,
        );
        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let mut next = next;
        while !matches!(next, Outcome::Done(_)) && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(2));
            next = ensure_folder_with(&ctx, &mut gate, Outcome::Open, &folder, Nth::FIRST, |_| {
                true
            });
        }
        assert!(matches!(next, Outcome::Done(9)));
    }
}

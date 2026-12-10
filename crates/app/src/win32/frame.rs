//! Window frames: the dialog frame, the caption-less frame CDM draws itself, its hit tests and animations.

#[allow(unused_imports)]
use super::*;

/// Give our window titled `title` IDM's modal-dialog frame (WS_EX_DLGMODALFRAME, no sizing
/// frame: 3 px borders, 26 px caption) and resize it so the client stays `client` points, at
/// `scale` pixels per point (the display's scaling times any zoom), with the frame measured for
/// the window's own DPI. `light` dialogs get a light caption. `owned`: the main window owns it
/// (see there). `sizable`: a dialog the user resizes (Link grabber, #714) keeps the system's
/// sizing frame instead of IDM's fixed one.
/// Returns true once applied (call again each frame until it is).
pub fn dialog_frame(
    title: &str,
    client: [f32; 2],
    light: bool,
    scale: f32,
    owned: bool,
    sizable: bool,
) -> bool {
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
    let Some(hwnd) = find_own_window(title) else {
        return false;
    };
    unsafe {
        // IDM's light dialogs keep a light caption even in dark mode.
        let dark: i32 = (!light).into();
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            &dark as *const i32 as *const c_void,
            size_of::<i32>() as u32,
        );
        // Owned by the main window, as IDM's dialogs are: no taskbar button, kept above it. Only
        // when asked for (`owned`): Windows brings an owned window's owner forward with it each
        // time it is activated (by CDM, or by a click on it), so a dialog over another program
        // (the browser's duplicate question) brought the main window up from behind it. One on
        // its own has its own taskbar button.
        if owned && let Some(main) = find_own_window(crate::MAIN_TITLE) {
            use windows_sys::Win32::UI::WindowsAndMessaging::{GWLP_HWNDPARENT, WS_EX_APPWINDOW};
            SetWindowLongPtrW(hwnd, GWLP_HWNDPARENT, main as isize);
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & !WS_EX_APPWINDOW;
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex as isize);
        }
        let (style, ex) = (
            GetWindowLongPtrW(hwnd, GWL_STYLE) as u32,
            GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32,
        );
        let (style, ex) = if sizable {
            (style | WS_THICKFRAME, ex & !WS_EX_DLGMODALFRAME)
        } else {
            (style & !WS_THICKFRAME, ex | WS_EX_DLGMODALFRAME)
        };
        SetWindowLongPtrW(hwnd, GWL_STYLE, style as isize);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex as isize);
        size_to_client(hwnd, style, ex, client_px(client, scale));
    }
    true
}

/// A client of `client` points at `scale` pixels per point, in whole device pixels.
pub(super) fn client_px(client: [f32; 2], scale: f32) -> [i32; 2] {
    [
        (client[0] * scale).round() as i32,
        (client[1] * scale).round() as i32,
    ]
}

/// Size our window `hwnd` so its client is `client` device pixels: the window its styles
/// (`style`, `ex`) put round that client at the window's own DPI, then its client measured and
/// the window made larger or smaller by what it came back short or over (#1495). A dialog is as
/// large as its fixed layout: a client a few pixels short of it showed both scroll bars over a
/// window whose content was all there, its buttons cut at the bottom. The frame of a window
/// whose title bar is ours was reckoned, not measured, on Windows 10 in 0.5.2: 2 px a side
/// counted, the system's sizing frame less 6 px drawn, which is 3 px at 125 %, 5 at 150 %.
/// Measured, the client is what was asked for, whatever puts the frame round it (a version of
/// Windows, a scale, a tool that changes the window borders). Not while minimized or maximized,
/// whose client isn't the window's own size.
///
/// # Safety
/// `hwnd` is a window of this thread.
pub(super) unsafe fn size_to_client(hwnd: HWND, style: u32, ex: u32, client: [i32; 2]) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetClientRect, GetWindowRect, IsIconic, IsZoomed,
    };
    // SAFETY: (the caller's) our own window, on its thread; the rectangles are locals written
    // during the calls.
    unsafe {
        let mut rc = RECT {
            left: 0,
            top: 0,
            right: client[0],
            bottom: client[1],
        };
        adjust_window_rect_for_window(hwnd, &mut rc, style, ex);
        SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            0,
            0,
            rc.right - rc.left,
            rc.bottom - rc.top,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
        if IsIconic(hwnd) != 0 || IsZoomed(hwnd) != 0 {
            return;
        }
        let (mut w, mut c): (RECT, RECT) = (zeroed(), zeroed());
        if GetWindowRect(hwnd, &mut w) == 0 || GetClientRect(hwnd, &mut c) == 0 {
            return;
        }
        let got = [c.right - c.left, c.bottom - c.top];
        let Some(outer) = outer_for_client([w.right - w.left, w.bottom - w.top], got, client)
        else {
            return;
        };
        tracing::info!(
            "window client {got:?} where {client:?} was asked for: the window made {outer:?}"
        );
        SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            0,
            0,
            outer[0],
            outer[1],
            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

/// The size for a window of `outer` pixels whose client came back `got` to have the client
/// `want`: its frame kept, whatever it measures. None when the client is right already.
pub(super) fn outer_for_client(outer: [i32; 2], got: [i32; 2], want: [i32; 2]) -> Option<[i32; 2]> {
    (got != want).then(|| [outer[0] + want[0] - got[0], outer[1] + want[1] - got[1]])
}

/// Hit-test results (winuser.h).
pub(super) const HTCLIENT: LRESULT = 1;
pub(super) const HTCAPTION: LRESULT = 2;
pub(super) const HTSYSMENU: LRESULT = 3;
/// The sizing frame's top edge.
pub(super) const HTTOP: LRESULT = 12;

/// Where a drawn title bar's parts are, in client pixels (egui publishes them each frame,
/// `set_caption_hits`): the caption strip's height, the icon (the system menu's place) and the
/// caption buttons, each [left, top, right, bottom].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CaptionHits {
    pub strip_h: i32,
    pub icon: [i32; 4],
    pub buttons: Vec<[i32; 4]>,
    /// Which of `buttons` is Maximize, answered as the system's (a resizable window, #45).
    pub max_button: Option<usize>,
}

thread_local! {
    /// Each framed window's caption parts, by HWND. Read in its subclass proc with try_borrow:
    /// WM_NCHITTEST can arrive while egui's frame holds the map (re-entered messages).
    pub(super) static CAPTION_HITS: std::cell::RefCell<std::collections::HashMap<isize, CaptionHits>> =
        Default::default();
}

/// Publish where window `hwnd`'s drawn title bar's parts are (client pixels), for its hit test.
pub fn set_caption_hits(hwnd: isize, hits: CaptionHits) {
    CAPTION_HITS.with(|m| {
        if let Ok(mut m) = m.try_borrow_mut() {
            m.insert(hwnd, hits);
        }
    });
}

/// The window is gone: forget its caption parts.
pub fn forget_caption(hwnd: isize) {
    CAPTION_HITS.with(|m| {
        if let Ok(mut m) = m.try_borrow_mut() {
            m.remove(&hwnd);
        }
    });
    for set in [&ANIMATING, &FADING] {
        set.with(|s| {
            if let Ok(mut s) = s.try_borrow_mut() {
                s.remove(&hwnd);
            }
        });
    }
}

pub(super) fn inside(r: &[i32; 4], x: i32, y: i32) -> bool {
    x >= r[0] && x < r[2] && y >= r[1] && y < r[3]
}

/// What client point `(x, y)` is: our caption buttons are the client's (egui hovers and clicks
/// them), the icon is the system menu, the rest of the caption strip is the caption (the system
/// moves, snaps and shakes the window from it, double-clicks and right-clicks it), below it the
/// client's.
pub(super) fn frame_hit(x: i32, y: i32, hits: &CaptionHits) -> LRESULT {
    if hits.buttons.iter().any(|b| inside(b, x, y)) {
        HTCLIENT
    } else if inside(&hits.icon, x, y) {
        HTSYSMENU
    } else if y >= 0 && y < hits.strip_h {
        HTCAPTION
    } else {
        HTCLIENT
    }
}

/// The Maximize button of a resizable window whose title bar is ours: under the pointer, or
/// pressed. Windows hit-tests it as the system's (HTMAXBUTTON), so Windows 11 shows its Snap
/// Layouts over it; the clicks are then the frame's, and so is its hover, which egui can't see:
/// the title bar reads it from here ([`max_button_state`]).
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct MaxButton {
    pub hot: bool,
    pub pressed: bool,
}

thread_local! {
    pub(super) static MAX_BUTTON: std::cell::RefCell<std::collections::HashMap<isize, MaxButton>> =
        Default::default();
}

/// Window `hwnd`'s Maximize button's state (see [`MaxButton`]).
pub fn max_button_state(hwnd: isize) -> MaxButton {
    MAX_BUTTON.with(|m| {
        m.try_borrow()
            .ok()
            .and_then(|m| m.get(&hwnd).copied())
            .unwrap_or_default()
    })
}

pub(super) fn set_max_button(hwnd: HWND, state: MaxButton) {
    use windows_sys::Win32::Graphics::Gdi::InvalidateRect;
    let changed = MAX_BUTTON.with(|m| {
        m.try_borrow_mut()
            .is_ok_and(|mut m| m.insert(hwnd as isize, state) != Some(state))
    });
    if changed {
        // SAFETY: our own window; a repaint is asked for (winit draws a frame).
        unsafe { InvalidateRect(hwnd, std::ptr::null(), 0) };
    }
}

/// Give our window titled `title`, whose title bar is drawn by us (winui::caption, #63), its fixed
/// frame without a caption style ([`caption_less`], #208, #620), the client staying `client`
/// points (the drawn title bar included) at `scale` pixels per point. Call while the window is
/// still hidden, and again when the size or the scale changes. Returns the window, once applied.
pub fn thin_frame(title: &str, client: [f32; 2], scale: f32) -> Option<isize> {
    thin_frame_on(find_own_window(title)? as isize, client, scale)
}

/// [`thin_frame`] on window `window`, when it is one of this process.
pub(super) fn thin_frame_on(window: isize, client: [f32; 2], scale: f32) -> Option<isize> {
    use windows_sys::Win32::UI::WindowsAndMessaging::IsWindow;
    let hwnd = window as HWND;
    let mut pid = 0;
    // SAFETY: queries accepting any handle; pid is a writable local.
    if unsafe { IsWindow(hwnd) } == 0
        || unsafe { GetWindowThreadProcessId(hwnd, &mut pid) } == 0
        || pid != unsafe { GetCurrentProcessId() }
    {
        return None;
    }
    // Windows 11 draws its 1 px border round a window without a caption style; Windows 10 draws
    // none, so there it has the system's own (WS_BORDER).
    let kind = if windows_11() {
        Drawn::Fixed
    } else {
        Drawn::Edged
    };
    // SAFETY: our own window, on its thread.
    unsafe {
        caption_less(hwnd, kind);
        // The window is the client and the frame its styles describe round it, for its own DPI:
        // none on Windows 11, the 1 px border on Windows 10 (without the caption style a
        // minimized window has for its animation, [`animation_caption`]).
        let style = drawn_style(GetWindowLongPtrW(hwnd, GWL_STYLE) as u32, kind);
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        size_to_client(hwnd, style, ex, client_px(client, scale));
    }
    Some(hwnd as isize)
}

/// Frame our window titled `title`, whose title bar is drawn by us, without a caption style
/// ([`caption_less`]), still resizable. The strip of its sizing frame above that bar takes
/// `colour` (Windows 11; Windows 10 keeps the system's). Returns the window, once applied.
pub fn resizable_frame(title: &str, colour: [u8; 3]) -> Option<isize> {
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_CAPTION_COLOR, DwmSetWindowAttribute};
    let hwnd = find_own_window(title)?;
    let colour = u32::from_le_bytes([colour[0], colour[1], colour[2], 0]);
    // SAFETY: our own window, on its thread; the attribute is read from a local during the call.
    unsafe {
        caption_less(hwnd, Drawn::Sizable);
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_CAPTION_COLOR as u32,
            &colour as *const u32 as *const c_void,
            size_of::<u32>() as u32,
        );
    }
    Some(hwnd as isize)
}

/// Windows 11 (build 22000 on). Every window whose title bar is ours and that keeps its size
/// (the progress window, a style theme's dialogs) is framed without a caption style on every
/// version ([`thin_frame`]): with the caption style hidden by our WM_NCCALCSIZE, a Windows 11
/// Insider build (#208) and Windows 10 22H2 (#620) showed the window's picture where the style's
/// client would have been, a black band a title bar tall above it, every click landing above what
/// it showed. The resizable main window with a style theme is framed so too ([`drawn_frame`],
/// #802). Windows 11 colours the sizing frame's strip above its title bar ([`caption_colour`]);
/// Windows 10 can't (DWMWA_CAPTION_COLOR is Windows 11's), so there the strip, 7 px at 100 %, keeps
/// the system's title bar colour (white, the accent colour, or black in dark mode).
pub(crate) fn windows_11() -> bool {
    windows_build().is_some_and(|build| build >= 22000)
}

pub(super) fn windows_build() -> Option<u32> {
    use windows_sys::Win32::System::Registry::HKEY_LOCAL_MACHINE;
    static BUILD: std::sync::OnceLock<Option<u32>> = std::sync::OnceLock::new();
    *BUILD.get_or_init(|| {
        reg_string_in(
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
            "CurrentBuild",
        )
        .and_then(|build| build.parse().ok())
    })
}

/// How a window whose title bar is ours is framed without a caption style ([`caption_less`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Drawn {
    /// A fixed size (the progress window, a dialog with a style theme's title bar): a plain
    /// popup, all client, as the drop target and the menus are (#210, #231). Windows 11 draws
    /// its border, over the client's edge.
    Fixed,
    /// The same with the system's 1 px border round the client (WS_BORDER): Windows 10, which
    /// draws no border round a window without a caption style (#620).
    Edged,
    /// Resizable (the main window with a style theme): a popup with the system's sizing frame,
    /// for resizing on every edge, Aero Snap and Snap Layouts, the shadow, and maximizing.
    Sizable,
}

/// The subclass of a window framed by [`caption_less`]: its id, and its data for each kind.
pub(super) const DRAWN_SUBCLASS: usize = 0x1d8;

impl Drawn {
    fn data(self) -> usize {
        match self {
            Drawn::Fixed => 0,
            Drawn::Sizable => 1,
            Drawn::Edged => 2,
        }
    }

    fn of(data: usize) -> Drawn {
        match data {
            1 => Drawn::Sizable,
            2 => Drawn::Edged,
            _ => Drawn::Fixed,
        }
    }
}

/// The style of a window whose title bar is ours, framed without a caption style (#208): a
/// popup with no caption, border or dialog frame, with the system's sizing frame when it is
/// resizable; its system menu and its Minimize and Maximize kept (the taskbar's and Alt+Space's
/// commands). With a caption style hidden by our WM_NCCALCSIZE, a Windows 11 Insider build
/// (22635) placed the window's picture where the style's client would have been: a black band a
/// title bar tall across the top of the progress window, as it did with the menus (#210) and the
/// drop target (#231). Here what the styles describe is what the window is: the system's own
/// WM_NCCALCSIZE frames it, no other reading can differ.
pub(crate) fn drawn_style(style: u32, kind: Drawn) -> u32 {
    use windows_sys::Win32::UI::WindowsAndMessaging::{WS_BORDER, WS_CAPTION, WS_POPUP};
    // WS_CAPTION is WS_BORDER | WS_DLGFRAME: both go, and the border comes back where wanted.
    let plain = (style & !(WS_CAPTION | WS_THICKFRAME)) | WS_POPUP;
    match kind {
        Drawn::Fixed => plain,
        Drawn::Edged => plain | WS_BORDER,
        Drawn::Sizable => plain | WS_THICKFRAME,
    }
}

/// Its extended styles: without the edges that add to a frame (IDM's dialog frame among them).
/// The rest stays: a taskbar button where it had one, never-activate in an off-screen test copy.
pub(crate) fn drawn_ex_style(ex: u32) -> u32 {
    use windows_sys::Win32::UI::WindowsAndMessaging::{WS_EX_CLIENTEDGE, WS_EX_STATICEDGE};
    ex & !(WS_EX_DLGMODALFRAME | WS_EX_CLIENTEDGE | WS_EX_STATICEDGE)
}

/// Frame our window `hwnd`, whose title bar is ours, without a caption style ([`drawn_style`]).
/// Its subclass keeps the styles when winit sets its own again (on every change of its window
/// flags) and hit-tests the drawn title bar. Again on the same window: the styles applied again.
///
/// # Safety
/// `hwnd` is a window of this thread.
pub(super) unsafe fn caption_less(hwnd: HWND, kind: Drawn) {
    use windows_sys::Win32::Graphics::Dwm::{
        DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::SWP_NOSIZE;
    // Register before the subclass can receive the shell's first button notification.
    taskbar_button_created_message();
    // SAFETY: (the caller's) our own window; the proc lives as long as the program; the DWM
    // attribute is read from a local during the call.
    unsafe {
        // The subclass first: it keeps the styles below when winit sets its own again.
        SetWindowSubclass(hwnd, Some(caption_less_proc), DRAWN_SUBCLASS, kind.data());
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, drawn_ex_style(ex) as isize);
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        SetWindowLongPtrW(hwnd, GWL_STYLE, drawn_style(style, kind) as isize);
        // Windows 11 rounds a window with a caption style by itself, not a popup: asked for.
        let corner = DWMWCP_ROUND;
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            &corner as *const _ as *const c_void,
            size_of::<i32>() as u32,
        );
        // No line of the system's round the window: one ran across the top of the title bar.
        let none = 0xFFFF_FFFEu32; // DWMWA_COLOR_NONE
        DwmSetWindowAttribute(
            hwnd,
            windows_sys::Win32::Graphics::Dwm::DWMWA_BORDER_COLOR as u32,
            &none as *const u32 as *const c_void,
            size_of::<u32>() as u32,
        );
        // The frame measured again (WM_NCCALCSIZE), by the system.
        SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

thread_local! {
    /// The windows framed by [`caption_less`] that have the caption style for the length of a
    /// minimize, maximize or restore ([`animation_caption`]), by HWND.
    pub(super) static ANIMATING: std::cell::RefCell<std::collections::HashSet<isize>> = Default::default();
    /// Those of them that have it for the moment they are hidden ([`fade_caption`]).
    pub(super) static FADING: std::cell::RefCell<std::collections::HashSet<isize>> = Default::default();
}

pub(super) fn animating(hwnd: HWND) -> bool {
    ANIMATING.with(|s| s.try_borrow().is_ok_and(|s| s.contains(&(hwnd as isize))))
}

/// The message a window framed by [`caption_less`] posts itself when it changed size or place
/// with the caption style of its animation still on: it is taken off once the window is out of
/// the taskbar ([`animation_caption`]).
pub(super) fn settled_message() -> u32 {
    use windows_sys::Win32::UI::WindowsAndMessaging::RegisterWindowMessageW;
    static ID: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *ID.get_or_init(|| {
        let name: Vec<u16> = "CDM.caption-less.settled\0".encode_utf16().collect();
        // SAFETY: a NUL-terminated string read during the call.
        unsafe { RegisterWindowMessageW(name.as_ptr()) }
    })
}

/// The caption style on (`on`) or off a window framed by [`caption_less`], for the length of the
/// system's minimize, maximize or restore (#874). Windows plays those animations only for a
/// window with a caption style; one without just pops in and out. The style is given as the
/// system's command starts and taken back as soon as the window is in its new state (minimized:
/// once it is back), and WM_NCCALCSIZE keeps the frame of the window without it the whole time
/// (the client filling the window inside its frame), so its picture never moves: a caption style
/// hidden for good is what put the black band above the title bar on Windows 10 (#620, #802).
///
/// # Safety
/// `hwnd` is a window of this thread framed by [`caption_less`] as `kind`.
pub(super) unsafe fn animation_caption(hwnd: HWND, kind: Drawn, on: bool) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{IsZoomed, SWP_NOSIZE, WS_CAPTION};
    if animating(hwnd) == on {
        return;
    }
    // First: the subclass's WM_STYLECHANGING keeps the caption style only while it is listed.
    ANIMATING.with(|s| {
        if let Ok(mut s) = s.try_borrow_mut() {
            if on {
                s.insert(hwnd as isize);
            } else {
                s.remove(&(hwnd as isize));
            }
        }
    });
    // SAFETY: (the caller's) our own window, on its thread.
    unsafe {
        if on {
            dwm_frame_off(hwnd, true);
        }
        let style = drawn_style(GetWindowLongPtrW(hwnd, GWL_STYLE) as u32, kind);
        let style = if on { style | WS_CAPTION } else { style };
        SetWindowLongPtrW(hwnd, GWL_STYLE, style as isize);
        // The frame measured again: the same, by our WM_NCCALCSIZE with the caption style on, by
        // the system's without it. Maximized with the caption style, the window was placed by
        // the system for a caption's frame, a pixel wider than its own on every side: put back
        // where it is maximized without it, its client the work area.
        let maximized = (!on && kind == Drawn::Sizable && IsZoomed(hwnd) != 0)
            .then(|| maximized_to_work_area(hwnd))
            .flatten();
        let (r, place) = match maximized {
            Some((r, _)) => (r, 0),
            None => (zeroed(), SWP_NOMOVE | SWP_NOSIZE),
        };
        SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            SWP_FRAMECHANGED | SWP_NOZORDER | SWP_NOACTIVATE | place,
        );
        if !on {
            dwm_frame_off(hwnd, false);
        }
    }
}

/// A set of windows by HWND, kept by the window thread ([`ANIMATING`], [`FADING`]).
pub(super) type WindowSet =
    std::thread::LocalKey<std::cell::RefCell<std::collections::HashSet<isize>>>;

pub(super) fn fading(hwnd: HWND) -> bool {
    FADING.with(|s| s.try_borrow().is_ok_and(|s| s.contains(&(hwnd as isize))))
}

/// The caption style on (`on`) or off a window framed by [`caption_less`] for the moment it is
/// hidden (the main window or a progress window into the tray): Windows fades a window out only
/// when it has a caption style as it goes (#874). Unlike [`animation_caption`], the style alone
/// changes: nothing is measured again, so the window's frame and picture stay as they are. Not
/// while it has the caption of a minimize, nor taken off one minimized meanwhile (its restore
/// takes it off). (Shown again, a window appears at once, with Classic too: Windows fades in
/// none of CDM's windows.)
///
/// # Safety
/// `hwnd` is a window of this thread framed by [`caption_less`] as `kind`.
pub(super) unsafe fn fade_caption(hwnd: HWND, kind: Drawn, on: bool) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{IsIconic, WS_CAPTION};
    if on == fading(hwnd) || (on && animating(hwnd)) {
        return;
    }
    // First: the subclass's WM_STYLECHANGING keeps the caption style only while it is listed.
    let list = |set: &'static WindowSet| {
        set.with(|s| {
            if let Ok(mut s) = s.try_borrow_mut() {
                if on {
                    s.insert(hwnd as isize);
                } else {
                    s.remove(&(hwnd as isize));
                }
            }
        })
    };
    list(&FADING);
    // SAFETY: (the caller's) our own window, on its thread.
    unsafe {
        if !on && IsIconic(hwnd) != 0 {
            return;
        }
        list(&ANIMATING);
        if on {
            dwm_frame_off(hwnd, true);
        }
        let style = drawn_style(GetWindowLongPtrW(hwnd, GWL_STYLE) as u32, kind);
        let style = if on { style | WS_CAPTION } else { style };
        SetWindowLongPtrW(hwnd, GWL_STYLE, style as isize);
        if !on {
            dwm_frame_off(hwnd, false);
        }
    }
}

/// DWM's own frame off (`caption`) or back on a window framed by [`caption_less`] for as long as it
/// has the caption style of an animation or a fade, on Windows 10: there DWM draws the caption
/// style's title bar over the window's for those frames, a white (or accent-coloured) band above
/// CDM's own title bar (#874). With DWM's frame off, a thin edge shows instead; the window is the
/// same before and after. Windows 11 draws no such band.
///
/// # Safety
/// `hwnd` is a window of this thread.
pub(super) unsafe fn dwm_frame_off(hwnd: HWND, caption: bool) {
    use windows_sys::Win32::Graphics::Dwm::{
        DWMNCRP_DISABLED, DWMNCRP_USEWINDOWSTYLE, DWMWA_NCRENDERING_POLICY, DwmSetWindowAttribute,
    };
    if windows_11() {
        return;
    }
    let policy = if caption {
        DWMNCRP_DISABLED
    } else {
        DWMNCRP_USEWINDOWSTYLE
    };
    // SAFETY: (the caller's) our own window; the policy is read from a local during the call.
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_NCRENDERING_POLICY as u32,
            &policy as *const _ as *const c_void,
            size_of::<i32>() as u32,
        );
    }
}

/// The frame (left, top, right, bottom) of a window framed by [`caption_less`] as `kind`, in its
/// own DPI's pixels, without the caption style of its animation ([`animation_caption`]).
///
/// # Safety
/// `hwnd` is a window of this thread.
pub(super) unsafe fn drawn_frame_edges(hwnd: HWND, kind: Drawn) -> [i32; 4] {
    // SAFETY: (the caller's) our own window; the rectangle is a local.
    unsafe {
        let style = drawn_style(GetWindowLongPtrW(hwnd, GWL_STYLE) as u32, kind);
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let mut f: RECT = zeroed();
        adjust_window_rect_for_window(hwnd, &mut f, style, ex);
        [-f.left, -f.top, f.right, f.bottom]
    }
}

/// Minimize our window `hwnd` as its title bar's own Minimize does: by the system's command
/// (WM_SYSCOMMAND), which a window framed by [`caption_less`] animates (#874), where winit
/// minimizes it at once.
pub fn minimize(hwnd: isize) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, SC_MINIMIZE, WM_SYSCOMMAND};
    // SAFETY: a message posted to our own window, a system command it handles.
    unsafe { PostMessageW(hwnd as HWND, WM_SYSCOMMAND, SC_MINIMIZE as WPARAM, 0) };
}

/// The window menu (the system menu) of a window framed by [`caption_less`], opened at screen
/// point `(x, y)` as the system opens it from a caption: right-click on the title bar, a click on
/// its icon. Its items are enabled as the window's state allows; the command chosen is carried
/// out as the system's (WM_SYSCOMMAND). Alt+Space opens it through the system already.
pub(super) fn window_menu(hwnd: HWND, x: i32, y: i32, sizable: bool) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnableMenuItem, GetSystemMenu, IsIconic, IsZoomed, MF_BYCOMMAND, MF_ENABLED, MF_GRAYED,
        PostMessageW, SC_CLOSE, SC_MAXIMIZE, SC_MINIMIZE, SC_MOVE, SC_RESTORE, SC_SIZE,
        SetMenuDefaultItem, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, WM_SYSCOMMAND,
        WS_MAXIMIZEBOX, WS_MINIMIZEBOX,
    };
    // SAFETY: our own window and its system menu, on its thread.
    unsafe {
        let menu = GetSystemMenu(hwnd, 0);
        if menu.is_null() {
            return;
        }
        let (zoomed, iconic) = (IsZoomed(hwnd) != 0, IsIconic(hwnd) != 0);
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        for (cmd, on) in [
            (SC_RESTORE, zoomed || iconic),
            (SC_MOVE, !zoomed),
            (SC_SIZE, sizable && !zoomed && !iconic),
            (SC_MINIMIZE, style & WS_MINIMIZEBOX != 0 && !iconic),
            (
                SC_MAXIMIZE,
                sizable && style & WS_MAXIMIZEBOX != 0 && !zoomed,
            ),
            (SC_CLOSE, true),
        ] {
            let flag = if on { MF_ENABLED } else { MF_GRAYED };
            EnableMenuItem(menu, cmd, MF_BYCOMMAND | flag);
        }
        SetMenuDefaultItem(menu, SC_CLOSE, 0);
        let cmd = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            x,
            y,
            0,
            hwnd,
            std::ptr::null(),
        );
        if cmd != 0 {
            PostMessageW(hwnd, WM_SYSCOMMAND, cmd as WPARAM, 0);
        }
    }
}

/// The system's frame (WM_NCCALCSIZE) of a window framed by [`caption_less`], but a resizable
/// one that is not maximized has none: its client is the whole window. The sizing frame, painted
/// by the system in a colour of its own, showed as a band across the top above the drawn title
/// bar's buttons and as strips down its sides. Sizing is the client's own edge rows instead
/// ([`edge_hit`], from WM_NCHITTEST in [`caption_less_proc`]); the shadow, Aero Snap and the
/// system menu stay with the style. Maximized, the system's frame is what puts the client on the
/// work area.
///
/// # Safety
/// `lparam` is the message's: with `wparam` TRUE the window's NCCALCSIZE_PARAMS, else its RECT.
unsafe fn no_frame(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM, sizable: bool) -> LRESULT {
    use windows_sys::Win32::UI::WindowsAndMessaging::{DefWindowProcW, IsZoomed};
    // SAFETY: the window is ours.
    if sizable && lparam != 0 && unsafe { IsZoomed(hwnd) } == 0 {
        // The proposed window rectangle stays as the client's.
        return 0;
    }
    // SAFETY: (the caller's) the message's own parameters.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// What the client point `(x, y)` is on a resizable window's edge, `edge` pixels thick (the
/// corners are twice that): the sizing hit the system's frame gave before the client was all of
/// the window.
fn edge_hit(x: i32, y: i32, w: i32, h: i32, edge: i32) -> Option<LRESULT> {
    const HTLEFT: LRESULT = 10;
    const HTRIGHT: LRESULT = 11;
    const HTTOPLEFT: LRESULT = 13;
    const HTTOPRIGHT: LRESULT = 14;
    const HTBOTTOM: LRESULT = 15;
    const HTBOTTOMLEFT: LRESULT = 16;
    const HTBOTTOMRIGHT: LRESULT = 17;
    let (l, r) = (x < edge, x >= w - edge);
    let (t, b) = (y < edge, y >= h - edge);
    let c = edge * 2;
    let (lc, rc) = (x < c, x >= w - c);
    let (tc, bc) = (y < c, y >= h - c);
    Some(match () {
        _ if (t && lc) || (l && tc) => HTTOPLEFT,
        _ if (t && rc) || (r && tc) => HTTOPRIGHT,
        _ if (b && lc) || (l && bc) => HTBOTTOMLEFT,
        _ if (b && rc) || (r && bc) => HTBOTTOMRIGHT,
        _ if t => HTTOP,
        _ if b => HTBOTTOM,
        _ if l => HTLEFT,
        _ if r => HTRIGHT,
        _ => return None,
    })
}

/// A window framed by [`caption_less`]: it keeps its styles, the system frames it
/// (WM_NCCALCSIZE as its styles say), and its drawn title bar is hit-tested as a caption: the
/// buttons are the client's (egui), the icon the system menu's, the rest the caption (moved,
/// snapped, shaken, double-clicked by the system). A resizable one's Maximize answers as the
/// system's (Snap Layouts) and it maximizes to the work area, as a window with a caption does.
pub(super) unsafe extern "system" fn caption_less_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    data: usize,
) -> LRESULT {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        HTMAXBUTTON, IsIconic, IsZoomed, NCCALCSIZE_PARAMS, PostMessageW, SC_CLOSE, SC_MAXIMIZE,
        SC_MINIMIZE, SC_RESTORE, STYLESTRUCT, SWP_HIDEWINDOW, SendMessageW, WINDOWPOS,
        WM_GETMINMAXINFO, WM_NCACTIVATE, WM_NCDESTROY, WM_NCLBUTTONDBLCLK, WM_NCLBUTTONDOWN,
        WM_NCLBUTTONUP, WM_NCMOUSELEAVE, WM_NCMOUSEMOVE, WM_NCRBUTTONUP, WM_STYLECHANGING,
        WM_SYSCOMMAND, WM_WINDOWPOSCHANGED, WM_WINDOWPOSCHANGING, WS_CAPTION, WS_MINIMIZE,
    };
    const HT_MAX: LRESULT = HTMAXBUTTON as LRESULT;
    let kind = Drawn::of(data);
    let sizable = kind == Drawn::Sizable;
    let at = |lp: LPARAM| {
        (
            (lp & 0xffff) as i16 as i32,
            ((lp >> 16) & 0xffff) as i16 as i32,
        )
    };
    match msg {
        m if m != 0 && m == taskbar_button_created_message() => {
            // COM can dispatch this while a progress update is in flight. Record it only:
            // the next watchdog-covered taskbar step resends even an unchanged fraction.
            TASKBAR_BUTTONS.with_borrow_mut(|(generation, windows)| {
                *generation = generation.wrapping_add(1);
                windows.insert(hwnd as isize, *generation);
            });
            return 0;
        }
        WM_NCDESTROY => {
            TASKBAR_BUTTONS.with_borrow_mut(|(_, windows)| {
                windows.remove(&(hwnd as isize));
            });
            forget_caption(hwnd as isize);
        }
        WM_STYLECHANGING if lparam != 0 => {
            // SAFETY: for WM_STYLECHANGING, lParam points to the STYLESTRUCT of the change,
            // whose styleNew the window may alter (Win32 contract).
            let s = unsafe { &mut *(lparam as *mut STYLESTRUCT) };
            match wparam as i32 {
                GWL_STYLE => {
                    // The caption style stays only for the length of an animation.
                    let caption = if animating(hwnd) { WS_CAPTION } else { 0 };
                    s.styleNew = drawn_style(s.styleNew, kind) | caption;
                }
                GWL_EXSTYLE => s.styleNew = drawn_ex_style(s.styleNew),
                _ => {}
            }
            return 0;
        }
        // With the caption style of an animation (#874): the frame of the window without it,
        // the client filling the window inside its sizing frame as before, so its picture
        // doesn't move. Minimized, the system's.
        // SAFETY: our own window.
        WM_NCCALCSIZE
            if lparam != 0
                && animating(hwnd)
                && unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } as u32 & WS_MINIMIZE == 0 =>
        {
            // SAFETY: with wParam TRUE, lParam points to NCCALCSIZE_PARAMS, whose first
            // rectangle is the window's and becomes its client's; with FALSE, to that rectangle
            // alone (Win32 contract).
            let r = unsafe {
                if wparam != 0 {
                    &mut (*(lparam as *mut NCCALCSIZE_PARAMS)).rgrc[0]
                } else {
                    &mut *(lparam as *mut RECT)
                }
            };
            // A resizable window's client is all of it ([`no_frame`]).
            if !(sizable && unsafe { IsZoomed(hwnd) } == 0) {
                let [l, t, rt, b] = unsafe { drawn_frame_edges(hwnd, kind) };
                r.left += l;
                r.top += t;
                r.right -= rt;
                r.bottom -= b;
            }
            return 0;
        }
        // The system's frame for these styles, nothing of ours or winit's: what any reading of
        // the styles finds, except the strip of a resizable window's frame above its title bar.
        WM_NCCALCSIZE => return unsafe { no_frame(hwnd, msg, wparam, lparam, sizable) },
        // Minimize, maximize and restore (the title bar's buttons, the taskbar, Win+Up and
        // Win+Down, the window menu all send these) animated: the caption style for their
        // length (#874), taken back once the window is in its new state, or once it is back
        // when it went to the taskbar.
        WM_SYSCOMMAND
            if matches!(
                (wparam & 0xFFF0) as u32,
                SC_MINIMIZE | SC_MAXIMIZE | SC_RESTORE
            ) =>
        {
            // SAFETY: our own window, framed by caption_less as `kind`, on its thread.
            unsafe {
                animation_caption(hwnd, kind, true);
                let res = DefSubclassProc(hwnd, msg, wparam, lparam);
                if IsIconic(hwnd) == 0 {
                    animation_caption(hwnd, kind, false);
                }
                return res;
            }
        }
        // Hidden (into the tray): the caption style for that moment, so it fades out as a window
        // with a title bar does (#874), taken back once it is hidden.
        WM_WINDOWPOSCHANGING | WM_WINDOWPOSCHANGED if lparam != 0 => {
            // SAFETY: for both, lParam points to the WINDOWPOS of the change (Win32 contract),
            // read here.
            let flags = unsafe { (*(lparam as *const WINDOWPOS)).flags };
            if flags & SWP_HIDEWINDOW != 0 {
                // SAFETY: our own window, framed by caption_less as `kind`, on its thread.
                unsafe { fade_caption(hwnd, kind, msg == WM_WINDOWPOSCHANGING) };
            }
            if msg == WM_WINDOWPOSCHANGED && animating(hwnd) {
                // As below.
                // SAFETY: a message posted to our own window.
                unsafe { PostMessageW(hwnd, settled_message(), 0, 0) };
            }
        }
        // Back from the taskbar some other way (winit restoring it, a program's ShowWindow):
        // the caption style goes as soon as the change is over.
        WM_WINDOWPOSCHANGED if animating(hwnd) => {
            // SAFETY: a message posted to our own window.
            unsafe { PostMessageW(hwnd, settled_message(), 0, 0) };
        }
        m if m == settled_message() => {
            // SAFETY: our own window, framed by caption_less as `kind`, on its thread.
            unsafe {
                if IsIconic(hwnd) == 0 {
                    animation_caption(hwnd, kind, false);
                }
            }
            return 0;
        }
        // Activation changes repaint the non-client area: with lParam -1 the system skips that.
        WM_NCACTIVATE => return unsafe { DefSubclassProc(hwnd, msg, wparam, -1) },
        // The window menu from the title bar, which the system opens only from a caption.
        WM_NCRBUTTONUP if wparam as LRESULT == HTCAPTION || wparam as LRESULT == HTSYSMENU => {
            let (x, y) = at(lparam);
            window_menu(hwnd, x, y, sizable);
            return 0;
        }
        WM_NCLBUTTONDOWN if wparam as LRESULT == HTSYSMENU => {
            // Under the icon, as the system opens it from its own.
            let hits = CAPTION_HITS.with(|m| {
                m.try_borrow()
                    .ok()
                    .and_then(|m| m.get(&(hwnd as isize)).map(|h| h.icon))
            });
            let mut pt = match hits {
                Some(icon) => POINT {
                    x: icon[0],
                    y: icon[3],
                },
                None => POINT { x: 0, y: 0 },
            };
            // SAFETY: our own window; the point is a local.
            unsafe { windows_sys::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut pt) };
            window_menu(hwnd, pt.x, pt.y, sizable);
            return 0;
        }
        WM_NCLBUTTONDBLCLK if wparam as LRESULT == HTSYSMENU => {
            // SAFETY: our own window, a system command it handles.
            unsafe { PostMessageW(hwnd, WM_SYSCOMMAND, SC_CLOSE as WPARAM, 0) };
            return 0;
        }
        // A double click on the title bar does nothing: the window keeps its size.
        WM_NCLBUTTONDBLCLK if wparam as LRESULT == HTCAPTION => return 0,
        // Maximize: pressed and released on it toggles the window (the system's own button would
        // draw itself over ours).
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if sizable && wparam as LRESULT == HT_MAX => {
            set_max_button(
                hwnd,
                MaxButton {
                    hot: true,
                    pressed: true,
                },
            );
            return 0;
        }
        WM_NCLBUTTONUP if sizable && wparam as LRESULT == HT_MAX => {
            let was = max_button_state(hwnd as isize);
            set_max_button(
                hwnd,
                MaxButton {
                    hot: true,
                    pressed: false,
                },
            );
            if was.pressed {
                // SAFETY: our own window, a system command it handles.
                let zoomed = unsafe { IsZoomed(hwnd) } != 0;
                let cmd = if zoomed { SC_RESTORE } else { SC_MAXIMIZE };
                unsafe { SendMessageW(hwnd, WM_SYSCOMMAND, cmd as WPARAM, 0) };
            }
            return 0;
        }
        WM_NCMOUSEMOVE if sizable => {
            let on = wparam as LRESULT == HT_MAX;
            let was = max_button_state(hwnd as isize);
            set_max_button(
                hwnd,
                MaxButton {
                    hot: on,
                    pressed: was.pressed && on,
                },
            );
            if on {
                let mut t = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE | TME_NONCLIENT,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                // SAFETY: a plain call with a filled struct, our own window.
                unsafe { TrackMouseEvent(&mut t) };
            }
        }
        WM_NCMOUSELEAVE if sizable => set_max_button(hwnd, MaxButton::default()),
        WM_GETMINMAXINFO if sizable && lparam != 0 => {
            let res = unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
            // SAFETY: for WM_GETMINMAXINFO, lParam points to the MINMAXINFO to fill.
            let info = unsafe {
                &mut *(lparam as *mut windows_sys::Win32::UI::WindowsAndMessaging::MINMAXINFO)
            };
            if let Some((r, m)) = maximized_to_work_area(hwnd) {
                info.ptMaxPosition = POINT {
                    x: r.left - m.x,
                    y: r.top - m.y,
                };
                info.ptMaxSize = POINT {
                    x: r.right - r.left,
                    y: r.bottom - r.top,
                };
            }
            return res;
        }
        _ => {}
    }
    let res = unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
    if msg == WM_NCHITTEST && res == HTCLIENT {
        let (x, y) = at(lparam);
        let mut pt = POINT { x, y };
        // SAFETY: our own window; the point is a local.
        unsafe { ScreenToClient(hwnd, &mut pt) };
        // A resizable window's edges are the client's own rows now ([`no_frame`]).
        // SAFETY: our own window, its styles and its client rectangle (a local).
        if sizable && unsafe { IsZoomed(hwnd) } == 0 {
            let edge = (unsafe { drawn_frame_edges(hwnd, kind) }[1] * 2 / 3).max(3);
            use windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect;
            let mut c: RECT = unsafe { zeroed() };
            unsafe { GetClientRect(hwnd, &mut c) };
            if let Some(hit) = edge_hit(pt.x, pt.y, c.right, c.bottom, edge) {
                return hit;
            }
        }
        let hit = CAPTION_HITS.with(|m| {
            m.try_borrow().ok().and_then(|m| {
                m.get(&(hwnd as isize)).map(|h| {
                    if sizable
                        && h.max_button
                            .and_then(|i| h.buttons.get(i))
                            .is_some_and(|b| inside(b, pt.x, pt.y))
                    {
                        HT_MAX
                    } else {
                        frame_hit(pt.x, pt.y, h)
                    }
                })
            })
        });
        return hit.unwrap_or(HTCLIENT);
    }
    res
}

/// Where window `hwnd` is when maximized, on the screen: its monitor's work area (not over the
/// taskbar), with its sizing frame (without the caption style it has while it maximizes, #874)
/// beyond the work area's edges, as a window with a caption style is maximized (Windows maximizes
/// one without a caption over the whole monitor). And its monitor's top left, from which
/// WM_GETMINMAXINFO counts.
pub(super) fn maximized_to_work_area(
    hwnd: HWND,
) -> Option<(RECT, windows_sys::Win32::Foundation::POINT)> {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
    };
    // SAFETY: plain queries about our own window and its monitor, into locals.
    unsafe {
        let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        if mon.is_null() || GetMonitorInfoW(mon, &mut mi) == 0 {
            return None;
        }
        let (w, m) = (mi.rcWork, mi.rcMonitor);
        let [l, t, r, b] = drawn_frame_edges(hwnd, Drawn::Sizable);
        Some((
            RECT {
                left: w.left - l,
                top: w.top - t,
                right: w.right + r,
                bottom: w.bottom + b,
            },
            POINT {
                x: m.left,
                y: m.top,
            },
        ))
    }
}

#[cfg(test)]
#[path = "tests/frame_tests.rs"]
pub(super) mod frame_tests;

#[cfg(test)]
#[path = "tests/caption_less_tests.rs"]
pub(super) mod caption_less_tests;

#[cfg(test)]
#[path = "tests/size_to_client_tests.rs"]
pub(super) mod size_to_client_tests;

#[cfg(test)]
#[path = "tests/find_own_window_tests.rs"]
pub(super) mod find_own_window_tests;

#[cfg(test)]
#[path = "tests/come_forward_tests.rs"]
pub(super) mod come_forward_tests;

#[cfg(test)]
#[path = "tests/main_window_tests.rs"]
pub(super) mod main_window_tests;

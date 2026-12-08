//! Minimizing to the notification area, the tray icon's state and picture, and the DPI functions they use.

#[allow(unused_imports)]
use super::*;

/// The main window's "Minimize to the notification area" (#63): its minimize command (title bar,
/// system menu, taskbar) asks the app to hide it instead. The app can't see the window go
/// minimized: an idle app runs no frame while minimized, so it would never know.
pub(super) struct MainMinimize {
    hwnd: isize,
    ctx: Option<egui::Context>,
    enabled: bool,
    asked: bool,
}

thread_local! {
    pub(super) static MAIN_MINIMIZE: std::cell::RefCell<MainMinimize> = const {
        std::cell::RefCell::new(MainMinimize { hwnd: 0, ctx: None, enabled: false, asked: false })
    };
}

pub(super) unsafe extern "system" fn main_minimize_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    use windows_sys::Win32::UI::WindowsAndMessaging::WM_SYSCOMMAND;
    const SC_MINIMIZE: usize = 0xF020;
    if msg == WM_SYSCOMMAND && (wparam & 0xFFF0) == SC_MINIMIZE {
        let caught = MAIN_MINIMIZE.with(|m| {
            let Ok(mut m) = m.try_borrow_mut() else {
                return false;
            };
            if !m.enabled {
                return false;
            }
            m.asked = true;
            if let Some(ctx) = &m.ctx {
                ctx.request_repaint();
            }
            true
        });
        if caught {
            return 0;
        }
    }
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

/// Keep the main window's minimize command in step with "Minimize to the notification area"
/// (`enabled`: the option is on and a tray shows CDM's icon). Call every frame (cheap once the
/// window is found). True once after the command came: hide the window now.
pub fn main_minimize_to_tray(ctx: &egui::Context, enabled: bool) -> bool {
    MAIN_MINIMIZE.with(|m| {
        let Ok(mut m) = m.try_borrow_mut() else {
            return false;
        };
        if m.hwnd == 0
            && let Some(hwnd) = find_own_window(crate::MAIN_TITLE)
        {
            // SAFETY: our own window; the proc lives as long as the program.
            unsafe { SetWindowSubclass(hwnd, Some(main_minimize_proc), 0x7a1, 0) };
            m.hwnd = hwnd as isize;
            m.ctx = Some(ctx.clone());
        }
        m.enabled = enabled;
        std::mem::take(&mut m.asked)
    })
}

/// The highest icon id [`tray_icon_ask`] tries. tray-icon gives each icon an id of its own
/// from a counter it shares with its icon names, and doesn't say which (a program's first icon
/// has 2).
pub(super) const TRAY_ICON_IDS: u32 = 16;

/// Longer than the shell takes to answer about an icon: a "no" that took this long is
/// Shell_NotifyIcon giving up on a busy Explorer, not the shell's answer.
pub(super) const TRAY_SLOW: std::time::Duration = std::time::Duration::from_millis(1500);

/// What the shell said of CDM's notification-area icon ([`tray_icon_ask`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayAnswer {
    /// No taskbar (no `Shell_TrayWnd` window): Explorer isn't running, or a shell without a
    /// notification area is.
    NoTaskbar,
    /// The taskbar is there but didn't answer: Windows says it stopped responding, or the
    /// question took as long as a timeout.
    Silent,
    /// The shell answered: the icon's id when it holds it (wherever it shows it), and whether it
    /// gives the icon a place on screen.
    Answered { held: Option<u32>, placed: bool },
}

/// Ask the shell about the notification-area icon of `hwnd` (the tray's own hidden window, which
/// has one icon); `known` is its id once found. Both questions wait for Explorer, for seconds when
/// it is busy (#747: 8 s), so this runs on the tray's watcher thread (tray.rs), never on the
/// window's.
///
/// - Held: an empty `NIM_MODIFY` changes nothing and succeeds only for an icon the shell has, in
///   the taskbar or among the hidden icons behind ^ (`known` first, else each id up to
///   [`TRAY_ICON_IDS`]).
/// - Placed: `Shell_NotifyIconGetRect`. Not enough on its own: Windows 10 and Windows 11 builds
///   before 26200 give an icon behind ^ no place (#750, #718, #754: 0.5.2 asked only this, and
///   left the window in the taskbar with the icon there); build 26200 gives it the place of ^.
///
/// `rect_withheld` answers "no place" without asking (CDM_TEST_TRAY_RECT=0: the reporters' case,
/// on a Windows that gives one).
pub fn tray_icon_ask(hwnd: isize, known: Option<u32>, rect_withheld: bool) -> TrayAnswer {
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, IsHungAppWindow};
    let hwnd = hwnd as HWND;
    if hwnd.is_null() {
        return TrayAnswer::Answered {
            held: None,
            placed: false,
        };
    }
    let class: Vec<u16> = "Shell_TrayWnd\0".encode_utf16().collect();
    // SAFETY: a NUL-ended class name and no title: no window is sent a message.
    let taskbar = unsafe { FindWindowW(class.as_ptr(), std::ptr::null()) };
    if taskbar.is_null() {
        return TrayAnswer::NoTaskbar;
    }
    // SAFETY: reads the window's state; never waits for it.
    if unsafe { IsHungAppWindow(taskbar) } != 0 {
        return TrayAnswer::Silent;
    }
    let start = std::time::Instant::now();
    let ids = || {
        known
            .into_iter()
            .chain((1..=TRAY_ICON_IDS).filter(move |id| Some(*id) != known))
    };
    let held = ids().find(|id| tray_icon_held(hwnd, *id));
    // An icon it doesn't hold is asked for its place too, under each id: should an empty
    // NIM_MODIFY fail on some Windows for an icon it has, its place still says it is there.
    let placed = !rect_withheld
        && match held {
            Some(id) => tray_icon_placed(hwnd, id),
            None => ids().any(|id| tray_icon_placed(hwnd, id)),
        };
    if held.is_none() && !placed && start.elapsed() >= TRAY_SLOW {
        return TrayAnswer::Silent;
    }
    TrayAnswer::Answered { held, placed }
}

/// Whether the shell holds icon `id` of `hwnd`: an empty `NIM_MODIFY`.
pub(super) fn tray_icon_held(hwnd: HWND, id: u32) -> bool {
    use windows_sys::Win32::UI::Shell::{NIM_MODIFY, NOTIFYICONDATAW, Shell_NotifyIconW};
    let nid = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: id,
        uFlags: 0,
        // SAFETY: a plain C struct; all zero is its empty value.
        ..unsafe { zeroed() }
    };
    // SAFETY: nid lives for the call; the shell only reads it.
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) != 0 }
}

/// Whether the shell gives icon `id` of `hwnd` a place on screen.
pub(super) fn tray_icon_placed(hwnd: HWND, id: u32) -> bool {
    use windows_sys::Win32::UI::Shell::{NOTIFYICONIDENTIFIER, Shell_NotifyIconGetRect};
    let ident = NOTIFYICONIDENTIFIER {
        cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
        hWnd: hwnd,
        uID: id,
        // SAFETY: a plain C struct; with a zero GUID the icon is named by its window and id.
        ..unsafe { zeroed() }
    };
    // SAFETY: a plain C struct, written by the call.
    let mut rect: RECT = unsafe { zeroed() };
    // SAFETY: both live for the call.
    unsafe { Shell_NotifyIconGetRect(&ident, &mut rect) >= 0 }
}

/// Set the tip of icon `id` of `hwnd` (127 characters at most, the rest cut). Waits for Explorer
/// as [`tray_icon_ask`] does, so it too runs on the tray's watcher thread. False when the shell
/// didn't take it (no such icon, or no answer).
pub fn tray_icon_tip(hwnd: isize, id: u32, tip: &str) -> bool {
    use windows_sys::Win32::UI::Shell::{NIF_TIP, NIM_MODIFY, NOTIFYICONDATAW, Shell_NotifyIconW};
    let mut nid = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd as HWND,
        uID: id,
        uFlags: NIF_TIP,
        // SAFETY: a plain C struct; all zero is its empty value.
        ..unsafe { zeroed() }
    };
    // The last unit stays the NUL that ends it. Filled in a copy: on 32-bit Windows the struct
    // is packed, and its fields can't be borrowed in place.
    let mut text = nid.szTip;
    let room = text.len() - 1;
    for (slot, unit) in text.iter_mut().zip(tip.encode_utf16().take(room)) {
        *slot = unit;
    }
    nid.szTip = text;
    // SAFETY: nid lives for the call; the shell only reads it.
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) != 0 }
}

/// Windows 10 1607+ HiDPI functions resolved from `user32.dll` at run time so builds start on
/// older Windows versions (such as Windows 10 1507 / build 10240) without static import errors.
#[derive(Clone, Copy)]
pub(super) struct DpiFns {
    get_dpi_for_window: Option<unsafe extern "system" fn(HWND) -> u32>,
    get_dpi_for_system: Option<unsafe extern "system" fn() -> u32>,
    adjust_window_rect_ex_for_dpi: Option<
        unsafe extern "system" fn(
            *mut RECT,
            u32,
            windows_sys::core::BOOL,
            u32,
            u32,
        ) -> windows_sys::core::BOOL,
    >,
    get_system_metrics_for_dpi: Option<unsafe extern "system" fn(i32, u32) -> i32>,
}

pub(super) fn dpi_fns() -> DpiFns {
    use windows_sys::Win32::System::LibraryLoader::{
        GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
    };
    static FNS: std::sync::OnceLock<DpiFns> = std::sync::OnceLock::new();
    *FNS.get_or_init(|| {
        let name: Vec<u16> = "user32.dll\0".encode_utf16().collect();
        // SAFETY: NUL-terminated System32 DLL name; module stays loaded for the process lifetime,
        // so retrieved function pointers remain valid and match user32's Win10 1607+ ABI.
        unsafe {
            let module = LoadLibraryExW(
                name.as_ptr(),
                std::ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            );
            if module.is_null() {
                return DpiFns {
                    get_dpi_for_window: None,
                    get_dpi_for_system: None,
                    adjust_window_rect_ex_for_dpi: None,
                    get_system_metrics_for_dpi: None,
                };
            }
            macro_rules! proc {
                ($sym:literal, $ty:ty) => {
                    GetProcAddress(module, $sym.as_ptr()).map(|p| {
                        std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(p)
                    })
                };
            }
            DpiFns {
                get_dpi_for_window: proc!(
                    b"GetDpiForWindow\0",
                    unsafe extern "system" fn(HWND) -> u32
                ),
                get_dpi_for_system: proc!(b"GetDpiForSystem\0", unsafe extern "system" fn() -> u32),
                adjust_window_rect_ex_for_dpi: proc!(
                    b"AdjustWindowRectExForDpi\0",
                    unsafe extern "system" fn(
                        *mut RECT,
                        u32,
                        windows_sys::core::BOOL,
                        u32,
                        u32,
                    ) -> windows_sys::core::BOOL
                ),
                get_system_metrics_for_dpi: proc!(
                    b"GetSystemMetricsForDpi\0",
                    unsafe extern "system" fn(i32, u32) -> i32
                ),
            }
        }
    })
}

pub(super) fn system_dpi_with(f: Option<unsafe extern "system" fn() -> u32>) -> u32 {
    use windows_sys::Win32::Graphics::Gdi::{GetDC, GetDeviceCaps, LOGPIXELSX, ReleaseDC};
    if let Some(get_dpi_for_system) = f {
        // SAFETY: no arguments; reads the system's DPI.
        let dpi = unsafe { get_dpi_for_system() };
        if dpi > 0 {
            return dpi;
        }
    }
    // SAFETY: desktop DC is released on the same thread after reading LOGPIXELSX.
    unsafe {
        let dc = GetDC(std::ptr::null_mut());
        if dc.is_null() {
            return 96;
        }
        let dpi = GetDeviceCaps(dc, LOGPIXELSX as i32);
        ReleaseDC(std::ptr::null_mut(), dc);
        u32::try_from(dpi).unwrap_or(96).max(96)
    }
}

/// Adjusts `rect` for `hwnd`'s window styles using `AdjustWindowRectExForDpi` when present,
/// falling back to `AdjustWindowRectEx` on Windows releases prior to Windows 10 1607.
///
/// # Safety
/// `hwnd` is a valid window on this thread and `rect` is writable.
pub(super) unsafe fn adjust_window_rect_for_window(
    hwnd: HWND,
    rect: &mut RECT,
    style: u32,
    ex: u32,
) {
    let fns = dpi_fns();
    // SAFETY: `hwnd` is valid per caller; `GetDpiForWindow` returns 0 on failure.
    let window_dpi = fns
        .get_dpi_for_window
        .map(|f| unsafe { f(hwnd) })
        .filter(|&dpi| dpi > 0)
        .unwrap_or_else(|| system_dpi_with(fns.get_dpi_for_system))
        .max(96);
    // SAFETY: `rect` is a valid mutable local RECT.
    unsafe {
        adjust_window_rect_with(
            fns.adjust_window_rect_ex_for_dpi,
            rect,
            style,
            ex,
            window_dpi,
        );
    }
}

pub(super) unsafe fn adjust_window_rect_with(
    f: Option<
        unsafe extern "system" fn(
            *mut RECT,
            u32,
            windows_sys::core::BOOL,
            u32,
            u32,
        ) -> windows_sys::core::BOOL,
    >,
    rect: &mut RECT,
    style: u32,
    ex: u32,
    dpi: u32,
) {
    use windows_sys::Win32::UI::WindowsAndMessaging::AdjustWindowRectEx;
    // SAFETY: `rect` points to a valid RECT.
    unsafe {
        if let Some(adjust) = f {
            adjust(rect, style, 0, ex, dpi);
        } else {
            AdjustWindowRectEx(rect, style, 0, ex);
        }
    }
}

/// The size the notification area draws CDM's icon at, in px, and the taskbar it draws it in (its
/// window, 0 if none): Windows' small icon size (`SM_CXSMICON`) at the taskbar's DPI (#1161). The
/// taskbar window's own DPI, not the system's: the system DPI is the main display's scale as it
/// was when the user signed in, kept until they sign out, while Explorer draws the taskbar at its
/// display's scale as soon as it changes. With no taskbar (Explorer isn't running), the system
/// DPI. Never waits: Explorer is sent no message.
pub fn tray_icon_px() -> (isize, u32) {
    use windows_sys::Win32::UI::WindowsAndMessaging::FindWindowW;
    let fns = dpi_fns();
    let class: Vec<u16> = "Shell_TrayWnd\0".encode_utf16().collect();
    // SAFETY: a NUL-ended class name and no title: no window is sent a message.
    let taskbar = unsafe { FindWindowW(class.as_ptr(), std::ptr::null()) };
    let mut dpi = 0;
    if !taskbar.is_null()
        && let Some(get_dpi_for_window) = fns.get_dpi_for_window
    {
        // SAFETY: reads a window's DPI, as its own awareness of DPI has it (Explorer's: its
        // display's); 0 for a window gone since.
        dpi = unsafe { get_dpi_for_window(taskbar) };
    }
    if dpi == 0 {
        dpi = system_dpi_with(fns.get_dpi_for_system);
    }
    let px = small_icon_px_for_dpi(dpi)
        .unwrap_or_else(|| crate::tray::small_icon_px(dpi))
        .clamp(16, 256);
    (taskbar as isize, px)
}

pub(super) fn small_icon_px_with(
    f: Option<unsafe extern "system" fn(i32, u32) -> i32>,
    dpi: u32,
) -> Option<u32> {
    use windows_sys::Win32::UI::WindowsAndMessaging::SM_CXSMICON;
    let get_metrics = f?;
    // SAFETY: a plain query.
    let px = unsafe { get_metrics(SM_CXSMICON, dpi) };
    u32::try_from(px).ok().filter(|&px| px > 0)
}

/// Windows' small icon size at `dpi` (`GetSystemMetricsForDpi(SM_CXSMICON)`), if it says.
pub fn small_icon_px_for_dpi(dpi: u32) -> Option<u32> {
    small_icon_px_with(dpi_fns().get_system_metrics_for_dpi, dpi)
}

#[cfg(test)]
#[path = "tests/dpi_import_tests.rs"]
pub(super) mod dpi_import_tests;

/// A picture handed to the shell as the notification-area icon ([`tray_icon_picture`]), kept for
/// as long as the shell may draw it, and destroyed when dropped (the next one handed over, or the
/// icon gone).
pub struct TrayPicture(isize);

impl Drop for TrayPicture {
    fn drop(&mut self) {
        // SAFETY: an icon made by CreateIcon, owned here alone.
        unsafe { DestroyIcon(self.0 as _) };
    }
}

/// Draw icon `id` of `hwnd` with `rgba`, a `size`×`size` picture (straight alpha), from the
/// tray's watcher thread: it waits for Explorer as [`tray_icon_ask`] does. The picture to keep
/// while the shell has it, or None when the shell didn't take it (no such icon, or no answer).
pub fn tray_icon_picture(hwnd: isize, id: u32, rgba: &[u8], size: u32) -> Option<TrayPicture> {
    use windows_sys::Win32::UI::Shell::{NIF_ICON, NIM_MODIFY, NOTIFYICONDATAW, Shell_NotifyIconW};
    use windows_sys::Win32::UI::WindowsAndMessaging::CreateIcon;
    let side = size as usize;
    if side == 0 || rgba.len() != side * side * 4 {
        return None;
    }
    let bgra: Vec<u8> = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| [p[2], p[1], p[0], p[3]])
        .collect();
    // The mask, for whatever draws the icon without its alpha: one bit a pixel, set where it is
    // clear, in rows of whole 16-bit words.
    let row = side.div_ceil(16) * 2;
    let mut mask = vec![0u8; row * side];
    for (i, p) in rgba.as_chunks::<4>().0.iter().enumerate() {
        if p[3] == 0 {
            let (y, x) = (i / side, i % side);
            mask[y * row + x / 8] |= 0x80 >> (x % 8);
        }
    }
    // SAFETY: both buffers live for the call and hold what the size says (32 bits a pixel, and
    // the mask's rows); no module: the icon is made from them.
    let icon = unsafe {
        CreateIcon(
            std::ptr::null_mut(),
            size as i32,
            size as i32,
            1,
            32,
            mask.as_ptr(),
            bgra.as_ptr(),
        )
    };
    if icon.is_null() {
        return None;
    }
    let picture = TrayPicture(icon as isize);
    let nid = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd as HWND,
        uID: id,
        uFlags: NIF_ICON,
        hIcon: icon,
        // SAFETY: a plain C struct; all zero is its empty value.
        ..unsafe { zeroed() }
    };
    // SAFETY: nid lives for the call; the shell only reads it (the icon stays alive in `picture`).
    (unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) } != 0).then_some(picture)
}

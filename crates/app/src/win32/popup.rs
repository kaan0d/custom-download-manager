//! Pop-up windows (menus, lists) and the dark caption and menus.

#[allow(unused_imports)]
use super::*;

/// Whether the window in front (the foreground window, which takes the keyboard) is another
/// program's: a click outside CDM's windows (the desktop, the taskbar, another program) put it
/// there. False while one of ours is in front, and while none is (Windows passing the foreground
/// on). An open menu closes at once on it (chrome.rs, #859).
pub fn foreground_is_another_program() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    // SAFETY: plain queries about a window handle, which may be gone (then pid stays 0); the
    // out pointer is a local.
    unsafe {
        let front = GetForegroundWindow();
        if front.is_null() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(front, &mut pid);
        pid != 0 && pid != GetCurrentProcessId()
    }
}

/// What a borderless window of ours is, for [`popup_window`]: every one is a plain popup
/// ([`popup_style`], #208); they differ in how they take the pointer and how they look.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Popup {
    /// A menu (chrome.rs): never activated, so the main window keeps the focus and the
    /// keyboard; Windows 11's small rounded corners and a 1 px border in this colour
    /// (0x00BBGGRR); no window-open animation (menus just appear).
    Menu { border: u32 },
    /// A small floating window (the drop target, droptarget.rs): activated when clicked, as
    /// any window; Windows 11's rounded corners, border and shadow, as it had with its caption
    /// style.
    #[allow(dead_code)]
    Floating,
}

/// The subclass of every borderless window of ours ([`popup_proc`]): its id, and its data's
/// flag for a window never activated (a menu).
pub(super) const POPUP_SUBCLASS: usize = 0x3e1;
pub(super) const POPUP_NO_ACTIVATE: usize = 1;

/// A borderless window's style: a plain popup, as Win32's own menus are, without the caption,
/// frame and caption buttons winit gives every borderless window (it keeps WS_CAPTION and hides
/// the frame in WM_NCCALCSIZE). With a caption style, whatever lays the window out by its
/// styles rather than by our WM_NCCALCSIZE puts the client a caption lower and a frame to the
/// right: on a Windows 11 Insider build (22635) each menu, and the drop target, showed a black
/// band a caption tall across its top and its picture moved down by as much (#208). Without
/// one, every reading agrees: the client is the whole window.
pub(crate) fn popup_style(style: u32) -> u32 {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        WS_CAPTION, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU,
    };
    (style & !(WS_CAPTION | WS_THICKFRAME | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX))
        | WS_POPUP
}

/// The extended styles a borderless window keeps: no taskbar button or Alt+Tab entry (a tool
/// window, without the app window style winit gives every window, which asks for a button),
/// and a menu is never activated.
pub(super) fn popup_ex_style(ex: u32, no_activate: bool) -> u32 {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    };
    (ex & !WS_EX_APPWINDOW) | WS_EX_TOOLWINDOW | if no_activate { WS_EX_NOACTIVATE } else { 0 }
}

#[cfg(test)]
#[path = "tests/popup_style_tests.rs"]
pub(super) mod popup_style_tests;

/// Every borderless window of ours: it keeps its popup styles when winit sets the styles again
/// (it does on every change of its window flags, showing the window included), and its client
/// is the whole window, with no frame (winit's borderless frame moves the client a pixel down,
/// for a shadow drawn round a caption style, which a popup has no need of). A menu's (`data`
/// has [`POPUP_NO_ACTIVATE`]) answers mouse-activation with "don't activate": clicking an item
/// must not take focus from the main window (which would close the menu before the click
/// completes).
pub(super) unsafe extern "system" fn popup_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    data: usize,
) -> LRESULT {
    use windows_sys::Win32::UI::WindowsAndMessaging::{STYLESTRUCT, WM_STYLECHANGING};
    const WM_MOUSEACTIVATE: u32 = 0x0021;
    const MA_NOACTIVATE: LRESULT = 3;
    let no_activate = data & POPUP_NO_ACTIVATE != 0;
    if msg == WM_MOUSEACTIVATE && no_activate {
        return MA_NOACTIVATE;
    }
    if msg == WM_STYLECHANGING && lparam != 0 {
        // SAFETY: for WM_STYLECHANGING, lParam points to the STYLESTRUCT of the change, whose
        // styleNew the window may alter (Win32 contract).
        let s = unsafe { &mut *(lparam as *mut STYLESTRUCT) };
        match wparam as i32 {
            GWL_STYLE => s.styleNew = popup_style(s.styleNew),
            GWL_EXSTYLE => s.styleNew = popup_ex_style(s.styleNew, no_activate),
            _ => {}
        }
        return 0;
    }
    if msg == WM_NCCALCSIZE {
        // No non-client area: the proposed window rectangle (rgrc[0], or the RECT itself when
        // wParam is FALSE) stays as the client's.
        return 0;
    }
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

/// Make our borderless window titled `title` a plain popup window whose client is all of it
/// ([`popup_style`], #208), with no taskbar entry, and the rest of what `kind` says. Every
/// borderless window of ours comes here (chrome.rs's `popup_viewport` and `style_popup`). Call
/// it in the window's own pass, before anything is drawn in it: its frame changes, and a
/// picture drawn before that is lost with the old frame (black until something makes it draw
/// again). Cheap to call every frame: returns true only on the call that applied it; the window
/// is created hidden and should be shown then.
pub fn popup_window(title: &str, kind: Popup) -> bool {
    use windows_sys::Win32::Graphics::Dwm::{
        DWMWA_BORDER_COLOR, DWMWA_TRANSITIONS_FORCEDISABLED, DWMWA_WINDOW_CORNER_PREFERENCE,
        DWMWCP_ROUND, DWMWCP_ROUNDSMALL, DwmSetWindowAttribute,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetPropW, SWP_NOSIZE, SetPropW};
    let Some(hwnd) = find_own_window(title) else {
        return false;
    };
    let no_activate = matches!(kind, Popup::Menu { .. });
    // SAFETY: our own window, on its thread; the subclass proc lives as long as the program;
    // the DWM attributes are read from locals during the calls.
    unsafe {
        // Done once (comctl32 5.8, which CDM links, has no GetWindowSubclass to ask by).
        let done: Vec<u16> = "CDM.popup\0".encode_utf16().collect();
        if !GetPropW(hwnd, done.as_ptr()).is_null() {
            return false;
        }
        SetPropW(hwnd, done.as_ptr(), 1usize as _);
        if let Popup::Menu { .. } = kind {
            let off: i32 = 1;
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_TRANSITIONS_FORCEDISABLED as u32,
                &off as *const i32 as *const c_void,
                size_of::<i32>() as u32,
            );
        }
        // The subclass first: it keeps the styles below when winit sets its own again.
        let data = if no_activate { POPUP_NO_ACTIVATE } else { 0 };
        SetWindowSubclass(hwnd, Some(popup_proc), POPUP_SUBCLASS, data);
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, popup_ex_style(ex, no_activate) as isize);
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        SetWindowLongPtrW(hwnd, GWL_STYLE, popup_style(style) as isize);
        // The frame measured again (WM_NCCALCSIZE): no caption, the client the whole window.
        SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
        // Windows 11 rounds a window with a caption style by itself, not a popup: asked for.
        let corner = match kind {
            Popup::Menu { .. } => DWMWCP_ROUNDSMALL,
            Popup::Floating => DWMWCP_ROUND,
        };
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            &corner as *const _ as *const c_void,
            size_of::<i32>() as u32,
        );
        if let Popup::Menu { border } = kind {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR as u32,
                &border as *const u32 as *const c_void,
                size_of::<u32>() as u32,
            );
        }
    }
    true
}

/// Cut our borderless window titled `title` down to `rects` (physical pixels, left top right
/// bottom, in the window): what lies between them is no part of it, shows what is behind and
/// takes no click. The corner panel's cards use it, so the gaps between them are the desktop's,
/// not a panel's. Square, without the system's border: the cards draw their own edge. Only
/// when `rects` changed.
pub fn clip_to(title: &str, rects: &[[i32; 4]]) {
    use std::cell::RefCell;
    use windows_sys::Win32::Graphics::Dwm::{
        DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
        DwmSetWindowAttribute,
    };
    use windows_sys::Win32::Graphics::Gdi::{
        CombineRgn, CreateRectRgn, DeleteObject, RGN_OR, SetWindowRgn,
    };
    thread_local!(static LAST: RefCell<Vec<[i32; 4]>> = const { RefCell::new(Vec::new()) });
    if LAST.with(|l| *l.borrow() == rects) {
        return;
    }
    let Some(hwnd) = find_own_window(title) else {
        return;
    };
    LAST.with(|l| *l.borrow_mut() = rects.to_vec());
    // SAFETY: our own window, on its thread; the regions are ours until SetWindowRgn takes the
    // union, and the parts are freed after it is made; attributes are read from locals.
    unsafe {
        let all = CreateRectRgn(0, 0, 0, 0);
        for [l, t, r, b] in rects {
            let one = CreateRectRgn(*l, *t, *r, *b);
            CombineRgn(all, all, one, RGN_OR);
            DeleteObject(one as _);
        }
        SetWindowRgn(hwnd, all, 1);
        let corner = DWMWCP_DONOTROUND;
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            &corner as *const _ as *const c_void,
            size_of::<i32>() as u32,
        );
        // DWMWA_COLOR_NONE: no border line round the window.
        let none = 0xFFFF_FFFEu32;
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR as u32,
            &none as *const u32 as *const c_void,
            size_of::<u32>() as u32,
        );
    }
}

/// Width of `text` in Segoe UI 12 px as GDI measures it (whole-pixel hinted advances) — the
/// width Win32 menus size themselves by. Cached per string.
pub fn menu_text_width(text: &str) -> i32 {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use windows_sys::Win32::Foundation::SIZE;
    use windows_sys::Win32::Graphics::Gdi::{
        CreateFontW, GetTextExtentPoint32W, HFONT, SelectObject,
    };
    thread_local! {
        static FONT: HFONT = {
            let face: Vec<u16> = "Segoe UI\0".encode_utf16().collect();
            // SAFETY: plain GDI object creation; the font lives for the thread.
            unsafe { CreateFontW(-12, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 0, 0, face.as_ptr()) }
        };
        static CACHE: RefCell<HashMap<String, i32>> = RefCell::new(HashMap::new());
    }
    if let Some(w) = CACHE.with(|c| c.borrow().get(text).copied()) {
        return w;
    }
    let wide: Vec<u16> = text.encode_utf16().collect();
    let w = FONT.with(|font| unsafe {
        let dc = GetDC(std::ptr::null_mut());
        let old = SelectObject(dc, *font);
        let mut size = SIZE { cx: 0, cy: 0 };
        GetTextExtentPoint32W(dc, wide.as_ptr(), wide.len() as i32, &mut size);
        SelectObject(dc, old);
        ReleaseDC(std::ptr::null_mut(), dc);
        size.cx
    });
    CACHE.with(|c| c.borrow_mut().insert(text.to_owned(), w));
    w
}

thread_local! {
    /// The caption each of our windows was last given by [`caption_dark`] (dark: true).
    pub(super) static CAPTION_DARK: std::cell::RefCell<std::collections::HashMap<isize, bool>> =
        Default::default();
}

/// Whether DWM is to be told `dark` for window `hwnd`: not when that is what it was last told.
/// Windows that are gone are forgotten.
pub(super) fn caption_news(hwnd: isize, dark: bool, alive: impl Fn(isize) -> bool) -> bool {
    CAPTION_DARK.with(|m| {
        let Ok(mut m) = m.try_borrow_mut() else {
            return true;
        };
        if m.get(&hwnd) == Some(&dark) {
            return false;
        }
        m.retain(|h, _| alive(*h));
        m.insert(hwnd, dark);
        true
    })
}

/// How many times [`caption_dark`] has asked DWM, for the tests.
#[cfg(test)]
pub(super) static CAPTION_DWM_CALLS: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

/// Give our window titled `title` a dark or light caption (DWM). Returns false if not found.
/// DWM is asked only when the window's caption changes, never again for the same one: a call
/// into DWM waits on a system that is stalled (its disk, its memory), and the window's thread
/// waited with it, every 2 s (#633). Callers call it when the theme changes and for a new window.
pub fn caption_dark(title: &str, dark: bool) -> bool {
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
    use windows_sys::Win32::Graphics::Gdi::{RDW_FRAME, RDW_INVALIDATE, RedrawWindow};
    use windows_sys::Win32::UI::WindowsAndMessaging::IsWindow;
    let Some(hwnd) = find_own_window(title) else {
        return false;
    };
    // SAFETY: a plain query; any value is accepted as the handle.
    let alive = |h: isize| unsafe { IsWindow(h as HWND) } != 0;
    if !caption_news(hwnd as isize, dark, alive) {
        return true;
    }
    #[cfg(test)]
    CAPTION_DWM_CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let v: i32 = dark.into();
    // SAFETY: documented attribute with a 4-byte BOOL value.
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            &v as *const i32 as *const c_void,
            size_of::<i32>() as u32,
        );
        // Windows repaints a caption only on the next activation change; force it now.
        RedrawWindow(
            hwnd,
            std::ptr::null(),
            std::ptr::null_mut(),
            RDW_FRAME | RDW_INVALIDATE,
        );
    }
    true
}

/// The popup menus Windows draws for us — the notification-area icon's (tray-icon's), the
/// window menu of a drawn title bar — in CDM's mode, not Windows' (#682): dark on a dark surface
/// (dark mode, a dark theme), light otherwise, whatever Windows' own app mode says. Windows has
/// no documented way: uxtheme's SetPreferredAppMode (ordinal 135, ForceDark 2 / ForceLight 3)
/// sets the process's mode and FlushMenuThemes (ordinal 136) makes menus read it again, as the
/// win32-darkmode project and the apps built on it do. They exist from Windows 10 1903 (build
/// 18362) on; 1809 has another function at 135 and older builds no dark menus, so there menus
/// stay as Windows draws them. Called when the mode changes; asks uxtheme only when it is news.
pub fn menus_dark(dark: bool) {
    use std::sync::atomic::{AtomicU8, Ordering};
    static TOLD: AtomicU8 = AtomicU8::new(u8::MAX);
    let mode: i32 = if dark { 2 } else { 3 };
    if TOLD.swap(mode as u8, Ordering::Relaxed) == mode as u8 {
        return;
    }
    let Some(f) = menu_mode_fns() else {
        return;
    };
    // SAFETY: the functions behind these ordinals on build 18362 and later (menu_mode_fns),
    // SetPreferredAppMode(int) -> int and FlushMenuThemes(void); process-wide, any thread.
    unsafe {
        (f.set_preferred_app_mode)(mode);
        (f.flush_menu_themes)();
    }
}

/// uxtheme's functions that set the mode of the menus Windows draws ([`menus_dark`]).
#[derive(Clone, Copy)]
pub(super) struct MenuModeFns {
    set_preferred_app_mode: unsafe extern "system" fn(i32) -> i32,
    flush_menu_themes: unsafe extern "system" fn(),
}

/// [`MenuModeFns`], looked up once: None before Windows 10 1903 or if uxtheme lacks them.
pub(super) fn menu_mode_fns() -> Option<MenuModeFns> {
    use windows_sys::Win32::System::LibraryLoader::{
        GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
    };
    use windows_sys::Win32::System::Registry::HKEY_LOCAL_MACHINE;
    static FNS: std::sync::OnceLock<Option<MenuModeFns>> = std::sync::OnceLock::new();
    *FNS.get_or_init(|| {
        let build = reg_string_in(
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
            "CurrentBuild",
        )
        .and_then(|b| b.parse::<u32>().ok())?;
        if build < 18362 {
            return None;
        }
        let name: Vec<u16> = "uxtheme.dll\0".encode_utf16().collect();
        // SAFETY: a NUL-terminated name, loaded from System32 only; the module stays loaded for
        // the process's life (never freed), so the pointers taken from it stay valid. An ordinal
        // goes as the name pointer's low word (MAKEINTRESOURCEA).
        unsafe {
            let module = LoadLibraryExW(
                name.as_ptr(),
                std::ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            );
            if module.is_null() {
                return None;
            }
            let set = GetProcAddress(module, 135usize as *const u8)?;
            let flush = GetProcAddress(module, 136usize as *const u8)?;
            Some(MenuModeFns {
                set_preferred_app_mode: std::mem::transmute::<
                    unsafe extern "system" fn() -> isize,
                    unsafe extern "system" fn(i32) -> i32,
                >(set),
                flush_menu_themes: std::mem::transmute::<
                    unsafe extern "system" fn() -> isize,
                    unsafe extern "system" fn(),
                >(flush),
            })
        }
    })
}

#[cfg(test)]
#[path = "tests/menus_dark_tests.rs"]
pub(super) mod menus_dark_tests;

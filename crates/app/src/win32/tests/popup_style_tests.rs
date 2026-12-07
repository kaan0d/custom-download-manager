use super::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRectEx, WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_EX_APPWINDOW, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
};

/// winit's borderless window as it creates a menu or the drop target (style 0x16CB0000: a
/// caption, system menu, minimize and maximize boxes), and the extended styles
/// popup_window gives a menu and the drop target (always on top, a window edge).
const WINIT_BORDERLESS: u32 = 0x16CB_0000;
const MENU_EX: u32 = 0x0804_0198;
const DROP_TARGET_EX: u32 = 0x0000_0198;

/// The frame (left, top, right, bottom) the styles alone put round a `w` × `h` client: what
/// a reader of the styles, rather than of our WM_NCCALCSIZE, takes for it.
fn frame(style: u32, ex: u32, w: i32, h: i32) -> [i32; 4] {
    let mut rc = RECT {
        left: 0,
        top: 0,
        right: w,
        bottom: h,
    };
    // SAFETY: plain computation on a local rectangle.
    unsafe { AdjustWindowRectEx(&mut rc, style, 0, ex) };
    [-rc.left, -rc.top, rc.right - w, rc.bottom - h]
}

#[test]
fn a_menu_window_is_a_popup_whose_client_is_all_of_it() {
    // As created, the styles alone give it a caption and a frame: what a reader of the
    // styles (rather than of our WM_NCCALCSIZE) took for its client on build 22635 (#208).
    assert_ne!(frame(WINIT_BORDERLESS, MENU_EX, 279, 275), [0, 0, 0, 0]);
    let style = popup_style(WINIT_BORDERLESS);
    assert_eq!(
        style,
        WS_POPUP | WS_VISIBLE | WS_CLIPSIBLINGS | WS_CLIPCHILDREN
    );
    // As a popup, no reading of its styles finds a frame (at any scale: none to scale).
    assert_eq!(frame(style, MENU_EX, 279, 275), [0, 0, 0, 0]);
    // Applied again (winit setting its styles once more), nothing changes.
    assert_eq!(popup_style(style), style);
}

#[test]
fn the_drop_target_is_a_popup_whose_client_is_all_of_it() {
    // The black band left on build 22635 once menus were fixed (#208): a caption about
    // 26 px tall over the 56 px box, its picture moved down by as much.
    let [_, top, _, _] = frame(WINIT_BORDERLESS, 0x0004_0118, 56, 56);
    assert!(top > 20, "a caption's height above its client: {top}");
    let style = popup_style(WINIT_BORDERLESS);
    assert_eq!(
        style,
        WS_POPUP | WS_VISIBLE | WS_CLIPSIBLINGS | WS_CLIPCHILDREN
    );
    // As winit makes it (always on top, a window edge, files accepted, an app window).
    let ex = popup_ex_style(0x0004_0118, false);
    assert_eq!(ex, DROP_TARGET_EX);
    assert_eq!(frame(style, ex, 56, 56), [0, 0, 0, 0]);
    assert_eq!(popup_style(style), style);
}

#[test]
fn a_popup_keeps_its_extended_styles() {
    // winit's own extended styles for it (always on top, a window edge, files accepted,
    // an app window), without ours: they come back, but for the app window's.
    let winit_ex = WS_EX_TOPMOST | 0x0000_0100 | 0x0000_0010 | WS_EX_APPWINDOW;
    let menu = popup_ex_style(winit_ex, true);
    assert_eq!(menu & WS_EX_APPWINDOW, 0);
    assert_eq!(menu & WS_EX_NOACTIVATE, WS_EX_NOACTIVATE);
    assert_eq!(menu & WS_EX_TOOLWINDOW, WS_EX_TOOLWINDOW);
    assert_eq!(menu & WS_EX_TOPMOST, WS_EX_TOPMOST);
    // The drop target is activated as any window (a click on it, a drag), but has no
    // taskbar button either; an off-screen test copy's never-activate stays.
    let floating = popup_ex_style(winit_ex, false);
    assert_eq!(floating & WS_EX_NOACTIVATE, 0);
    assert_eq!(floating & WS_EX_TOOLWINDOW, WS_EX_TOOLWINDOW);
    assert_eq!(floating & WS_EX_TOPMOST, WS_EX_TOPMOST);
    assert_eq!(
        popup_ex_style(winit_ex | WS_EX_NOACTIVATE, false) & WS_EX_NOACTIVATE,
        WS_EX_NOACTIVATE
    );
}

/// A real (hidden, off-screen) window with winit's borderless styles, made a popup by
/// popup_window: plain popup styles, its client the whole window, and both kept when its
/// styles are set again (winit does on every change of its flags).
#[test]
fn popup_window_makes_a_real_window_a_popup_and_keeps_it_one() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, GetClientRect, GetWindowRect, WS_CAPTION,
    };
    for (n, kind) in [
        Popup::Floating,
        Popup::Menu {
            border: 0x00ff_0000,
        },
    ]
    .into_iter()
    .enumerate()
    {
        let title = format!("mdm popup test {n} {}", std::process::id());
        let wide: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        // SAFETY: a hidden window of the system's STATIC class on this thread, destroyed
        // below; the strings are NUL-terminated.
        let hwnd = unsafe {
            CreateWindowExW(
                0x0000_0108,
                class.as_ptr(),
                wide.as_ptr(),
                WINIT_BORDERLESS & !WS_VISIBLE,
                -20000,
                -20000,
                56,
                56,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        };
        assert!(!hwnd.is_null());
        assert!(popup_window(&title, kind), "applied once");
        assert!(!popup_window(&title, kind), "only once");
        // SAFETY: our own window; plain queries and style changes, as winit's.
        unsafe {
            let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
            assert_eq!(style & WS_CAPTION, 0);
            assert_ne!(style & WS_POPUP, 0);
            // winit setting its caption style again: the subclass keeps the popup's.
            SetWindowLongPtrW(hwnd, GWL_STYLE, (style | WS_CAPTION) as isize);
            assert_eq!(GetWindowLongPtrW(hwnd, GWL_STYLE) as u32, style);
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, 0x0000_0108);
            assert_eq!(GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32, ex);
            assert_eq!(
                ex & WS_EX_NOACTIVATE != 0,
                matches!(kind, Popup::Menu { .. })
            );
            // Its size as the drop target's (a window with a caption style can't be made
            // that narrow: a popup can), then its client is the whole window.
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                0,
                0,
                56,
                56,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
            let (mut w, mut c): (RECT, RECT) = (zeroed(), zeroed());
            GetWindowRect(hwnd, &mut w);
            GetClientRect(hwnd, &mut c);
            assert_eq!([w.right - w.left, w.bottom - w.top], [56, 56]);
            assert_eq!([c.left, c.top, c.right, c.bottom], [0, 0, 56, 56]);
            DestroyWindow(hwnd);
        }
    }
}

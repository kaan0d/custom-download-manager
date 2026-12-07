use super::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GW_HWNDNEXT, GetClientRect, GetTopWindow,
    GetWindow, GetWindowRect, RegisterClassW, WNDCLASSW, WS_EX_TOPMOST,
};

/// Lifted only when it didn't get the foreground, and never a topmost one (a question, a
/// notice) or a minimized one.
#[test]
fn only_a_window_left_behind_is_lifted() {
    assert!(lifted_when_shown(false, false, false));
    assert!(!lifted_when_shown(true, false, false));
    assert!(!lifted_when_shown(false, true, false));
    assert!(!lifted_when_shown(false, false, true));
}

/// Where `hwnd` is in the z-order of the top-level windows (0: the top).
fn z(hwnd: HWND) -> usize {
    // SAFETY: plain queries walking the desktop's top-level windows.
    unsafe {
        let mut w = GetTopWindow(std::ptr::null_mut());
        let mut i = 0;
        while !w.is_null() && w != hwnd {
            w = GetWindow(w, GW_HWNDNEXT);
            i += 1;
        }
        assert!(!w.is_null(), "not a top-level window");
        i
    }
}

/// Two real (hidden, off-screen) windows with winit's styles for the progress window, one
/// framed by caption_less as on Windows 11: each in turn goes above the other, neither stays
/// topmost, and nothing else of it changes (styles, place, size, client: the frame #208's
/// first part made stays as it was).
#[test]
fn above_others_lifts_a_real_window_and_changes_nothing_else() {
    const WINIT_PROGRESS: u32 = 0x04CE_0000;
    const WINIT_EX: u32 = 0x0004_0100;
    let class: Vec<u16> = "cdm-come-forward-test\0".encode_utf16().collect();
    // SAFETY: a class registered with the system's own procedure, and hidden windows of it on
    // this thread, destroyed below; the strings are NUL-terminated; plain queries, and
    // z-order changes of our own windows.
    unsafe {
        let mut wc: WNDCLASSW = zeroed();
        wc.lpfnWndProc = Some(DefWindowProcW);
        wc.lpszClassName = class.as_ptr();
        RegisterClassW(&wc);
        let make = |n: u32| {
            let title: Vec<u16> = format!("mdm come-forward test {n} {}", std::process::id())
                .encode_utf16()
                .chain(Some(0))
                .collect();
            let h = CreateWindowExW(
                WINIT_EX,
                class.as_ptr(),
                title.as_ptr(),
                WINIT_PROGRESS,
                -20000,
                -20000,
                548,
                444,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            );
            assert!(!h.is_null());
            h
        };
        let (a, b) = (make(0), make(1));
        caption_less(a, Drawn::Fixed);
        let state = |h: HWND| {
            let (mut w, mut c): (RECT, RECT) = (zeroed(), zeroed());
            GetWindowRect(h, &mut w);
            GetClientRect(h, &mut c);
            (
                GetWindowLongPtrW(h, GWL_STYLE) as u32,
                GetWindowLongPtrW(h, GWL_EXSTYLE) as u32,
                [w.left, w.top, w.right, w.bottom],
                [c.right, c.bottom],
            )
        };
        for (up, other) in [(a, b), (b, a), (a, b)] {
            let before = state(up);
            above_others(up);
            assert!(z(up) < z(other), "lifted above the other window");
            let after = state(up);
            assert_eq!(after.1 & WS_EX_TOPMOST, 0, "left topmost");
            assert_eq!(before, after, "only its place in the z-order changes");
        }
        DestroyWindow(a);
        DestroyWindow(b);
    }
}

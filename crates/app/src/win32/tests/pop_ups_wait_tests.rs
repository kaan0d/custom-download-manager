use super::*;
use crate::hold::Busy;
use windows_sys::Win32::UI::Shell::{
    QUNS_ACCEPTS_NOTIFICATIONS, QUNS_APP, QUNS_BUSY, QUNS_NOT_PRESENT, QUNS_PRESENTATION_MODE,
    QUNS_QUIET_TIME, QUNS_RUNNING_D3D_FULL_SCREEN,
};

#[test]
fn the_shell_s_states_that_hold_pop_ups() {
    assert_eq!(busy_of(QUNS_NOT_PRESENT), Some(Busy::Away));
    assert_eq!(busy_of(QUNS_BUSY), Some(Busy::FullScreen));
    assert_eq!(busy_of(QUNS_RUNNING_D3D_FULL_SCREEN), Some(Busy::Game));
    assert_eq!(busy_of(QUNS_PRESENTATION_MODE), Some(Busy::Presentation));
    for free in [QUNS_ACCEPTS_NOTIFICATIONS, QUNS_QUIET_TIME, QUNS_APP, 0, 99] {
        assert_eq!(busy_of(free), None, "{free}");
    }
}

#[test]
fn a_frameless_window_over_its_whole_monitor_is_full_screen() {
    let rect = |left, top, right, bottom| RECT {
        left,
        top,
        right,
        bottom,
    };
    // A second monitor up and to the left of the main one.
    let monitor = rect(-1919, -1083, 1, -3);
    assert!(fills_monitor(monitor, monitor, false, false));
    assert!(fills_monitor(
        rect(-1925, -1090, 7, 4),
        monitor,
        false,
        false
    ));
    // A window with a title bar, a maximized one, one short of the edge: not full screen.
    assert!(!fills_monitor(monitor, monitor, true, false));
    assert!(!fills_monitor(
        rect(-1927, -1091, 9, 5),
        monitor,
        false,
        true
    ));
    assert!(!fills_monitor(
        rect(-1919, -1083, 1, -43),
        monitor,
        false,
        false
    ));
}

/// The real call answers on this computer (whatever it says).
#[test]
fn the_shell_answers() {
    use windows_sys::Win32::UI::Shell::SHQueryUserNotificationState;
    let mut state = 0;
    // SAFETY: a plain query writing one i32 we own.
    let hr = unsafe { SHQueryUserNotificationState(&mut state) };
    assert!(hr >= 0, "{hr:#x}");
    assert!((1..=7).contains(&state), "{state}");
}

/// A real hidden window of this thread, sent what Windows sends: the lock holds pop-ups and
/// wakes the window, the unlock lets them go.
#[test]
fn the_session_s_lock_is_heard() {
    use std::cell::Cell;
    use std::rc::Rc;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassW, SendMessageW,
        WM_WTSSESSION_CHANGE, WNDCLASSW, WS_OVERLAPPEDWINDOW, WTS_SESSION_LOCK, WTS_SESSION_UNLOCK,
    };
    let class: Vec<u16> = "cdm-session-lock-test\0".encode_utf16().collect();
    let woke = Rc::new(Cell::new(0));
    // SAFETY: a class with the system's own procedure and a hidden window of it on this
    // thread, destroyed below; NUL-terminated strings; messages sent to it.
    unsafe {
        let mut wc: WNDCLASSW = zeroed();
        wc.lpfnWndProc = Some(DefWindowProcW);
        wc.lpszClassName = class.as_ptr();
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            class.as_ptr(),
            WS_OVERLAPPEDWINDOW,
            -20000,
            -20000,
            200,
            100,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null(),
        );
        assert!(!hwnd.is_null());
        let seen = woke.clone();
        ON_LOCK.with(|c| *c.borrow_mut() = Some(Box::new(move || seen.set(seen.get() + 1))));
        SetWindowSubclass(hwnd, Some(lock_proc), LOCK_SUBCLASS, 0);
        SendMessageW(hwnd, WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK as WPARAM, 0);
        assert_eq!(pop_ups_wait(), Some(Busy::Away));
        assert_eq!(woke.get(), 1);
        SendMessageW(hwnd, WM_WTSSESSION_CHANGE, WTS_SESSION_UNLOCK as WPARAM, 0);
        assert!(!SESSION_LOCKED.load(std::sync::atomic::Ordering::Relaxed));
        assert_eq!(woke.get(), 2);
        // Other session changes (a remote connection) change nothing.
        SendMessageW(hwnd, WM_WTSSESSION_CHANGE, 1, 0);
        assert_eq!(woke.get(), 2);
        DestroyWindow(hwnd);
    }
}

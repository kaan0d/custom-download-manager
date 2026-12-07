use super::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, ENDSESSION_CLOSEAPP, ENDSESSION_LOGOFF,
    RegisterClassW, SendMessageW, WM_ENDSESSION, WM_QUERYENDSESSION, WNDCLASSW,
    WS_OVERLAPPEDWINDOW,
};

#[test]
fn the_reason_comes_from_lparam() {
    assert_eq!(SessionEnd::of(0), SessionEnd::ShutDown);
    assert_eq!(
        SessionEnd::of(ENDSESSION_LOGOFF as LPARAM),
        SessionEnd::SignOut
    );
    assert_eq!(
        SessionEnd::of(ENDSESSION_CLOSEAPP as LPARAM),
        SessionEnd::Closed
    );
    // A critical end (the battery running out) is still a shut down.
    assert_eq!(SessionEnd::of(0x4000_0000), SessionEnd::ShutDown);
}

/// A real hidden top-level window, sent what Windows sends: asked, it says yes at once
/// without running the end; a session that goes on runs nothing; the end runs it, once,
/// before WM_ENDSESSION returns.
#[test]
fn a_window_answers_the_session_s_end_and_saves_before_it_returns() {
    use std::cell::RefCell;
    use std::rc::Rc;
    let ran: Rc<RefCell<Vec<SessionEnd>>> = Rc::default();
    let class: Vec<u16> = "cdm-session-end-test\0".encode_utf16().collect();
    let title: Vec<u16> = "mdm session end test\0".encode_utf16().collect();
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
            title.as_ptr(),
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
        let seen = ran.clone();
        watch_session_end(hwnd, Box::new(move |why| seen.borrow_mut().push(why)));
        let logoff = ENDSESSION_LOGOFF as LPARAM;
        assert_eq!(SendMessageW(hwnd, WM_QUERYENDSESSION, 0, logoff), 1);
        assert!(
            ran.borrow().is_empty(),
            "nothing is done while it may be cancelled"
        );
        assert_eq!(SendMessageW(hwnd, WM_ENDSESSION, 0, logoff), 0);
        assert!(
            ran.borrow().is_empty(),
            "a session that goes on ends nothing"
        );
        SendMessageW(hwnd, WM_ENDSESSION, 1, logoff);
        assert_eq!(*ran.borrow(), [SessionEnd::SignOut]);
        SendMessageW(hwnd, WM_ENDSESSION, 1, logoff);
        assert_eq!(ran.borrow().len(), 1, "once");
        DestroyWindow(hwnd);
    }
}

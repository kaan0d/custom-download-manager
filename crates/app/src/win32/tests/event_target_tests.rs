use super::*;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

#[test]
fn only_winit_s_class_is_matched() {
    // SAFETY: NUL-terminated strings, and an atom.
    unsafe {
        assert!(is_event_target_class(wide(EVENT_TARGET_CLASS).as_ptr()));
        assert!(!is_event_target_class(wide("Window Class").as_ptr()));
        assert!(!is_event_target_class(wide("Winit Thread Event").as_ptr()));
        assert!(!is_event_target_class(
            wide("Winit Thread Event Target 2").as_ptr()
        ));
        assert!(!is_event_target_class(wide("").as_ptr()));
        assert!(!is_event_target_class(0xC123 as *const u16));
    }
}

unsafe extern "system" fn find_class(hwnd: HWND, lparam: LPARAM) -> windows_sys::core::BOOL {
    use windows_sys::Win32::UI::WindowsAndMessaging::GetClassNameW;
    // SAFETY: lparam is the test's `target`, alive for the enumeration.
    let found = unsafe { &mut *(lparam as *mut HWND) };
    let mut buf = [0u16; 64];
    // SAFETY: at most buf.len() units written, the NUL included.
    let n = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    if n > 0 && String::from_utf16_lossy(&buf[..n as usize]) == EVENT_TARGET_CLASS {
        *found = hwnd;
        return 0;
    }
    1
}

/// winit's real event loop, made as eframe makes it inside the guard: its window is made off
/// every screen, the hook is gone once it is, and the window still gets the WM_PAINT winit
/// runs a resize's frames from (it stays visible, only elsewhere).
#[test]
fn winit_s_event_loop_window_is_made_off_the_screens() {
    use egui_winit::winit::event_loop::EventLoop;
    use egui_winit::winit::platform::windows::EventLoopBuilderExtWindows;
    use windows_sys::Win32::Graphics::Gdi::{
        MONITOR_DEFAULTTONULL, MonitorFromRect, RDW_INTERNALPAINT, RedrawWindow,
    };
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumThreadWindows, GetWindowRect, IsWindowVisible, MSG, PM_NOREMOVE, PeekMessageW, WM_PAINT,
    };
    let guard = EventTargetOffScreen::install();
    assert!(
        !CBT_HOOK.with(|h| h.get()).is_null(),
        "the hook is installed"
    );
    // The only event loop of this test program (winit makes one per process).
    let event_loop = EventLoop::builder().with_any_thread(true).build().unwrap();
    assert!(
        CBT_HOOK.with(|h| h.get()).is_null(),
        "the hook goes once winit's window is made"
    );
    drop(guard);
    let mut target: HWND = std::ptr::null_mut();
    // SAFETY: plain queries about this thread's windows; `target` outlives the enumeration;
    // a message looked at, not taken.
    unsafe {
        EnumThreadWindows(
            GetCurrentThreadId(),
            Some(find_class),
            &mut target as *mut HWND as LPARAM,
        );
        assert!(!target.is_null(), "winit's window, found by its class");
        let mut r: RECT = zeroed();
        GetWindowRect(target, &mut r);
        assert_eq!([r.left, r.top], EVENT_TARGET_AT);
        // On no screen, not even at its corner.
        let corner = RECT {
            left: r.left,
            top: r.top,
            right: r.left + 1,
            bottom: r.top + 1,
        };
        assert!(MonitorFromRect(&r, MONITOR_DEFAULTTONULL).is_null());
        assert!(MonitorFromRect(&corner, MONITOR_DEFAULTTONULL).is_null());
        assert_eq!(IsWindowVisible(target), 1, "winit's style is kept");
        RedrawWindow(
            target,
            std::ptr::null(),
            std::ptr::null_mut(),
            RDW_INTERNALPAINT,
        );
        let mut msg: MSG = zeroed();
        assert_ne!(
            PeekMessageW(&mut msg, target, WM_PAINT, WM_PAINT, PM_NOREMOVE),
            0,
            "still painted where it is"
        );
    }
    drop(event_loop);
}

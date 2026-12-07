use super::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetWindowRect,
    NCCALCSIZE_PARAMS, RegisterClassW, WNDCLASSW, WS_BORDER, WS_POPUP,
};

/// The size a window must be for the client asked for: its frame added back, whatever it is.
#[test]
fn the_window_grows_or_shrinks_by_what_its_client_is_off() {
    // #1495: Keys at 125 % on Windows 10 in 0.5.2, a 500 × 240 px client asked for in a
    // window of 505 × 243 whose frame was 3 px a side, not 2.5: 499 × 240 came back.
    assert_eq!(
        outer_for_client([505, 243], [499, 240], [500, 240]),
        Some([506, 243])
    );
    // Over: smaller.
    assert_eq!(
        outer_for_client([512, 250], [504, 246], [500, 240]),
        Some([508, 244])
    );
    assert_eq!(outer_for_client([502, 242], [500, 240], [500, 240]), None);
    assert_eq!(client_px([400.0, 192.0], 1.25), [500, 240]);
    assert_eq!(client_px([420.0, 268.0], 1.15), [483, 308]);
}

/// A window procedure framing the client as Windows 10 framed a window whose title bar is
/// ours in 0.5.2 at 125 %: 3 px left, right and bottom (the 9 px sizing frame less a fixed
/// 6), none at the top, where its styles (a plain popup) say there is none.
unsafe extern "system" fn three_px_frame(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_NCCALCSIZE && wparam != 0 {
        // SAFETY: with wParam TRUE, lParam points to NCCALCSIZE_PARAMS (Win32 contract).
        let r = unsafe { &mut (*(lparam as *mut NCCALCSIZE_PARAMS)).rgrc[0] };
        r.left += 3;
        r.right -= 3;
        r.bottom -= 3;
        return 0;
    }
    // SAFETY: the system's own procedure, with the message as it came.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// Real (hidden, off-screen) windows: one framed as its styles say has its client at once;
/// one framed otherwise (0.5.2's frame on Windows 10 at 125 %) has it too, its window
/// made larger by what the client came back short.
#[test]
fn a_window_s_client_is_what_was_asked_whatever_its_frame() {
    for (n, (proc_, style, frame)) in [
        (
            DefWindowProcW as unsafe extern "system" fn(_, _, _, _) -> _,
            WS_POPUP | WS_BORDER,
            [2, 2],
        ),
        (three_px_frame, WS_POPUP, [6, 3]),
    ]
    .into_iter()
    .enumerate()
    {
        let class: Vec<u16> = format!("cdm-size-to-client-test-{n}\0")
            .encode_utf16()
            .collect();
        // SAFETY: a class of this test's, and a hidden window of it on this thread,
        // destroyed below; the strings are NUL-terminated; plain queries to it.
        unsafe {
            let mut wc: WNDCLASSW = zeroed();
            wc.lpfnWndProc = Some(proc_);
            wc.lpszClassName = class.as_ptr();
            RegisterClassW(&wc);
            let hwnd = CreateWindowExW(
                0,
                class.as_ptr(),
                class.as_ptr(),
                style,
                -20000,
                -20000,
                300,
                200,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            );
            assert!(!hwnd.is_null());
            size_to_client(hwnd, style, 0, [500, 240]);
            let (mut w, mut c): (RECT, RECT) = (zeroed(), zeroed());
            GetWindowRect(hwnd, &mut w);
            GetClientRect(hwnd, &mut c);
            assert_eq!([c.right, c.bottom], [500, 240], "{n}");
            assert_eq!(
                [w.right - w.left, w.bottom - w.top],
                [500 + frame[0], 240 + frame[1]],
                "{n}"
            );
            DestroyWindow(hwnd);
        }
    }
}

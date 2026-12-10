use super::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRectEx, CreateWindowExW, DestroyWindow, DispatchMessageW, GetClientRect,
    GetWindowRect, MINMAXINFO, MSG, PM_REMOVE, PeekMessageW, SWP_NOSIZE, SendMessageW,
    WM_GETMINMAXINFO, WS_BORDER, WS_CAPTION, WS_EX_APPWINDOW, WS_POPUP,
};

/// The styles winit gives the progress window (a caption, a sizing frame trimmed by us, a
/// system menu, Minimize; 0x14CE0000 less WS_VISIBLE) and the main window (Maximize too), and
/// their extended styles (a window edge, an app window: a taskbar button).
const WINIT_PROGRESS: u32 = 0x04CE_0000;
const WINIT_MAIN: u32 = 0x04CF_0000;
const WINIT_EX: u32 = 0x0004_0100;

/// The frame (left, top, right, bottom) the styles alone put round a client: what a reader
/// of the styles, rather than of the window's WM_NCCALCSIZE, takes for it.
fn styles_frame(style: u32, ex: u32) -> [i32; 4] {
    let mut rc: RECT = unsafe { zeroed() };
    // SAFETY: plain computation on a local rectangle.
    unsafe { AdjustWindowRectEx(&mut rc, style, 0, ex) };
    [-rc.left, -rc.top, rc.right, rc.bottom]
}

#[test]
fn a_drawn_title_bar_s_window_has_no_caption_style() {
    // The caption style the band came from (#208): 31 px above the client, by the styles.
    assert!(styles_frame(WINIT_PROGRESS, WINIT_EX)[1] > 20);
    let fixed = drawn_style(WINIT_PROGRESS, Drawn::Fixed);
    assert_eq!(fixed & WS_CAPTION, 0);
    assert_eq!(fixed & WS_THICKFRAME, 0);
    assert_ne!(fixed & WS_POPUP, 0);
    // The system menu and Minimize stay (Alt+Space, the taskbar's commands).
    assert_eq!(fixed & 0x000A_0000, 0x000A_0000);
    assert_eq!(styles_frame(fixed, drawn_ex_style(WINIT_EX)), [0, 0, 0, 0]);
    // Windows 10's (#620): the same with the system's 1 px border, the same on every side.
    let edged = drawn_style(WINIT_PROGRESS, Drawn::Edged);
    assert_eq!(edged & WS_CAPTION, WS_BORDER);
    assert_eq!(edged & WS_THICKFRAME, 0);
    assert_ne!(edged & WS_POPUP, 0);
    assert_eq!(edged & 0x000A_0000, 0x000A_0000);
    assert_eq!(styles_frame(edged, drawn_ex_style(WINIT_EX)), [1, 1, 1, 1]);
    // Resizable: the sizing frame, the same on every side (none taller at the top).
    let sizable = drawn_style(WINIT_MAIN, Drawn::Sizable);
    assert_eq!(sizable & WS_CAPTION, 0);
    assert_ne!(sizable & WS_THICKFRAME, 0);
    assert_eq!(sizable & 0x000B_0000, 0x000B_0000);
    let [l, t, r, b] = styles_frame(sizable, WINIT_EX);
    assert!(l > 0 && l == t && t == r && r == b, "{l} {t} {r} {b}");
    // Applied again (winit setting its own styles once more), nothing changes.
    assert_eq!(drawn_style(fixed, Drawn::Fixed), fixed);
    assert_eq!(drawn_style(edged, Drawn::Edged), edged);
    for kind in [Drawn::Fixed, Drawn::Edged, Drawn::Sizable] {
        assert_eq!(Drawn::of(kind.data()), kind);
    }
    assert_eq!(drawn_style(sizable, Drawn::Sizable), sizable);
    // IDM's dialog frame goes; the taskbar button stays.
    let ex = drawn_ex_style(WINIT_EX | WS_EX_DLGMODALFRAME);
    assert_eq!(ex & WS_EX_DLGMODALFRAME, 0);
    assert_ne!(ex & WS_EX_APPWINDOW, 0);
}

/// A real (hidden, off-screen) window with winit's styles, framed by caption_less: its client
/// is where its styles say, it keeps its styles when they are set again (winit does on every
/// change of its flags), its edges size it (resizable) or don't (fixed), and maximized it
/// fills its monitor's work area, not the whole monitor.
#[test]
fn caption_less_frames_a_real_window_as_its_styles_say() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{HTBOTTOMRIGHT, HTLEFT, HTTOP};
    for (n, (style, kind)) in [
        (WINIT_PROGRESS, Drawn::Fixed),
        (WINIT_PROGRESS, Drawn::Edged),
        (WINIT_MAIN, Drawn::Sizable),
    ]
    .into_iter()
    .enumerate()
    {
        let title = format!("mdm caption-less test {n} {}", std::process::id());
        let wide: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
        // A class of its own whose procedure is the system's (a STATIC control answers
        // every hit test as transparent).
        let class: Vec<u16> = "cdm-caption-less-test\0".encode_utf16().collect();
        // SAFETY: a class registered with the system's own procedure, and a hidden window
        // of it on this thread, destroyed below; the strings are NUL-terminated; plain
        // queries and messages to it.
        unsafe {
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                DefWindowProcW, RegisterClassW, WNDCLASSW,
            };
            let mut wc: WNDCLASSW = zeroed();
            wc.lpfnWndProc = Some(DefWindowProcW);
            wc.lpszClassName = class.as_ptr();
            // Registered once for both windows (the second call fails: already there).
            RegisterClassW(&wc);
            let hwnd = CreateWindowExW(
                WINIT_EX,
                class.as_ptr(),
                wide.as_ptr(),
                style,
                -20000,
                -20000,
                548,
                444,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            );
            assert!(!hwnd.is_null());
            caption_less(hwnd, kind);
            let st = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            assert_eq!(st, drawn_style(style, kind));
            // winit setting its caption style again: the subclass keeps ours.
            SetWindowLongPtrW(hwnd, GWL_STYLE, (st | WS_CAPTION) as isize);
            assert_eq!(GetWindowLongPtrW(hwnd, GWL_STYLE) as u32, st);
            // The client is where the styles alone put it: no reading of them can differ.
            let (mut w, mut c): (RECT, RECT) = (zeroed(), zeroed());
            GetWindowRect(hwnd, &mut w);
            GetClientRect(hwnd, &mut c);
            let mut at = windows_sys::Win32::Foundation::POINT { x: 0, y: 0 };
            windows_sys::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut at);
            let [l, t, r, b] = styles_frame(st, ex);
            // A resizable window has no frame of its own while it is not maximized: its client
            // is all of it (its edges are the client's rows). The styles' frame is what puts
            // it on the work area maximized.
            let sizable = kind == Drawn::Sizable;
            let [cl, ct, cr, cb] = if sizable { [0; 4] } else { [l, t, r, b] };
            assert_eq!([at.x - w.left, at.y - w.top], [cl, ct]);
            assert_eq!(
                [c.right, c.bottom],
                [w.right - w.left - cl - cr, w.bottom - w.top - ct - cb]
            );
            // Its edges: the system's sizing edges where it is resizable, else the client's
            // (the progress window keeps its size).
            let hit = |x: i32, y: i32| {
                SendMessageW(
                    hwnd,
                    WM_NCHITTEST,
                    0,
                    ((y as u16 as u32) << 16 | x as u16 as u32) as LPARAM,
                )
            };
            let mid = (w.top + w.bottom) / 2;
            assert_eq!(
                hit(w.left + 1, mid),
                if sizable { HTLEFT as LRESULT } else { HTCLIENT }
            );
            assert_eq!(
                hit((w.left + w.right) / 2, w.top + 1),
                if sizable { HTTOP as LRESULT } else { HTCLIENT }
            );
            assert_eq!(
                hit(w.right - 2, w.bottom - 2),
                if sizable {
                    HTBOTTOMRIGHT as LRESULT
                } else {
                    HTCLIENT
                }
            );
            // Resized, the client follows as the styles say.
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                0,
                0,
                700,
                500,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
            GetClientRect(hwnd, &mut c);
            assert_eq!([c.right, c.bottom], [700 - cl - cr, 500 - ct - cb]);
            // Minimizing, maximizing or restoring (#874): the caption style for the length of
            // the animation, and the window framed as without it, its client in place.
            animation_caption(hwnd, kind, true);
            let on = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
            assert_eq!(on, st | WS_CAPTION);
            // winit setting its own styles again: it stays while the animation lasts.
            SetWindowLongPtrW(hwnd, GWL_STYLE, st as isize);
            assert_eq!(GetWindowLongPtrW(hwnd, GWL_STYLE) as u32, on);
            let framed = |hwnd| {
                let (mut w, mut c): (RECT, RECT) = (zeroed(), zeroed());
                GetWindowRect(hwnd, &mut w);
                GetClientRect(hwnd, &mut c);
                let mut at = windows_sys::Win32::Foundation::POINT { x: 0, y: 0 };
                windows_sys::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut at);
                [
                    at.x - w.left,
                    at.y - w.top,
                    w.right - w.left - c.right,
                    w.bottom - w.top - c.bottom,
                ]
            };
            assert_eq!(framed(hwnd), [cl, ct, cl + cr, ct + cb]);
            // Maximized (asked, not done: that would show it): its monitor's work area, with
            // the caption style of the animation on as without it.
            if sizable {
                let mut info: MINMAXINFO = zeroed();
                SendMessageW(
                    hwnd,
                    WM_GETMINMAXINFO,
                    0,
                    &mut info as *mut MINMAXINFO as LPARAM,
                );
                // The work area with the sizing frame beyond its edges, from the monitor's
                // top left.
                use windows_sys::Win32::Graphics::Gdi::{
                    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
                };
                let mut mi: MONITORINFO = zeroed();
                mi.cbSize = size_of::<MONITORINFO>() as u32;
                GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut mi);
                let (wa, m) = (mi.rcWork, mi.rcMonitor);
                assert_eq!(
                    [info.ptMaxPosition.x, info.ptMaxPosition.y],
                    [wa.left - m.left - l, wa.top - m.top - t]
                );
                assert_eq!(
                    [info.ptMaxSize.x, info.ptMaxSize.y],
                    [wa.right - wa.left + l + r, wa.bottom - wa.top + t + b]
                );
            }
            // Moved or sized with it on (a window back from the taskbar): it goes once the
            // window has settled, by the message the window posts itself; nothing else moves.
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                -19990,
                -19990,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
            assert_eq!(GetWindowLongPtrW(hwnd, GWL_STYLE) as u32, on);
            assert_eq!(framed(hwnd), [cl, ct, cl + cr, ct + cb]);
            let mut msg: MSG = zeroed();
            while PeekMessageW(&mut msg, hwnd, 0, 0, PM_REMOVE) != 0 {
                DispatchMessageW(&msg);
            }
            assert_eq!(GetWindowLongPtrW(hwnd, GWL_STYLE) as u32, st);
            assert!(!animating(hwnd));
            assert_eq!(framed(hwnd), [cl, ct, cl + cr, ct + cb]);
            // Hidden (#874: into the tray, so Windows fades it out): the caption style from
            // the change's start, kept if winit sets its styles meanwhile, the frame
            // untouched, gone once it is hidden. Shown, or moved, nothing changes. (The
            // messages of the change, sent as the system sends them: the test window itself
            // never shows.)
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                SWP_HIDEWINDOW, SWP_SHOWWINDOW, WINDOWPOS, WM_WINDOWPOSCHANGED,
                WM_WINDOWPOSCHANGING,
            };
            for change in [SWP_HIDEWINDOW, SWP_SHOWWINDOW, 0] {
                let mut pos: WINDOWPOS = zeroed();
                pos.hwnd = hwnd;
                pos.flags = change | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
                let lp = &mut pos as *mut WINDOWPOS as LPARAM;
                SendMessageW(hwnd, WM_WINDOWPOSCHANGING, 0, lp);
                let during = if change == SWP_HIDEWINDOW {
                    st | WS_CAPTION
                } else {
                    st
                };
                assert_eq!(GetWindowLongPtrW(hwnd, GWL_STYLE) as u32, during);
                SetWindowLongPtrW(hwnd, GWL_STYLE, st as isize);
                assert_eq!(GetWindowLongPtrW(hwnd, GWL_STYLE) as u32, during);
                assert_eq!(framed(hwnd), [cl, ct, cl + cr, ct + cb]);
                SendMessageW(hwnd, WM_WINDOWPOSCHANGED, 0, lp);
                assert_eq!(GetWindowLongPtrW(hwnd, GWL_STYLE) as u32, st);
                assert!(!animating(hwnd) && !fading(hwnd));
                assert_eq!(framed(hwnd), [cl, ct, cl + cr, ct + cb]);
            }
            // Hidden while it sits minimized with the caption of its animation: it keeps
            // it (it goes once the window is back, as above).
            animation_caption(hwnd, kind, true);
            let mut pos: WINDOWPOS = zeroed();
            pos.hwnd = hwnd;
            pos.flags = SWP_HIDEWINDOW | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER;
            let lp = &mut pos as *mut WINDOWPOS as LPARAM;
            SendMessageW(hwnd, WM_WINDOWPOSCHANGING, 0, lp);
            SendMessageW(hwnd, WM_WINDOWPOSCHANGED, 0, lp);
            assert_eq!(GetWindowLongPtrW(hwnd, GWL_STYLE) as u32, st | WS_CAPTION);
            assert!(animating(hwnd));
            animation_caption(hwnd, kind, false);
            assert_eq!(GetWindowLongPtrW(hwnd, GWL_STYLE) as u32, st);
            DestroyWindow(hwnd);
        }
    }
}

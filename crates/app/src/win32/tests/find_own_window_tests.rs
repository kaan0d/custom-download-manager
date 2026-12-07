use super::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassW, WNDCLASSW,
};

/// Our windows are found by their whole title, however long (a progress window is named
/// after its file, #540), and never by a title that only starts the same.
#[test]
fn a_window_is_found_by_its_whole_title_however_long() {
    let class: Vec<u16> = "cdm-find-own-window-test\0".encode_utf16().collect();
    // SAFETY: a class registered with the system's own procedure, and hidden windows of it
    // on this thread, destroyed below; the strings are NUL-terminated.
    unsafe {
        let mut wc: WNDCLASSW = zeroed();
        wc.lpfnWndProc = Some(DefWindowProcW);
        wc.lpszClassName = class.as_ptr();
        RegisterClassW(&wc);
        let make = |title: &str| {
            let t: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
            let h = CreateWindowExW(
                0,
                class.as_ptr(),
                t.as_ptr(),
                0,
                -20000,
                -20000,
                100,
                100,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            );
            assert!(!h.is_null());
            h
        };
        for len in [40, 255, 256, 300, 1000] {
            let head = format!("mdm find test {} {len} ", std::process::id());
            let title = format!("{head}{}", "x".repeat(len - head.len()));
            assert_eq!(title.encode_utf16().count(), len);
            // One title longer by a unit, made first: found first, were it taken for ours.
            let longer = make(&format!("{title}x"));
            let window = make(&title);
            assert_eq!(find_own_window(&title), Some(window), "{len} units");
            DestroyWindow(window);
            assert_eq!(find_own_window(&title), None, "{len} units, gone");
            assert_eq!(find_own_window(&format!("{title}x")), Some(longer));
            DestroyWindow(longer);
        }
    }
}

/// #919: a window is given its title without isolates, and found by the title CDM knows it
/// by, isolates and all.
#[test]
fn a_window_titled_without_isolates_is_found() {
    let title = format!("71% {} {}", "mdm isolate test.zip", std::process::id());
    let given = title.clone();
    assert!(
        !given
            .chars()
            .any(|c| ('\u{2066}'..='\u{2069}').contains(&c))
    );
    let window = test_window(&given);
    assert_eq!(find_own_window(&title), Some(window));
    // SAFETY: the test's own window, made on this thread.
    unsafe { DestroyWindow(window) };
}

/// A hidden test window of this thread titled `title`, destroyed by the caller.
fn test_window(title: &str) -> HWND {
    let class: Vec<u16> = "cdm-find-own-window-test-2\0".encode_utf16().collect();
    let t: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
    // SAFETY: a class registered with the system's own procedure (again: a no-op), and a
    // hidden window of it on this thread; the strings are NUL-terminated.
    unsafe {
        let mut wc: WNDCLASSW = zeroed();
        wc.lpfnWndProc = Some(DefWindowProcW);
        wc.lpszClassName = class.as_ptr();
        RegisterClassW(&wc);
        let h = CreateWindowExW(
            0,
            class.as_ptr(),
            t.as_ptr(),
            0,
            -20000,
            -20000,
            100,
            100,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null(),
        );
        assert!(!h.is_null());
        h
    }
}

/// #583: looking for our window doesn't wait for another thread of this process whose window
/// isn't answering (busy, on a stalled disk): the titles are read without a message.
#[test]
fn a_busy_threads_window_does_not_hold_the_search() {
    let pid = std::process::id();
    let (made, window_made) = std::sync::mpsc::channel();
    let (release, released) = std::sync::mpsc::channel::<()>();
    let busy = std::thread::spawn(move || {
        let h = test_window(&format!("mdm busy window {pid}"));
        made.send(()).unwrap();
        // Busy: no message is taken until the test is done.
        let _ = released.recv();
        // SAFETY: the window made above, on this thread.
        unsafe { DestroyWindow(h) };
    });
    window_made.recv().unwrap();
    let (answer, answered) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = answer.send(find_own_window(&format!("mdm no such window {pid}")).is_some());
    });
    let got = answered.recv_timeout(std::time::Duration::from_secs(3));
    release.send(()).unwrap();
    busy.join().unwrap();
    assert_eq!(
        got,
        Ok(false),
        "the search waited for the busy thread's window"
    );
}

/// #633: DWM is asked for a window's caption once per change, not each time it's re-asserted.
#[test]
fn the_caption_goes_to_dwm_only_when_it_changes() {
    use std::sync::atomic::Ordering::Relaxed;
    let title = format!("mdm caption test {}", std::process::id());
    let h = test_window(&title);
    let calls = || CAPTION_DWM_CALLS.load(Relaxed);
    let before = calls();
    for _ in 0..50 {
        assert!(caption_dark(&title, true));
    }
    assert_eq!(calls() - before, 1, "dark, asked once");
    for _ in 0..50 {
        assert!(caption_dark(&title, false));
    }
    assert_eq!(calls() - before, 2, "light, once more");
    assert!(caption_dark(&title, true));
    assert_eq!(calls() - before, 3, "dark again");
    // SAFETY: the window made above, on this thread.
    unsafe { DestroyWindow(h) };
    assert!(!caption_dark(&title, true), "gone: not found");
    assert_eq!(calls() - before, 3);
}

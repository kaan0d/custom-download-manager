//! Dragging downloaded files out of CDM.

#[allow(unused_imports)]
use super::*;

/// A drag out (of Download complete or the list) is under way ([`drag_files_out`]): one at a
/// time, the mouse holds only one.
pub(super) static DRAGGING: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
/// When the last drag out ended.
pub(super) static DRAG_ENDED: std::sync::Mutex<Option<std::time::Instant>> =
    std::sync::Mutex::new(None);

/// A drag out is under way, or ended a moment ago. Its keys are its own: Escape cancels the
/// drag in OLE's loop, on the drag's thread, while the window (whose thread the keys go to)
/// sees them too, often after the drag already ended, and must not take Escape as Close.
pub fn dragging_out() -> bool {
    use std::sync::atomic::Ordering;
    DRAGGING.load(Ordering::Acquire)
        || DRAG_ENDED
            .lock()
            .ok()
            .and_then(|t| *t)
            .is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(500))
}

/// Start dragging `files` out of our window (to Explorer, a mail, a chat, a player…): from
/// Download complete's grip, as IDM's, or from the download list's rows (#1210). The drag is the
/// shell's own for the files, as Explorer's is (its preview, its formats). The window is the one
/// holding the mouse (the button is down on it: winit captured the mouse for it), so it is the
/// right one when several show the same title; else our window titled `title`, given in the
/// interface language, as it shows. The files are looked for on the drag's thread (#743): those
/// that aren't there are left out, and with none there is no drag.
///
/// The drop target decides what the drag does (#869): CDM offers a move, a copy and a link, so
/// Explorer applies its own rules, as for files dragged in Explorer: moved on the same drive or
/// with Shift, copied to another drive or with Ctrl, a shortcut with Alt. A move is followed:
/// `followed` is told, for each file moved (as it was given), where it went (from the shell's
/// change notifications), or that it went where CDM can't learn; a copy, a link or a cancelled
/// drag tell nothing. It may come long after the drop (a move to another drive copies first),
/// from the drag's thread. CDM never deletes a file itself, even for a target that asks the
/// source to (a move it doesn't optimize): the file stays, so nothing is lost.
///
/// The drag runs on a thread of its own (#561): OLE's drag loop lasts as long as the button is
/// held, and each step calls the program under the pointer (its drop target, in its own process),
/// so on the window thread a busy or hung target, or a target that copies the file before it
/// answers the drop, froze every window until it answered. That thread shares the window
/// thread's input ([`with_shared_input`]): OLE reads the held button and takes the mouse from
/// there, as it did from the window thread.
pub fn drag_files_out(
    title: &str,
    files: Vec<std::path::PathBuf>,
    followed: impl FnMut(std::path::PathBuf, crate::dialogs::DraggedOut) + Send + 'static,
) -> Result<(), String> {
    use std::sync::atomic::Ordering;
    let hwnd = own_capture()
        .or_else(|| find_own_window(title))
        .ok_or("window not found")? as isize;
    if DRAGGING.swap(true, Ordering::AcqRel) {
        return Ok(());
    }
    let started = with_shared_input("drag out", move |shared| {
        if !shared {
            tracing::warn!("drag out: the window's input isn't shared");
        }
        // Looked for here, beside the window (#743): a drive slow to answer doesn't hold it.
        let there: Vec<_> = files.into_iter().filter(|f| f.exists()).collect();
        let result = if there.is_empty() {
            Ok(None)
        } else {
            dragout::drag(hwnd as HWND, &there)
        };
        if let Ok(mut t) = DRAG_ENDED.lock() {
            *t = Some(std::time::Instant::now());
        }
        DRAGGING.store(false, Ordering::Release);
        // OLE's drag loop took the button's release, so the window never saw it: without it
        // the next press on the grip only ended the drag the window still thought was on, and
        // the grip worked every other time.
        release_button(hwnd as HWND);
        let dropped = result.unwrap_or_else(|e| {
            tracing::warn!("drag out: {e}");
            None
        });
        // Once the window's input is given back: what became of the files.
        move || {
            if let Some(dropped) = dropped {
                dropped.follow(followed);
            }
        }
    });
    if started.is_err() {
        DRAGGING.store(false, Ordering::Release);
    }
    started
}

/// A drag out of ours is over our own windows' drop target now: it refuses it (#1210), so a
/// download's file dropped back on CDM isn't taken for a list of links or a torrent to add.
pub(super) fn own_drag_over_us() -> bool {
    DRAGGING.load(std::sync::atomic::Ordering::Acquire)
}

/// Tell `hwnd` the left button is up, at the pointer, as Windows would have done had OLE's
/// drag loop not taken the release. A move first: the pointer left the window during the drag,
/// and a release with no pointer position is dropped before it reaches the interface.
pub(super) fn release_button(hwnd: HWND) {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
    // The left button's flag in a mouse message's wParam (MK_LBUTTON, winuser.h).
    const MK_LBUTTON: usize = 0x0001;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetCursorPos, PostMessageW, WM_LBUTTONUP, WM_MOUSEMOVE,
    };
    let mut pt = POINT { x: 0, y: 0 };
    // SAFETY: reads into a local; `hwnd` is our own window (a closed one fails harmlessly).
    unsafe {
        GetCursorPos(&mut pt);
        ScreenToClient(hwnd, &mut pt);
    }
    let lparam = (((pt.y as u16 as u32) << 16) | pt.x as u16 as u32) as isize;
    // SAFETY: messages posted to our own window.
    unsafe {
        PostMessageW(hwnd, WM_MOUSEMOVE, MK_LBUTTON, lparam);
        PostMessageW(hwnd, WM_LBUTTONUP, 0, lparam);
    }
}

/// Run `work` on a new thread named `name`, with OLE (a single-threaded apartment) and the
/// calling thread's input state: the keys and mouse buttons held, the mouse capture and the
/// focus (AttachThreadInput), as a modal loop like OLE's drag needs when the button went down in
/// the caller's window. `work` is told whether the input is shared. Returns at once; the input
/// is detached when `work` ends, then what `work` returned runs (still with OLE: the drag's
/// follow-up), and OLE is closed. The caller has a message queue (a window thread).
pub(super) fn with_shared_input<A: FnOnce()>(
    name: &str,
    work: impl FnOnce(bool) -> A + Send + 'static,
) -> Result<(), String> {
    use windows_sys::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows_sys::Win32::UI::WindowsAndMessaging::{MSG, PM_NOREMOVE, PeekMessageW};
    #[link(name = "ole32")]
    unsafe extern "system" {
        fn OleInitialize(reserved: *mut c_void) -> i32;
        fn OleUninitialize();
    }
    // SAFETY: a plain query.
    let caller = unsafe { GetCurrentThreadId() };
    std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(move || {
            // SAFETY: OLE for this new thread, closed below on the same thread when it took.
            let ole = unsafe { OleInitialize(std::ptr::null_mut()) } >= 0;
            // A thread is given its message queue by its first window call, and only threads
            // with one can share input: a look at the (empty) queue makes it.
            // SAFETY: a read into a local MSG; nothing is removed.
            let mut msg: MSG = unsafe { zeroed() };
            unsafe { PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_NOREMOVE) };
            // SAFETY: plain calls with two live threads of this process; undone below.
            let me = unsafe { GetCurrentThreadId() };
            let attached = unsafe { AttachThreadInput(me, caller, 1) } != 0;
            let after = work(attached);
            if attached {
                // SAFETY: as above.
                unsafe { AttachThreadInput(me, caller, 0) };
            }
            after();
            if ole {
                // SAFETY: matches the OleInitialize above, on this thread.
                unsafe { OleUninitialize() };
            }
        })
        .map(drop)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
#[path = "tests/drag_thread_tests.rs"]
pub(super) mod drag_thread_tests;

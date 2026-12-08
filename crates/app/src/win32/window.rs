//! Finding CDM's own windows, winit's event target off the screens, the session's end and coming to the front.

#[allow(unused_imports)]
use super::*;

pub(super) struct Find {
    pid: u32,
    title: Vec<u16>,
    /// Where each window's title is read: as long as the title looked for, one more unit and the
    /// NUL, so a longer title reads longer, never the same. A fixed 256 units cut every title to
    /// 255, and a window named after a long file was never found (#540).
    buf: Vec<u16>,
    found: HWND,
}

pub(super) unsafe extern "system" fn enum_cb(
    hwnd: HWND,
    lparam: LPARAM,
) -> windows_sys::core::BOOL {
    // SAFETY: lparam is the &mut Find passed to EnumWindows below, alive for the call.
    let f = unsafe { &mut *(lparam as *mut Find) };
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    if pid != f.pid {
        return 1;
    }
    // The title as the window keeps it, read without a message: GetWindowTextW sends WM_GETTEXT
    // to a window of this process, and one whose thread is busy (on a stalled disk: the file
    // icons' COM window) held the window's thread until it answered (#583).
    // SAFETY: InternalGetWindowText writes at most buf.len() units, the NUL included.
    let n = unsafe { InternalGetWindowText(hwnd, f.buf.as_mut_ptr(), f.buf.len() as i32) };
    if n > 0 && f.buf[..n as usize] == f.title[..] {
        f.found = hwnd;
        return 0;
    }
    1
}

/// The window of this thread that holds the mouse capture (a button is down in it), if any.
pub(super) fn own_capture() -> Option<HWND> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetCapture;
    // SAFETY: a plain query; GetCapture only sees this thread's windows.
    let h = unsafe { GetCapture() };
    (!h.is_null()).then_some(h)
}

/// The main window of this run, once it exists ([`set_main_window`]). 0: not known yet.
pub(super) static MAIN_WINDOW: std::sync::atomic::AtomicIsize =
    std::sync::atomic::AtomicIsize::new(0);

/// Whether the main window is in front: no visible window of another program covers any part
/// of it from above. A tray click asks (#520): the click itself takes the focus first, and with
/// the icon under the taskbar's ^ the focus went to the flyout well before, so focus alone
/// can't tell. The taskbar and its flyout, always on top, don't count, nor do hidden, minimized
/// or cloaked windows (another virtual desktop, a suspended app) or this program's own (its
/// dialogs over it). None: the main window isn't known yet.
pub fn main_window_in_front() -> Option<bool> {
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GW_HWNDPREV, GetWindow, GetWindowRect, IsIconic, IsWindowVisible, WS_EX_TOPMOST,
    };
    let main = MAIN_WINDOW.load(std::sync::atomic::Ordering::Relaxed) as HWND;
    if main.is_null() {
        return None;
    }
    let rect = |h: HWND| {
        let mut r = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        // SAFETY: a read into a local; a gone window fails harmlessly.
        (unsafe { GetWindowRect(h, &mut r) } != 0 && r.right > r.left && r.bottom > r.top)
            .then_some(r)
    };
    let m = rect(main)?;
    // SAFETY: plain queries about windows, walking the z-order up from ours.
    let me = unsafe { GetCurrentProcessId() };
    let mut h = unsafe { GetWindow(main, GW_HWNDPREV) };
    // A bound, in case windows come and go under the walk.
    for _ in 0..4096 {
        if h.is_null() {
            break;
        }
        let mut pid = 0;
        // SAFETY: as above.
        let (visible, topmost) = unsafe {
            GetWindowThreadProcessId(h, &mut pid);
            (
                IsWindowVisible(h) != 0 && IsIconic(h) == 0,
                GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0,
            )
        };
        if visible && !topmost && pid != me {
            let mut cloaked: u32 = 0;
            // SAFETY: a u32 read into a local of that size.
            let known = unsafe {
                DwmGetWindowAttribute(
                    h,
                    DWMWA_CLOAKED as _,
                    (&mut cloaked as *mut u32).cast(),
                    std::mem::size_of::<u32>() as u32,
                )
            } >= 0;
            if !(known && cloaked != 0)
                && let Some(r) = rect(h)
                && r.left < m.right
                && m.left < r.right
                && r.top < m.bottom
                && m.top < r.bottom
            {
                return Some(false);
            }
        }
        // SAFETY: as above.
        h = unsafe { GetWindow(h, GW_HWNDPREV) };
    }
    Some(true)
}

/// Remember the window the app was made for: the one that stays. A way of drawing that fails
/// (Direct3D with no usable adapter, renderer.rs) leaves its own window behind under the same
/// title until the event loop next runs, and a dialog owned by that window goes down with it
/// (#337).
pub fn set_main_window(cc: &eframe::CreationContext<'_>) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    if let Ok(RawWindowHandle::Win32(h)) = cc.window_handle().map(|h| h.as_raw()) {
        MAIN_WINDOW.store(h.hwnd.get(), std::sync::atomic::Ordering::Relaxed);
    }
}

// ---- winit's own window, made off the screens -------------------------------------------------

/// The class of the window winit makes with its event loop, one per loop: posted wake-ups,
/// device and display changes, and the WM_PAINT it runs a resize's frames from. winit makes it
/// at 0,0 and then gives it `WS_VISIBLE | WS_POPUP` (it has to be visible to get WM_PAINT): never
/// drawn (layered, with nothing given to draw) and clicks go through it, but a shown window, 6×6
/// px at the top left of the main screen, for every program that lists windows (an agent's or a
/// screen reader's, a recorder's window picker). An off-screen test copy (CDM_OFFSCREEN) showed it
/// there, on the screen of the person at the computer, while its own windows were far off.
pub(super) const EVENT_TARGET_CLASS: &str = "Winit Thread Event Target";

/// Where that window is made instead ([`EventTargetOffScreen`]): far off every screen, in normal
/// runs as in off-screen ones (no program of CDM's ever needs it on a screen).
pub(super) const EVENT_TARGET_AT: [i32; 2] = [-32000, -32000];

thread_local! {
    /// The CBT hook of [`EventTargetOffScreen`] on this thread, while it is installed.
    pub(super) static CBT_HOOK: std::cell::Cell<windows_sys::Win32::UI::WindowsAndMessaging::HHOOK> =
        const { std::cell::Cell::new(std::ptr::null_mut()) };
}

/// While it lives, the window winit makes for its event loop on this thread
/// ([`EVENT_TARGET_CLASS`]) is made at [`EVENT_TARGET_AT`], off the screens, before it exists
/// anywhere: a CBT hook on this thread only changes its place in its CREATESTRUCT, and goes as
/// soon as that window is made (or with the guard). Held around eframe's start
/// (renderer::run), which makes the event loop on this thread; every other window is left as it
/// is made.
pub struct EventTargetOffScreen(());

impl EventTargetOffScreen {
    pub fn install() -> Self {
        use windows_sys::Win32::System::Threading::GetCurrentThreadId;
        use windows_sys::Win32::UI::WindowsAndMessaging::{SetWindowsHookExW, WH_CBT};
        unhook_cbt();
        // SAFETY: a hook on this thread only (no module: our own procedure, in this process),
        // whose procedure lives as long as the program; removed by `unhook_cbt`.
        let hook = unsafe {
            SetWindowsHookExW(
                WH_CBT,
                Some(event_target_cbt),
                std::ptr::null_mut(),
                GetCurrentThreadId(),
            )
        };
        if hook.is_null() {
            tracing::warn!(
                "winit's event loop window may be made on the screen: {}",
                std::io::Error::last_os_error()
            );
        }
        CBT_HOOK.with(|h| h.set(hook));
        EventTargetOffScreen(())
    }
}

impl Drop for EventTargetOffScreen {
    fn drop(&mut self) {
        unhook_cbt();
    }
}

pub(super) fn unhook_cbt() {
    use windows_sys::Win32::UI::WindowsAndMessaging::UnhookWindowsHookEx;
    let hook = CBT_HOOK.with(|h| h.replace(std::ptr::null_mut()));
    if !hook.is_null() {
        // SAFETY: the hook this thread installed and hasn't removed yet (taken out above).
        unsafe { UnhookWindowsHookEx(hook) };
    }
}

/// Whether `class` (a window's class as CreateWindowExW was given it: a string, or an atom in
/// its low 16 bits) is [`EVENT_TARGET_CLASS`].
///
/// # Safety
/// `class` is an atom, or a NUL-terminated UTF-16 string.
pub(super) unsafe fn is_event_target_class(class: *const u16) -> bool {
    if (class as usize) >> 16 == 0 {
        return false;
    }
    // Read no further than the name and its NUL: a shorter string ends at its own NUL first.
    for (i, w) in EVENT_TARGET_CLASS.encode_utf16().chain([0]).enumerate() {
        // SAFETY: (the caller's) a NUL-terminated string, read up to its NUL at most.
        if unsafe { *class.add(i) } != w {
            return false;
        }
    }
    true
}

/// [`EventTargetOffScreen`]'s hook: winit's window made at [`EVENT_TARGET_AT`], then the hook
/// removed. Everything else goes on as it came.
pub(super) unsafe extern "system" fn event_target_cbt(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CBT_CREATEWNDW, CallNextHookEx, HCBT_CREATEWND,
    };
    let mut made = false;
    if code == HCBT_CREATEWND as i32 {
        // SAFETY: for HCBT_CREATEWND, lparam is the CBT_CREATEWNDW of the window being made, and
        // its CREATESTRUCTW may be changed by the hook (the system makes the window from it).
        unsafe {
            let cw = lparam as *const CBT_CREATEWNDW;
            if let Some(cs) = cw.as_ref().and_then(|cw| cw.lpcs.as_mut())
                && is_event_target_class(cs.lpszClass)
            {
                cs.x = EVENT_TARGET_AT[0];
                cs.y = EVENT_TARGET_AT[1];
                made = true;
            }
        }
    }
    // SAFETY: the hook chain's own arguments, passed on (the first is ignored).
    let next = unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) };
    if made {
        unhook_cbt();
    }
    next
}

#[cfg(test)]
#[path = "tests/event_target_tests.rs"]
pub(super) mod event_target_tests;

// ---- The session's end (shut down, restart, sign out; an installer closing CDM) ---------------

/// Why the session ends, as WM_QUERYENDSESSION and WM_ENDSESSION say (their lParam).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionEnd {
    /// The computer shuts down or restarts.
    ShutDown,
    /// The user signs out.
    SignOut,
    /// A program closes CDM through the Restart Manager (an installer replacing its files).
    Closed,
}

impl SessionEnd {
    fn of(lparam: LPARAM) -> SessionEnd {
        use windows_sys::Win32::UI::WindowsAndMessaging::{ENDSESSION_CLOSEAPP, ENDSESSION_LOGOFF};
        let flags = lparam as u32;
        if flags & ENDSESSION_CLOSEAPP != 0 {
            SessionEnd::Closed
        } else if flags & ENDSESSION_LOGOFF != 0 {
            SessionEnd::SignOut
        } else {
            SessionEnd::ShutDown
        }
    }
}

/// The subclass that hears the session's end on the main window.
pub(super) const SESSION_SUBCLASS: usize = 0x5e5;

/// What the session's end runs ([`on_session_end`]).
pub(super) type OnSessionEnd = Box<dyn FnOnce(SessionEnd)>;

thread_local! {
    /// Taken when the session's end comes.
    pub(super) static SESSION_END: std::cell::RefCell<Option<OnSessionEnd>> =
        const { std::cell::RefCell::new(None) };
}

/// At the session's end, run `end` on the window's thread before Windows is answered: Windows may
/// end the process as soon as WM_ENDSESSION returns, so whatever must be saved is saved in it.
/// Heard on the main window ([`set_main_window`]; call this after it, on its thread): Windows
/// asks every top-level window, hidden in the tray or not. winit answers neither message itself.
pub fn on_session_end(end: impl FnOnce(SessionEnd) + 'static) {
    let hwnd = MAIN_WINDOW.load(std::sync::atomic::Ordering::Relaxed);
    if hwnd == 0 {
        tracing::warn!("the session's end isn't heard: no main window");
        return;
    }
    // SAFETY: the main window, made on this thread (eframe's creator runs on it).
    unsafe { watch_session_end(hwnd as HWND, Box::new(end)) };
}

/// # Safety
/// `hwnd` is a window of this thread.
pub(super) unsafe fn watch_session_end(hwnd: HWND, end: OnSessionEnd) {
    SESSION_END.with(|s| *s.borrow_mut() = Some(end));
    // SAFETY: (the caller's) our own window; the proc lives as long as the program.
    unsafe { SetWindowSubclass(hwnd, Some(session_proc), SESSION_SUBCLASS, 0) };
}

/// CDM never holds the session up: nothing it does then needs the user (a download stops where
/// it is and resumes at the next start), so it answers yes at once and does its saving when the
/// end is certain (WM_ENDSESSION), not when another program could still cancel it.
pub(super) unsafe extern "system" fn session_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    use windows_sys::Win32::UI::WindowsAndMessaging::{WM_ENDSESSION, WM_QUERYENDSESSION};
    match msg {
        WM_QUERYENDSESSION => {
            let why = SessionEnd::of(lparam);
            tracing::info!("Windows asks whether the session may end ({why:?}): yes");
            return 1;
        }
        WM_ENDSESSION if wparam != 0 => {
            let why = SessionEnd::of(lparam);
            tracing::info!("the session ends ({why:?})");
            let end = SESSION_END.with(|s| s.try_borrow_mut().ok().and_then(|mut s| s.take()));
            if let Some(end) = end {
                end(why);
            }
            return 0;
        }
        WM_ENDSESSION => {
            tracing::info!("the session goes on (another program kept it, or it was cancelled)");
            return 0;
        }
        _ => {}
    }
    // SAFETY: the subclass's own arguments, passed on.
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

#[cfg(test)]
#[path = "tests/session_end_tests.rs"]
pub(super) mod session_end_tests;

/// The system's double-click time (Control Panel → Mouse): a tray icon's double click is two
/// clicks within it (#1365).
pub fn double_click_time() -> std::time::Duration {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime;
    // SAFETY: a plain query with no arguments.
    std::time::Duration::from_millis(u64::from(unsafe { GetDoubleClickTime() }))
}

/// This process's top-level window with exactly `title`; the main window by its handle.
pub(crate) fn find_own_window(title: &str) -> Option<HWND> {
    let known = MAIN_WINDOW.load(std::sync::atomic::Ordering::Relaxed);
    own_window(
        title,
        (title == crate::MAIN_TITLE && known != 0).then_some(known as HWND),
    )
}

/// `known` while that window exists, else the top-level window of this process titled `title`.
pub(super) fn own_window(title: &str, known: Option<HWND>) -> Option<HWND> {
    use windows_sys::Win32::UI::WindowsAndMessaging::IsWindow;
    // SAFETY: a plain query; any value is accepted as the handle.
    if let Some(h) = known.filter(|h| unsafe { IsWindow(*h) } != 0) {
        return Some(h);
    }
    // As the window was given it (dialogs.rs, progress.rs): without isolates (#919).
    let title: Vec<u16> = title.encode_utf16().collect();
    let mut f = Find {
        pid: unsafe { GetCurrentProcessId() },
        buf: vec![0; title.len() + 2],
        title,
        found: std::ptr::null_mut(),
    };
    unsafe { EnumWindows(Some(enum_cb), &mut f as *mut Find as LPARAM) };
    (!f.found.is_null()).then_some(f.found)
}

/// Off-screen test runs (CDM_OFFSCREEN=1): every top-level window of ours gets WS_EX_NOACTIVATE,
/// so Windows never makes it the foreground window, whatever asks (a click, a dialog coming to
/// the front, an accessibility client): the user's keystrokes stay in their own window while
/// tests run. UI Automation still works on them (Select, Invoke, Toggle need no activation).
/// Cheap: only our own windows are touched, once each.
pub fn keep_from_foreground() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowThreadProcessId, IsWindowVisible, WS_EX_NOACTIVATE,
    };
    unsafe extern "system" fn cb(hwnd: HWND, lparam: LPARAM) -> windows_sys::core::BOOL {
        let pid = lparam as u32;
        let mut owner = 0u32;
        // SAFETY: plain queries and a style change on a window of this process.
        unsafe {
            GetWindowThreadProcessId(hwnd, &mut owner);
            if owner == pid && IsWindowVisible(hwnd) != 0 {
                let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
                if ex & WS_EX_NOACTIVATE == 0 {
                    SetWindowLongPtrW(hwnd, GWL_EXSTYLE, (ex | WS_EX_NOACTIVATE) as isize);
                }
            }
        }
        1
    }
    // SAFETY: the callback only reads its pid from lparam.
    unsafe {
        EnumWindows(Some(cb), GetCurrentProcessId() as LPARAM);
    }
}

/// Our window titled `title`, just shown (dialogs::keep_theme), in front of the other programs'
/// windows if Windows didn't make it the foreground window (#208). Windows gives a program the
/// foreground only when it may take it (the user's click is in it, or the browser's native host
/// passed its right on, `AllowSetForegroundWindow`, which the user's next input elsewhere ends).
/// Refused, the window is placed under the program in front, just above our own windows, and
/// stays there: `HWND_TOP` and `BringWindowToTop` don't move it either. So a window opened at the
/// browser's request (Download File Info, a progress window) could open behind the browser. A
/// round trip through topmost puts it above every window that isn't topmost, as Download
/// complete is (#77), without taking the keyboard from the program being typed in (a click on
/// it does). None while it isn't shown yet (ask again in the next frame); else whether it was
/// lifted.
pub fn come_forward(title: &str) -> Option<bool> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, IsIconic, IsWindowVisible, WS_EX_TOPMOST,
    };
    let hwnd = find_own_window(title)?;
    // SAFETY: plain queries about our own window.
    let (visible, foreground, topmost, minimized) = unsafe {
        (
            IsWindowVisible(hwnd) != 0,
            GetForegroundWindow() == hwnd,
            GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0,
            IsIconic(hwnd) != 0,
        )
    };
    if !visible {
        return None;
    }
    let lift = lifted_when_shown(foreground, topmost, minimized);
    if lift {
        // SAFETY: our own window, on its thread.
        unsafe { above_others(hwnd) };
    }
    Some(lift)
}

/// Whether the window in front (the one the keyboard goes to) is the main window or one of the
/// dialogs it owns: the user is working in the main window. Not another program's window, nor
/// a window of ours that stands on its own (a progress window, a dialog opened over the browser).
pub fn main_in_front() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GW_OWNER, GetForegroundWindow, GetWindow};
    let Some(main) = find_own_window(crate::MAIN_TITLE) else {
        return false;
    };
    // SAFETY: plain queries; any handle, or none, is accepted.
    let mut hwnd = unsafe { GetForegroundWindow() };
    // A dialog's question is owned by the main window too: a short chain.
    for _ in 0..4 {
        if hwnd.is_null() {
            return false;
        }
        if hwnd == main {
            return true;
        }
        // SAFETY: as above.
        hwnd = unsafe { GetWindow(hwnd, GW_OWNER) };
    }
    false
}

/// Whether our window titled `title` exists and is not on the screen: hidden and not minimized
/// (a window whose owner is minimized counts: Windows hides it with its owner).
pub fn window_hidden(title: &str) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{IsIconic, IsWindowVisible};
    // SAFETY: plain queries about our own window.
    find_own_window(title).is_some_and(|h| unsafe { IsWindowVisible(h) == 0 && IsIconic(h) == 0 })
}

/// Whether our dialog titled `title` is owned by the main window: one opened from it (its Help
/// menu, a toolbar button), as IDM's dialogs are. Ask while the dialog still exists (its closing
/// pass, #1852).
pub fn owned_by_main_window(title: &str) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GW_OWNER, GetWindow};
    let (Some(dialog), Some(main)) = (find_own_window(title), find_own_window(crate::MAIN_TITLE))
    else {
        return false;
    };
    // SAFETY: plain queries about our own windows.
    unsafe { GetWindow(dialog, GW_OWNER) == main }
}

/// Whether the main window should come back to the front now (#1852): it is on the screen
/// (neither hidden nor minimized) and the window in front is one of ours (a dialog closing) or
/// the shell (the taskbar or the desktop). Windows leaves the focus on the taskbar when a dialog
/// activated from its button closes, and the main window behind it never takes it back. False
/// while another program is in front: its window stays the person's.
pub fn main_should_come_back() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetClassNameW, GetForegroundWindow, IsIconic, IsWindowVisible,
    };
    let Some(main) = find_own_window(crate::MAIN_TITLE) else {
        return false;
    };
    // SAFETY: plain queries about any window; the class name is a local.
    unsafe {
        if IsWindowVisible(main) == 0 || IsIconic(main) != 0 {
            return false;
        }
        let front = GetForegroundWindow();
        if front.is_null() || front == main {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(front, &mut pid);
        if pid == GetCurrentProcessId() {
            return true;
        }
        let mut class = [0u16; 32];
        let n = GetClassNameW(front, class.as_mut_ptr(), class.len() as i32);
        let class = String::from_utf16_lossy(&class[..n.max(0) as usize]);
        matches!(
            class.as_str(),
            "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "Progman" | "WorkerW"
        )
    }
}

/// Our window titled `title` shown (it was hidden behind winit's back), not activated, and above
/// the other programs' windows ([`come_forward`]) unless off-screen.
pub fn show_hidden(title: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SW_SHOWNOACTIVATE, ShowWindow};
    if let Some(h) = find_own_window(title) {
        // SAFETY: our own window, on its thread.
        unsafe { ShowWindow(h, SW_SHOWNOACTIVATE) };
        if !crate::offscreen() {
            come_forward(title);
        }
    }
}

/// Whether a window just shown goes above the others ([`come_forward`]): it isn't the foreground
/// window, isn't minimized, and isn't topmost already (a question, a notice: lifting it would
/// end its topmost).
pub(super) fn lifted_when_shown(foreground: bool, topmost: bool, minimized: bool) -> bool {
    !foreground && !topmost && !minimized
}

/// Window `hwnd` above every window that isn't topmost, not activated, nothing else changed (its
/// size, place, frame and styles; its owner stays where it is).
///
/// # Safety
/// `hwnd` is a window of this thread.
pub(super) unsafe fn above_others(hwnd: HWND) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOOWNERZORDER, SWP_NOSIZE,
    };
    let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
    // SAFETY: (the caller's) our own window; z-order changes only.
    unsafe {
        SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, flags);
        SetWindowPos(hwnd, HWND_NOTOPMOST, 0, 0, 0, 0, flags);
    }
}

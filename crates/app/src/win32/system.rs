//! The system's state: the app mode, screens, the pointer, idle time, and pop-ups that wait while a full-screen app or the locked screen is on.

#[allow(unused_imports)]
use super::*;

/// The key of Windows' "Choose your app mode" (`AppsUseLightTheme`), under HKEY_CURRENT_USER.
/// For tests, `CDM_PERSONALIZE_KEY` names another key to read it from (and to watch), so a check
/// can switch the mode CDM sees without touching the system's.
pub(super) fn personalize_key() -> String {
    std::env::var("CDM_PERSONALIZE_KEY")
        .ok()
        .filter(|k| !k.trim().is_empty())
        .unwrap_or_else(|| r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize".into())
}

/// Windows' "Choose your app mode": true when apps should be dark (`AppsUseLightTheme` = 0).
/// Missing value (older Windows): light. A registry read, which can wait for seconds (#719): for
/// a thread other than the window's (`lookwatch`).
pub fn apps_use_dark() -> bool {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    let key: Vec<u16> = personalize_key().encode_utf16().chain([0]).collect();
    let name: Vec<u16> = "AppsUseLightTheme\0".encode_utf16().collect();
    let mut value: u32 = 1;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: plain registry read into a u32 of the stated size.
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            &mut value as *mut u32 as *mut c_void,
            &mut size,
        )
    };
    rc == 0 && value == 0
}

/// Waits for a change to what the theme follows in the registry (#719): the app mode
/// ([`personalize_key`]), the accent colour, high contrast and the system colours, each key
/// watched with `RegNotifyChangeKeyValue`. Opened, armed and waited on by `lookwatch`'s thread,
/// never the window's: those calls can wait as long as a read.
pub struct LookKeys {
    /// The keys open for watching and the event each signals (HKEYs and HANDLEs, kept as numbers
    /// so the watcher can be moved to its thread).
    keys: Vec<(isize, isize)>,
    /// Their notifications are registered (each fires once, and is registered again then).
    armed: bool,
}

impl LookKeys {
    /// The keys that exist (the accent's is missing on older Windows).
    pub fn open() -> Self {
        use windows_sys::Win32::System::Registry::{
            HKEY, HKEY_CURRENT_USER, KEY_NOTIFY, RegCloseKey, RegOpenKeyExW,
        };
        use windows_sys::Win32::System::Threading::CreateEventW;
        let paths = [
            personalize_key(),
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent".into(),
            r"Control Panel\Accessibility\HighContrast".into(),
            r"Control Panel\Colors".into(),
        ];
        let keys = paths
            .iter()
            .filter_map(|p| {
                let wide: Vec<u16> = p.encode_utf16().chain([0]).collect();
                let mut h: HKEY = std::ptr::null_mut();
                // SAFETY: opens a key into `h`, closed in Drop (or below).
                let rc = unsafe {
                    RegOpenKeyExW(HKEY_CURRENT_USER, wide.as_ptr(), 0, KEY_NOTIFY, &mut h)
                };
                if rc != 0 {
                    return None;
                }
                // SAFETY: an unnamed auto-reset event, not signalled; closed in Drop.
                let event = unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) };
                if event.is_null() {
                    // SAFETY: the key just opened, closed once.
                    unsafe { RegCloseKey(h) };
                    return None;
                }
                Some((h as isize, event as isize))
            })
            .collect();
        LookKeys { keys, armed: false }
    }

    /// Wait until one of the keys changed, or `limit` passed (what the keys miss is read then).
    pub fn wait(&mut self, limit: std::time::Duration) {
        use windows_sys::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
        use windows_sys::Win32::System::Registry::{
            REG_NOTIFY_CHANGE_LAST_SET, REG_NOTIFY_THREAD_AGNOSTIC, RegNotifyChangeKeyValue,
        };
        use windows_sys::Win32::System::Threading::WaitForMultipleObjects;
        if self.keys.is_empty() {
            std::thread::sleep(limit);
            return;
        }
        let arm = |(key, event): (isize, isize)| {
            // SAFETY: an open key and its event; the notification is asynchronous, fires once and
            // ends when the key is closed.
            unsafe {
                RegNotifyChangeKeyValue(
                    key as _,
                    0,
                    REG_NOTIFY_CHANGE_LAST_SET | REG_NOTIFY_THREAD_AGNOSTIC,
                    event as _,
                    1,
                )
            };
        };
        if !self.armed {
            self.keys.iter().copied().for_each(arm);
            self.armed = true;
        }
        let events: Vec<HANDLE> = self.keys.iter().map(|&(_, e)| e as HANDLE).collect();
        let ms = limit.as_millis().min(u128::from(u32::MAX - 1)) as u32;
        // SAFETY: our own events, as many as the count says.
        let rc = unsafe { WaitForMultipleObjects(events.len() as u32, events.as_ptr(), 0, ms) };
        let fired = rc.wrapping_sub(WAIT_OBJECT_0) as usize;
        if let Some(&k) = self.keys.get(fired) {
            // Registered again before the read that follows, so a change during it is seen too.
            arm(k);
        }
    }
}

impl Drop for LookKeys {
    fn drop(&mut self) {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Registry::RegCloseKey;
        for &(key, event) in &self.keys {
            // SAFETY: a key and an event made in `open`, each closed once.
            unsafe {
                RegCloseKey(key as _);
                CloseHandle(event as _);
            }
        }
    }
}

/// Sleep now (not hibernate: rundll32's SetSuspendState read its own window handle as
/// "hibernate"). `force`: don't let programs delay it. False when Windows refused.
pub fn sleep() -> bool {
    use windows_sys::Win32::System::Power::SetSuspendState;
    // SAFETY: a plain call; FALSE / FALSE / FALSE (no wake events disabled).
    unsafe { SetSuspendState(false, false, false) }
}

/// Is this screen point (a saved window's corner, in points) on a monitor now? A window put
/// back where a since-removed screen was would open out of sight.
pub fn on_a_screen(x: i32, y: i32) -> bool {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromPoint};
    // SAFETY: a plain query.
    !unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONULL) }.is_null()
}

/// The monitors in screen pixels (each one's rect and work area, [left, top, right, bottom]),
/// the primary first.
pub fn screens() -> Vec<([i32; 4], [i32; 4])> {
    use windows_sys::Win32::Graphics::Gdi::{
        EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
    };
    const MONITORINFOF_PRIMARY: u32 = 1;
    type Found = Vec<(bool, [i32; 4], [i32; 4])>;
    unsafe extern "system" fn cb(
        mon: HMONITOR,
        _dc: HDC,
        _rc: *mut RECT,
        lparam: LPARAM,
    ) -> windows_sys::core::BOOL {
        let rect = |r: RECT| [r.left, r.top, r.right, r.bottom];
        // SAFETY: lparam is the Vec below, alive for the enumeration; mi is a writable local.
        unsafe {
            let found = &mut *(lparam as *mut Found);
            let mut mi: MONITORINFO = zeroed();
            mi.cbSize = size_of::<MONITORINFO>() as u32;
            if GetMonitorInfoW(mon, &mut mi) != 0 {
                found.push((
                    mi.dwFlags & MONITORINFOF_PRIMARY != 0,
                    rect(mi.rcMonitor),
                    rect(mi.rcWork),
                ));
            }
        }
        1
    }
    let mut found: Found = Vec::new();
    // SAFETY: the callback only pushes to `found`, which outlives the call.
    unsafe {
        EnumDisplayMonitors(
            std::ptr::null_mut(),
            std::ptr::null(),
            Some(cb),
            &mut found as *mut Found as LPARAM,
        );
    }
    // The primary first (a stable sort keeps the others' order).
    found.sort_by_key(|(primary, ..)| !primary);
    found.into_iter().map(|(_, r, w)| (r, w)).collect()
}

/// Our window titled `title`: its rect in screen pixels ([left, top, right, bottom]) and
/// whether it is visible. None while it is minimized (its rect is then the taskbar's icon's).
pub fn window_rect(title: &str) -> Option<([i32; 4], bool)> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindowRect, IsIconic, IsWindowVisible};
    let hwnd = find_own_window(title)?;
    let mut r: RECT = unsafe { zeroed() };
    // SAFETY: plain queries about our own window; r is a writable local.
    let (got, visible, minimized) = unsafe {
        (
            GetWindowRect(hwnd, &mut r) != 0,
            IsWindowVisible(hwnd) != 0,
            IsIconic(hwnd) != 0,
        )
    };
    (got && !minimized).then_some(([r.left, r.top, r.right, r.bottom], visible))
}

/// Our window titled `title` moved to screen pixel (x, y), nothing else changed (its size, its
/// place among the windows, the focus). Moved onto a screen of another scale, Windows gives it
/// that scale (WM_DPICHANGED), which resizes it.
pub fn move_window(title: &str, x: i32, y: i32) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SWP_NOOWNERZORDER, SWP_NOSIZE};
    let Some(hwnd) = find_own_window(title) else {
        return false;
    };
    // SAFETY: our own window, on its thread.
    unsafe {
        SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            x,
            y,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
        ) != 0
    }
}

/// Whether an assistive technology (a screen reader, a UI Automation client) is listening to
/// this desktop's windows now (#131): the windows then keep their accessibility tree ready, so
/// a window read for the first time answers with its contents at once.
pub fn assistive_technology_listening() -> bool {
    // SAFETY: a plain query, no arguments.
    unsafe { windows_sys::Win32::UI::Accessibility::UiaClientsAreListening() != 0 }
}

/// Rows a notch of the mouse wheel scrolls (Mouse settings → "lines to scroll at a time", 3
/// unless changed); None when it is set to a screen at a time.
pub fn wheel_lines() -> Option<f32> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SPI_GETWHEELSCROLLLINES, SystemParametersInfoW,
    };
    let mut lines: u32 = 3;
    // SAFETY: a plain query into a u32 it writes.
    let ok =
        unsafe { SystemParametersInfoW(SPI_GETWHEELSCROLLLINES, 0, (&raw mut lines).cast(), 0) };
    match lines {
        _ if ok == 0 => Some(3.0),
        // WHEEL_PAGESCROLL
        u32::MAX => None,
        n => Some(n as f32),
    }
}

/// Seconds since the last keyboard or mouse input anywhere ("limit while I'm using the
/// computer").
pub fn idle_seconds() -> u64 {
    use windows_sys::Win32::System::SystemInformation::GetTickCount;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    let mut info = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY: `info` is a LASTINPUTINFO with its size set, as the call requires.
    let (ok, now) = unsafe { (GetLastInputInfo(&mut info), GetTickCount()) };
    if ok == 0 {
        return 0;
    }
    u64::from(now.wrapping_sub(info.dwTime) / 1000)
}

// ---- pop-ups that wait (#1773, hold.rs) ---------------------------------------------------

/// The session is locked, as its lock and unlock were last heard ([`watch_session_lock`]).
pub(super) static SESSION_LOCKED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Why CDM's pop-ups wait now: the session locked, what the shell says of the user (the state
/// Windows holds its own notifications by: `SHQueryUserNotificationState`), or a frameless
/// window in front filling its monitor (any monitor: [`foreground_full_screen`]). None when
/// notifications are welcome, or when the shell can't say.
pub fn pop_ups_wait() -> Option<crate::hold::Busy> {
    use windows_sys::Win32::UI::Shell::SHQueryUserNotificationState;
    if SESSION_LOCKED.load(std::sync::atomic::Ordering::Relaxed) {
        return Some(crate::hold::Busy::Away);
    }
    let mut state = 0;
    // SAFETY: a plain query writing one i32 we own.
    let hr = unsafe { SHQueryUserNotificationState(&mut state) };
    let busy = if hr < 0 { None } else { busy_of(state) };
    busy.or_else(|| foreground_full_screen().then_some(crate::hold::Busy::FullScreen))
}

/// Whether the window in front fills its whole monitor without a frame: a game, a video or a
/// slide show full screen. The shell's state says so only for the main monitor (Windows 11 26200
/// answers "accepts notifications" with a full-screen window in front on another one), and
/// games are played on any. Not CDM's own windows, nor the desktop's or the taskbars'.
pub(super) fn foreground_full_screen() -> bool {
    use windows_sys::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromWindow,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetClassNameW, GetForegroundWindow, GetWindowRect, IsIconic, IsZoomed, WS_CAPTION,
    };
    // SAFETY: plain queries about the foreground window (any handle is accepted, a gone one
    // fails), writing into structures and buffers we own, with their sizes given.
    unsafe {
        let fg = GetForegroundWindow();
        if fg.is_null() {
            return false;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(fg, &mut pid);
        if pid == GetCurrentProcessId() {
            return false;
        }
        let mut class = [0u16; 64];
        let n = GetClassNameW(fg, class.as_mut_ptr(), class.len() as i32).max(0) as usize;
        let class = String::from_utf16_lossy(&class[..n]);
        if matches!(
            class.as_str(),
            "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
        ) {
            return false;
        }
        let mut window: RECT = zeroed();
        if GetWindowRect(fg, &mut window) == 0 {
            return false;
        }
        let monitor = MonitorFromWindow(fg, MONITOR_DEFAULTTONULL);
        if monitor.is_null() {
            return false;
        }
        let mut info: MONITORINFO = zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(monitor, &mut info) == 0 {
            return false;
        }
        let style = GetWindowLongPtrW(fg, GWL_STYLE) as u32;
        fills_monitor(
            window,
            info.rcMonitor,
            style & WS_CAPTION == WS_CAPTION,
            IsZoomed(fg) != 0 || IsIconic(fg) != 0,
        )
    }
}

/// A window at `window` covers the whole monitor at `monitor`, without a title bar and not
/// maximized (a maximized window can cover a monitor that has no taskbar).
pub(super) fn fills_monitor(window: RECT, monitor: RECT, captioned: bool, maximized: bool) -> bool {
    !captioned
        && !maximized
        && monitor.right > monitor.left
        && window.left <= monitor.left
        && window.top <= monitor.top
        && window.right >= monitor.right
        && window.bottom >= monitor.bottom
}

/// The shell's notification state as a reason to wait.
pub(super) fn busy_of(state: i32) -> Option<crate::hold::Busy> {
    use crate::hold::Busy;
    use windows_sys::Win32::UI::Shell::{
        QUNS_BUSY, QUNS_NOT_PRESENT, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
    };
    match state {
        // The screen saver, the locked screen, or another user's session in front.
        QUNS_NOT_PRESENT => Some(Busy::Away),
        // A full-screen app or video in front (borderless games too), or presentation settings.
        QUNS_BUSY => Some(Busy::FullScreen),
        QUNS_RUNNING_D3D_FULL_SCREEN => Some(Busy::Game),
        QUNS_PRESENTATION_MODE => Some(Busy::Presentation),
        // QUNS_ACCEPTS_NOTIFICATIONS; QUNS_QUIET_TIME (the first hour after a new account's
        // first sign-in, which holds Windows' own tips, not a user at work); QUNS_APP (a Store
        // app in front, which is windowed on Windows 10 and 11); and whatever comes later.
        _ => None,
    }
}

/// The subclass that hears the session's lock and unlock on the main window.
pub(super) const LOCK_SUBCLASS: usize = 0x10c;

/// What a lock or an unlock runs ([`watch_session_lock`]).
pub(super) type OnLock = Box<dyn Fn()>;

thread_local! {
    /// Run when the session is locked or unlocked (wakes the window for its pop-ups).
    pub(super) static ON_LOCK: std::cell::RefCell<Option<OnLock>> = const { std::cell::RefCell::new(None) };
}

/// Hear the session's lock and unlock (WM_WTSSESSION_CHANGE) on the main window
/// ([`set_main_window`]; call this after it, on its thread): [`pop_ups_wait`] knows at once, and
/// `changed` runs (a frame, for the windows that waited to show as soon as the user is back).
/// The shell's state says "not present" when locked too, but only when asked.
///
/// No appbar's ABN_FULLSCREENAPP either: the state is asked whenever a pop-up would open, so none
/// is missed; it would only tell the end of a full-screen app sooner than CDM's next look
/// (`hold::LOOK_EVERY`).
pub fn watch_session_lock(changed: impl Fn() + 'static) {
    use windows_sys::Win32::System::RemoteDesktop::{
        NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification,
    };
    let hwnd = MAIN_WINDOW.load(std::sync::atomic::Ordering::Relaxed);
    if hwnd == 0 {
        tracing::warn!("the session's lock isn't heard: no main window");
        return;
    }
    ON_LOCK.with(|c| *c.borrow_mut() = Some(Box::new(changed)));
    // SAFETY: the main window, made on this thread (eframe's creator runs on it); the proc lives
    // as long as the program. Windows stops the notifications when the window is destroyed.
    unsafe {
        SetWindowSubclass(hwnd as HWND, Some(lock_proc), LOCK_SUBCLASS, 0);
        if WTSRegisterSessionNotification(hwnd as HWND, NOTIFY_FOR_THIS_SESSION) == 0 {
            tracing::warn!("the session's lock isn't heard: WTSRegisterSessionNotification failed");
        }
    }
}

pub(super) unsafe extern "system" fn lock_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK, WTS_SESSION_UNLOCK,
    };
    if msg == WM_WTSSESSION_CHANGE {
        let locked = match wparam as u32 {
            WTS_SESSION_LOCK => Some(true),
            WTS_SESSION_UNLOCK => Some(false),
            _ => None,
        };
        if let Some(locked) = locked {
            tracing::info!(
                "the session is {}",
                if locked { "locked" } else { "unlocked" }
            );
            SESSION_LOCKED.store(locked, std::sync::atomic::Ordering::Relaxed);
            ON_LOCK.with(|c| {
                if let Ok(c) = c.try_borrow()
                    && let Some(changed) = c.as_ref()
                {
                    changed();
                }
            });
        }
    }
    // SAFETY: the subclass's own arguments, passed on.
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

#[cfg(test)]
#[path = "tests/pop_ups_wait_tests.rs"]
pub(super) mod pop_ups_wait_tests;

//! Files handed to other programs: the foreground right, copying, sharing and opening a file in front.

#[allow(unused_imports)]
use super::*;

// ---- a downloaded file handed to other programs (#1496, fileclip.rs) ---------------------------

/// Let the program CDM starts now come to the front (#1496): the right the browser's native
/// host passed to CDM (`AllowSetForegroundWindow` on CDM's process) is passed on to any, so a
/// file opened, Explorer's window or the share sheet asked for from the browser popup's list
/// doesn't open behind the browser. Explorer's window comes from an Explorer process already
/// running, not from one CDM starts: hence any, not a process id.
pub fn pass_foreground() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
    // SAFETY: a plain call; it fails harmlessly when CDM has no right to pass on.
    unsafe {
        AllowSetForegroundWindow(ASFW_ANY);
    }
}

/// Let the process `pid` (the running copy of CDM, from a second launch) come to the front
/// now: this process's right to the foreground, if it has one, passed on.
pub fn allow_foreground(pid: u32) {
    use windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;
    // SAFETY: a plain call; it fails harmlessly when this process has no right to pass on.
    unsafe {
        AllowSetForegroundWindow(pid);
    }
}

/// The `CF_HDROP` block for `paths` (`DROPFILES`, shellapi.h): its 20-byte header (where the
/// list starts, a point, whether it is a non-client drop, wide characters), then each path in
/// UTF-16 ending with a null, then one more null.
pub(super) fn drop_files(paths: &[&std::path::Path]) -> Vec<u8> {
    use std::os::windows::ffi::OsStrExt;
    let mut out = Vec::new();
    for v in [20u32, 0, 0, 0, 1] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    for p in paths {
        for u in p.as_os_str().encode_wide().chain(Some(0)) {
            out.extend_from_slice(&u.to_le_bytes());
        }
    }
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

/// Put `paths` on the clipboard as Explorer's Copy does (#1496): `CF_HDROP` with their paths,
/// and `Preferred DropEffect` = copy, so a paste in a folder copies them (never moves them) and
/// a chat, a mail or a web page's upload box takes them as files. Called under CDM's clipboard
/// lock (fileclip.rs).
pub fn copy_files(paths: &[&std::path::Path]) -> Result<(), String> {
    use windows_sys::Win32::Foundation::GlobalFree;
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
    };
    use windows_sys::Win32::System::Memory::{
        GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock,
    };
    const CF_HDROP: u32 = 15;
    const DROPEFFECT_COPY: u32 = 1;
    let name: Vec<u16> = "Preferred DropEffect"
        .encode_utf16()
        .chain(Some(0))
        .collect();
    // SAFETY: a NUL-terminated name; 0 when it can't be registered (then left out).
    let effect = unsafe { RegisterClipboardFormatW(name.as_ptr()) };
    let blocks = [
        (CF_HDROP, drop_files(paths)),
        (effect, DROPEFFECT_COPY.to_le_bytes().to_vec()),
    ];
    // Another program may have it open a moment (a clipboard manager reading what changed).
    let mut opened = false;
    for _ in 0..10 {
        // SAFETY: no owner window, as arboard opens it; closed below.
        if unsafe { OpenClipboard(std::ptr::null_mut()) } != 0 {
            opened = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
    if !opened {
        return Err(format!(
            "another program holds the clipboard ({})",
            std::io::Error::last_os_error()
        ));
    }
    let put = || -> Result<(), String> {
        // SAFETY: the clipboard is open on this thread. Each block is copied into memory of its
        // own size, which the clipboard owns once SetClipboardData takes it (freed here when it
        // doesn't).
        unsafe {
            if EmptyClipboard() == 0 {
                return Err(format!("{}", std::io::Error::last_os_error()));
            }
            for (format, bytes) in &blocks {
                if *format == 0 {
                    continue;
                }
                let mem = GlobalAlloc(GMEM_MOVEABLE, bytes.len());
                if mem.is_null() {
                    return Err("out of memory".into());
                }
                let at = GlobalLock(mem);
                if at.is_null() {
                    GlobalFree(mem);
                    return Err("out of memory".into());
                }
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), at.cast::<u8>(), bytes.len());
                GlobalUnlock(mem);
                if SetClipboardData(*format, mem).is_null() {
                    let e = std::io::Error::last_os_error();
                    GlobalFree(mem);
                    return Err(format!("{e}"));
                }
            }
            Ok(())
        }
    };
    let done = put();
    // SAFETY: opened above, on this thread.
    unsafe {
        CloseClipboard();
    }
    done
}

/// How long the share sheet's window waits for the share to end before it goes (a share the
/// sheet never says ended: closed without choosing, on a Windows before 11).
pub(super) const SHARE_WAIT_MS: u32 = 5 * 60 * 1000;

/// Windows' share sheet for the file at `path` (#1496): DataTransferManager through its interop
/// for desktop programs (`IDataTransferManagerInterop`: `ShowShareUIForWindow` alone fails for
/// them), the file as a `StorageFile` (any size, nothing copied). The sheet belongs to a window:
/// one of CDM's own at the pointer, 1×1, all but transparent and clicks going through it,
/// which the browser's right to come to the front ([`pass_foreground`]) brings up. On a thread
/// of its own, the window's: the sheet asks that thread for the file (`DataRequested`), and
/// the window stays until the share is done or cancelled ([`SHARE_WAIT_MS`] at most). Returns
/// once the sheet was asked for, or why it couldn't be.
pub fn share_file(path: &std::path::Path) -> Result<(), String> {
    let (tx, rx) = std::sync::mpsc::channel();
    let path = path.to_owned();
    std::thread::Builder::new()
        .name("share sheet".into())
        .spawn(move || share_on_this_thread(&path, &tx))
        .map_err(|e| e.to_string())?;
    // The file and the sheet come within a moment; a slower one is taken as asked for (the
    // app's answer to the browser waits meanwhile).
    rx.recv_timeout(std::time::Duration::from_millis(1500))
        .unwrap_or(Ok(()))
}

pub(super) fn share_on_this_thread(
    path: &std::path::Path,
    said: &std::sync::mpsc::Sender<Result<(), String>>,
) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, GetMessageW, KillTimer, MSG, SetTimer, TranslateMessage, WM_CLOSE,
        WM_TIMER,
    };
    com_on_this_thread();
    let Some(window) = ShareAnchor::new(true) else {
        let _ = said.send(Err("no window for the share sheet".into()));
        return;
    };
    let hwnd = window.0;
    // Its first messages handled (shown, activated) before the sheet is asked for.
    // SAFETY: this thread's own queue.
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::{PM_REMOVE, PeekMessageW};
        let mut msg: MSG = zeroed();
        let until = std::time::Instant::now() + std::time::Duration::from_millis(200);
        while std::time::Instant::now() < until {
            while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
    let asked = share_prepare(hwnd, path).and_then(|interop| {
        // SAFETY: our window, shown and in front.
        unsafe { interop.ShowShareUIForWindow(windows::Win32::Foundation::HWND(hwnd)) }
    });
    let failed = asked.as_ref().err().map(|e| e.to_string());
    let _ = said.send(asked.map_err(|e| e.to_string()));
    if let Some(e) = failed {
        tracing::warn!("share sheet: {e}");
        return;
    }
    // SAFETY: this thread's own window and message loop; the timer is ours and killed after.
    unsafe {
        let timer = SetTimer(hwnd, 1, SHARE_WAIT_MS, None);
        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            if msg.hwnd == hwnd && (msg.message == WM_CLOSE || msg.message == WM_TIMER) {
                break;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        KillTimer(hwnd, timer);
    }
    drop(window);
}

/// Everything the share sheet needs for the file at `path` and window `hwnd` but showing it:
/// the file as a `StorageFile`, the window's DataTransferManager (through the desktop interop),
/// and its `DataRequested` handler, which gives the sheet the file and closes the window once
/// the share is done or cancelled. On the window's thread, with COM on it.
pub(super) fn share_prepare(
    hwnd: HWND,
    path: &std::path::Path,
) -> windows::core::Result<windows::Win32::UI::Shell::IDataTransferManagerInterop> {
    use windows::ApplicationModel::DataTransfer::{
        DataPackage, DataRequestedEventArgs, DataTransferManager, ShareCompletedEventArgs,
    };
    use windows::Foundation::TypedEventHandler;
    use windows::Storage::{IStorageItem, StorageFile};
    use windows::Win32::UI::Shell::IDataTransferManagerInterop;
    use windows::core::{AgileReference, HSTRING, IInspectable, Interface, Ref};
    use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
    {
        let file: StorageFile = StorageFile::GetFileFromPathAsync(&HSTRING::from(path))?.join()?;
        // The handler may run on another thread: the file reaches it through an agile
        // reference (a StorageFile itself isn't sent between threads).
        let item = AgileReference::new(&file.cast::<IStorageItem>()?)?;
        let title = HSTRING::from(
            path.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
        );
        let interop = windows::core::factory::<DataTransferManager, IDataTransferManagerInterop>()?;
        let raw = windows::Win32::Foundation::HWND(hwnd);
        // SAFETY: our window, alive while its thread's loop runs.
        let manager: DataTransferManager = unsafe { interop.GetForWindow(raw)? };
        // The window's handle as a number, for the handlers (on this thread or another).
        let anchor = hwnd as usize;
        let close = move || {
            // SAFETY: a message to our window; harmless once it is gone.
            unsafe { PostMessageW(anchor as HWND, WM_CLOSE, 0, 0) };
        };
        manager.DataRequested(&TypedEventHandler::new(
            move |_: Ref<DataTransferManager>, args: Ref<DataRequestedEventArgs>| {
                let data = args.ok()?.Request()?.Data()?;
                data.Properties()?.SetTitle(&title)?;
                let items: windows_collections::IIterable<IStorageItem> =
                    vec![Some(item.resolve()?)].into();
                data.SetStorageItemsReadOnly(&items)?;
                // Done or cancelled (Windows 11): the window goes. A Windows without these
                // events keeps it until SHARE_WAIT_MS.
                let _ = data.ShareCompleted(&TypedEventHandler::new(
                    move |_: Ref<DataPackage>, _: Ref<ShareCompletedEventArgs>| {
                        close();
                        Ok(())
                    },
                ));
                let _ = data.ShareCanceled(&TypedEventHandler::new(
                    move |_: Ref<DataPackage>, _: Ref<IInspectable>| {
                        close();
                        Ok(())
                    },
                ));
                Ok(())
            },
        ))?;
        Ok(interop)
    }
}

/// The share sheet's window ([`share_file`]): destroyed when dropped.
pub(super) struct ShareAnchor(HWND);

impl ShareAnchor {
    /// A 1×1 window at the pointer, all but transparent (a window at alpha 0 counts as hidden);
    /// `show`: shown, activated and brought to the front (the tests make one never shown). The
    /// share sheet belongs to the active window, so a tool window or one never activated gets
    /// none.
    fn new(show: bool) -> Option<ShareAnchor> {
        use windows_sys::Win32::Foundation::POINT;
        use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, GetCursorPos, GetForegroundWindow, LWA_ALPHA,
            RegisterClassW, SW_SHOW, SetLayeredWindowAttributes, ShowWindow, WNDCLASSW,
            WS_EX_LAYERED, WS_EX_TOPMOST, WS_POPUP,
        };
        let class: Vec<u16> = "CDM share sheet".encode_utf16().chain(Some(0)).collect();
        // SAFETY: a window class of plain defaults, registered once per process (a second
        // registration fails harmlessly); the window is ours, checked before use.
        unsafe {
            let module = GetModuleHandleW(std::ptr::null());
            let mut wc: WNDCLASSW = zeroed();
            wc.lpfnWndProc = Some(DefWindowProcW);
            wc.hInstance = module;
            wc.lpszClassName = class.as_ptr();
            RegisterClassW(&wc);
            let mut at = POINT { x: 0, y: 0 };
            GetCursorPos(&mut at);
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOPMOST,
                class.as_ptr(),
                class.as_ptr(),
                WS_POPUP,
                at.x,
                at.y,
                1,
                1,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                module,
                std::ptr::null(),
            );
            if hwnd.is_null() {
                return None;
            }
            SetLayeredWindowAttributes(hwnd, 0, 1, LWA_ALPHA);
            if show {
                // Activated with the right the browser's host passed on, or by joining the
                // foreground window's input ([`bring_forward`]).
                ShowWindow(hwnd, SW_SHOW);
                bring_forward(hwnd);
                tracing::info!(
                    "share sheet: its window in front: {}",
                    GetForegroundWindow() == hwnd
                );
            }
            Some(ShareAnchor(hwnd))
        }
    }
}

impl Drop for ShareAnchor {
    fn drop(&mut self) {
        use windows_sys::Win32::UI::WindowsAndMessaging::DestroyWindow;
        // SAFETY: our window, on the thread that made it.
        unsafe {
            DestroyWindow(self.0);
        }
    }
}

#[cfg(test)]
#[path = "tests/fileclip_tests.rs"]
pub(super) mod fileclip_tests;

/// The visible top-level windows of other processes whose title names `file` (its name, or its
/// name without the extension), with their titles: the window of a program showing that file.
pub(super) fn windows_naming(file: &str) -> Vec<(HWND, String)> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{InternalGetWindowText, IsWindowVisible};
    struct Look {
        own: u32,
        names: Vec<String>,
        found: Vec<(HWND, String)>,
    }
    unsafe extern "system" fn each(hwnd: HWND, lparam: LPARAM) -> windows_sys::core::BOOL {
        // SAFETY: lparam is the &mut Look passed to EnumWindows below, alive for the call.
        let l = unsafe { &mut *(lparam as *mut Look) };
        let mut pid = 0u32;
        // SAFETY: plain queries about any window.
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        if pid == l.own || unsafe { IsWindowVisible(hwnd) } == 0 {
            return 1;
        }
        let mut buf = vec![0u16; 512];
        // SAFETY: writes at most buf.len() units, the NUL included.
        let n = unsafe { InternalGetWindowText(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
        let title = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
        let lower = title.to_lowercase();
        if l.names
            .iter()
            .any(|n| !n.is_empty() && lower.contains(n.as_str()))
        {
            l.found.push((hwnd, title));
        }
        1
    }
    let name = file.to_lowercase();
    let stem = std::path::Path::new(&name)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut look = Look {
        // SAFETY: takes nothing.
        own: unsafe { GetCurrentProcessId() },
        names: vec![name, stem],
        found: Vec::new(),
    };
    // SAFETY: the callback only reads windows and writes to `look`, alive for the call.
    unsafe { EnumWindows(Some(each), &mut look as *mut Look as LPARAM) };
    look.found
}

/// Bring the window `hwnd` (another program's, or a window of ours that must be active) to the
/// foreground. Windows refuses it to a program in the background unless the right was passed on
/// (the browser's native host passes it to CDM) or the caller shares the foreground window's
/// input: so, when refused, lifted above the others ([`above_others`]) and asked again while
/// joined to the foreground window's thread. Whether it is the foreground window now.
pub(super) fn bring_forward(hwnd: HWND) -> bool {
    use windows_sys::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, GetForegroundWindow, IsIconic, SW_RESTORE, SetForegroundWindow,
        ShowWindow,
    };
    // SAFETY: plain calls on window handles and thread ids; they fail harmlessly for a window
    // that is gone; the threads' input is joined only for the call and parted after it.
    unsafe {
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        }
        if SetForegroundWindow(hwnd) == 0 || GetForegroundWindow() != hwnd {
            above_others(hwnd);
            let front = GetForegroundWindow();
            let theirs = GetWindowThreadProcessId(front, std::ptr::null_mut());
            let mine = GetCurrentThreadId();
            let joined = theirs != 0 && theirs != mine && AttachThreadInput(mine, theirs, 1) != 0;
            BringWindowToTop(hwnd);
            SetForegroundWindow(hwnd);
            if joined {
                AttachThreadInput(mine, theirs, 0);
            }
        }
        GetForegroundWindow() == hwnd
    }
}

/// Our window titled `title` brought to the foreground (`dialogs::focus`, #1645): by
/// [`bring_forward`], with no made-up input (winit's way, a Left Alt press and release sent to
/// the whole system, set off other programs' Alt hotkeys). Refused, its taskbar button flashes
/// until it is clicked, as Windows has a program in the background ask for the user's eye. None
/// while there is no such window on the screen yet (ask again in a later frame); else whether it
/// is the foreground window now.
pub fn bring_own_forward(title: &str) -> Option<bool> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FLASHW_TIMERNOFG, FLASHW_TRAY, FLASHWINFO, FlashWindowEx, GetForegroundWindow,
        IsWindowVisible,
    };
    let hwnd = find_own_window(title)?;
    // SAFETY: plain queries about our own window.
    let (visible, foreground) =
        unsafe { (IsWindowVisible(hwnd) != 0, GetForegroundWindow() == hwnd) };
    if !visible {
        return None;
    }
    if foreground || bring_forward(hwnd) {
        return Some(true);
    }
    let flash = FLASHWINFO {
        cbSize: size_of::<FLASHWINFO>() as u32,
        hwnd,
        dwFlags: FLASHW_TRAY | FLASHW_TIMERNOFG,
        uCount: 0,
        dwTimeout: 0,
    };
    // SAFETY: a filled structure about our own window, read for the call only.
    unsafe { FlashWindowEx(&flash) };
    Some(false)
}

/// Open the file at `path` with its program and bring the window showing it in front (#1496:
/// from the browser popup's list). `ShellExecuteW` alone hands a file to a program already
/// running (Explorer for a zip, a browser for a PDF, Notepad's open window), which then shows it
/// in a window of its own and doesn't take the foreground: the window came up behind the browser.
/// So the right to come to the front is passed on first (to any process, and to the program
/// started, when one is), and the window whose title names the file, new or retitled, is looked
/// for for a few seconds and brought forward.
pub fn open_file_in_front(path: &std::path::Path) -> Result<(), std::io::Error> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::Threading::GetProcessId;
    use windows_sys::Win32::UI::Shell::{
        SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, SW_SHOWNORMAL};
    com_on_this_thread();
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let before: Vec<(HWND, String)> = windows_naming(&name);
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let folder: Option<Vec<u16>> = std::path::absolute(path).ok().and_then(|p| {
        p.parent()
            .map(|d| d.as_os_str().encode_wide().chain(Some(0)).collect())
    });
    pass_foreground();
    // SAFETY: every field admits zero; the strings are NUL-terminated and outlive the call; the
    // process handle, when one comes back, is closed below.
    let mut info: SHELLEXECUTEINFOW = unsafe { zeroed() };
    info.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC;
    info.lpFile = wide.as_ptr();
    info.lpDirectory = folder.as_ref().map_or(std::ptr::null(), |f| f.as_ptr());
    info.nShow = SW_SHOWNORMAL;
    // SAFETY: as above.
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    if !info.hProcess.is_null() {
        // SAFETY: the handle ShellExecuteExW gave, closed once used.
        unsafe {
            AllowSetForegroundWindow(GetProcessId(info.hProcess));
            windows_sys::Win32::Foundation::CloseHandle(info.hProcess);
        }
    }
    // The window naming the file: a new one, or one whose title changed to it (a browser's tab).
    let start = std::time::Instant::now();
    while start.elapsed() < std::time::Duration::from_secs(8) {
        std::thread::sleep(std::time::Duration::from_millis(150));
        let now = windows_naming(&name);
        let fresh = now
            .iter()
            .find(|(h, t)| !before.iter().any(|(b, bt)| b == h && bt == t))
            .or(if before.is_empty() { None } else { now.first() });
        if let Some((hwnd, title)) = fresh {
            // A moment for it to finish showing (Explorer paints, then activates).
            std::thread::sleep(std::time::Duration::from_millis(250));
            let front = bring_forward(*hwnd);
            tracing::info!("open: {title:?} brought in front ({front})");
            return Ok(());
        }
    }
    tracing::info!("open: no window named {name:?} came within 8 s");
    Ok(())
}

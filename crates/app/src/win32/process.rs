//! The process and the browsers: running mark, memory, graphics drivers, browsers' registrations, zones, keeping the computer awake.

#[allow(unused_imports)]
use super::*;

/// A named mutex held while the app runs, so the installer can tell (Inno Setup's `AppMutex`)
/// and wait for `/exit` to finish before replacing or removing the program. The handle closes
/// with the process.
pub fn mark_running() {
    use windows_sys::Win32::System::Threading::CreateMutexW;
    let name: Vec<u16> = "CustomDownloadManager.Running\0".encode_utf16().collect();
    // SAFETY: NUL-terminated name; the handle is deliberately kept for the process's life.
    unsafe {
        CreateMutexW(std::ptr::null(), 0, name.as_ptr());
    }
}

/// Give this process's working set back to the system while every window is out of sight
/// (#72, #2446: hidden to the tray or minimized): the pages go to the standby list, still in
/// RAM, and come back on first touch (soft faults, no disk). What Task Manager's "Memory" column
/// shows for a tray app is this working set.
pub fn trim_working_set() {
    use windows_sys::Win32::System::ProcessStatus::EmptyWorkingSet;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    // SAFETY: a plain call on this process's own pseudo-handle.
    let ok = unsafe { EmptyWorkingSet(GetCurrentProcess()) } != 0;
    if !ok {
        tracing::debug!("EmptyWorkingSet failed");
    }
}

/// The OpenGL driver in its own words, for the log and the crash reports (#280): its renderer
/// (the graphics card) and version, which on Windows carries the driver's build (Intel's
/// "4.6.0 - Build 31.0.101.…", NVIDIA's "4.6.0 NVIDIA 5xx.xx").
pub fn gl_driver(gl: &eframe::glow::Context) -> String {
    use eframe::glow::{self, HasContext as _};
    // SAFETY: called while eframe makes the app, with its context current on this thread;
    // glGetString only reads the driver's strings.
    let (renderer, version) = unsafe {
        (
            gl.get_parameter_string(glow::RENDERER),
            gl.get_parameter_string(glow::VERSION),
        )
    };
    format!("{renderer} ({version})")
}

/// The graphics adapters and their drivers' versions, as Direct3D 12 sees them (DXGI; the
/// version as wgpu writes it, "32.0.15.6224"), and whether each is a software renderer (WARP):
/// a remembered failure is tried again once they change (renderer.rs, #1205). Read without
/// starting Direct3D 12 on any of them. None when DXGI can't say.
pub fn graphics_drivers() -> Option<Vec<(String, String, bool)>> {
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIDevice, IDXGIFactory1,
    };
    use windows::core::Interface as _;
    // SAFETY: a DXGI factory and its adapters, asked for their descriptions and their drivers'
    // versions only; each COM object is released when dropped.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        let mut list = Vec::new();
        // EnumAdapters1 fails past the last one (DXGI_ERROR_NOT_FOUND).
        for i in 0..32 {
            let Ok(adapter) = factory.EnumAdapters1(i) else {
                break;
            };
            let Ok(desc) = adapter.GetDesc1() else {
                continue;
            };
            let end = desc.Description.iter().position(|&c| c == 0);
            let name = String::from_utf16_lossy(&desc.Description[..end.unwrap_or(128)]);
            let version = adapter
                .CheckInterfaceSupport(&IDXGIDevice::IID)
                .map_or_else(
                    |_| String::new(),
                    |v| {
                        let v = v as u64;
                        format!(
                            "{}.{}.{}.{}",
                            (v >> 48) as u16,
                            (v >> 32) as u16,
                            (v >> 16) as u16,
                            v as u16
                        )
                    },
                );
            let software = desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0;
            list.push((name.trim().to_owned(), version, software));
        }
        Some(list)
    }
}

#[cfg(test)]
#[path = "tests/private_clipboard.rs"]
pub mod private_clipboard;

/// End process `pid`.
pub fn end_process(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_TERMINATE, TerminateProcess};
    // SAFETY: the handle is checked and closed.
    unsafe {
        let h = OpenProcess(PROCESS_TERMINATE, 0, pid);
        if h.is_null() {
            return false;
        }
        let ok = TerminateProcess(h, 1) != 0;
        CloseHandle(h);
        ok
    }
}

/// The processors' idle time and all their time since Windows started (100 ns units, summed over
/// every processor), for how busy they are: the first frame's watch (renderer.rs).
pub fn processor_times() -> Option<(u64, u64)> {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::GetSystemTimes;
    let mut idle = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut kernel, mut user) = (idle, idle);
    // SAFETY: three valid FILETIMEs to write.
    let ok = unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } != 0;
    let value = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    // The kernel's time counts the idle time too.
    ok.then(|| (value(idle), value(kernel).saturating_add(value(user))))
}

/// The crash test's access violation (CDM_CRASH_TEST=1, `/show crash-test:crash`).
pub fn crash_now() {
    // SAFETY: none: a write through a null pointer, on purpose, to test the crash reports.
    unsafe { std::ptr::write_volatile(std::ptr::null_mut::<u32>(), 1) };
}

/// The names of the subkeys of `key` under `root`.
pub(super) fn reg_subkeys(
    root: windows_sys::Win32::System::Registry::HKEY,
    key: &str,
) -> Vec<String> {
    use windows_sys::Win32::System::Registry::{
        HKEY, KEY_READ, RegCloseKey, RegEnumKeyExW, RegOpenKeyExW,
    };
    let wide: Vec<u16> = key.encode_utf16().chain(Some(0)).collect();
    let mut h: HKEY = std::ptr::null_mut();
    // SAFETY: opens a key for reading into `h`, closed below.
    if unsafe { RegOpenKeyExW(root, wide.as_ptr(), 0, KEY_READ, &mut h) } != 0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    for i in 0.. {
        let mut buf = [0u16; 256];
        let mut len = buf.len() as u32;
        // SAFETY: the subkey's name into `buf`, whose length in characters is in `len`.
        let rc = unsafe {
            RegEnumKeyExW(
                h,
                i,
                buf.as_mut_ptr(),
                &mut len,
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if rc != 0 {
            break;
        }
        out.push(String::from_utf16_lossy(&buf[..len as usize]));
    }
    // SAFETY: `h` was opened above.
    unsafe { RegCloseKey(h) };
    out
}

/// The browsers installed, by name, with their program: those Windows lists for "default
/// browser" (StartMenuInternet, this user's then everyone's), named by their program
/// (cdm_ipc::browsers::windows_named: Helium's chrome.exe isn't Chrome) or else by their own
/// display name; then the known programs registered only under the shell's App Paths (a zip or
/// portable install). The browser extension's offer (extension.rs) opens its page in each.
pub fn browsers() -> Vec<(String, std::path::PathBuf)> {
    use cdm_ipc::browsers::{command_program, windows_can_run_extension, windows_named};
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    const CLIENTS: &str = r"Software\Clients\StartMenuInternet";
    const APP_PATHS: &str = r"Software\Microsoft\Windows\CurrentVersion\App Paths";
    let mut out: Vec<(String, std::path::PathBuf)> = Vec::new();
    let mut add = |name: String, path: std::path::PathBuf| {
        let same = |p: &std::path::PathBuf| {
            p.to_string_lossy()
                .eq_ignore_ascii_case(&path.to_string_lossy())
        };
        if path.is_file() && !out.iter().any(|(n, p)| same(p) || *n == name) {
            out.push((name, path));
        }
    };
    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        for sub in reg_subkeys(root, CLIENTS) {
            let key = format!(r"{CLIENTS}\{sub}");
            let Some(program) = reg_string_in(root, &format!(r"{key}\shell\open\command"), "")
                .as_deref()
                .and_then(command_program)
            else {
                continue;
            };
            if !windows_can_run_extension(&program) {
                continue;
            }
            let name = windows_named(&program)
                .map(str::to_owned)
                .or_else(|| reg_string_in(root, &key, "").filter(|n| !n.trim().is_empty()));
            add(name.unwrap_or(sub), std::path::PathBuf::from(program));
        }
    }
    for (exe, _, _) in cdm_ipc::browsers::WINDOWS_PROGRAMS {
        let key = format!(r"{APP_PATHS}\{exe}");
        let Some(path) = reg_string_in(HKEY_CURRENT_USER, &key, "")
            .or_else(|| reg_string_in(HKEY_LOCAL_MACHINE, &key, ""))
        else {
            continue;
        };
        let path = path.trim().trim_matches('"').to_owned();
        if let Some(name) = windows_named(&path) {
            add(name.to_owned(), std::path::PathBuf::from(path));
        }
    }
    out
}

/// Open `url` in the browser whose program is `program` (from `browsers`).
pub fn open_in(program: &std::path::Path, url: &str) {
    let program = program.to_owned();
    let url = url.to_owned();
    crate::launch::spawn("open browser", move || {
        let _ = std::process::Command::new(program).arg(url).spawn();
    });
}

/// Windows' Group Policy "Do not preserve zone information in file attachments" (#813), as
/// (the computer's, the user's) `SaveZoneInformation` values: 1 keeps no zone information, 2
/// keeps it; None where it isn't set. Browsers save their downloads through Windows'
/// attachment services, which follow it; `webmark::keeps_zones` decides the same way. Two
/// registry reads: for a thread other than the window's (the download's, as it starts).
pub fn zone_policy() -> (Option<u32>, Option<u32>) {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Policies\Attachments";
    const NAME: &str = "SaveZoneInformation";
    (
        reg_dword_in(HKEY_LOCAL_MACHINE, KEY, NAME),
        reg_dword_in(HKEY_CURRENT_USER, KEY, NAME),
    )
}

#[cfg(test)]
#[path = "tests/zone_policy_tests.rs"]
pub(super) mod zone_policy_tests;

/// Mark-of-the-Web on a file being downloaded from `url` (`referrer`'s page): the zone stream
/// browsers write, so SmartScreen checks a program, Office opens a document in Protected View and
/// archive tools pass the mark on, as for the browser's own download. Written on the part file
/// as it is created (the engine renames it, the stream going along). Through `webmark::mark`,
/// which asks the option and Windows' policy first.
pub fn mark_downloaded(path: &std::path::Path, url: &str, referrer: Option<&str>) {
    // Both addresses come without their login (`webmark::source`, `webmark::page`); one line
    // each.
    let clean = |u: &str| u.split(['\r', '\n']).next().unwrap_or("").to_owned();
    let mut text = String::from("[ZoneTransfer]\r\nZoneId=3\r\n");
    if let Some(r) = referrer.filter(|r| r.starts_with("http")) {
        text.push_str(&format!("ReferrerUrl={}\r\n", clean(r)));
    }
    text.push_str(&format!("HostUrl={}\r\n", clean(url)));
    let mut stream = path.as_os_str().to_owned();
    stream.push(":Zone.Identifier");
    let _ = std::fs::write(stream, text);
}

/// The default value of the key at `place` (HKLM or HKCU, in its view: #1688), when it is a
/// string.
pub(super) fn reg_string_at(place: &cdm_ipc::browsers::RegPlace) -> Option<String> {
    use cdm_ipc::browsers::RegView;
    use windows_sys::Win32::System::Registry::{
        HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RRF_SUBKEY_WOW6432KEY,
        RRF_SUBKEY_WOW6464KEY, RegGetValueW,
    };
    let root = if place.machine {
        HKEY_LOCAL_MACHINE
    } else {
        HKEY_CURRENT_USER
    };
    // The computer's 32-bit view is WOW6432Node's (32-bit Windows has one view: ignored there).
    let view = match place.view {
        Some(RegView::Machine32) => RRF_SUBKEY_WOW6432KEY,
        Some(RegView::Machine64) => RRF_SUBKEY_WOW6464KEY,
        _ => 0,
    };
    let key: Vec<u16> = place.key.encode_utf16().chain(Some(0)).collect();
    let mut buf = vec![0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    // SAFETY: registry read into `buf`, whose size in bytes is passed in `size`; a null value
    // name reads the key's default value.
    let rc = unsafe {
        RegGetValueW(
            root,
            key.as_ptr(),
            std::ptr::null(),
            RRF_RT_REG_SZ | view,
            std::ptr::null_mut(),
            buf.as_mut_ptr() as *mut c_void,
            &mut size,
        )
    };
    if rc != 0 {
        return None;
    }
    let len = (size as usize / 2).saturating_sub(1).min(buf.len());
    Some(String::from_utf16_lossy(&buf[..len]))
}

/// What each browser's registry entries for the native host lead to, for every key the browsers
/// read (`cdm_ipc::browsers::WINDOWS_HOST_KEYS`): the user's (HKCU) and the computer's (HKLM)
/// in both its views, 32-bit and 64-bit (#1688), each with its key. Off-screen test copies read
/// a test registry instead (`cdm_ipc::browsers::test_registry`).
pub(super) fn host_holders() -> Vec<(&'static str, cdm_ipc::browsers::HostEntries)> {
    use cdm_ipc::browsers::{
        HOST_NAME, Holder, HostEntries, RegView, WINDOWS_HOST_KEYS, reg_place, registered_manifest,
        test_registry,
    };
    let test = test_registry().filter(|_| crate::offscreen());
    WINDOWS_HOST_KEYS
        .iter()
        .map(|key| {
            let entry = format!(r"{key}\{HOST_NAME}");
            let holder = |view| {
                reg_string_at(&reg_place(view, &entry, test.as_deref()))
                    .map(|v| Holder::of(&registered_manifest(&v)))
            };
            let entries = HostEntries {
                user: holder(RegView::User),
                machine32: holder(RegView::Machine32),
                machine64: holder(RegView::Machine64),
            };
            (*key, entries)
        })
        .collect()
}

/// Where browser integration stands: what a browser looking for the native host finds, for
/// every key the browsers read: the user's entry (HKCU), or without one the computer's (HKLM),
/// its 32-bit view's first, as the browsers read them (Chromium's launch_context_win.cc). One
/// naming a manifest that is gone (a copy run from inside a zip, #818) or a helper program that
/// isn't there is the problem, whatever the others say; a 32-bit entry read instead of the
/// 64-bit one, when it leads nowhere or elsewhere, says so and where it is (#1688: the 64-bit
/// one, the one people find, looked right). Options → General → Test browser integration.
pub fn host_registration() -> crate::extension::Registration {
    use crate::extension::Registration;
    use cdm_ipc::browsers::{HOST_NAME, Holder, RegView};
    let mut ready = false;
    let mut dead = None;
    let mut in_the_way = None;
    for (key, entries) in host_holders() {
        if let Some(read) = entries.in_the_way() {
            let entry = RegView::Machine32.shown(&format!(r"{key}\{HOST_NAME}"));
            tracing::warn!(
                "browser integration: {entry} is read before {}: {read:?}",
                RegView::Machine64.shown(key)
            );
            in_the_way = in_the_way.or(Some((entry, read.clone())));
        }
        match entries.read() {
            Some(Holder::Alive(_)) => ready = true,
            Some(gone) => dead = dead.or(Some(gone.clone())),
            None => {}
        }
    }
    if let Some((entry, read)) = in_the_way {
        return Registration::InTheWay(entry, read);
    }
    match dead {
        Some(Holder::ManifestGone(manifest)) => Registration::Gone(manifest),
        Some(Holder::ProgramGone(program)) => Registration::HelperMissing(program),
        _ if ready => Registration::Ready,
        _ => Registration::Missing,
    }
}

/// At each start, on a thread of its own (#818): when a browser's registration leads nowhere
/// (`cdm_ipc::browsers::windows_repair`: its manifest or helper gone, such as a copy run from
/// inside a zip whose temporary folder was deleted; the computer's 32-bit entry too, which the
/// browsers read first, #1688), the native host's `--repair` points it at this copy, for this
/// user. Nothing runs while every one works or there is none: one that works naming another copy
/// is that copy's, and none is the setup's box unticked.
pub fn repair_browsers() {
    use cdm_ipc::browsers::{Repair, windows_repair};
    let started = std::thread::Builder::new()
        .name("repair-browsers".into())
        .spawn(|| {
            let needed = host_holders().iter().any(|(_, entries)| {
                windows_repair(entries.user.as_ref(), entries.machine()) != Repair::Keep
            });
            if !needed {
                return;
            }
            let result = std::env::current_exe()
                .map_err(|e| e.to_string())
                .and_then(|exe| {
                    crate::extension::run_host(
                        &exe.with_file_name("customdownloadmanager-nmhost.exe"),
                        "--repair",
                        crate::extension::SET_UP_LIMIT,
                    )
                });
            crate::extension::registered_as(&result);
        });
    if let Err(e) = started {
        tracing::warn!("browser integration: not repaired, no thread for it: {e}");
    }
}

/// `cmd` runs without a console window of its own (the native host is a console program).
pub fn no_console(cmd: &mut std::process::Command) {
    use std::os::windows::process::CommandExt;
    // CREATE_NO_WINDOW
    cmd.creation_flags(0x0800_0000);
}

// ---- waking the computer for a queue (#142) -----------------------------------------------

/// Keep the computer from sleeping while `reason` is given (a power request, listed with its
/// reason in `powercfg /requests`); None lets it sleep again as its power plan says. False when
/// Windows refused.
pub fn keep_awake(reason: Option<&str>) -> bool {
    use std::sync::Mutex;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Power::{
        PowerClearRequest, PowerCreateRequest, PowerRequestSystemRequired, PowerSetRequest,
    };
    use windows_sys::Win32::System::Threading::{
        POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT,
    };
    static REQUEST: Mutex<Option<isize>> = Mutex::new(None);
    let mut held = REQUEST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(h) = held.take() {
        // SAFETY: the request made below, cleared and closed once.
        unsafe {
            PowerClearRequest(h as _, PowerRequestSystemRequired);
            CloseHandle(h as _);
        }
    }
    let Some(reason) = reason else {
        return true;
    };
    let mut text: Vec<u16> = reason.encode_utf16().chain(Some(0)).collect();
    // SAFETY: plain data, zero is valid.
    let mut ctx: REASON_CONTEXT = unsafe { zeroed() };
    // POWER_REQUEST_CONTEXT_VERSION is 0.
    ctx.Version = 0;
    ctx.Flags = POWER_REQUEST_CONTEXT_SIMPLE_STRING;
    ctx.Reason.SimpleReasonString = text.as_mut_ptr();
    // SAFETY: `ctx` and the string it points to live through the call (Windows copies it).
    let h = unsafe { PowerCreateRequest(&ctx) };
    if h.is_null() || h as isize == -1 {
        tracing::warn!("wake: PowerCreateRequest failed");
        return false;
    }
    // SAFETY: the request just made; closed if it can't be set.
    if unsafe { PowerSetRequest(h, PowerRequestSystemRequired) } == 0 {
        tracing::warn!("wake: PowerSetRequest failed");
        unsafe { CloseHandle(h) };
        return false;
    }
    *held = Some(h as isize);
    true
}

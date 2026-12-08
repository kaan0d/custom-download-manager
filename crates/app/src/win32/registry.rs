//! The registry: the default browser, torrent and magnet handlers, Default apps and running at startup.

#[allow(unused_imports)]
use super::*;

/// A REG_SZ / REG_DWORD value under HKEY_CURRENT_USER\`key` (None when absent).
pub(super) fn reg_string(key: &str, name: &str) -> Option<String> {
    reg_string_in(
        windows_sys::Win32::System::Registry::HKEY_CURRENT_USER,
        key,
        name,
    )
}

/// What the installer's task "Open .torrent files and magnet links with Custom Download
/// Manager" was (tools/installer/cdm.iss writes `1` or `0` on every install): None when no
/// installer wrote it. Only read: the app settles Torrent settings' switch from it once
/// (`Settings::settle_torrent_handler`, #1058), and an upgrade's value is never asked again.
pub fn install_torrents() -> Option<bool> {
    reg_string(r"Software\CustomDownloadManager", "InstallTorrents").map(|v| v.trim() == "1")
}

/// The torrent task of a first install (tools/installer/cdm.iss), to apply once: read and
/// removed. It wins over a list kept from an earlier copy.
pub fn take_setup_torrents() -> Option<bool> {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RegDeleteKeyValueW};
    let key = r"Software\CustomDownloadManager";
    let value = reg_string(key, "SetupTorrents")?;
    let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    // SAFETY: NUL-terminated strings.
    unsafe {
        RegDeleteKeyValueW(
            HKEY_CURRENT_USER,
            wide(key).as_ptr(),
            wide("SetupTorrents").as_ptr(),
        )
    };
    Some(value.trim() == "1")
}

/// Is this program what Windows opens .torrent files with by their class (the user's or
/// everyone's, as HKEY_CLASSES_ROOT merges them): the installer's task, or Torrent settings'
/// switch? A copy elsewhere (another install, a portable one) isn't this one.
pub fn torrent_handler_is_ours() -> bool {
    use windows_sys::Win32::System::Registry::HKEY_CLASSES_ROOT;
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let Some(class) = reg_string_in(HKEY_CLASSES_ROOT, ".torrent", "") else {
        return false;
    };
    let command = format!(r"{}\shell\open\command", class.trim());
    reg_string_in(HKEY_CLASSES_ROOT, &command, "")
        .is_some_and(|c| runs_program(&c, &exe.display().to_string()))
}

/// Does an open command (`"C:\…\customdownloadmanager.exe" "%1"`) start `exe`? Windows' paths
/// are case-insensitive.
pub(super) fn runs_program(command: &str, exe: &str) -> bool {
    !exe.is_empty() && command.to_lowercase().contains(&exe.to_lowercase())
}

#[cfg(test)]
#[path = "tests/torrent_handler_tests.rs"]
pub(super) mod torrent_handler_tests;

/// The default browser (#668): the program https links open with (the user's choice in Default
/// apps, `UserChoice`'s ProgId, and that ProgId's `shell\open\command`), and its file's version.
/// None when it isn't a browser CDM knows (CDM then speaks as Chrome).
pub fn default_browser() -> Option<cdm_engine::agent::Found> {
    use cdm_engine::agent::{Browser, Found};
    use windows_sys::Win32::System::Registry::HKEY_CLASSES_ROOT;
    const HTTPS: &str = r"Software\Microsoft\Windows\Shell\Associations\UrlAssociations\https";
    // Windows 11 keeps the choice in UserChoiceLatest since 2025, its ProgId in a key of its
    // own (UserChoiceLatest\ProgId's ProgId); UserChoice stays, and may be an older choice.
    let prog_id = [r"UserChoiceLatest\ProgId", "UserChoiceLatest", "UserChoice"]
        .iter()
        .find_map(|k| {
            reg_string(&format!(r"{HTTPS}\{k}"), "ProgId").filter(|p| !p.trim().is_empty())
        })?;
    let command = reg_string_in(
        HKEY_CLASSES_ROOT,
        &format!(r"{prog_id}\shell\open\command"),
        "",
    )?;
    let exe = std::path::PathBuf::from(crate::defaultbrowser::windows_program(&command)?);
    let stem = exe.file_stem()?.to_string_lossy().into_owned();
    // Opera starts through its launcher.exe, in a folder named after it ("Opera", "Opera GX").
    let name = if stem.eq_ignore_ascii_case("launcher") {
        exe.parent()?.file_name()?.to_string_lossy().into_owned()
    } else {
        stem
    };
    let browser = Browser::named(&name).or_else(|| Browser::named(&prog_id))?;
    Some(Found {
        browser,
        version: file_version(&exe),
    })
}

/// A program's file version ("157.1.99.55"): its version resource's fixed part.
pub(super) fn file_version(exe: &std::path::Path) -> Option<String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, VS_FIXEDFILEINFO, VerQueryValueW,
    };
    let path: Vec<u16> = exe.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: a NUL-terminated path; the handle argument is optional and ignored.
    let size = unsafe { GetFileVersionInfoSizeW(path.as_ptr(), std::ptr::null_mut()) };
    if size == 0 {
        return None;
    }
    let mut data = vec![0u8; size as usize];
    // SAFETY: `data` holds `size` bytes, as GetFileVersionInfoSizeW asked.
    if unsafe { GetFileVersionInfoW(path.as_ptr(), 0, size, data.as_mut_ptr().cast()) } == 0 {
        return None;
    }
    let root: Vec<u16> = "\\".encode_utf16().chain(Some(0)).collect();
    let (mut info, mut len) = (std::ptr::null_mut::<c_void>(), 0u32);
    // SAFETY: `data` is the version block just read; the pointer returned points into it.
    let ok = unsafe { VerQueryValueW(data.as_ptr().cast(), root.as_ptr(), &mut info, &mut len) };
    if ok == 0 || info.is_null() || (len as usize) < size_of::<VS_FIXEDFILEINFO>() {
        return None;
    }
    // SAFETY: VerQueryValueW returned a VS_FIXEDFILEINFO of `len` bytes inside `data`, which is
    // still alive; read unaligned, as a byte buffer promises no alignment.
    let fixed = unsafe { std::ptr::read_unaligned(info.cast::<VS_FIXEDFILEINFO>()) };
    let (ms, ls) = (fixed.dwFileVersionMS, fixed.dwFileVersionLS);
    Some(format!(
        "{}.{}.{}.{}",
        ms >> 16,
        ms & 0xffff,
        ls >> 16,
        ls & 0xffff
    ))
}

pub(super) fn reg_string_in(
    root: windows_sys::Win32::System::Registry::HKEY,
    key: &str,
    name: &str,
) -> Option<String> {
    use windows_sys::Win32::System::Registry::{RRF_RT_REG_SZ, RegGetValueW};
    let key: Vec<u16> = key.encode_utf16().chain(Some(0)).collect();
    let name: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    let mut buf = vec![0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    // SAFETY: registry read into `buf`, whose size in bytes is passed in `size`.
    let rc = unsafe {
        RegGetValueW(
            root,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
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

/// Whether Windows lets programs that ask for it use paths past `MAX_PATH` (Group Policy's
/// "Enable Win32 long paths", `LongPathsEnabled`; off on a new install): yt-dlp and ffmpeg ask,
/// so a video's files may then pass 259 characters (#1102). Read only.
pub fn long_paths_enabled() -> bool {
    reg_dword_in(
        windows_sys::Win32::System::Registry::HKEY_LOCAL_MACHINE,
        r"SYSTEM\CurrentControlSet\Control\FileSystem",
        "LongPathsEnabled",
    ) == Some(1)
}

pub(super) fn reg_dword_in(
    root: windows_sys::Win32::System::Registry::HKEY,
    key: &str,
    name: &str,
) -> Option<u32> {
    use windows_sys::Win32::System::Registry::{RRF_RT_REG_DWORD, RegGetValueW};
    let key: Vec<u16> = key.encode_utf16().chain(Some(0)).collect();
    let name: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    let mut value: u32 = 0;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: plain registry read into a u32 of the stated size.
    let rc = unsafe {
        RegGetValueW(
            root,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            &mut value as *mut u32 as *mut c_void,
            &mut size,
        )
    };
    (rc == 0).then_some(value)
}

/// The name CDM is listed under in Windows' Default apps: its value in RegisteredApplications,
/// the same as its Capabilities' ApplicationName (Microsoft: "ApplicationName must always match
/// the name that is registered under RegisteredApplications"). tools/installer/cdm.iss writes
/// the same.
pub const REGISTERED_NAME: &str = "Custom Download Manager";
/// CDM's Capabilities (Default apps' list of what it can open), under HKCU or HKLM.
pub(super) const CAPABILITIES: &str = r"Software\CustomDownloadManager\Capabilities";
/// The ProgIDs CDM's Capabilities name: Default apps wants an application-specific one for each
/// file type and protocol, never the generic `magnet` class.
pub(super) const TORRENT_PROGID: &str = "CustomDownloadManager.Torrent";
pub(super) const MAGNET_PROGID: &str = "CustomDownloadManager.Magnet";

/// Make CDM (on) or stop it being (off) what Windows opens magnet links and .torrent files
/// with, for the current user (HKCU; no admin). Off removes only what points at us.
///
/// On writes the classes (`magnet`, `.torrent`), which Windows follows while no one has chosen
/// in Default apps, and registers CDM with Default apps (#1091: Capabilities and
/// RegisteredApplications, so CDM is listed for MAGNET and .torrent). A choice recorded there
/// (UserChoice, hash-protected) stays first: no program can set it, only the user, in Settings →
/// Default apps (`torrent_defaults_elsewhere` tells, `default_apps_page` opens it). An all-users
/// install that registered this program (the installer's HKLM) isn't registered twice.
pub fn set_torrent_handlers(on: bool) {
    use windows_sys::Win32::System::Registry::{
        HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegDeleteTreeW, RegGetValueW,
        RegSetKeyValueW,
    };
    let w = |s: &str| -> Vec<u16> { s.encode_utf16().chain(Some(0)).collect() };
    let set = |key: &str, name: Option<&str>, value: &str| {
        let (key, value) = (w(key), w(value));
        let name = name.map(w);
        // SAFETY: NUL-terminated strings; the size covers the value's bytes.
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ref().map_or(std::ptr::null(), |n| n.as_ptr()),
                REG_SZ,
                value.as_ptr() as *const c_void,
                (value.len() * 2) as u32,
            );
        }
    };
    let get = |key: &str, name: Option<&str>| -> Option<String> {
        let key = w(key);
        let name = name.map(w);
        let mut buf = vec![0u16; 1024];
        let mut len = (buf.len() * 2) as u32;
        // SAFETY: NUL-terminated key/name; `len` is the buffer's size in bytes.
        let r = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ref().map_or(std::ptr::null(), |n| n.as_ptr()),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                buf.as_mut_ptr() as *mut c_void,
                &mut len,
            )
        };
        (r == 0).then(|| String::from_utf16_lossy(&buf[..(len as usize / 2).saturating_sub(1)]))
    };
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let exe = exe.display().to_string();
    let open = format!("\"{exe}\" \"%1\"");
    let icon = format!("\"{exe}\",0");
    if on {
        set("Software\\Classes\\magnet", None, "URL:Magnet link");
        set("Software\\Classes\\magnet", Some("URL Protocol"), "");
        set("Software\\Classes\\magnet\\DefaultIcon", None, &icon);
        set(
            "Software\\Classes\\magnet\\shell\\open\\command",
            None,
            &open,
        );
        let prog = format!("Software\\Classes\\{TORRENT_PROGID}");
        set(&prog, None, "Torrent file");
        set(&format!("{prog}\\DefaultIcon"), None, &icon);
        set(&format!("{prog}\\shell\\open\\command"), None, &open);
        set("Software\\Classes\\.torrent", None, TORRENT_PROGID);
        // Default apps (#1091): CDM listed for MAGNET and .torrent, unless everyone's
        // registration (an all-users install of this program) already lists it.
        if !registered_for_everyone(&exe) {
            let magnet = format!("Software\\Classes\\{MAGNET_PROGID}");
            set(&magnet, None, "URL:Magnet link");
            set(&magnet, Some("URL Protocol"), "");
            set(&format!("{magnet}\\DefaultIcon"), None, &icon);
            set(&format!("{magnet}\\shell\\open\\command"), None, &open);
            set(CAPABILITIES, Some("ApplicationName"), REGISTERED_NAME);
            set(
                CAPABILITIES,
                Some("ApplicationDescription"),
                "Downloads files, videos and torrents",
            );
            set(CAPABILITIES, Some("ApplicationIcon"), &icon);
            set(
                &format!("{CAPABILITIES}\\FileAssociations"),
                Some(".torrent"),
                TORRENT_PROGID,
            );
            set(
                &format!("{CAPABILITIES}\\UrlAssociations"),
                Some("magnet"),
                MAGNET_PROGID,
            );
            set(
                "Software\\RegisteredApplications",
                Some(REGISTERED_NAME),
                CAPABILITIES,
            );
        }
    } else {
        let ours = get("Software\\Classes\\magnet\\shell\\open\\command", None)
            .is_some_and(|c| c.contains(&exe));
        let tree = |k: &str| {
            let k = w(k);
            // SAFETY: NUL-terminated key under HKCU.
            unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, k.as_ptr()) };
        };
        if ours {
            tree("Software\\Classes\\magnet");
        }
        tree(&format!("Software\\Classes\\{TORRENT_PROGID}"));
        let value = |key: &str, name: &str| {
            let (k, n) = (w(key), w(name));
            // SAFETY: NUL-terminated key and value names (empty: the default value).
            unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, k.as_ptr(), n.as_ptr()) };
        };
        // Older installers wrote the ProgID in lower case; Windows' keys ignore case.
        if get("Software\\Classes\\.torrent", None)
            .is_some_and(|c| c.trim().eq_ignore_ascii_case(TORRENT_PROGID))
        {
            value("Software\\Classes\\.torrent", "");
        }
        // Off Default apps' list too (#1091): what this user's registration wrote. A choice made
        // there for CDM then finds no program, and Windows asks again, as for an app removed.
        tree(&format!("Software\\Classes\\{MAGNET_PROGID}"));
        tree(CAPABILITIES);
        if get("Software\\RegisteredApplications", Some(REGISTERED_NAME)).as_deref()
            == Some(CAPABILITIES)
        {
            value("Software\\RegisteredApplications", REGISTERED_NAME);
        }
    }
    // Tell Explorer the associations changed.
    // SAFETY: no pointers are passed.
    unsafe {
        windows_sys::Win32::UI::Shell::SHChangeNotify(
            windows_sys::Win32::UI::Shell::SHCNE_ASSOCCHANGED as i32,
            windows_sys::Win32::UI::Shell::SHCNF_IDLIST,
            std::ptr::null(),
            std::ptr::null(),
        );
    }
}

/// Does everyone's registration (an all-users install, tools/installer/cdm.iss's HKLM) list this
/// program with Default apps? Its magnet ProgID's command starts `exe`.
pub(super) fn registered_for_everyone(exe: &str) -> bool {
    use windows_sys::Win32::System::Registry::HKEY_LOCAL_MACHINE;
    reg_string_in(
        HKEY_LOCAL_MACHINE,
        r"Software\RegisteredApplications",
        REGISTERED_NAME,
    )
    .is_some_and(|c| c.eq_ignore_ascii_case(CAPABILITIES))
        && reg_string_in(
            HKEY_LOCAL_MACHINE,
            &format!(r"Software\Classes\{MAGNET_PROGID}\shell\open\command"),
            "",
        )
        .is_some_and(|c| runs_program(&c, exe))
}

/// Settings → Default apps at CDM's own page (#1091), where the user picks it for MAGNET and
/// .torrent: `registeredAppMachine` names an all-users registration, `registeredAppUser` this
/// user's (Microsoft's "Launch the Default Apps settings page"; Windows 11 since its 2023-04
/// update, earlier ones open Default apps itself).
pub fn default_apps_page() -> String {
    let Ok(exe) = std::env::current_exe() else {
        return "ms-settings:defaultapps".into();
    };
    default_apps_uri(registered_for_everyone(&exe.display().to_string()))
}

pub(super) fn default_apps_uri(everyone: bool) -> String {
    let who = if everyone {
        "registeredAppMachine"
    } else {
        "registeredAppUser"
    };
    // The name, URI-escaped: its only character to escape is the space.
    let name = REGISTERED_NAME.replace(' ', "%20");
    format!("ms-settings:defaultapps?{who}={name}")
}

/// What Windows opens magnet links and .torrent files with when that isn't this program (#1091):
/// the other programs' names (as Windows shows them, else their file), none when CDM opens both.
/// Asked as Windows decides (AssocQueryString: the user's choice in Default apps first, then the
/// classes), after Torrent settings' switch was turned on.
pub fn torrent_defaults_elsewhere() -> Vec<String> {
    use windows_sys::Win32::UI::Shell::{
        ASSOCF_IS_PROTOCOL, ASSOCF_NONE, ASSOCSTR_EXECUTABLE, ASSOCSTR_FRIENDLYAPPNAME,
        AssocQueryStringW,
    };
    let Ok(exe) = std::env::current_exe() else {
        return Vec::new();
    };
    let ask = |what: &str, flags, string| -> Option<String> {
        let what: Vec<u16> = what.encode_utf16().chain(Some(0)).collect();
        let open: Vec<u16> = "open".encode_utf16().chain(Some(0)).collect();
        let mut out = vec![0u16; 1024];
        let mut len = out.len() as u32;
        // SAFETY: the strings end in NUL and outlive the call; `len` is `out`'s size in
        // characters, and the call writes at most that many.
        let hr = unsafe {
            AssocQueryStringW(
                flags,
                string,
                what.as_ptr(),
                open.as_ptr(),
                out.as_mut_ptr(),
                &mut len,
            )
        };
        (hr == 0).then(|| {
            let end = out.iter().position(|&c| c == 0).unwrap_or(out.len());
            String::from_utf16_lossy(&out[..end])
        })
    };
    let handlers =
        [("magnet", ASSOCF_IS_PROTOCOL), (".torrent", ASSOCF_NONE)].map(|(what, flags)| Handler {
            program: ask(what, flags, ASSOCSTR_EXECUTABLE),
            name: ask(what, flags, ASSOCSTR_FRIENDLYAPPNAME),
        });
    others(&handlers, &exe.display().to_string())
}

/// The program Windows opens one kind (magnet links, .torrent files) with: its file and its name.
pub(super) struct Handler {
    program: Option<String>,
    name: Option<String>,
}

/// The names of the handlers that aren't `exe`, each once. One Windows doesn't name (none
/// chosen, nothing found) isn't another program's.
pub(super) fn others(handlers: &[Handler], exe: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for h in handlers {
        let Some(program) = h.program.as_deref().filter(|p| !p.trim().is_empty()) else {
            continue;
        };
        if program.eq_ignore_ascii_case(exe) || runs_program(program, exe) {
            continue;
        }
        let name = h
            .name
            .clone()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| {
                program
                    .rsplit(['\\', '/'])
                    .next()
                    .unwrap_or(program)
                    .to_owned()
            });
        if !names.iter().any(|n| n.eq_ignore_ascii_case(&name)) {
            names.push(name);
        }
    }
    names
}

#[cfg(test)]
#[path = "tests/default_apps_tests.rs"]
pub(super) mod default_apps_tests;

/// The Run key's value CDM keeps its startup entry in (Options → "Launch on startup", the
/// installer's "Start when Windows starts"). An off-screen test copy never touches the user's:
/// it uses `CDM_TEST_RUN_VALUE`'s name when given one, else none at all (#226's checks).
pub(super) fn run_value() -> Option<String> {
    if crate::offscreen() {
        return std::env::var("CDM_TEST_RUN_VALUE")
            .ok()
            .filter(|v| v.starts_with("CustomDownloadManagerTest"));
    }
    Some("CustomDownloadManager".to_owned())
}

pub(super) const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

/// The startup entry's command for the program `exe`: started with the session, CDM waits in
/// the notification area (`/startup`, #226).
pub(super) fn startup_command(exe: &std::path::Path) -> String {
    format!("\"{}\" {}", exe.display(), cdm_ipc::STARTUP)
}

/// A startup entry `value` (a command line) written before #226 for the program `exe`: the same
/// program, without the argument. Another program's entry (a copy of CDM elsewhere) is not this
/// one's to rewrite.
pub(super) fn startup_outdated(value: &str, exe: &std::path::Path) -> bool {
    // The program compared as Windows compares paths: in any case, either slash.
    let norm = |s: &str| s.replace('/', "\\").to_lowercase();
    let exe = norm(&exe.display().to_string());
    let value = value.trim();
    let args = match value.strip_prefix('"') {
        Some(rest) => match rest.split_once('"') {
            Some((program, args)) if norm(program) == exe => args,
            _ => return false,
        },
        // Unquoted (written by hand): the program's path, spaces and all, then its arguments.
        None => match value.get(..exe.len()).zip(value.get(exe.len()..)) {
            Some((program, args))
                if norm(program) == exe && (args.is_empty() || args.starts_with(' ')) =>
            {
                args
            }
            _ => return false,
        },
    };
    !args
        .split_whitespace()
        .any(|a| a.eq_ignore_ascii_case(cdm_ipc::STARTUP))
}

/// Is Custom Download Manager in the user's Run key (set by Options or by the installer's
/// "Start when Windows starts")? The registry is the truth for Options → "Launch on startup".
pub fn run_at_startup() -> bool {
    run_value().is_some_and(|name| {
        reg_string_in(
            windows_sys::Win32::System::Registry::HKEY_CURRENT_USER,
            RUN_KEY,
            &name,
        )
        .is_some()
    })
}

/// The startup entry rewritten with its argument when it was written without (by versions
/// before 0.5.0, or by their installer) for this very program (#226).
pub fn update_run_at_startup() {
    let (Some(name), Ok(exe)) = (run_value(), std::env::current_exe()) else {
        return;
    };
    let value = reg_string_in(
        windows_sys::Win32::System::Registry::HKEY_CURRENT_USER,
        RUN_KEY,
        &name,
    );
    if value.is_some_and(|v| startup_outdated(&v, &exe)) {
        tracing::info!("startup entry written again, to start in the notification area");
        set_run_at_startup(true);
    }
}

pub fn set_run_at_startup(on: bool) {
    use windows_sys::Win32::System::Registry::{
        HKEY_CURRENT_USER, REG_SZ, RegDeleteKeyValueW, RegSetKeyValueW,
    };
    let Some(name) = run_value() else {
        return;
    };
    let key: Vec<u16> = RUN_KEY.encode_utf16().chain(Some(0)).collect();
    let name: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    if on {
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let value: Vec<u16> = startup_command(&exe)
            .encode_utf16()
            .chain(Some(0))
            .collect();
        // SAFETY: NUL-terminated key, name and value; the size covers the value's bytes.
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                REG_SZ,
                value.as_ptr() as *const c_void,
                (value.len() * 2) as u32,
            );
        }
    } else {
        // SAFETY: NUL-terminated key and value name.
        unsafe {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr());
        }
    }
}

#[cfg(test)]
#[path = "tests/startup_tests.rs"]
pub(super) mod startup_tests;

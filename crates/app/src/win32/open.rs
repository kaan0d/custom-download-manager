//! Opening files and folders: Open with, the shell's default verb, the folder opener.

#[allow(unused_imports)]
use super::*;

/// What Explorer's "Open with → Choose another app" asks of the chooser: the "Always use this
/// app" choice may be saved for the file's type (`ALLOW_REGISTRATION`, `REGISTER_EXT`), and the
/// app chosen opens the file (`EXEC`; without it the chooser only records the choice).
pub(super) const OPEN_WITH_FLAGS: windows_sys::Win32::UI::Shell::OPEN_AS_INFO_FLAGS = {
    use windows_sys::Win32::UI::Shell::{OAIF_ALLOW_REGISTRATION, OAIF_EXEC, OAIF_REGISTER_EXT};
    OAIF_ALLOW_REGISTRATION | OAIF_REGISTER_EXT | OAIF_EXEC
};

/// `path` as `SHOpenWithDialog` reads it: the path itself, wide and NUL-ended, with no quotes
/// round it (a path with spaces is one string here, not a command line).
pub(super) fn open_with_file(path: &std::path::Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}

/// Windows' own "Open with" chooser for the file `path` ("How do you want to open this file?"),
/// as Explorer shows it: the app chosen there opens the file (#720). It waits until the chooser
/// is closed, so it is called on a thread of its own (with COM, apartment-threaded, as the shell
/// expects). `Err(HRESULT)` when Windows couldn't show it; closing the chooser without a choice
/// is `Ok`.
///
/// It used to run `rundll32 shell32.dll,OpenAs_RunDLL <path>`, which takes the rest of its
/// command line as the path, quotes included: the quotes a path with a space gets made it a file
/// that isn't there, and the chooser never showed.
pub fn open_with_dialog(path: &std::path::Path) -> Result<(), i32> {
    use windows_sys::Win32::Foundation::ERROR_CANCELLED;
    use windows_sys::Win32::UI::Shell::{OPENASINFO, SHOpenWithDialog};
    com_on_this_thread();
    let file = open_with_file(path);
    let info = OPENASINFO {
        pcszFile: file.as_ptr(),
        pcszClass: std::ptr::null(),
        oaifInFlags: OPEN_WITH_FLAGS,
    };
    // SAFETY: `info` and the NUL-ended `file` it points to outlive the call, which only reads
    // them. No owner window: the window's thread isn't this one, and an owner would tie the two
    // threads' input together while the chooser is open.
    let hr = unsafe { SHOpenWithDialog(std::ptr::null_mut(), &info) };
    // HRESULT_FROM_WIN32(ERROR_CANCELLED): the chooser closed without a choice.
    let cancelled = (0x8007_0000 | ERROR_CANCELLED) as i32;
    if hr >= 0 || hr == cancelled {
        Ok(())
    } else {
        Err(hr)
    }
}

#[cfg(test)]
#[path = "tests/open_with_tests.rs"]
pub(super) mod open_with_tests;

/// Open a file with its registered default application via Win32 `ShellExecuteW` (#811).
///
/// Unlike invoking `explorer.exe <file>`, which fails with `ExitStatus(1)` on archive files
/// (.zip, .7z) when a third-party tool such as 7-Zip is the default handler, `ShellExecuteW`
/// invokes the user's registered file association directly.
///
/// The program starts in the file's folder, as Explorer starts it (#1216): without a folder it
/// would start in CDM's own working folder, which is `C:\Windows\System32` when Windows started
/// CDM with the session, and a downloaded program writing beside itself would be refused there.
pub fn open_file_shell(path: &std::path::Path) -> Result<(), std::io::Error> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    com_on_this_thread();
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let folder: Option<Vec<u16>> = std::path::absolute(path).ok().and_then(|p| {
        p.parent()
            .map(|d| d.as_os_str().encode_wide().chain(Some(0)).collect())
    });
    // SAFETY: lpFile and lpDirectory (or NULL) are null-terminated UTF-16 strings that outlive
    // the call; lpOperation is NULL so Windows executes the default action for the file type.
    let ret = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            std::ptr::null(),
            wide.as_ptr(),
            std::ptr::null(),
            folder.as_ref().map_or(std::ptr::null(), |f| f.as_ptr()),
            SW_SHOWNORMAL,
        )
    };
    let code = ret as usize;
    if code <= 32 {
        let err = std::io::Error::last_os_error();
        return Err(if err.raw_os_error().unwrap_or(0) != 0 {
            err
        } else {
            std::io::Error::from_raw_os_error(code as i32)
        });
    }
    Ok(())
}

#[cfg(test)]
pub(super) mod open_file_as_tests {}

#[cfg(test)]
#[path = "tests/open_file_tests.rs"]
pub(super) mod open_file_tests;

/// The `(Default)` verb under `HKCR\<class>\shell`, when a file manager registers its own verb
/// name (such as `OpenInOneCommander`) instead of `open`: `AssocQueryStringW` with `verb = None`
/// looks up `open` rather than `shell`'s `(Default)` value. The value may list several verbs,
/// comma-separated, in order: the first is the default.
pub(super) fn default_shell_verb(class: &str) -> Option<String> {
    use windows_sys::Win32::System::Registry::HKEY_CLASSES_ROOT;
    reg_string_in(HKEY_CLASSES_ROOT, &format!(r"{class}\shell"), "")
        .as_deref()
        .and_then(first_verb)
}

/// The first verb of a `shell` key's `(Default)` value, which may list several (`a, b`).
pub(super) fn first_verb(value: &str) -> Option<String> {
    let first = value.split(',').next().unwrap_or("").trim();
    (!first.is_empty()).then(|| first.to_owned())
}

/// The program Windows runs to open folders, when that isn't Explorer (a file manager such as
/// Directory Opus or One Commander set up to replace it, #446, #1335); None for Explorer, or
/// when Windows doesn't say.
pub fn folder_opener() -> Option<String> {
    use windows_sys::Win32::UI::Shell::{ASSOCF_NONE, ASSOCSTR_EXECUTABLE, AssocQueryStringW};
    other_folder_opener(default_shell_verb, |class, verb| {
        let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
        let class = wide(class);
        let verb = verb.map(wide);
        let mut out = vec![0u16; 1024];
        let mut len = out.len() as u32;
        // SAFETY: the strings end in NUL and outlive the call; `len` is `out`'s size in
        // characters, and the call writes at most that many.
        let hr = unsafe {
            AssocQueryStringW(
                ASSOCF_NONE,
                ASSOCSTR_EXECUTABLE,
                class.as_ptr(),
                verb.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
                out.as_mut_ptr(),
                &mut len,
            )
        };
        (hr == 0).then(|| {
            let end = out.iter().position(|&c| c == 0).unwrap_or(out.len());
            String::from_utf16_lossy(&out[..end])
        })
    })
}

/// Who opens a folder, asked of `default_verb_for(class)` and `executable_for(class, verb)` as
/// the shell reads it: a folder is a `Directory` first (where a replacement registers its verb,
/// as `shell`'s `(Default)` verb, as the default query, or as `open`), then a `Folder` (where
/// Windows registers Explorer, or another manager sets `Folder\shell`'s `(Default)`). An installed
/// program's other verbs there ("Open with Code") are not the default and aren't asked for.
pub(super) fn other_folder_opener(
    default_verb_for: impl Fn(&str) -> Option<String>,
    executable_for: impl Fn(&str, Option<&str>) -> Option<String>,
) -> Option<String> {
    let dir_default = default_verb_for("Directory");
    let folder_default = default_verb_for("Folder");
    let candidates = [
        dir_default.as_deref().map(|v| ("Directory", Some(v))),
        Some(("Directory", None)),
        Some(("Directory", Some("open"))),
        folder_default.as_deref().map(|v| ("Folder", Some(v))),
        Some(("Folder", None)),
    ];
    let opener = candidates
        .into_iter()
        .flatten()
        .find_map(|(class, verb)| executable_for(class, verb))?;
    let name = opener.rsplit(['\\', '/']).next().unwrap_or(&opener);
    (!name.is_empty() && !name.eq_ignore_ascii_case("explorer.exe")).then_some(opener)
}

#[cfg(test)]
#[path = "tests/folder_opener_tests.rs"]
pub(super) mod folder_opener_tests;

#[cfg(test)]
#[path = "tests/classic_text_tests.rs"]
pub(super) mod classic_text_tests;

//! The Chromium browsers the extension runs in, and where Windows registers the native host for
//! each: one table for the native host (which writes the registry entries) and the app (which
//! lists the browsers and checks the entries are there).

use std::path::{Path, PathBuf};

/// Which manifest a browser reads: Chromium's (`allowed_origins`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Chromium,
}

/// A browser MDM knows by name.
#[derive(Debug)]
pub struct Browser {
    /// Its name in the app (the offer window, Options).
    pub name: &'static str,
    pub family: Family,
}

/// The browsers in the order the window lists them.
pub const BROWSERS: &[Browser] = &[
    Browser {
        name: "Google Chrome",
        family: Family::Chromium,
    },
    Browser {
        name: "Chromium",
        family: Family::Chromium,
    },
    Browser {
        name: "Microsoft Edge",
        family: Family::Chromium,
    },
    Browser {
        name: "Brave",
        family: Family::Chromium,
    },
    Browser {
        name: "Vivaldi",
        family: Family::Chromium,
    },
    Browser {
        name: "Opera",
        family: Family::Chromium,
    },
    Browser {
        name: "Helium",
        family: Family::Chromium,
    },
    Browser {
        name: "Thorium",
        family: Family::Chromium,
    },
    Browser {
        name: "Arc",
        family: Family::Chromium,
    },
    Browser {
        name: "Cra",
        family: Family::Chromium,
    },
];

/// The browser named `name` in the table.
pub fn named(name: &str) -> Option<&'static Browser> {
    BROWSERS.iter().find(|b| b.name == name)
}

/// Windows: the programs of the browsers in the table, with the folder that tells apart those
/// that share a program's name (Chrome, Chromium and Helium all install a `chrome.exe`).
pub const WINDOWS_PROGRAMS: &[(&str, Option<&str>, &str)] = &[
    ("chrome.exe", Some(r"\google\chrome\"), "Google Chrome"),
    ("chrome.exe", Some(r"\imput\helium\"), "Helium"),
    ("chrome.exe", Some(r"\chromium\"), "Chromium"),
    ("msedge.exe", None, "Microsoft Edge"),
    ("brave.exe", None, "Brave"),
    ("vivaldi.exe", None, "Vivaldi"),
    ("opera.exe", None, "Opera"),
    ("thorium.exe", None, "Thorium"),
];

/// Windows: the browser `program` (a full path) is, by its file name and folder; none for a
/// program not in the table (or a `chrome.exe` in another folder).
pub fn windows_named(program: &str) -> Option<&'static str> {
    let lower = program.to_lowercase();
    let file = lower.rsplit(['\\', '/']).next().unwrap_or(&lower);
    WINDOWS_PROGRAMS
        .iter()
        .find(|(exe, folder, _)| *exe == file && folder.is_none_or(|f| lower.contains(f)))
        .map(|(_, _, name)| *name)
}

/// Windows: the program a `shell\open\command` value starts (`"C:\…\zen.exe" -osint -url "%1"`
/// or unquoted `C:\…\x.exe %1`).
pub fn command_program(command: &str) -> Option<String> {
    let c = command.trim();
    let program = if let Some(rest) = c.strip_prefix('"') {
        rest.split('"').next()?
    } else {
        // An ASCII lower case keeps every byte where it was; `to_lowercase` does not (U+0130,
        // U+212A), and slicing `c` with an offset from it would panic or cut a character.
        let end = c.to_ascii_lowercase().find(".exe").map(|i| i + 4)?;
        &c[..end]
    };
    let program = program.trim();
    (!program.is_empty()).then(|| program.to_owned())
}

/// Windows lists Internet Explorer as a browser; it can't run the extension.
pub fn windows_can_run_extension(program: &str) -> bool {
    !program.to_lowercase().ends_with("iexplore.exe")
}

/// A program file that can be run.
fn runs(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    // Windows reads its manifests through the registry, not these folders.
    meta.is_file()
}

/// The program the host manifest at `manifest` starts (its `path`; a relative one, which
/// Windows allows, is beside the manifest), when the manifest can be read.
pub fn manifest_program(manifest: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(manifest).ok()?;
    let json: serde_json::Value = serde_json::from_str(&text).ok()?;
    let path = PathBuf::from(json.get("path")?.as_str()?.trim());
    if path.as_os_str().is_empty() {
        return None;
    }
    Some(match manifest.parent() {
        Some(dir) if path.is_relative() => dir.join(path),
        _ => path,
    })
}

/// The native host's name, which its manifests and registry entries carry.
pub const HOST_NAME: &str = "com.customdownloadmanager.host";

/// Windows: the registry keys the browsers look the native host up under (`<key>\HOST_NAME`'s
/// default value: the manifest's path), under HKCU for one user or HKLM for everyone, each with
/// the family whose manifest it names. Chromium-branded builds (Chromium, Helium, Thorium, Brave
/// and Brave Origin with every channel) read Chromium's first, then Chrome's, as most other forks
/// do (Chromium's `launch_context_win.cc`); Brave's own key is kept for builds that read it.
pub const WINDOWS_HOST_KEYS: [(&str, Family); 4] = [
    (
        r"Software\Google\Chrome\NativeMessagingHosts",
        Family::Chromium,
    ),
    (r"Software\Chromium\NativeMessagingHosts", Family::Chromium),
    (
        r"Software\Microsoft\Edge\NativeMessagingHosts",
        Family::Chromium,
    ),
    (
        r"Software\BraveSoftware\Brave-Browser\NativeMessagingHosts",
        Family::Chromium,
    ),
];

/// Windows: where a browser reads a registry entry for the native host (#1688). The user's
/// `HKCU\Software` is one key for 32-bit and 64-bit programs alike; the computer's
/// `HKLM\Software` has two views, the 32-bit programs' under `WOW6432Node`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegView {
    User,
    Machine32,
    Machine64,
}

impl RegView {
    /// The order the browsers read them in, the first entry found winning even when it leads
    /// nowhere: the user's, then the computer's 32-bit view, then its 64-bit one (Chromium's
    /// `native_process_launcher_win.cc`; Microsoft Edge's and Firefox's documentation, Firefox
    /// from 64 on).
    pub const ORDER: [RegView; 3] = [RegView::User, RegView::Machine32, RegView::Machine64];

    /// `key` (under `Software\`) in this view, as `reg query` and regedit show it.
    pub fn shown(self, key: &str) -> String {
        match self {
            RegView::User => format!(r"HKCU\{key}"),
            RegView::Machine64 => format!(r"HKLM\{key}"),
            RegView::Machine32 => match key.split_once('\\') {
                Some((software, rest)) => format!(r"HKLM\{software}\WOW6432Node\{rest}"),
                None => format!(r"HKLM\WOW6432Node\{key}"),
            },
        }
    }
}

/// Windows: what one browser key's entries for the native host lead to, in each view (#1688).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HostEntries {
    pub user: Option<Holder>,
    pub machine32: Option<Holder>,
    pub machine64: Option<Holder>,
}

impl HostEntries {
    /// The computer's entry the browsers read: the 32-bit view's when there is one.
    pub fn machine(&self) -> Option<&Holder> {
        self.machine32.as_ref().or(self.machine64.as_ref())
    }

    /// The entry the browsers read.
    pub fn read(&self) -> Option<&Holder> {
        self.user.as_ref().or(self.machine())
    }

    /// The computer's 32-bit entry when it is the one read and it gets in the way (#1688): it
    /// leads nowhere, or somewhere else than the 64-bit one, which is never read while it is
    /// there. An old copy's registration, or a 32-bit program's, can leave one behind; the
    /// browser then says "Specified native messaging host not found" although the 64-bit entry
    /// (the one regedit shows first) is right.
    pub fn in_the_way(&self) -> Option<&Holder> {
        if self.user.is_some() {
            return None;
        }
        let read = self.machine32.as_ref()?;
        match &self.machine64 {
            Some(other) => (other != read).then_some(read),
            None => read.dead().then_some(read),
        }
    }
}

/// Windows: whether the entry `value` names `manifest` (Windows' paths are the same in any
/// case).
pub fn names_manifest(value: &str, manifest: &Path) -> bool {
    registered_manifest(value)
        .to_string_lossy()
        .eq_ignore_ascii_case(&manifest.to_string_lossy())
}

/// Off-screen tests only (#1688): `MDM_TEST_REGISTRY`, a key under HKCU starting with this,
/// stands in for every registry entry of the native host. Each view's entries go under its
/// `user`, `machine32` and `machine64` subkeys there, so the registration, its repair and Test
/// browser integration run against them, and never against the browsers' real keys or the
/// computer's (which needs no administrator either).
pub const TEST_REGISTRY_PREFIX: &str = r"Software\MisterDownloadManager-tests\";

/// [`TEST_REGISTRY_PREFIX`]'s key from `MDM_TEST_REGISTRY`, when it is one under it.
pub fn test_registry() -> Option<String> {
    let key = std::env::var("MDM_TEST_REGISTRY").ok()?;
    test_registry_key(key.trim())
}

fn test_registry_key(key: &str) -> Option<String> {
    let key = key.trim_matches('\\');
    let under = key
        .get(..TEST_REGISTRY_PREFIX.len())
        .is_some_and(|p| p.eq_ignore_ascii_case(TEST_REGISTRY_PREFIX));
    let named = key.len() > TEST_REGISTRY_PREFIX.len()
        && !key.split('\\').any(|part| part.is_empty() || part == "..");
    (under && named).then(|| key.to_owned())
}

/// Where `view`'s `key` is: under HKLM (`machine`) or HKCU, and the view to open it in (a test
/// registry's are all plain HKCU keys).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegPlace {
    pub machine: bool,
    pub key: String,
    /// The computer's 32-bit view (`KEY_WOW64_32KEY`, `reg /reg:32`), its 64-bit one, or the
    /// one key there is.
    pub view: Option<RegView>,
}

/// [`RegPlace`] of `key` in `view`, in the test registry `test` when there is one.
pub fn reg_place(view: RegView, key: &str, test: Option<&str>) -> RegPlace {
    if let Some(test) = test {
        let sub = match view {
            RegView::User => "user",
            RegView::Machine32 => "machine32",
            RegView::Machine64 => "machine64",
        };
        return RegPlace {
            machine: false,
            key: format!(r"{test}\{sub}\{key}"),
            view: None,
        };
    }
    RegPlace {
        machine: view != RegView::User,
        key: key.to_owned(),
        view: (view != RegView::User).then_some(view),
    }
}

/// Windows: the manifest a registry entry's value names (quotes and spaces around it dropped).
pub fn registered_manifest(value: &str) -> PathBuf {
    PathBuf::from(value.trim().trim_matches('"'))
}

/// What a browser finds where it looks for the native host (#818).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Holder {
    /// A manifest naming a helper program that runs (this one).
    Alive(PathBuf),
    /// The manifest isn't there (or can't be read): the copy that wrote it is gone, such as one
    /// run from inside a zip, whose temporary folder the archive tool deleted afterwards.
    ManifestGone(PathBuf),
    /// The manifest names a helper program that isn't there or can't be run, or the AppImage's
    /// copy of the helper whose AppImage is gone (this path).
    ProgramGone(PathBuf),
}

impl Holder {
    /// What the manifest at `manifest` leads to.
    pub fn of(manifest: &Path) -> Holder {
        let Some(program) = manifest_program(manifest) else {
            return Holder::ManifestGone(manifest.to_owned());
        };
        if !runs(&program) {
            return Holder::ProgramGone(program);
        }
        Holder::Alive(program)
    }

    /// The helper it leads to is gone: no browser can start it.
    pub fn dead(&self) -> bool {
        !matches!(self, Holder::Alive(_))
    }
}

/// What a copy of MDM does at its start with one browser's registry entries on Windows (#818).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Repair {
    /// Nothing: they work (whichever copy they name: two copies are both legitimate, and
    /// neither takes the other's), or there are none (the setup's box was unticked).
    Keep,
    /// Point the user's entry at this copy: the one there leads nowhere, or there is none and
    /// the computer's leads nowhere.
    Take,
    /// Remove the user's entry, which leads nowhere: the computer's works, and is read once the
    /// user's is gone.
    Clear,
}

/// The [`Repair`] for one browser's entries, the user's (HKCU) and the computer's (HKLM) that
/// the browsers read ([`HostEntries::machine`]: its 32-bit view's first, #1688). The browsers
/// read the user's first, and the computer's only when there is no user's: a user's that leads
/// nowhere hides a computer's that works (Chromium's `launch_context_win.cc`), and a computer's
/// 32-bit one that leads nowhere hides its 64-bit one, so the user gets an entry of their own.
pub fn windows_repair(user: Option<&Holder>, machine: Option<&Holder>) -> Repair {
    match (user, machine) {
        (Some(Holder::Alive(_)), _) => Repair::Keep,
        (Some(_), Some(Holder::Alive(_))) => Repair::Clear,
        (Some(_), _) => Repair::Take,
        (None, Some(m)) if m.dead() => Repair::Take,
        (None, _) => Repair::Keep,
    }
}

/// Whether `program` runs from a folder that is deleted soon after it quits (#818), where a
/// registration would lead the browsers nowhere once it is gone: under the system's temporary
/// folder (where WinRAR, 7-Zip, Windows Explorer and Linux's archive managers put a program run
/// from inside an archive, and where macOS moves an app run from its download, App
/// Translocation), or in an archive tool's own extraction folder wherever its temporary folder
/// was set.
pub fn in_temporary_folder(program: &Path) -> bool {
    temporary(program, &temporary_folders())
}

/// The system's temporary folders: this process's, the system's own, and the usual ones.
fn temporary_folders() -> Vec<PathBuf> {
    let mut dirs = vec![std::env::temp_dir()];
    for var in ["TMP", "TEMP", "TMPDIR"] {
        if let Some(d) = std::env::var_os(var).filter(|d| !d.is_empty()) {
            dirs.push(PathBuf::from(d));
        }
    }
    if let Some(root) = std::env::var_os("SystemRoot") {
        dirs.push(PathBuf::from(root).join("Temp"));
    }

    dirs.retain(|d| d.is_absolute());
    dirs
}

/// [`in_temporary_folder`] with the temporary folders given.
fn temporary(program: &Path, temps: &[PathBuf]) -> bool {
    let program = full_path(program);
    let under = |dir: &PathBuf| {
        let dir = full_path(dir);
        let lower = |p: &Path| PathBuf::from(p.to_string_lossy().to_lowercase());
        lower(&program).starts_with(lower(&dir))
    };
    let extracted = program
        .parent()
        .into_iter()
        .flat_map(Path::components)
        .any(|c| archive_folder(&c.as_os_str().to_string_lossy()));
    extracted || temps.iter().any(under)
}

/// A folder an archive tool extracts a program into to run it from inside the archive, and
/// deletes afterwards: WinRAR's `Rar$EXa…` (`Rar$DIa…` for a drag), 7-Zip's `7zO…` / `7zE…`
/// followed by hex digits, Windows Explorer's `Temp1_<name>.zip`.
fn archive_folder(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let seven = lower.strip_prefix("7z").is_some_and(|rest| {
        rest.len() >= 5
            && rest.starts_with(['o', 'e', 's'])
            && rest[1..].chars().all(|c| c.is_ascii_hexdigit())
    });
    let explorer = lower.strip_prefix("temp").is_some_and(|rest| {
        rest.ends_with(".zip")
            && rest
                .split_once('_')
                .is_some_and(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
    });
    lower.starts_with("rar$") || seven || explorer
}

/// `path` with its links and short names resolved (`C:\Users\MEGAPC~1` is `C:\Users\Mega PC`,
/// macOS' `/tmp` is `/private/tmp`), without Windows' `\\?\` before a drive. A path that isn't
/// there (yet) is resolved as far as it is, the rest kept as given, so it compares with a folder
/// that is; as given when none of it can be read.
fn full_path(path: &Path) -> PathBuf {
    let mut there = path;
    let mut rest = Vec::new();
    let full = loop {
        if let Ok(full) = std::fs::canonicalize(there) {
            break rest
                .iter()
                .rev()
                .fold(full, |p: PathBuf, name| p.join(name));
        }
        match (there.parent(), there.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name);
                there = parent;
            }
            _ => break path.to_owned(),
        }
    };
    let text = full.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => full,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Windows program is a browser by its file name and folder: Chrome, Chromium and Helium
    /// all install a `chrome.exe`.
    #[test]
    fn windows_programs_by_file_and_folder() {
        let n = windows_named;
        assert_eq!(
            n(r"C:\Program Files\Google\Chrome\Application\chrome.exe"),
            Some("Google Chrome")
        );
        assert_eq!(
            n(r"C:\Users\a\AppData\Local\imput\Helium\Application\chrome.exe"),
            Some("Helium")
        );
        assert_eq!(
            n(r"C:\Program Files\Microsoft\Edge\Application\MSEDGE.EXE"),
            Some("Microsoft Edge")
        );
        assert_eq!(n(r"C:\Elsewhere\chrome.exe"), None);
        assert_eq!(n(r"C:\Program Files\Mozilla Firefox\firefox.exe"), None);
    }

    #[test]
    fn programs_from_open_commands() {
        assert_eq!(
            command_program(r#""C:\Program Files\Zen Browser\zen.exe" -osint -url "%1""#)
                .as_deref(),
            Some(r"C:\Program Files\Zen Browser\zen.exe")
        );
        assert_eq!(
            command_program(r"C:\Browsers\x.EXE %1").as_deref(),
            Some(r"C:\Browsers\x.EXE")
        );
        assert_eq!(command_program(r#""""#), None);
        assert_eq!(command_program("rundll32"), None);
        // A program whose name lowercases to more bytes than it has: U+0130 is two bytes,
        // "i" + U+0307 three. A `to_lowercase` offset ran past the end of the first and kept
        // part of the second's arguments.
        assert_eq!(
            command_program("\u{130}.exe").as_deref(),
            Some("\u{130}.exe")
        );
        assert_eq!(
            command_program("\u{130}\u{130}.exe %1").as_deref(),
            Some("\u{130}\u{130}.exe")
        );
        assert!(!windows_can_run_extension(
            r"C:\Program Files\Internet Explorer\iexplore.exe"
        ));
        assert!(windows_can_run_extension(r"C:\x\zen.exe"));
    }

    #[test]
    fn names_are_unique_and_found() {
        for b in BROWSERS {
            assert_eq!(named(b.name).map(|x| x.name), Some(b.name));
        }
        assert!(named("Netscape").is_none());
    }

    #[test]
    fn a_manifests_program() {
        let d = tempfile::tempdir().unwrap();
        let m = d.path().join("host.json");
        let abs = d.path().join("elsewhere").join("host");
        let json = serde_json::json!({ "name": "x", "path": abs, "type": "stdio" });
        std::fs::write(&m, json.to_string()).unwrap();
        assert_eq!(manifest_program(&m), Some(abs));
        std::fs::write(&m, r#"{"name":"x","path":"host.exe"}"#).unwrap();
        assert_eq!(manifest_program(&m), Some(d.path().join("host.exe")));
        for bad in [r#"{"name":"x"}"#, r#"{"path":""}"#, "not json"] {
            std::fs::write(&m, bad).unwrap();
            assert_eq!(manifest_program(&m), None, "{bad}");
        }
        assert_eq!(manifest_program(&d.path().join("none.json")), None);
    }

    /// #818: a copy run from inside an archive, or from anywhere under the temporary folder, is
    /// in a folder that is deleted later; a copy in a folder of its own isn't.
    #[test]
    fn temporary_folders_are_found() {
        let names = [
            ("Rar$EXa34720.17029.rartemp", true),
            ("Rar$DIa1234.5678", true),
            ("7zO8A3B1C2D", true),
            ("7zE0F12AB34", true),
            ("Temp1_MisterDownloadManager-0.5.2-x64.zip", true),
            ("Temp12_x.zip", true),
            ("7-Zip", false),
            ("7zip", false),
            ("7zOops", false),
            ("Templates", false),
            ("Temp_x.zip", false),
            ("MisterDownloadManager-0.5.2-x64", false),
            ("Rar", false),
        ];
        for (name, archive) in names {
            assert_eq!(archive_folder(name), archive, "{name}");
        }
        let (temp, home) = { (r"C:\Users\x\AppData\Local\Temp", r"C:\Users\x") };
        let temps = [PathBuf::from(temp)];
        let at = |p: &str| Path::new(p).join("misterdownloadmanager.exe");
        let rar = format!(r"{temp}/Rar$EXa34720.17029.rartemp/MisterDownloadManager-0.5.2-x64");
        assert!(temporary(&at(&rar), &temps));
        assert!(temporary(&at(&format!("{temp}/mdm")), &temps));
        assert!(temporary(&at(temp), &temps));
        // An archive tool's folder outside the temporary folder (WinRAR's own setting).
        assert!(temporary(&at(&format!("{home}/rt/Rar$EXa1.2")), &temps));
        assert!(!temporary(&at(&format!("{home}/CDM")), &temps));
        assert!(!temporary(&at(&format!("{home}/Temporary/CDM")), &temps));
        assert!(!temporary(&at(&format!("{temp}x/CDM")), &temps));
        let upper = r"C:\USERS\X\APPDATA\LOCAL\TEMP\mdm";
        assert!(temporary(&at(upper), &temps), "Windows' paths ignore case");

        // The folder itself, read through its links and short names, as the system gives it.
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("copy")).unwrap();
        let exe = d.path().join("copy").join("misterdownloadmanager.exe");
        std::fs::write(&exe, b"").unwrap();
        assert!(in_temporary_folder(&exe));
    }

    /// #818: Windows, at a start: only an entry that leads nowhere is repaired; one that works is
    /// never taken, whichever copy it names; a user's that leads nowhere is removed when the
    /// computer's works (the browsers read the user's first).
    #[test]
    fn only_a_dead_registration_is_repaired() {
        let alive = Holder::Alive(PathBuf::from(r"C:\Other\misterdownloadmanager-nmhost.exe"));
        let gone = Holder::ManifestGone(PathBuf::from(r"C:\Temp\Rar$EXa1\x.json"));
        let helper = Holder::ProgramGone(PathBuf::from(r"C:\Old\misterdownloadmanager-nmhost.exe"));
        use Repair::*;
        for (user, machine, repair) in [
            (None, None, Keep),
            (Some(&alive), None, Keep),
            (Some(&alive), Some(&gone), Keep),
            (Some(&alive), Some(&alive), Keep),
            (None, Some(&alive), Keep),
            (Some(&gone), None, Take),
            (Some(&helper), None, Take),
            (Some(&gone), Some(&helper), Take),
            (None, Some(&gone), Take),
            (Some(&gone), Some(&alive), Clear),
            (Some(&helper), Some(&alive), Clear),
        ] {
            assert_eq!(
                windows_repair(user, machine),
                repair,
                "{user:?} {machine:?}"
            );
        }
    }

    /// #1688: Windows' views, in the browsers' order: the user's, then the computer's 32-bit
    /// one, then its 64-bit one. A 32-bit entry that leads nowhere, or elsewhere than the 64-bit
    /// one, is in the way (the browser reads it and never the right one) unless the user's comes
    /// first; at a start it gets the user an entry of their own.
    #[test]
    fn a_32_bit_entry_read_first_is_found_in_the_way() {
        let ours = Holder::Alive(PathBuf::from(r"I:\MDM\misterdownloadmanager-nmhost.exe"));
        let other = Holder::Alive(PathBuf::from(r"C:\Old\misterdownloadmanager-nmhost.exe"));
        let gone = Holder::ManifestGone(PathBuf::from(
            r"C:\Gone\com.customdownloadmanager.host.json",
        ));
        let entries =
            |user: Option<&Holder>, m32: Option<&Holder>, m64: Option<&Holder>| HostEntries {
                user: user.cloned(),
                machine32: m32.cloned(),
                machine64: m64.cloned(),
            };
        // The reporter's: none for the user, a dead 32-bit one over the right 64-bit one.
        let e = entries(None, Some(&gone), Some(&ours));
        assert_eq!(e.machine(), Some(&gone));
        assert_eq!(e.read(), Some(&gone));
        assert_eq!(e.in_the_way(), Some(&gone));
        assert_eq!(windows_repair(e.user.as_ref(), e.machine()), Repair::Take);
        // Another copy's 32-bit one, working: in the way of ours, but it works, so kept.
        let e = entries(None, Some(&other), Some(&ours));
        assert_eq!(e.in_the_way(), Some(&other));
        assert_eq!(windows_repair(e.user.as_ref(), e.machine()), Repair::Keep);
        // Only a 32-bit one, leading nowhere; only a working one; the same as the 64-bit one.
        assert_eq!(entries(None, Some(&gone), None).in_the_way(), Some(&gone));
        assert_eq!(entries(None, Some(&ours), None).in_the_way(), None);
        assert_eq!(entries(None, Some(&ours), Some(&ours)).in_the_way(), None);
        assert_eq!(entries(None, Some(&gone), Some(&gone)).in_the_way(), None);
        // No 32-bit one: the 64-bit one is read; the user's first: nothing else matters.
        let e = entries(None, None, Some(&ours));
        assert_eq!((e.read(), e.in_the_way()), (Some(&ours), None));
        let e = entries(Some(&ours), Some(&gone), Some(&ours));
        assert_eq!((e.read(), e.in_the_way()), (Some(&ours), None));
        // How each is shown (reg query's way).
        let key = r"Software\Microsoft\Edge\NativeMessagingHosts";
        assert_eq!(
            RegView::Machine32.shown(key),
            r"HKLM\Software\WOW6432Node\Microsoft\Edge\NativeMessagingHosts"
        );
        assert_eq!(RegView::Machine64.shown(key), format!(r"HKLM\{key}"));
        assert_eq!(RegView::User.shown(key), format!(r"HKCU\{key}"));
        assert!(names_manifest(
            r#" "i:\mdm\COM.customdownloadmanager.host.json" "#,
            Path::new(r"I:\MDM\com.customdownloadmanager.host.json")
        ));
        assert!(!names_manifest(
            r"C:\Gone\com.customdownloadmanager.host.json",
            Path::new(r"I:\MDM\com.customdownloadmanager.host.json")
        ));
    }

    /// #1688: a test registry stands in for every view only under its own key in HKCU; anything
    /// else (the browsers' keys, a way out with `..`) is refused, and without one each view is
    /// its own place.
    #[test]
    fn only_a_test_key_stands_in_for_the_registry() {
        let key = r"Software\Microsoft\Edge\NativeMessagingHosts";
        let test = r"Software\MisterDownloadManager-tests\run1";
        assert_eq!(test_registry_key(test).as_deref(), Some(test));
        assert_eq!(
            test_registry_key(r"software\misterdownloadmanager-TESTS\run1\").as_deref(),
            Some(r"software\misterdownloadmanager-TESTS\run1")
        );
        for refused in [
            r"Software\MisterDownloadManager-tests",
            r"Software\MisterDownloadManager-tests\",
            r"Software\MisterDownloadManager-tests\..\..\Microsoft",
            r"Software\MisterDownloadManager-tests\a\\b",
            r"Software\Microsoft\Edge\NativeMessagingHosts",
            "",
        ] {
            assert_eq!(test_registry_key(refused), None, "{refused}");
        }
        for (view, sub) in [
            (RegView::User, "user"),
            (RegView::Machine32, "machine32"),
            (RegView::Machine64, "machine64"),
        ] {
            assert_eq!(
                reg_place(view, key, Some(test)),
                RegPlace {
                    machine: false,
                    key: format!(r"{test}\{sub}\{key}"),
                    view: None
                }
            );
        }
        assert_eq!(
            reg_place(RegView::User, key, None),
            RegPlace {
                machine: false,
                key: key.into(),
                view: None
            }
        );
        assert_eq!(
            reg_place(RegView::Machine32, key, None),
            RegPlace {
                machine: true,
                key: key.into(),
                view: Some(RegView::Machine32)
            }
        );
    }
}

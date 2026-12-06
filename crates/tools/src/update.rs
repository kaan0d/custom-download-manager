//! Custom Download Manager updating itself: how this copy was installed, the release file that
//! replaces it, and that file fetched and checked against the release's SHA256SUMS.txt, whose
//! signature by CDM's release key ([`crate::signed_by_mdm`]) is checked first. Putting the file
//! in place is the app's (`crates/app/src/update.rs`): it has to close itself to do it.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::{Error, signed_by_mdm, sum_for};

/// How this copy of CDM was installed: what an update replaces, and how.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Install {
    /// Windows, the setup program.
    Installer,
    /// Windows, the portable zip (a `data` folder next to the program).
    PortableZip,
    /// Windows, the plain zip.
    PlainZip,
    /// Built here: never updated from a release.
    Source,
}

impl Install {
    /// This copy's, from where its program is (found once).
    pub fn detect() -> Install {
        static FOUND: std::sync::OnceLock<Install> = std::sync::OnceLock::new();
        *FOUND.get_or_init(Install::find)
    }

    fn find() -> Install {
        if cfg!(debug_assertions) {
            return Install::Source;
        }
        if cdm_ipc::portable_dir().is_some() {
            return Install::PortableZip;
        }
        let Some(exe) = std::env::current_exe().ok() else {
            return Install::Source;
        };
        let dir = exe.parent().unwrap_or(Path::new("."));
        // The installer leaves its uninstaller next to the program; the zips don't.
        if dir.join("unins000.exe").is_file() {
            Install::Installer
        } else {
            Install::PlainZip
        }
    }

    /// As the bug report form words it (.github/ISSUE_TEMPLATE/bug.yml, "Installed with").
    pub fn label(self) -> &'static str {
        match self {
            Install::Installer => "The installer (setup.exe)",
            Install::PortableZip => "The portable zip",
            Install::PlainZip => "The plain zip",
            Install::Source => "Built from source",
        }
    }

    pub const ALL: [Install; 4] = [
        Install::Installer,
        Install::PortableZip,
        Install::PlainZip,
        Install::Source,
    ];

    /// The release files of `version` that replace this kind of copy on this build's processor
    /// ([`Arch::THIS`]), the one to take first first: see [`Install::assets_on`].
    pub fn assets(self, version: &str) -> Vec<String> {
        self.assets_on(Arch::THIS, version)
    }

    /// The release files of `version` that replace this kind of copy built for `arch` (the names
    /// tools/installer/build.ps1 gives them). The x64 files keep the names they had before there
    /// were others (`setup.exe`, `portable.zip`, `x64.zip`), so every copy installed before finds
    /// its update; the others name their processor (`setup-arm64.exe`, `portable-x86.zip`,
    /// `arm64.zip`). None for a build from source, or for a processor CDM publishes nothing for
    /// (`None`, see [`Arch::THIS`]).
    pub fn assets_on(self, arch: Option<Arch>, version: &str) -> Vec<String> {
        let Some(arch) = arch else {
            return Vec::new();
        };
        let windows = |kind: &str| match arch {
            Arch::X64 => kind.to_owned(),
            other => format!("{kind}-{}", other.name()),
        };
        let tail = match self {
            Install::Source => return Vec::new(),
            Install::Installer => windows("setup") + ".exe",
            Install::PortableZip => windows("portable") + ".zip",
            Install::PlainZip => arch.name().to_owned() + ".zip",
        };
        vec![format!("CustomDownloadManager-{version}-{tail}")]
    }
}

/// The processor a release file is built for, as the Windows files' names say it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arch {
    /// 64-bit Intel and AMD (x86-64).
    X64,
    /// 64-bit ARM (Windows on ARM).
    Arm64,
    /// 32-bit Intel and AMD.
    X86,
}

impl Arch {
    /// This build's processor. A copy built for x64 and run emulated on an ARM PC says x64: it
    /// updates to the x64 files until the ARM build is installed. None for a processor CDM
    /// publishes nothing for (a build from source on RISC-V, ...): it never updates itself.
    pub const THIS: Option<Arch> = if cfg!(target_arch = "x86_64") {
        Some(Arch::X64)
    } else if cfg!(target_arch = "aarch64") {
        Some(Arch::Arm64)
    } else if cfg!(target_arch = "x86") {
        Some(Arch::X86)
    } else {
        None
    };

    /// `x64`, `arm64`, `x86`.
    pub fn name(self) -> &'static str {
        match self {
            Arch::X64 => "x64",
            Arch::Arm64 => "arm64",
            Arch::X86 => "x86",
        }
    }
}

/// How far a download is: bytes so far, and of how many (0 while unknown).
#[derive(Default, Debug)]
pub struct Progress {
    pub got: AtomicU64,
    pub total: AtomicU64,
}

impl Progress {
    pub fn fraction(&self) -> Option<f32> {
        let total = self.total.load(Ordering::Relaxed);
        (total > 0).then(|| self.got.load(Ordering::Relaxed) as f32 / total as f32)
    }
}

/// Fetch release file `name` from `assets` (name, download address) into `dir` with CDM's own
/// engine (`net`), after checking the release's SHA256SUMS.txt is signed by CDM's key, and check
/// the file against it. Returns the file.
pub async fn fetch(
    assets: &[(String, String)],
    name: &str,
    dir: &Path,
    net: &cdm_engine::Options,
    progress: &Progress,
) -> Result<PathBuf, Error> {
    let url = |file: &str| {
        assets
            .iter()
            .find(|(n, _)| n == file)
            .map(|(_, u)| u.clone())
            .ok_or_else(|| Error::Missing(file.to_owned()))
    };
    let client = crate::client(net, &url("SHA256SUMS.txt")?)?;
    let sums = crate::signed_list(
        &client,
        &url("SHA256SUMS.txt")?,
        &url("SHA256SUMS.txt.sig")?,
        signed_by_mdm,
    )
    .await?;
    let expected =
        sum_for(&sums, name).ok_or_else(|| Error::Missing(format!("checksum for {name}")))?;
    std::fs::create_dir_all(dir)?;
    let file = dir.join(name);
    // Downloaded under a name of its own, renamed once it checks out.
    let part = dir.join(format!("{name}.download"));
    crate::fetch_verified(&url(name)?, &part, expected, net, Some(progress)).await?;
    std::fs::rename(&part, &file)?;
    crate::mark_downloaded(&file, &url(name)?);
    Ok(file)
}

/// Unpack every file of `zip` into `dest`, keeping its folders (nothing can climb out of it).
pub fn unzip(zip: &Path, dest: &Path) -> Result<(), Error> {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(zip)?)
        .map_err(|e| Error::BadRelease(e.to_string()))?;
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| Error::BadRelease(e.to_string()))?;
        let Some(path) = entry.enclosed_name() else {
            continue;
        };
        let out = dest.join(path);
        if entry.is_dir() {
            std::fs::create_dir_all(&out)?;
            continue;
        }
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::io::copy(&mut entry, &mut std::fs::File::create(&out)?)?;
    }
    Ok(())
}

/// The one folder an unpacked release holds (its files are inside it), or `dir` itself.
pub fn single_folder(dir: &Path) -> PathBuf {
    let entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|r| r.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    match entries.as_slice() {
        [only] if only.is_dir() => only.clone(),
        _ => dir.to_owned(),
    }
}

/// Put every file of folder `new` into `target` (the program's folder), keeping `keep` (a
/// portable copy's `data`). A file in use (the running programs) is renamed to `<name>.old`
/// first, which Windows allows, and removed on the next start ([`remove_old`]).
pub fn replace_files(new: &Path, target: &Path, keep: &[&str]) -> Result<(), Error> {
    for entry in std::fs::read_dir(new)?.flatten() {
        let name = entry.file_name();
        if keep.iter().any(|k| name == *k) {
            continue;
        }
        let (from, to) = (entry.path(), target.join(&name));
        if from.is_dir() {
            std::fs::create_dir_all(&to)?;
            replace_files(&from, &to, &[])?;
            continue;
        }
        if to.exists() {
            let old = target.join(format!("{}.old", name.to_string_lossy()));
            let _ = std::fs::remove_file(&old);
            std::fs::rename(&to, &old)?;
        }
        if std::fs::rename(&from, &to).is_err() {
            std::fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

/// Remove what [`replace_files`] set aside in `dir` (and its folders) once nothing runs it.
pub fn remove_old(dir: &Path) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.extension().is_some_and(|e| e == "old") {
                let _ = std::fs::remove_dir_all(&path);
            } else if path.file_name().is_some_and(|n| n != "data") {
                remove_old(&path);
            }
        } else if path.extension().is_some_and(|e| e == "old") {
            let _ = std::fs::remove_file(&path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A server for `files` (published name → fixture file), one answer per connection.
    fn serve(files: Vec<(&'static str, &'static str)>) -> String {
        use std::io::{BufRead, BufReader, Write};
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for conn in listener.incoming().flatten() {
                let mut line = String::new();
                BufReader::new(&conn).read_line(&mut line).unwrap();
                let path = line
                    .split(' ')
                    .nth(1)
                    .unwrap_or("/")
                    .trim_start_matches('/');
                let body = files
                    .iter()
                    .find(|(name, _)| *name == path)
                    .and_then(|(_, f)| std::fs::read(dir.join(f)).ok());
                let mut out = &conn;
                match body {
                    Some(b) => {
                        let head = format!(
                            "HTTP/1.1 200 OK
Content-Length: {}
Connection: close

",
                            b.len()
                        );
                        let _ = out.write_all(head.as_bytes());
                        let _ = out.write_all(&b);
                    }
                    None => {
                        let _ = out.write_all(
                            b"HTTP/1.1 404 Not Found
Content-Length: 0
Connection: close

",
                        );
                    }
                }
            }
        });
        base
    }

    #[tokio::test]
    async fn a_release_file_is_taken_only_from_a_list_signed_by_mdm() {
        let zip = "MisterDownloadManager-9.9.9-x64.zip";
        let setup = "MisterDownloadManager-9.9.9-setup.exe";
        let assets = |base: &str| -> Vec<(String, String)> {
            ["SHA256SUMS.txt", "SHA256SUMS.txt.sig", zip, setup]
                .iter()
                .map(|n| (n.to_string(), format!("{base}/{n}")))
                .collect()
        };
        let base = serve(vec![
            ("SHA256SUMS.txt", "cdm-SHA256SUMS.txt"),
            ("SHA256SUMS.txt.sig", "cdm-SHA256SUMS.txt.sig"),
            (zip, zip),
            // Not what the signed list says it is.
            (setup, "cdm-SHA256SUMS.txt"),
        ]);
        let dir = tempfile::tempdir().unwrap();
        // Through CDM's own engine, as the app fetches it.
        let net = crate::net(cdm_engine::Proxy::None);
        let progress = Progress::default();
        let file = fetch(&assets(&base), zip, dir.path(), &net, &progress)
            .await
            .unwrap();
        let len = std::fs::metadata(&file).unwrap().len();
        assert_eq!(progress.got.load(Ordering::Relaxed), len);
        assert_eq!(progress.fraction(), Some(1.0));
        let out = dir.path().join("out");
        unzip(&file, &out).unwrap();
        assert_eq!(
            std::fs::read(single_folder(&out).join("misterdownloadmanager.exe")).unwrap(),
            b"new program"
        );
        // A file that isn't the one the signed list names is refused, and not kept.
        let err = fetch(
            &assets(&base),
            setup,
            dir.path(),
            &net,
            &Progress::default(),
        )
        .await;
        assert!(matches!(err, Err(Error::BadChecksum)), "{err:?}");
        assert!(!dir.path().join(setup).exists());
        // Nothing of it is left behind (its part file, its resume state).
        let left: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with(setup))
            .collect();
        assert!(left.is_empty(), "{left:?}");
        // A list signed by another key (yt-dlp's real one) is refused.
        let base = serve(vec![
            ("SHA256SUMS.txt", "SHA2-256SUMS"),
            ("SHA256SUMS.txt.sig", "SHA2-256SUMS.sig"),
            (zip, zip),
        ]);
        let err = fetch(&assets(&base), zip, dir.path(), &net, &Progress::default()).await;
        assert!(matches!(err, Err(Error::BadSignature)), "{err:?}");
    }

    #[test]
    fn every_kind_has_its_release_file() {
        let x64 = Some(Arch::X64);
        assert_eq!(
            Install::Installer.assets_on(x64, "0.2.2"),
            ["CustomDownloadManager-0.2.2-setup.exe"]
        );
        assert_eq!(
            Install::PortableZip.assets_on(x64, "0.2.2"),
            ["CustomDownloadManager-0.2.2-portable.zip"]
        );
        assert_eq!(
            Install::PlainZip.assets_on(x64, "0.2.2"),
            ["CustomDownloadManager-0.2.2-x64.zip"]
        );
        assert!(Install::Source.assets_on(x64, "1.0.0").is_empty());
        // This build asks for its own processor's.
        assert_eq!(
            Install::Installer.assets("1.0.0"),
            Install::Installer.assets_on(Arch::THIS, "1.0.0")
        );
        let labels: std::collections::HashSet<_> = Install::ALL.iter().map(|i| i.label()).collect();
        assert_eq!(labels.len(), Install::ALL.len());
    }

    /// Windows on ARM and 32-bit Windows update to their own processor's files, never to x64's.
    #[test]
    fn each_processor_updates_to_its_own_files() {
        let (arm, x86) = (Some(Arch::Arm64), Some(Arch::X86));
        assert_eq!(
            Install::Installer.assets_on(arm, "1.0.0"),
            ["CustomDownloadManager-1.0.0-setup-arm64.exe"]
        );
        assert_eq!(
            Install::PortableZip.assets_on(arm, "1.0.0"),
            ["CustomDownloadManager-1.0.0-portable-arm64.zip"]
        );
        assert_eq!(
            Install::PlainZip.assets_on(arm, "1.0.0"),
            ["CustomDownloadManager-1.0.0-arm64.zip"]
        );
        assert_eq!(
            Install::Installer.assets_on(x86, "1.0.0"),
            ["CustomDownloadManager-1.0.0-setup-x86.exe"]
        );
        assert_eq!(
            Install::PortableZip.assets_on(x86, "1.0.0"),
            ["CustomDownloadManager-1.0.0-portable-x86.zip"]
        );
        assert_eq!(
            Install::PlainZip.assets_on(x86, "1.0.0"),
            ["CustomDownloadManager-1.0.0-x86.zip"]
        );
        // A processor CDM publishes nothing for never updates itself.
        for install in Install::ALL {
            assert!(install.assets_on(None, "1.0.0").is_empty());
        }
        // Each kind and processor has a name of its own: no copy takes another's file.
        let mut seen = std::collections::HashMap::new();
        for arch in [Arch::X64, Arch::Arm64, Arch::X86] {
            for install in Install::ALL {
                for name in install.assets_on(Some(arch), "1.0.0") {
                    if let Some(other) = seen.insert(name.clone(), (install, arch)) {
                        panic!("{name}: {other:?} and {:?}", (install, arch));
                    }
                }
            }
        }
    }

    /// The Windows names are build.ps1's and cdm.iss's: x64's as before, the others with their
    /// processor.
    #[test]
    fn the_windows_names_are_build_ps1_s() {
        let script = include_str!("../../../tools/installer/build.ps1").replace("\r\n", "\n");
        assert!(script.contains(
            "\nNew-Zip \"CustomDownloadManager-$version-portable$suffix\" $true\nNew-Zip \"CustomDownloadManager-$version-$Arch\" $false\n"
        ));
        assert!(script.contains("$suffix = if ($Arch -eq \"x64\") { \"\" } else { \"-$Arch\" }"));
        assert!(script.contains("[ValidateSet(\"x64\", \"arm64\", \"x86\")]"));
        let iss = include_str!("../../../tools/installer/cdm.iss").replace("\r\n", "\n");
        assert!(iss.contains(
            "#if Arch == \"x64\"\nOutputBaseFilename=CustomDownloadManager-{#AppVersion}-setup\n#else\nOutputBaseFilename=CustomDownloadManager-{#AppVersion}-setup-{#Arch}\n#endif"
        ));
        for arch in [Arch::X64, Arch::Arm64, Arch::X86] {
            let (a, suffix) = match arch {
                Arch::X64 => ("x64", String::new()),
                other => (other.name(), format!("-{}", other.name())),
            };
            assert_eq!(
                Install::Installer.assets_on(Some(arch), "1.0.0"),
                [format!("CustomDownloadManager-1.0.0-setup{suffix}.exe")]
            );
            assert_eq!(
                Install::PortableZip.assets_on(Some(arch), "1.0.0"),
                [format!("CustomDownloadManager-1.0.0-portable{suffix}.zip")]
            );
            assert_eq!(
                Install::PlainZip.assets_on(Some(arch), "1.0.0"),
                [format!("CustomDownloadManager-1.0.0-{a}.zip")]
            );
        }
    }

    #[test]
    fn files_are_replaced_and_the_old_ones_set_aside_then_removed() {
        let root = tempfile::tempdir().unwrap();
        let (new, target) = (root.path().join("new"), root.path().join("app"));
        std::fs::create_dir_all(new.join("extension")).unwrap();
        std::fs::create_dir_all(target.join("data")).unwrap();
        std::fs::write(new.join("cdm.exe"), "new").unwrap();
        std::fs::write(new.join("extension").join("manifest.json"), "new").unwrap();
        std::fs::write(new.join("data"), "must not land").unwrap();
        std::fs::write(target.join("cdm.exe"), "old").unwrap();
        std::fs::write(target.join("data").join("downloads.json"), "mine").unwrap();
        replace_files(&new, &target, &["data"]).unwrap();
        assert_eq!(
            std::fs::read_to_string(target.join("cdm.exe")).unwrap(),
            "new"
        );
        assert_eq!(
            std::fs::read_to_string(target.join("cdm.exe.old")).unwrap(),
            "old"
        );
        assert_eq!(
            std::fs::read_to_string(target.join("extension").join("manifest.json")).unwrap(),
            "new"
        );
        assert_eq!(
            std::fs::read_to_string(target.join("data").join("downloads.json")).unwrap(),
            "mine"
        );
        remove_old(&target);
        assert!(!target.join("cdm.exe.old").exists());
        assert!(target.join("cdm.exe").exists());
    }

    #[test]
    fn a_zip_unpacks_into_its_folder_and_nothing_climbs_out() {
        use std::io::Write;
        let root = tempfile::tempdir().unwrap();
        let zip_path = root.path().join("r.zip");
        let mut w = zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
        let opts = zip::write::SimpleFileOptions::default();
        w.start_file("CustomDownloadManager-9.9.9-x64/cdm.exe", opts)
            .unwrap();
        w.write_all(b"exe").unwrap();
        w.start_file("../escape.txt", opts).unwrap();
        w.write_all(b"no").unwrap();
        w.finish().unwrap();
        let out = root.path().join("out");
        unzip(&zip_path, &out).unwrap();
        let folder = single_folder(&out);
        assert_eq!(std::fs::read(folder.join("cdm.exe")).unwrap(), b"exe");
        assert!(!root.path().join("escape.txt").exists());
    }
}

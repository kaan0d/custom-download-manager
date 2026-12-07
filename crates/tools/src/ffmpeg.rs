//! ffmpeg for merging video and audio (D-011, user 2026-10-30), on Windows: CDM's own build
//! (#2316), ffmpeg made from its source with only what CDM uses (tools/ffmpeg/build.sh, about a
//! tenth of a general-purpose build) for x64, ARM64 and 32-bit Windows
//! (`cdm-ffmpeg-<ffmpeg version>-<CDM build>-<win64|winarm64|win32>.zip`, published by
//! .github/workflows/ffmpeg.yml). Downloaded on first need, its `bin/` unpacked into
//! `tools/ffmpeg/<version>/`, switched to atomically, the previous version kept.
//!
//! The zip is installed only when its SHA-256 is the one the release's `checksums.sha256` gives.
//! The list is not signed: this trusts GitHub's HTTPS and this repository's release.

use std::path::{Path, PathBuf};

use crate::autoupdate::Got;
use crate::{Error, Installed, mark_downloaded, newer};

/// This repository's `ffmpeg` release.
const RELEASE: &str = "https://github.com/kaan0d/custom-download-manager/releases/download/ffmpeg";
/// Its checksum list (`hash  name` lines).
const SUMS: &str = "checksums.sha256";

/// Why the ffmpeg release let no build in.
#[derive(Debug, thiserror::Error)]
pub enum ListError {
    /// Its checksum list couldn't be fetched (why).
    #[error("it couldn't be downloaded ({0})")]
    Unavailable(Box<Error>),
    /// It names no build for this system and processor.
    #[error("it names no build for {0}")]
    NoBuild(String),
    /// The downloaded build's SHA-256 isn't the one the list gives.
    #[error("the downloaded build isn't the one it names")]
    NotListed,
}

/// The name of CDM's Windows build for this processor (`win64`, `winarm64`, `win32`); None off
/// Windows, where the system's ffmpeg is used.
pub fn build() -> Option<&'static str> {
    build_for(std::env::consts::OS, std::env::consts::ARCH)
}

/// Whether CDM downloads an ffmpeg of its own on this system ([`build`]). Where it doesn't, the
/// person's own (chosen in Helpers) or the system's is used.
pub fn available() -> bool {
    build().is_some()
}

/// [`build`] for a system and a processor, as Rust names them (`std::env::consts`).
fn build_for(os: &str, arch: &str) -> Option<&'static str> {
    match (os, arch) {
        ("windows", "x86_64") => Some("win64"),
        ("windows", "aarch64") => Some("winarm64"),
        ("windows", "x86") => Some("win32"),
        _ => None,
    }
}

/// The version CDM gives its build named `name` for `build` (`win64`):
/// `cdm-ffmpeg-9.1-20261203-win64.zip` → `9.1.20261203`, ffmpeg's stable line then the build's
/// date (tools/ffmpeg/build.sh's `CDM_BUILD`). None for another name or another processor's.
fn own_version(name: &str, build: &str) -> Option<String> {
    let rest = name
        .strip_prefix("cdm-ffmpeg-")?
        .strip_suffix(&format!("-{build}.zip"))?;
    let (version, date) = rest.rsplit_once('-')?;
    let parts: Vec<&str> = version.split('.').collect();
    let numeric = |v: &str| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit());
    let ok = (2..=3).contains(&parts.len())
        && parts.iter().all(|p| numeric(p))
        && date.len() == 8
        && numeric(date);
    ok.then(|| format!("{}.{}.{date}", parts[0], parts[1]))
}

/// The newest build for `build` in `sums`: its version, file name and SHA-256.
fn newest<'a>(sums: &'a str, build: &str) -> Option<(String, &'a str, [u8; 32])> {
    sums.lines()
        .filter_map(|l| {
            let (sum, name) = l.split_once(char::is_whitespace)?;
            let name = name.trim_start();
            let sum = hex::decode(sum).ok()?.try_into().ok()?;
            Some((own_version(name, build)?, name, sum))
        })
        .reduce(|a, b| if newer(&b.0, &a.0) { b } else { a })
}

/// The ffmpeg to use: the person's own (`chosen`, #51), else CDM's install in `dir`
/// (`dir/ffmpeg/current.json`), if any and still there; else the system's own. Its `exe` is
/// `ffmpeg(.exe)`; yt-dlp is given its folder.
pub fn installed(dir: &Path) -> Option<Installed> {
    let own = crate::chosen::chosen(dir, crate::chosen::Helper::Ffmpeg).or_else(|| own(dir));
    own.or_else(|| crate::system::installed("ffmpeg"))
}

/// CDM's own install in `dir`.
fn own(dir: &Path) -> Option<Installed> {
    std::fs::read(dir.join("ffmpeg").join("current.json"))
        .ok()
        .and_then(|text| serde_json::from_slice::<Installed>(&text).ok())
        .filter(|i| i.exe.is_file())
}

/// Install the release's newest build into `dir` unless the installed one is as new, the
/// zip downloaded with CDM's engine (`net`), counted into `progress`.
pub async fn install_latest(
    dir: &Path,
    net: &cdm_engine::Options,
    progress: Option<&crate::progress::Progress>,
) -> Result<Installed, Error> {
    // The person's own copy: theirs to update (#51).
    if let Some(mine) = crate::chosen::chosen(dir, crate::chosen::Helper::Ffmpeg) {
        return Ok(mine);
    }
    install_with(dir, net, progress, None).await?;
    own(dir).ok_or_else(|| Error::Missing("ffmpeg after its install".into()))
}

/// [`install_latest`] for `autoupdate`: that build, installed when it is newer than
/// the version in use and than `floor` (a version the person went back from), switched to now or
/// once the runs using ffmpeg end.
pub(crate) async fn install_with(
    dir: &Path,
    net: &cdm_engine::Options,
    progress: Option<&crate::progress::Progress>,
    floor: Option<&str>,
) -> Result<Got, Error> {
    let system = (std::env::consts::OS, std::env::consts::ARCH);
    install_from(dir, net, progress, floor, RELEASE, system).await
}

/// [`install_with`] from the release at `release`, for `system` (its OS and processor, as Rust
/// names them).
async fn install_from(
    dir: &Path,
    net: &cdm_engine::Options,
    progress: Option<&crate::progress::Progress>,
    floor: Option<&str>,
    release: &str,
    (os, arch): (&str, &str),
) -> Result<Got, Error> {
    let Some(target) = build_for(os, arch) else {
        return Err(Error::Missing({
            "ffmpeg build for this processor (choose your own ffmpeg in Helpers)".into()
        }));
    };
    let root = dir.join("ffmpeg");
    let _installing = crate::autoupdate::installing(&root, "ffmpeg")?;
    let sums_url = format!("{release}/{SUMS}");
    let sums = async {
        let client = crate::client(net, &sums_url)?;
        crate::get_bytes(&client, &sums_url).await
    }
    .await
    .map_err(|e| Error::FfmpegList(ListError::Unavailable(Box::new(e))))?;
    let sums = String::from_utf8_lossy(&sums);
    let (version, name, sha256) = newest(&sums, target)
        .ok_or_else(|| Error::FfmpegList(ListError::NoBuild(format!("{os} {arch}"))))?;
    // Never the same again, never older, never at or below `floor`.
    if own(dir).is_some_and(|c| !newer(&version, &c.version))
        || floor.is_some_and(|f| !newer(&version, f))
    {
        return Ok(Got {
            latest: version,
            settled: None,
        });
    }
    // Already here (staged, or kept after going back): switched to, not downloaded again.
    if let Some(here) = crate::autoupdate::kept(&root, &version) {
        let settled = Some(crate::autoupdate::settle(&root, here)?);
        return Ok(Got {
            latest: version,
            settled,
        });
    }
    // Download to a file beside the install (about 7 MB), checked against the list's SHA-256.
    std::fs::create_dir_all(&root)?;
    // Named by its checksum: one build's cut-off download resumes, never another's.
    let zip_path = root.join(format!("ffmpeg-{}.zip", hex::encode(&sha256[..8])));
    let url = format!("{release}/{name}");
    match crate::fetch_verified(&url, &zip_path, sha256, net, progress).await {
        Err(Error::BadChecksum) => return Err(Error::FfmpegList(ListError::NotListed)),
        got => got?,
    }
    let res = unpack(&zip_path, &root, &version, &url);
    let _ = std::fs::remove_file(&zip_path);
    let exe = res?;
    tracing::info!("ffmpeg {version} verified against its release's checksum and installed");
    let settled = Some(crate::autoupdate::settle(
        &root,
        Installed {
            version: version.clone(),
            exe,
        },
    )?);
    Ok(Got {
        latest: version,
        settled,
    })
}

/// Unpack the zip's `bin/` (ffmpeg.exe, ffprobe.exe and their DLLs) into `root/<version>/`.
fn unpack(zip_path: &Path, root: &Path, version: &str, from: &str) -> Result<PathBuf, Error> {
    if version.is_empty() || version.contains(['/', '\\', ':']) || version.starts_with('.') {
        return Err(Error::BadRelease(format!("version {version:?}")));
    }
    let folder = root.join(version);
    std::fs::create_dir_all(&folder)?;
    let mut zip = zip::ZipArchive::new(std::fs::File::open(zip_path)?)
        .map_err(|e| Error::BadRelease(e.to_string()))?;
    for i in 0..zip.len() {
        let mut entry = zip
            .by_index(i)
            .map_err(|e| Error::BadRelease(e.to_string()))?;
        // Only plain files directly in a `bin` folder, by their own name (nothing can climb out).
        let Some(path) = entry.enclosed_name() else {
            continue;
        };
        let in_bin = path
            .parent()
            .and_then(Path::file_name)
            .is_some_and(|p| p == "bin");
        let Some(name) = path.file_name().map(|n| n.to_owned()) else {
            continue;
        };
        if !entry.is_file() || !in_bin {
            continue;
        }
        let dest = folder.join(&name);
        let mut out = std::fs::File::create(&dest)?;
        std::io::copy(&mut entry, &mut out)?;
        if Path::new(&name).extension().is_some_and(|e| e == "exe") {
            mark_downloaded(&dest, from);
        }
    }
    let exe = folder.join("ffmpeg.exe");
    if !exe.is_file() {
        return Err(Error::Missing("ffmpeg.exe in the build".into()));
    }
    Ok(exe)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unpacks_only_bin_files() {
        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("b.zip");
        {
            use std::io::Write;
            let mut w = zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
            let opts = zip::write::SimpleFileOptions::default();
            for (name, data) in [
                ("ffmpeg-n9.0/bin/ffmpeg.exe", "exe"),
                ("ffmpeg-n9.0/bin/avcodec-62.dll", "dll"),
                ("ffmpeg-n9.0/doc/readme.txt", "doc"),
                ("ffmpeg-n9.0/LICENSE.txt", "lic"),
            ] {
                w.start_file(name, opts).unwrap();
                w.write_all(data.as_bytes()).unwrap();
            }
            w.finish().unwrap();
        }
        let exe = unpack(&zip_path, dir.path(), "9.0.20261028", "https://x/").unwrap();
        let folder = exe.parent().unwrap();
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "exe");
        assert!(folder.join("avcodec-62.dll").is_file());
        assert!(!folder.join("readme.txt").exists());
        assert!(!folder.join("LICENSE.txt").exists());
    }

    /// Each processor takes the newest build named for it, never another's.
    #[test]
    fn each_processor_takes_its_newest_build() {
        assert_eq!(build_for("windows", "x86_64"), Some("win64"));
        assert_eq!(build_for("windows", "aarch64"), Some("winarm64"));
        assert_eq!(build_for("windows", "x86"), Some("win32"));
        assert_eq!(build_for("linux", "x86_64"), None);
        assert_eq!(available(), build().is_some());
        let v = |name: &str| own_version(name, "win64");
        assert_eq!(
            v("cdm-ffmpeg-9.0.3-20261203-win64.zip").as_deref(),
            Some("9.0.20261203")
        );
        for other in [
            "cdm-ffmpeg-9.1-20261203-winarm64.zip",
            "cdm-ffmpeg-9.1-2026120-win64.zip",
            "cdm-ffmpeg-9-20261203-win64.zip",
            "cdm-ffmpeg-9.x-20261203-win64.zip",
            "ffmpeg-9.1-20261203-win64.zip",
        ] {
            assert_eq!(v(other), None, "{other}");
        }
        let (a, b) = (hex::encode([1; 32]), hex::encode([2; 32]));
        let sums = format!(
            "{b}  cdm-ffmpeg-10.0-20261203-win64.zip
             {a}  cdm-ffmpeg-9.1-20261209-win64.zip
             {a}  cdm-ffmpeg-11.0-20261203-winarm64.zip
"
        );
        assert_eq!(
            newest(&sums, "win64"),
            Some((
                "10.0.20261203".to_owned(),
                "cdm-ffmpeg-10.0-20261203-win64.zip",
                [2; 32]
            ))
        );
        assert_eq!(newest("not a list", "win64"), None);
    }

    /// A zip of the build's layout holding `exe` as its ffmpeg.exe.
    fn zip_of(path: &Path, exe: &str) {
        use std::io::Write;
        let mut w = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        let opts = zip::write::SimpleFileOptions::default();
        for (name, data) in [
            ("ffmpeg-n9.0/bin/ffmpeg.exe", exe),
            ("ffmpeg-n9.0/bin/avcodec-62.dll", "dll"),
            ("ffmpeg-n9.0/LICENSE.txt", "lic"),
        ] {
            w.start_file(name, opts).unwrap();
            w.write_all(data.as_bytes()).unwrap();
        }
        w.finish().unwrap();
    }

    /// End to end against a lab server: the build the checksum list names is installed; a zip
    /// that isn't the one it names and no list at all install nothing.
    #[tokio::test]
    async fn installs_only_the_build_the_checksum_list_names() {
        let files = tempfile::tempdir().unwrap();
        let f = files.path();
        let x64 = "cdm-ffmpeg-9.1-20261203-win64.zip";
        let arm = "cdm-ffmpeg-9.1-20261203-winarm64.zip";
        zip_of(&f.join(x64), "the listed build");
        zip_of(&f.join(arm), "another build");
        let sum: [u8; 32] =
            <sha2::Sha256 as sha2::Digest>::digest(std::fs::read(f.join(x64)).unwrap()).into();
        std::fs::write(
            f.join(SUMS),
            format!(
                "{}  {x64}\n{}  {arm}\n",
                hex::encode(sum),
                hex::encode([7; 32])
            ),
        )
        .unwrap();
        let lab = cdm_labserver::LabServer::start(cdm_labserver::Config {
            files: Some(f.to_owned()),
            ..Default::default()
        })
        .await
        .unwrap();
        let release = lab.url("/files");
        let net = crate::net(cdm_engine::Proxy::None);
        let install = async |dir: &Path, release: &str, arch: &str| {
            install_from(dir, &net, None, None, release, ("windows", arch)).await
        };

        let tools = tempfile::tempdir().unwrap();
        let d = tools.path();
        let got = install(d, &release, "x86_64").await.unwrap();
        assert_eq!(got.latest, "9.1.20261203");
        let now = own(d).unwrap();
        assert_eq!(
            std::fs::read_to_string(&now.exe).unwrap(),
            "the listed build"
        );
        let again = install(d, &release, "x86_64").await.unwrap();
        assert!(again.settled.is_none());

        let fresh = tempfile::tempdir().unwrap();
        let err = install(fresh.path(), &release, "aarch64").await;
        assert!(
            matches!(err, Err(Error::FfmpegList(ListError::NotListed))),
            "{err:?}"
        );
        let err = install(fresh.path(), &lab.url("/files/gone"), "x86_64").await;
        assert!(
            matches!(err, Err(Error::FfmpegList(ListError::Unavailable(_)))),
            "{err:?}"
        );
        assert!(own(fresh.path()).is_none());
    }
}

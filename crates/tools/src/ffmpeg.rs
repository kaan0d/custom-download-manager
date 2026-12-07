//! ffmpeg for merging video and audio (D-011, user 2026-10-30), on Windows: BtbN's LGPL "shared"
//! build (ffmpeg.org's download page links to it) of the newest stable line, for x64 and ARM64.
//! Downloaded on first need, its `bin/` unpacked into `tools/ffmpeg/<line>/`, switched to
//! atomically, the previous version kept.
//!
//! The zip is installed only when its SHA-256 is the one the same release's `checksums.sha256`
//! gives. BtbN signs nothing, so this trusts GitHub's HTTPS and BtbN's release.

use std::path::{Path, PathBuf};

use crate::autoupdate::Got;
use crate::{Error, Installed, mark_downloaded, newer};

/// BtbN's `latest` release: fixed addresses, its files remade each day.
const RELEASE: &str = "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest";
/// Its checksum list (`hash  name` lines).
const SUMS: &str = "checksums.sha256";

/// Why BtbN's release let no build in.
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

/// BtbN's name for this processor's Windows build (`win64`, `winarm64`); None where it builds
/// none, and the person's or the system's ffmpeg is used.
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
        _ => None,
    }
}

/// The stable line of an LGPL shared asset for `build` (`win64`, `winarm64`), named as BtbN's
/// `latest` release names it (`ffmpeg-n9.0-latest-win64-lgpl-shared-9.0.zip`) or as a dated build
/// does (`ffmpeg-n9.0.2-47-gb204e94e90-win64-lgpl-shared-9.0.zip`) → `9.0`. Never the development
/// (`master`, `ffmpeg-N-…`) builds, nor another processor's.
fn stable_line<'a>(name: &'a str, build: &str) -> Option<&'a str> {
    let rest = name.strip_prefix("ffmpeg-n")?.strip_suffix(".zip")?;
    let (head, line) = rest.rsplit_once(&format!("-{build}-lgpl-shared-"))?;
    let numeric = |v: &str| !v.is_empty() && v.split('.').all(|p| p.parse::<u32>().is_ok());
    let (version, build) = head.split_once('-')?;
    let of_line = version == line || version.starts_with(&format!("{line}."));
    let build_ok = build == "latest"
        || build.split_once("-g").is_some_and(|(n, hash)| {
            n.parse::<u32>().is_ok() && hash.chars().all(|c| c.is_ascii_hexdigit())
        });
    (numeric(line) && numeric(version) && of_line && build_ok).then_some(line)
}

/// The newest stable line's build for `build` in `sums`: its line, file name and SHA-256.
fn newest<'a>(sums: &'a str, build: &str) -> Option<(&'a str, &'a str, [u8; 32])> {
    sums.lines()
        .filter_map(|l| {
            let (sum, name) = l.split_once(char::is_whitespace)?;
            let name = name.trim_start();
            let sum = hex::decode(sum).ok()?.try_into().ok()?;
            Some((stable_line(name, build)?, name, sum))
        })
        .max_by_key(|(line, ..)| {
            line.split('.')
                .filter_map(|p| p.parse::<u32>().ok())
                .collect::<Vec<_>>()
        })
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

/// Install BtbN's newest stable build into `dir` unless the installed one is as new, the
/// zip downloaded with CDM's engine (`net`), counted into `progress`.
pub async fn install_latest(
    dir: &Path,
    net: &cdm_engine::Options,
    progress: Option<&crate::update::Progress>,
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
    progress: Option<&crate::update::Progress>,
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
    progress: Option<&crate::update::Progress>,
    floor: Option<&str>,
    release: &str,
    (os, arch): (&str, &str),
) -> Result<Got, Error> {
    let Some(btbn) = build_for(os, arch) else {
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
    let (line, name, sha256) = newest(&sums, btbn)
        .ok_or_else(|| Error::FfmpegList(ListError::NoBuild(format!("{os} {arch}"))))?;
    let version = line.to_owned();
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
    // Download to a file beside the install (about 80 MB), checked against the list's SHA-256.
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

    fn line(name: &str) -> Option<&str> {
        stable_line(name, "win64")
    }

    #[test]
    fn picks_stable_lgpl_shared_builds_only() {
        assert_eq!(
            line("ffmpeg-n9.0-latest-win64-lgpl-shared-9.0.zip"),
            Some("9.0")
        );
        assert_eq!(line("ffmpeg-n9.0-latest-win64-lgpl-9.0.zip"), None);
        assert_eq!(line("ffmpeg-master-latest-win64-lgpl-shared.zip"), None);
        assert_eq!(line("ffmpeg-n9.0-latest-win64-gpl-shared-9.0.zip"), None);
        assert_eq!(line("ffmpeg-n8.1-latest-win64-lgpl-shared-9.0.zip"), None);
        // A dated build's names (what GitHub calls "latest" while BtbN remakes its own).
        assert_eq!(
            line("ffmpeg-n9.0.2-47-gb204e94e90-win64-lgpl-shared-9.0.zip"),
            Some("9.0")
        );
        assert_eq!(
            line("ffmpeg-n8.1.3-34-ga35157abb9-win64-lgpl-shared-8.1.zip"),
            Some("8.1")
        );
        for other in [
            "ffmpeg-N-128406-g1fe6854fd9-win64-lgpl-shared.zip",
            "ffmpeg-n9.0.2-47-gb204e94e90-win64-lgpl-9.0.zip",
            "ffmpeg-n9.0.2-47-gb204e94e90-win64-gpl-shared-9.0.zip",
            "ffmpeg-n9.0.2-47-gb204e94e90-linux64-lgpl-shared-9.0.tar.xz",
            "ffmpeg-n8.1.3-34-ga35157abb9-win64-lgpl-shared-9.0.zip",
            "ffmpeg-n9.0.2-x-gzz-win64-lgpl-shared-9.0.zip",
            // Windows on ARM's: not x64's.
            "ffmpeg-n9.0-latest-winarm64-lgpl-shared-9.0.zip",
        ] {
            assert_eq!(line(other), None, "{other}");
        }
    }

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

    /// Each processor takes BtbN's build for it, of the newest stable line, never another's.
    #[test]
    fn each_processor_takes_its_newest_build() {
        assert_eq!(build_for("windows", "x86_64"), Some("win64"));
        assert_eq!(build_for("windows", "aarch64"), Some("winarm64"));
        assert_eq!(build_for("windows", "x86"), None);
        assert_eq!(build_for("linux", "x86_64"), None);
        assert_eq!(available(), build().is_some());
        let (a, b, c) = (
            hex::encode([1; 32]),
            hex::encode([2; 32]),
            hex::encode([3; 32]),
        );
        let sums = format!(
            "{c}  ffmpeg-master-latest-win64-lgpl-shared.zip\n\
             {a}  ffmpeg-n9.1-latest-win64-lgpl-shared-9.1.zip\n\
             {b}  ffmpeg-n10.0-latest-win64-lgpl-shared-10.0.zip\n\
             {c}  ffmpeg-n11.0-latest-winarm64-lgpl-shared-11.0.zip\n"
        );
        assert_eq!(
            newest(&sums, "win64"),
            Some((
                "10.0",
                "ffmpeg-n10.0-latest-win64-lgpl-shared-10.0.zip",
                [2; 32]
            ))
        );
        assert_eq!(newest(&sums, "winarm64").map(|n| n.0), Some("11.0"));
        assert_eq!(newest("not a list", "win64"), None);
    }

    /// A zip of BtbN's layout holding `exe` as its ffmpeg.exe.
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
        let x64 = "ffmpeg-n9.1-latest-win64-lgpl-shared-9.1.zip";
        let arm = "ffmpeg-n9.1-latest-winarm64-lgpl-shared-9.1.zip";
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
        assert_eq!(got.latest, "9.1");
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

//! Whether GitHub's releases have a newer version: asked once as the app starts and by Options →
//! General → Check now. A copy installed by the setup offers Update: only when it is pressed,
//! this processor's setup is downloaded from the release over HTTPS, checked against the
//! release's SHA256SUMS.txt and run silently (`/VERYSILENT /RELAUNCH`: no wizard; it asks this
//! CDM to quit, replaces the files and starts the new version). A setup that stops early leaves
//! this CDM running with the reason; one that fails after CDM quit starts the old CDM again
//! (tools/installer/cdm.iss) and the next start says so ([`failed_earlier`]). A portable or zip
//! copy opens the release's page instead.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use cdm_tools::github;
use sha2::{Digest, Sha256};

use crate::version::VERSION;

const REPO: &str = "kaan0d/custom-download-manager";
/// The release's list of checksums.
const SUMS: &str = "SHA256SUMS.txt";
/// The most a setup may weigh: an answer past it is not a setup.
const MOST: usize = 200 << 20;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    NotAsked,
    Checking,
    Latest,
    /// The newer version's number.
    Newer(String),
    Failed,
}

/// Where Update stands.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Install {
    #[default]
    Idle,
    /// Downloading the setup: how far, when its size is known.
    Downloading(Option<f32>),
    /// The setup runs: it asks CDM to quit and starts the new version, so this one goes away.
    Started,
    /// Why it did not finish, with the setup's log named. Update can be pressed again.
    Failed(String),
}

static STATE: Mutex<State> = Mutex::new(State::NotAsked);
static INSTALL: Mutex<Install> = Mutex::new(Install::Idle);
/// This copy was installed by the setup (asked beside the window, with the check).
static INSTALLED: AtomicBool = AtomicBool::new(false);

pub fn state() -> State {
    STATE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn set(state: State) {
    *STATE.lock().unwrap_or_else(|e| e.into_inner()) = state;
}

pub fn install_state() -> Install {
    INSTALL.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn set_install(state: Install) {
    *INSTALL.lock().unwrap_or_else(|e| e.into_inner()) = state;
}

/// Whether Update can download and run the setup here: an installed copy with a newer version
/// found. Otherwise the release's page is the way.
pub fn can_install() -> bool {
    INSTALLED.load(Ordering::Relaxed) && matches!(state(), State::Newer(_))
}

/// The latest release's page.
pub fn page() -> String {
    github::latest_page(github::WEB, REPO)
}

/// Ask GitHub, beside the window; [`state`] has the answer.
pub fn check(rt: &tokio::runtime::Handle, ctx: &egui::Context) {
    if state() == State::Checking {
        return;
    }
    set(State::Checking);
    let ctx = ctx.clone();
    rt.spawn(async move {
        let here = std::env::current_exe().ok();
        let installed = here
            .as_deref()
            .and_then(Path::parent)
            .is_some_and(installed_by_setup);
        INSTALLED.store(installed, Ordering::Relaxed);
        // The same test server the setup comes from, in an off-screen test copy.
        let (web, _) = base_of(
            crate::offscreen(),
            std::env::var("CDM_TEST_UPDATE_BASE").ok(),
        );
        let tag = async {
            let url = url::Url::parse(&github::latest_page(&web, REPO)).ok()?;
            let client = cdm_engine::hop_client(&Default::default(), &url).ok()?;
            github::latest_tag(&client, &web, REPO)
                .await
                .map_err(|e| tracing::info!("update check: {e}"))
                .ok()
        }
        .await;
        set(tag.map_or(State::Failed, |t| of_tag(&t, VERSION)));
        ctx.request_repaint();
    });
}

/// Update, pressed: the newer version's setup downloaded, checked and run, beside the window
/// ([`install_state`] says how it goes). Nothing without a newer version on an installed copy.
pub fn install(rt: &tokio::runtime::Handle, ctx: &egui::Context) {
    let State::Newer(version) = state() else {
        return;
    };
    if !can_install() || matches!(install_state(), Install::Downloading(_)) {
        return;
    }
    let Some(name) = setup_name(&version, std::env::consts::ARCH) else {
        set_install(Install::Failed(
            "No update for this version or computer".into(),
        ));
        return;
    };
    set_install(Install::Downloading(None));
    let ctx = ctx.clone();
    rt.spawn(async move {
        let (base, test) = base_of(
            crate::offscreen(),
            std::env::var("CDM_TEST_UPDATE_BASE").ok(),
        );
        let wake = ctx.clone();
        let got = fetch_setup(&base, &version, &name, test, move |f| {
            set_install(Install::Downloading(f));
            wake.request_repaint();
        })
        .await;
        match got.and_then(|bytes| save(&name, &bytes)) {
            // Checked: a setup that could not start (blocked, refused) says so. It waits on a
            // thread of its own, not the runtime's: the setup asks this CDM to quit, and the
            // runtime waits for its blocking tasks as CDM ends, so a task waiting for the setup
            // held CDM open until the setup gave up (30 s) and the update never happened.
            Ok(path) => {
                std::thread::spawn(move || {
                    match run_setup(&path, &version) {
                        Ok(()) => set_install(Install::Started),
                        Err(e) => {
                            tracing::warn!("update: {e}");
                            set_install(Install::Failed(e));
                        }
                    }
                    ctx.request_repaint();
                });
            }
            Err(e) => {
                tracing::warn!("update: {e}");
                set_install(Install::Failed(e));
                ctx.request_repaint();
            }
        }
    });
}

/// The file in the data folder that says an update to a version was started: still there at the
/// next start with this version still running, the update did not finish.
fn pending_file() -> Option<PathBuf> {
    cdm_ipc::data_dir().map(|d| d.join("update-pending"))
}

/// The setup's own log of the update ([`run_setup`]).
pub fn log_file() -> PathBuf {
    std::env::temp_dir().join("cdm-update").join("setup.log")
}

/// At start: the version an earlier run began to update to and did not reach, once (None: no
/// update was under way, or it arrived). The note is cleared by this.
pub fn failed_earlier() -> Option<String> {
    let file = pending_file()?;
    let target = std::fs::read_to_string(&file).ok()?;
    let _ = std::fs::remove_file(&file);
    let target = target.trim();
    let failed = matches!(of_tag(target, VERSION), State::Newer(_));
    if failed {
        // The app was gone when the setup failed: its own log's last lines go in ours.
        let log = std::fs::read(log_file()).unwrap_or_default();
        let log = String::from_utf8_lossy(&log);
        let lines: Vec<&str> = log.lines().filter(|l| !l.trim().is_empty()).collect();
        let tail = lines[lines.len().saturating_sub(15)..].join(
            "
",
        );
        tracing::warn!(
            "update to {target} did not finish; the setup's log ends:
{tail}"
        );
    }
    failed.then(|| target.to_owned())
}

/// What a setup's exit code says (Inno Setup's): the ones that mean something to a user.
fn why_it_stopped(code: i32) -> &'static str {
    match code {
        5 => "cancelled",
        8 => "CDM didn't close in time (it may be finishing a download)",
        1 | 2 => "couldn't start",
        _ => "stopped unexpectedly",
    }
}

/// Run the checked `setup` for `version` with no window and wait for it. It asks this CDM to quit
/// and replaces the files; the new version starts by itself. An error: the setup did not start or
/// stopped before it was done; the version is then not marked as pending, and this CDM, still
/// here or started again by the setup, says why.
fn run_setup(setup: &Path, version: &str) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let log = log_file();
    let pending = pending_file();
    if let Some(file) = &pending {
        let _ = std::fs::write(file, version);
    }
    let forget = || {
        if let Some(file) = &pending {
            let _ = std::fs::remove_file(file);
        }
    };
    tracing::info!(
        "update: running {} silently, log {}",
        setup.display(),
        log.display()
    );
    let mut cmd = std::process::Command::new(setup);
    cmd.args([
        "/VERYSILENT",
        "/SUPPRESSMSGBOXES",
        "/NORESTART",
        "/RELAUNCH",
    ])
    .raw_arg(format!("/LOG=\"{}\"", log.display()));
    if let Some(dir) = setup.parent() {
        cmd.current_dir(dir);
    }
    let mut child = cmd.spawn().map_err(|e| {
        forget();
        format!("Couldn't start setup: {e}")
    })?;
    set_install(Install::Started);
    let status = child.wait().map_err(|e| {
        forget();
        format!("Setup didn't finish: {e}")
    })?;
    if status.success() {
        return Ok(());
    }
    forget();
    let code = status.code().unwrap_or(-1);
    Err(format!(
        "{} (code {code}). Its log: {}",
        why_it_stopped(code),
        log.display()
    ))
}

/// The checked setup written to a folder of its own in TEMP, to be run from there.
fn save(name: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    let dir = std::env::temp_dir().join("cdm-update");
    std::fs::create_dir_all(&dir).map_err(|e| format!("Couldn't save setup: {e}"))?;
    let path = dir.join(name);
    std::fs::write(&path, bytes).map_err(|e| format!("Couldn't save setup: {e}"))?;
    Ok(path)
}

/// Whether the copy in `dir` was put there by the setup: its uninstaller beside it, and no
/// `data` folder (a portable copy's). The zips have neither uninstaller nor registration.
fn installed_by_setup(dir: &Path) -> bool {
    dir.join("unins000.exe").is_file() && !dir.join("data").is_dir()
}

/// The setup's file name in release `version` for processor `arch` (`std::env::consts::ARCH`),
/// as tools/installer/build.ps1 names them; None for a processor with no setup.
fn setup_name(version: &str, arch: &str) -> Option<String> {
    // It goes into a file name: only what a version is made of.
    if version.is_empty()
        || !(version.chars()).all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
    {
        return None;
    }
    let suffix = match arch {
        "x86_64" => "",
        "aarch64" => "-arm64",
        "x86" => "-x86",
        _ => return None,
    };
    Some(format!("CustomDownloadManager-{version}-setup{suffix}.exe"))
}

/// Where releases are downloaded from, and whether that is a test's server: GitHub, or
/// CDM_TEST_UPDATE_BASE (`var`) in an off-screen test copy only; never in a normal run.
fn base_of(offscreen: bool, var: Option<String>) -> (String, bool) {
    match var {
        Some(base) if offscreen => (base, true),
        _ => (github::WEB.to_owned(), false),
    }
}

/// An address the download may go to: HTTPS on GitHub or its file servers; a test's server
/// anywhere.
fn allowed(url: &url::Url, test: bool) -> bool {
    let host = url.host_str().unwrap_or_default();
    test || (url.scheme() == "https"
        && (host == "github.com" || host.ends_with(".githubusercontent.com")))
}

/// `name`'s line in a SHA256SUMS.txt: its checksum, lower case.
fn sum_of(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|l| {
        let (hash, file) = l.trim().split_once(char::is_whitespace)?;
        let file = file.trim_start().trim_start_matches('*');
        (file == name && hash.len() == 64).then(|| hash.to_ascii_lowercase())
    })
}

/// Whether `bytes` are `name` as `sums` lists it; a name not listed is refused.
fn verify(bytes: &[u8], sums: &str, name: &str) -> Result<(), String> {
    let want =
        sum_of(sums, name).ok_or_else(|| format!("Update check failed: no checksum for {name}"))?;
    if hex::encode(Sha256::digest(bytes)) == want {
        Ok(())
    } else {
        Err(format!("Update file is damaged: {name}"))
    }
}

/// Release `version`'s setup `name` and its checksums from `base`, the setup checked against
/// them. `progress` hears how far the setup's download is.
async fn fetch_setup(
    base: &str,
    version: &str,
    name: &str,
    test: bool,
    progress: impl Fn(Option<f32>),
) -> Result<Vec<u8>, String> {
    let policy = reqwest::redirect::Policy::custom(move |a| {
        if a.previous().len() >= 10 || !allowed(a.url(), test) {
            a.stop()
        } else {
            a.follow()
        }
    });
    let client = reqwest::Client::builder()
        .redirect(policy)
        .user_agent(concat!("CustomDownloadManager/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| e.to_string())?;
    let tag = format!("v{version}");
    let get = |file: &str| {
        let url = github::download_url(base, REPO, &tag, file);
        let client = client.clone();
        let file = file.to_owned();
        async move {
            let url = url::Url::parse(&url).map_err(|e| e.to_string())?;
            if !allowed(&url, test) {
                return Err(format!(
                    "Blocked update download from an unexpected link: {url}"
                ));
            }
            let resp = client.get(url).send().await.map_err(|e| e.to_string())?;
            if !resp.status().is_success() || !allowed(resp.url(), test) {
                return Err(format!("{file}: {}", resp.status()));
            }
            Ok(resp)
        }
    };
    let sums = get(SUMS).await?.text().await.map_err(|e| e.to_string())?;
    // Refused before the setup is downloaded at all.
    sum_of(&sums, name).ok_or_else(|| format!("Update check failed: no checksum for {name}"))?;
    let mut resp = get(name).await?;
    let total = resp.content_length().filter(|n| *n > 0);
    let mut bytes = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|e| e.to_string())? {
        bytes.extend_from_slice(&chunk);
        if bytes.len() > MOST {
            return Err(format!("Update file is unexpectedly large: {name}"));
        }
        progress(total.map(|t| bytes.len() as f32 / t as f32));
    }
    verify(&bytes, &sums, name)?;
    Ok(bytes)
}

/// What release `tag` (`vX.Y.Z`) says to version `current`. A tag that is no version (the
/// repository's `ffmpeg` release) is nothing newer.
fn of_tag(tag: &str, current: &str) -> State {
    let numbers = |v: &str| {
        v.split('.')
            .map(str::parse)
            .collect::<Result<Vec<u32>, _>>()
            .ok()
    };
    let found = tag.strip_prefix('v').unwrap_or(tag);
    match (numbers(found), numbers(current)) {
        (Some(new), Some(old)) if new > old => State::Newer(found.to_owned()),
        _ => State::Latest,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_higher_version_is_newer() {
        assert_eq!(of_tag("v0.10.0", "0.9.1"), State::Newer("0.10.0".into()));
        assert_eq!(of_tag("v0.6.0", "0.6.0"), State::Latest);
        assert_eq!(of_tag("v0.5.2", "0.6.0"), State::Latest);
        assert_eq!(of_tag("ffmpeg", "0.6.0"), State::Latest);
    }

    /// Each processor's setup as build.ps1 names it; none for one without a setup.
    #[test]
    fn the_setup_is_this_processors() {
        for bad in ["", "1.0/../x", "1.0;x", "1.0 x", "1.0:x"] {
            assert_eq!(setup_name(bad, "x86_64"), None, "{bad}");
        }
        assert!(setup_name("1.0.0-rc1", "x86_64").is_some());
        assert_eq!(
            setup_name("0.8.0", "x86_64").unwrap(),
            "CustomDownloadManager-0.8.0-setup.exe"
        );
        assert_eq!(
            setup_name("0.8.0", "aarch64").unwrap(),
            "CustomDownloadManager-0.8.0-setup-arm64.exe"
        );
        assert_eq!(
            setup_name("0.8.0", "x86").unwrap(),
            "CustomDownloadManager-0.8.0-setup-x86.exe"
        );
        assert_eq!(setup_name("0.8.0", "riscv64"), None);
    }

    /// The checksum must be listed and match; another file's line or a changed byte is refused.
    #[test]
    fn the_setup_must_match_its_listed_checksum() {
        let name = "CustomDownloadManager-0.8.0-setup.exe";
        let bytes = b"the setup";
        let sum = hex::encode(Sha256::digest(bytes));
        let sums = format!("{sum}  {name}\n{sum}  CustomDownloadManager-0.8.0-x64.zip\n");
        assert_eq!(verify(bytes, &sums, name), Ok(()));
        assert!(verify(b"the setuq", &sums, name).is_err());
        let other = format!("{sum}  CustomDownloadManager-0.8.0-x64.zip\n");
        assert!(verify(bytes, &other, name).is_err(), "missing checksum");
        assert!(verify(bytes, "", name).is_err());
        // sha256sum's binary mark and upper case are read too.
        let upper = format!("{}  *{name}", sum.to_uppercase());
        assert_eq!(verify(bytes, &upper, name), Ok(()));
    }

    /// Installed: the uninstaller beside the exe and no portable data folder.
    #[test]
    fn only_a_copy_the_setup_installed_updates_itself() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!installed_by_setup(dir.path()), "a zip's copy");
        std::fs::write(dir.path().join("unins000.exe"), b"").unwrap();
        assert!(installed_by_setup(dir.path()));
        std::fs::create_dir(dir.path().join("data")).unwrap();
        assert!(!installed_by_setup(dir.path()), "a portable copy");
    }

    /// The test server's address counts only in an off-screen test copy; only HTTPS on GitHub
    /// otherwise.
    #[test]
    fn a_test_base_works_only_in_a_test_copy() {
        let var = Some("http://127.0.0.1:9".to_owned());
        assert_eq!(base_of(false, var.clone()), (github::WEB.to_owned(), false));
        assert_eq!(base_of(true, None), (github::WEB.to_owned(), false));
        assert_eq!(base_of(true, var), ("http://127.0.0.1:9".to_owned(), true));
        let u = |s: &str| url::Url::parse(s).unwrap();
        assert!(allowed(&u("https://github.com/a"), false));
        assert!(allowed(
            &u("https://release-assets.githubusercontent.com/x"),
            false
        ));
        assert!(!allowed(&u("http://github.com/a"), false));
        assert!(!allowed(&u("https://example.com/a"), false));
        assert!(!allowed(&u("https://github.com.example.com/a"), false));
    }

    /// A local server playing the release: the setup downloads and is checked; a changed setup
    /// or a missing checksum is refused; without the test flag the plain HTTP server is refused.
    #[tokio::test]
    async fn the_setup_downloads_from_a_release_and_is_checked() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let name = "CustomDownloadManager-9.9.9-setup.exe";
        let setup = vec![7u8; 300_000];
        let mut changed = setup.clone();
        changed[0] = 8;
        let sums = format!("{}  {name}\n", hex::encode(Sha256::digest(&setup))).into_bytes();
        let other = format!("{}  other.zip\n", "0".repeat(64)).into_bytes();
        // The answers, one per request, in order.
        let answers = vec![sums.clone(), setup.clone(), sums, changed, other];
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            for out in answers {
                let (mut c, _) = listener.accept().await.unwrap();
                let mut buf = vec![0; 4096];
                let _ = c.read(&mut buf).await.unwrap();
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    out.len()
                );
                c.write_all(head.as_bytes()).await.unwrap();
                c.write_all(&out).await.unwrap();
            }
        });
        let fetch = |test| fetch_setup(&base, "9.9.9", name, test, |_| {});
        assert_eq!(fetch(true).await.unwrap(), setup);
        let e = fetch(true).await.unwrap_err();
        assert!(e.contains("is damaged"), "{e}");
        let e = fetch(true).await.unwrap_err();
        assert!(e.contains("no checksum"), "{e}");
        server.await.unwrap();
        // Outside a test the local server is never asked.
        let e = fetch(false).await.unwrap_err();
        assert!(e.contains("unexpected link"), "{e}");
    }
}

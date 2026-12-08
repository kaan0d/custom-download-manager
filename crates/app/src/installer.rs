//! The setup: the program carrying its other files at its end is its own installer
//! (tools/installer/build.ps1 appends them), and the installed copy removes itself with
//! `/uninstall`. One window for both, for the current user only (no administrator rights).
//!
//! Over an installed copy it is an update: one button, that copy's folder and choices kept, the
//! app closed first. `/quiet` does either without a window (the exit code says how it went).
//!
//! The appended part: a zip, its length as 8 bytes (little-endian), then [`MAGIC`].
//!
//! `CDM_SETUP_TEST=<folder>` keeps a test run out of the user's system: it installs there, its
//! registry entries go under a test key, its shortcuts into that folder, and neither the browsers
//! nor the torrent associations are touched.

use std::fs;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::{Arc, Mutex};

use egui::{Rect, Stroke, pos2, vec2};

use crate::ink::{self, Look};
use crate::winui::caption::{CAPTION_H, CaptionButton};

const MAGIC: &[u8; 8] = b"CDMSETUP";
const EXE: &str = "customdownloadmanager.exe";
const HOST: &str = "customdownloadmanager-nmhost.exe";
const NAME: &str = "Custom Download Manager";
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const TITLE: &str = "Custom Download Manager Setup";
const SIZE: [f32; 2] = [420.0, 440.0];
/// The browsers' entry that says integration was set up.
const HOST_ENTRY: &str =
    r"Software\Google\Chrome\NativeMessagingHosts\com.customdownloadmanager.host";
/// Inno Setup's uninstall entry, which releases up to 0.7.0 wrote.
const OLD_ENTRY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{D65E1554-AB9A-46B1-A7B1-7CBA74E5AE61}_is1";

fn testing() -> bool {
    std::env::var_os("CDM_SETUP_TEST").is_some()
}

fn uninstall_key() -> &'static str {
    if testing() {
        r"Software\CustomDownloadManagerTest\Uninstall"
    } else {
        r"Software\Microsoft\Windows\CurrentVersion\Uninstall\CustomDownloadManager"
    }
}

fn app_key() -> &'static str {
    if testing() {
        r"Software\CustomDownloadManagerTest"
    } else {
        r"Software\CustomDownloadManager"
    }
}

fn run_value() -> &'static str {
    if testing() {
        "CustomDownloadManagerTest"
    } else {
        "CustomDownloadManager"
    }
}

/// Where the Start menu and desktop shortcuts go.
fn shortcut_dirs(dir: &Path) -> Option<(PathBuf, PathBuf)> {
    if testing() {
        return Some((dir.join("_start_menu"), dir.join("_desktop")));
    }
    let start =
        PathBuf::from(std::env::var_os("APPDATA")?).join(r"Microsoft\Windows\Start Menu\Programs");
    let desktop = PathBuf::from(std::env::var_os("USERPROFILE")?).join("Desktop");
    Some((start, crate::win32::desktop_dir().unwrap_or(desktop)))
}

/// The length of the program itself and of the zip appended to it, when `file` carries one.
fn payload(file: &mut (impl Read + Seek)) -> Option<(u64, u64)> {
    let end = file.seek(SeekFrom::End(0)).ok()?;
    file.seek(SeekFrom::Start(end.checked_sub(16)?)).ok()?;
    let mut tail = [0u8; 16];
    file.read_exact(&mut tail).ok()?;
    if &tail[8..] != MAGIC {
        return None;
    }
    let len = u64::from_le_bytes(tail[..8].try_into().ok()?);
    Some((end.checked_sub(16)?.checked_sub(len)?, len))
}

/// An entry's path under the install folder; None for one that would leave it.
fn entry_path(name: &str) -> Option<PathBuf> {
    // Windows PowerShell's Compress-Archive writes backslashes.
    let path = PathBuf::from(name.replace('\\', "/"));
    path.components()
        .all(|c| matches!(c, Component::Normal(_)))
        .then_some(path)
}

/// The folder installed into: a full path on a local drive that ends in the app's name, so
/// removing it later never takes a folder shared with other things.
fn normalize(raw: &str) -> Result<PathBuf, &'static str> {
    let text = raw.trim().trim_matches('"');
    let path = PathBuf::from(text);
    // A drive letter's: not a share, however its slashes lean.
    let on_a_drive = matches!(
        path.components().next(),
        Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_))
    );
    if !path.is_absolute() || !on_a_drive {
        return Err("Pick a full folder path on this computer.");
    }
    // The removal's last step runs in cmd, which would read these.
    if text.contains(['%', '^', '&', '!', '<', '>', '|', '"'])
        || path.components().any(|c| c == Component::ParentDir)
    {
        return Err("The folder name cannot contain % ^ & ! < > | or quotes.");
    }
    let named = path
        .file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case(NAME));
    Ok(if named { path } else { path.join(NAME) })
}

/// Where a copy is installed, as its uninstall entry says; else the usual place.
fn default_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("CDM_SETUP_TEST") {
        return dir.into();
    }
    let recorded = [uninstall_key(), OLD_ENTRY]
        .into_iter()
        .filter_map(|key| crate::win32::reg_get(key, "InstallLocation"))
        .map(|dir| PathBuf::from(dir.trim_end_matches('\\')))
        .find(|dir| dir.join(EXE).is_file());
    recorded.unwrap_or_else(|| {
        let local = std::env::var_os("LOCALAPPDATA").map_or_else(std::env::temp_dir, PathBuf::from);
        local.join("Programs").join(NAME)
    })
}

#[derive(Clone, Copy)]
struct Choices {
    browser: bool,
    torrents: bool,
    startup: bool,
    desktop: bool,
}

/// The boxes of a new install; over an installed copy (`update`), what that one has, as no box
/// is shown then.
fn choices(dir: &Path, update: bool) -> Choices {
    if !update {
        return Choices {
            browser: true,
            torrents: true,
            startup: false,
            desktop: false,
        };
    }
    let linked = shortcut_dirs(dir)
        .is_some_and(|(_, desktop)| desktop.join(format!("{NAME}.lnk")).is_file());
    Choices {
        browser: crate::win32::reg_get(HOST_ENTRY, "").is_some(),
        torrents: false,
        startup: crate::win32::reg_get(RUN, run_value()).is_some(),
        desktop: linked,
    }
}

/// The version of the installed copy, as its uninstall entry says.
fn installed_version() -> Option<String> {
    let old = (!testing()).then_some(OLD_ENTRY);
    [Some(uninstall_key()), old]
        .into_iter()
        .flatten()
        .find_map(|key| crate::win32::reg_get(key, "DisplayVersion"))
}

/// Close what runs from `dir`, whose files Windows holds while it does: the app is asked to save
/// and quit, and ended if it hasn't after 10 s; the browsers' host is ended (a browser starts it
/// again when it needs it).
fn close_running(dir: &Path) {
    let (exe, host) = (dir.join(EXE), dir.join(HOST));
    let pause = || std::thread::sleep(std::time::Duration::from_millis(250));
    if !crate::win32::processes_of(&exe).is_empty() {
        let _ = std::process::Command::new(&exe).arg("/exit").status();
        for _ in 0..40 {
            if crate::win32::processes_of(&exe).is_empty() {
                break;
            }
            pause();
        }
    }
    let left = || {
        let mut ids = crate::win32::processes_of(&exe);
        ids.extend(crate::win32::processes_of(&host));
        ids
    };
    for pid in left() {
        crate::win32::end_process(pid);
    }
    for _ in 0..12 {
        if left().is_empty() {
            break;
        }
        pause();
    }
}

/// Write `from` to `to` whole: under another name first, then renamed onto it.
fn write(to: &Path, from: &mut impl Read) -> io::Result<()> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut part = to.as_os_str().to_owned();
    part.push(".new");
    io::copy(from, &mut fs::File::create(&part)?)?;
    fs::rename(&part, to)
}

fn install(
    dir: &Path,
    choices: Choices,
    update: bool,
    progress: &dyn Fn(f32),
) -> Result<(), String> {
    let say = |what: &'static str| move |e: io::Error| format!("{what}: {e}");
    let me = std::env::current_exe().map_err(say("Cannot find the setup file"))?;
    let mut file = fs::File::open(&me).map_err(say("Cannot read the setup file"))?;
    let (program, len) = payload(&mut file).ok_or("The setup file is damaged.")?;

    // The 32-bit setup on 64-bit Windows would replace a 64-bit copy for good.
    if cfg!(target_arch = "x86") && std::env::var_os("PROCESSOR_ARCHITEW6432").is_some() {
        return Err(
            "This setup is for 32-bit Windows. Get the one without x86 in its name.".into(),
        );
    }
    // Releases up to 0.7.0 could install for everyone; a second copy beside that one would fight it.
    if !testing() && crate::win32::reg_get_machine(OLD_ENTRY, "InstallLocation").is_some() {
        return Err(
            "Uninstall the copy installed for all users first, then run this again.".into(),
        );
    }

    close_running(dir);
    progress(0.1);
    file.seek(SeekFrom::Start(0))
        .map_err(say("Cannot read the setup file"))?;
    let exe = dir.join(EXE);
    write(&exe, &mut (&mut file).take(program)).map_err(say("Cannot copy the app"))?;
    progress(0.4);

    let mut zipped = Vec::new();
    (&mut file)
        .take(len)
        .read_to_end(&mut zipped)
        .map_err(say("Cannot read the setup file"))?;
    let mut zip = zip::ZipArchive::new(io::Cursor::new(zipped))
        .map_err(|e| format!("The setup file is damaged: {e}"))?;
    let total = zip.len();
    for i in 0..total {
        let mut entry = zip
            .by_index(i)
            .map_err(|e| format!("The setup file is damaged: {e}"))?;
        let name = entry
            .name()
            .map_err(|e| format!("The setup file is damaged: {e}"))?
            .into_owned();
        if name.ends_with(['/', '\\']) {
            continue;
        }
        let path = entry_path(&name).ok_or("The setup file is damaged.")?;
        write(&dir.join(path), &mut entry).map_err(say("Cannot copy a file"))?;
        progress(0.4 + 0.4 * (i + 1) as f32 / total as f32);
    }

    if choices.browser && !testing() {
        let registered = std::process::Command::new(dir.join(HOST))
            .arg("--register")
            .status();
        if !registered.is_ok_and(|s| s.success()) {
            return Err("Browser integration could not be set up.".to_owned());
        }
    }
    // The app applies it at its next start, once, and registers the associations itself. An
    // update leaves what the user set in the app.
    if !update {
        crate::win32::reg_set(
            app_key(),
            "SetupTorrents",
            if choices.torrents { "1" } else { "0" },
        )
        .map_err(say("Cannot write the registry"))?;
    }
    if choices.startup {
        crate::win32::reg_set(RUN, run_value(), &crate::win32::startup_command(&exe))
            .map_err(say("Cannot add the startup entry"))?;
    } else {
        crate::win32::reg_delete_value(RUN, run_value());
    }
    progress(0.9);

    if let Some((start, desktop)) = shortcut_dirs(dir) {
        let link = format!("{NAME}.lnk");
        fs::create_dir_all(&start).map_err(say("Cannot add the Start menu shortcut"))?;
        crate::win32::create_shortcut(&start.join(&link), &exe)
            .map_err(say("Cannot add the Start menu shortcut"))?;
        if choices.desktop {
            let _ = fs::create_dir_all(&desktop);
            crate::win32::create_shortcut(&desktop.join(&link), &exe)
                .map_err(say("Cannot add the desktop shortcut"))?;
        }
    }
    write_entry(dir, &exe).map_err(say("Cannot register the uninstaller"))?;
    // An Inno Setup install in the same folder: its uninstaller and entry give way to ours.
    if !testing() {
        for old in ["unins000.exe", "unins000.dat"] {
            let _ = fs::remove_file(dir.join(old));
        }
        crate::win32::reg_delete_tree(OLD_ENTRY);
    }
    progress(1.0);
    Ok(())
}

/// The entry Windows' "Installed apps" lists the copy by.
fn write_entry(dir: &Path, exe: &Path) -> io::Result<()> {
    let key = uninstall_key();
    let set = |name: &str, value: &str| crate::win32::reg_set(key, name, value);
    set("DisplayName", NAME)?;
    set("DisplayVersion", env!("CARGO_PKG_VERSION"))?;
    set("Publisher", "Kaan Dinç")?;
    set("InstallLocation", &dir.display().to_string())?;
    set("DisplayIcon", &exe.display().to_string())?;
    set(
        "UninstallString",
        &format!("\"{}\" /uninstall", exe.display()),
    )?;
    set(
        "QuietUninstallString",
        &format!("\"{}\" /uninstall /quiet", exe.display()),
    )?;
    let size = fs::metadata(exe).map_or(0, |m| (m.len() / 1024) as u32);
    crate::win32::reg_set_dword(key, "EstimatedSize", size)?;
    crate::win32::reg_set_dword(key, "NoModify", 1)?;
    crate::win32::reg_set_dword(key, "NoRepair", 1)
}

/// Remove the copy in `dir` (this program's own folder): what [`install`] wrote, and with
/// `data` the download list and settings. Only files of ours are deleted.
fn uninstall(dir: &Path, data: bool, progress: &dyn Fn(f32)) -> Result<(), String> {
    close_running(dir);
    progress(0.2);
    if !testing() {
        let _ = std::process::Command::new(dir.join(HOST))
            .arg("--unregister")
            .status();
        crate::win32::set_torrent_handlers(false);
    }
    crate::win32::reg_delete_value(RUN, run_value());
    for value in ["SetupTorrents", "InstallTorrents"] {
        crate::win32::reg_delete_value(app_key(), value);
    }
    progress(0.5);
    if let Some((start, desktop)) = shortcut_dirs(dir) {
        for at in [start, desktop] {
            let _ = fs::remove_file(at.join(format!("{NAME}.lnk")));
            if testing() {
                let _ = fs::remove_dir(at);
            }
        }
    }
    crate::win32::reg_delete_tree(uninstall_key());
    progress(0.7);
    for file in [HOST, "LICENSE.txt", "ATTRIBUTION.txt"] {
        let _ = fs::remove_file(dir.join(file));
    }
    for host in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = host.file_name();
        if name
            .to_string_lossy()
            .starts_with("com.customdownloadmanager.host")
        {
            let _ = fs::remove_file(host.path());
        }
    }
    let _ = fs::remove_dir_all(dir.join("extension"));
    if data && let Some(data) = cdm_ipc::data_dir() {
        fs::remove_dir_all(&data)
            .or_else(|e| match e.kind() {
                io::ErrorKind::NotFound => Ok(()),
                _ => Err(e),
            })
            .map_err(|e| format!("The settings could not be deleted: {e}"))?;
    }
    // A running program cannot delete itself: cmd waits for this one to end, then takes the
    // program and the folder, if nothing else is in it.
    crate::win32::delete_after_exit(&dir.join(EXE), dir)
        .map_err(|e| format!("Cannot finish the removal: {e}"))?;
    progress(1.0);
    Ok(())
}

/// What this launch is, if it isn't the app's: the setup file, or the installed copy asked to
/// remove itself. Runs it and returns true.
pub fn run(args: &[String]) -> bool {
    let Ok(me) = std::env::current_exe() else {
        return false;
    };
    let asked = |what: &str| args.iter().any(|a| a.eq_ignore_ascii_case(what));
    let mode = if asked("/uninstall") {
        Mode::Uninstall
    } else if fs::File::open(&me).is_ok_and(|mut f| payload(&mut f).is_some()) {
        Mode::Install
    } else {
        return false;
    };
    let dir = match mode {
        Mode::Uninstall => me.parent().map(Path::to_path_buf).unwrap_or_default(),
        Mode::Install => default_dir(),
    };
    if mode == Mode::Uninstall {
        // Only a folder an install wrote into: never one a portable or built copy runs from.
        let recorded = crate::win32::reg_get(uninstall_key(), "InstallLocation");
        if !recorded.is_some_and(|d| Path::new(&d) == dir) {
            return true;
        }
    }
    if asked("/quiet") {
        let done = match mode {
            Mode::Uninstall => uninstall(&dir, false, &|_| {}),
            Mode::Install => {
                let update = dir.join(EXE).is_file();
                normalize(&dir.display().to_string())
                    .map_err(str::to_owned)
                    .and_then(|dir| install(&dir, choices(&dir, update), update, &|_| {}))
            }
        };
        if let Err(why) = done {
            eprintln!("{why}");
            std::process::exit(1);
        }
        return true;
    }
    window(mode, dir);
    true
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Mode {
    Install,
    Uninstall,
}

#[derive(Clone, Default)]
enum State {
    #[default]
    Ask,
    Working(f32),
    Done,
    Failed(String),
}

struct Setup {
    mode: Mode,
    /// A copy is installed there already; its version, when its entry says.
    update: bool,
    from: Option<String>,
    dir: String,
    choices: Choices,
    wipe: bool,
    state: Arc<Mutex<State>>,
    hwnd: Option<isize>,
}

fn window(mode: Mode, dir: PathBuf) {
    let mut viewport = crate::quiet(
        crate::window_builder()
            .with_title(TITLE)
            .with_inner_size(SIZE)
            .with_resizable(false)
            .with_maximize_button(false)
            .with_icon(crate::app_icon()),
    );
    if crate::offscreen() {
        viewport = viewport.with_position(crate::offscreen_at());
    }
    let options = eframe::NativeOptions {
        viewport,
        centered: !crate::offscreen(),
        ..Default::default()
    };
    let update = mode == Mode::Install && dir.join(EXE).is_file();
    let setup = Setup {
        mode,
        update,
        from: installed_version(),
        dir: dir.display().to_string(),
        choices: choices(&dir, update),
        wipe: false,
        state: Default::default(),
        hwnd: None,
    };
    let _ = eframe::run_native(
        TITLE,
        options,
        Box::new(move |cc| {
            crate::theme::apply(&cc.egui_ctx);
            Ok(Box::new(setup))
        }),
    );
}

impl Setup {
    fn start(&mut self, ctx: &egui::Context) {
        let dir = match self.mode {
            Mode::Uninstall => PathBuf::from(&self.dir),
            Mode::Install => match normalize(&self.dir) {
                Ok(dir) => dir,
                Err(why) => {
                    *self.state.lock().unwrap() = State::Failed(why.to_owned());
                    return;
                }
            },
        };
        self.dir = dir.display().to_string();
        *self.state.lock().unwrap() = State::Working(0.0);
        let (state, ctx) = (self.state.clone(), ctx.clone());
        let (mode, choices, wipe) = (self.mode, self.choices, self.wipe);
        let update = self.update;
        std::thread::spawn(move || {
            let progress = |p| {
                *state.lock().unwrap() = State::Working(p);
                ctx.request_repaint();
            };
            let done = match mode {
                Mode::Install => install(&dir, choices, update, &progress),
                Mode::Uninstall => uninstall(&dir, wipe, &progress),
            };
            *state.lock().unwrap() = done.map_or_else(State::Failed, |()| State::Done);
            ctx.request_repaint();
        });
    }

    fn body(&mut self, ui: &mut egui::Ui, state: &State) {
        let ctx = ui.ctx().clone();
        let removing = self.mode == Mode::Uninstall;
        ui.vertical_centered(|ui| {
            ui.add_space(8.0);
            ui.add(
                egui::Image::new(egui::include_image!("../assets/icons/app/cdm-48.png"))
                    .fit_to_exact_size(vec2(48.0, 48.0)),
            );
            ui.add_space(8.0);
            let update = self.update;
            let title = match (state, removing) {
                (State::Done, false) if update => "Updated",
                (State::Working(_), false) if update => "Updating",
                (State::Done, false) => "Ready",
                (State::Done, true) => "Removed",
                (State::Working(_), false) => "Installing",
                (State::Working(_), true) => "Removing",
                (_, false) => NAME,
                (_, true) => "Remove Custom Download Manager?",
            };
            ui.label(egui::RichText::new(title).font(ink::semi(17.0)));
            let sub = match (state, removing) {
                (State::Done, true) => "Your downloaded files were not touched.".to_owned(),
                _ => match &self.from {
                    Some(from) if update && from != env!("CARGO_PKG_VERSION") => {
                        format!("Version {from} → {}", env!("CARGO_PKG_VERSION"))
                    }
                    _ => format!("Version {}", env!("CARGO_PKG_VERSION")),
                },
            };
            ui.label(
                egui::RichText::new(sub)
                    .font(ink::sans(12.0))
                    .color(ink::mute()),
            );
        });
        ui.add_space(18.0);
        match state {
            State::Ask | State::Failed(_) => {
                if removing {
                    ink::checkbox(
                        ui,
                        &mut self.wipe,
                        "Also delete my download list and settings",
                        true,
                    );
                } else if !self.update {
                    ui.horizontal(|ui| {
                        let browse = 76.0;
                        let width = ui.available_width() - browse - ui.spacing().item_spacing.x;
                        ui.add_sized(
                            [width, 28.0],
                            egui::TextEdit::singleline(&mut self.dir)
                                .font(ink::sans(12.0))
                                .align(egui::Align2::LEFT_CENTER),
                        );
                        if ink::button_sized(ui, "Browse", Look::Plain, browse, 28.0).clicked() {
                            crate::winui::start_pick(&ctx, "setup-dir", || {
                                crate::winui::file_dialog("Install to").pick_folder()
                            });
                        }
                    });
                    ui.add_space(10.0);
                    let c = &mut self.choices;
                    ink::checkbox(
                        ui,
                        &mut c.browser,
                        "Browser integration (Chrome, Edge, Brave)",
                        true,
                    );
                    ink::checkbox(
                        ui,
                        &mut c.torrents,
                        "Open torrent files and magnet links",
                        true,
                    );
                    ink::checkbox(ui, &mut c.startup, "Start when Windows starts", true);
                    ink::checkbox(ui, &mut c.desktop, "Desktop shortcut", true);
                }
            }
            State::Working(p) => {
                let (rect, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 6.0), egui::Sense::hover());
                ui.painter().rect_filled(rect, 3.0, ink::panel());
                let done = Rect::from_min_size(rect.min, vec2(rect.width() * p, rect.height()));
                ui.painter().rect_filled(done, 3.0, ink::amber());
            }
            State::Done => {}
        }
    }

    /// What the window's button (and Enter) does now.
    fn word(&self, state: &State) -> Option<&'static str> {
        let removing = self.mode == Mode::Uninstall;
        match state {
            State::Working(_) => None,
            State::Done => Some(if removing { "Close" } else { "Open" }),
            _ if removing => Some("Remove"),
            _ => Some(if self.update { "Update" } else { "Install" }),
        }
    }

    fn press(&mut self, ctx: &egui::Context, state: &State) {
        if matches!(state, State::Done) {
            if self.mode == Mode::Install {
                let _ = std::process::Command::new(Path::new(&self.dir).join(EXE)).spawn();
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else {
            self.start(ctx);
        }
    }

    /// The window's one button at its bottom, and what went wrong above it.
    fn foot(&mut self, ui: &mut egui::Ui, state: &State) {
        let ctx = ui.ctx().clone();
        let area = ui.max_rect();
        if let State::Failed(why) = state {
            let galley =
                ui.painter()
                    .layout(why.clone(), ink::sans(12.0), ink::amber(), area.width());
            let at = pos2(area.left(), area.bottom() - 44.0 - galley.size().y);
            ui.painter().galley(at, galley, ink::amber());
        }
        let Some(word) = self.word(state) else {
            return;
        };
        let button = Rect::from_min_max(pos2(area.left(), area.bottom() - 36.0), area.max);
        ui.scope_builder(egui::UiBuilder::new().max_rect(button), |ui| {
            if ink::button_sized(ui, word, Look::Solid, area.width(), 36.0).clicked() {
                self.press(&ctx, state);
            }
        });
    }
}

impl eframe::App for Setup {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if crate::offscreen() {
            crate::win32::keep_from_foreground();
        }
        let ctx = ui.ctx().clone();
        if self.hwnd.is_none() {
            crate::theme::update(true, false, &ctx);
            crate::theme::apply_mode(&ctx);
            let scale = ctx.pixels_per_point();
            self.hwnd = crate::win32::thin_frame(TITLE, SIZE, scale, None);
        }
        if let Some(dir) = crate::winui::picked(&ctx, "setup-dir") {
            self.dir = dir.display().to_string();
        }
        let state = self.state.lock().unwrap().clone();
        ink::style(ui);
        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0.0, ink::bg());
        // Not closed half-way.
        let working = matches!(state, State::Working(_));
        if working && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        let pressed = crate::dialogs::drawn_title(
            ui,
            full.min,
            full.width(),
            "Setup",
            &[(CaptionButton::Close, !working)],
            self.hwnd,
        );
        if pressed == Some(CaptionButton::Close) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        ui.painter().hline(
            full.x_range(),
            full.top() + CAPTION_H,
            Stroke::new(1.0, ink::edge()),
        );
        let inner = Rect::from_min_max(
            pos2(full.left() + 28.0, full.top() + CAPTION_H + 12.0),
            pos2(full.right() - 28.0, full.bottom() - 20.0),
        );
        let foot = Rect::from_min_max(pos2(inner.left(), inner.bottom() - 90.0), inner.max);
        ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
            self.body(ui, &state)
        });
        ui.scope_builder(egui::UiBuilder::new().max_rect(foot), |ui| {
            self.foot(ui, &state)
        });
        let (enter, escape) = ctx.input(|i| {
            (
                i.key_pressed(egui::Key::Enter),
                i.key_pressed(egui::Key::Escape),
            )
        });
        if escape && !working {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else if enter && self.word(&state).is_some() {
            self.press(&ctx, &state);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folder_ends_in_the_apps_name_and_is_a_local_full_path() {
        let n = |s| normalize(s).unwrap();
        assert_eq!(
            n(r"D:\Apps"),
            PathBuf::from(r"D:\Apps\Custom Download Manager")
        );
        assert_eq!(
            n(r#" "D:\Apps\custom download manager" "#),
            PathBuf::from(r"D:\Apps\custom download manager")
        );
        for bad in [
            "",
            "apps",
            r"\\server\share",
            "//server/share",
            r"D:\a\..\b",
            r"D:\a&b",
        ] {
            assert!(normalize(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_appended_zip_is_found_and_an_entry_never_leaves_the_folder() {
        let mut file = b"program".to_vec();
        file.extend_from_slice(b"zip!");
        file.extend_from_slice(&4u64.to_le_bytes());
        file.extend_from_slice(MAGIC);
        assert_eq!(payload(&mut io::Cursor::new(file)), Some((7, 4)));
        assert_eq!(
            payload(&mut io::Cursor::new(b"just a program".to_vec())),
            None
        );
        assert_eq!(
            entry_path(r"extension\chromium\a.js"),
            Some(PathBuf::from("extension/chromium/a.js"))
        );
        for bad in ["../x", "/x", r"C:\x", "a/../../x"] {
            assert_eq!(entry_path(bad), None, "{bad}");
        }
    }
}

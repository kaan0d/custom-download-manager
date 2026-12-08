//! The browser extension's offer: at a start (a week after it was last closed), until a
//! browser's extension has reached the app (the native host notes it:
//! cdm_ipc::extension::seen), a window lists the browsers
//! installed and opens the extension's page in the one picked (addons.mozilla.org for Firefox
//! and its family, the Chrome Web Store for Chrome, Edge, Brave, Opera and Vivaldi), with the
//! tutorial that adds it by hand as the fallback. Chrome may ask by itself too: registering the
//! host also names the store's extension to it (crates/nmhost). "Don't ask again" stops the
//! offer; `/show extension` brings it back.
//!
//! Safari (macOS) has its extension in the app already (tools/safari): its row says "How to
//! Add", which opens the steps that turn on an extension Apple hasn't notarized.
//!
//! Where it stands (the browsers' folders, the extension's notes) is read beside the window,
//! never on its thread (#1218): a browser's folder can take seconds to answer (a sleeping disk,
//! a network home folder, macOS asking the person whether CDM may read another app's data), and
//! the window shows what it read last meanwhile.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use egui::Ui;

use crate::dialogs::{Outcome, window};
use crate::winui;

const W: f32 = 440.0;
/// A browser's row.
const ROW: f32 = 40.0;
/// A browser's logo before its name: 16 points, the size of a list's icons.
const ICON: f32 = 16.0;

/// How long after the offer was closed it waits before it comes again: a week.
pub const OFFER_AGAIN: i64 = 7 * 24 * 3600;

/// Whether to offer the extension at this start (`now`, unix seconds): browser integration on
/// and registered (not a portable copy, which registers nothing), no browser's extension seen
/// yet, not refused, and not closed within the last [`OFFER_AGAIN`].
pub fn worth_asking(settings: &crate::settings::Settings, now: i64) -> bool {
    offer_due(settings, now)
        && settings.advanced_integration
        && cdm_ipc::portable_dir().is_none()
        && !cdm_ipc::extension::seen()
}

/// Not refused, and not closed within the last [`OFFER_AGAIN`] before `now`.
fn offer_due(settings: &crate::settings::Settings, now: i64) -> bool {
    !settings.extension_never_ask
        && settings
            .extension_offered
            .is_none_or(|at| now - at >= OFFER_AGAIN)
}

pub struct Extension {
    /// The browsers installed: name and program. Empty: one row for the system's browser.
    browsers: Vec<(String, Option<PathBuf>)>,
    /// Where it stands, read beside the window (once a second, and again once a Set it up
    /// finished: its key is [`set_up_runs`]), and what was read last. None before the first
    /// answer ("Checking...").
    status: crate::launch::Asked<u64, Status>,
    shown: Option<Status>,
    /// What reads it ([`Status::read`]; a test's slow one).
    read: fn() -> Status,
    /// The browsers installed, looked for beside the window's thread (#1292: each is a program
    /// on the disk), when they didn't come within [`FIRST_WAIT`]: one row for the system's
    /// browser until then.
    finding: Option<std::sync::mpsc::Receiver<Browsers>>,
}

/// The browsers installed: name and program (none for Safari, which comes with macOS).
type Browsers = Vec<(String, Option<PathBuf>)>;

/// How often the window reads where it stands again: the host marks the extension seen when a
/// browser starts it.
const LOOK_EVERY: Duration = Duration::from_secs(1);
/// How long a window waits for its very first read (none after): a read that answers at once,
/// as nearly all do, is shown at once, without a "Checking..." frame first.
const FIRST_WAIT: Duration = Duration::from_millis(100);

/// What the extension's window shows of where it stands, read beside it ([`Status::read`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Status {
    /// A browser's extension has reached the app.
    connected: bool,
    /// The browsers whose extension has (Options' names, cdm_ipc::extension::seen_browsers).
    seen: Vec<String>,
    /// The browsers can find the app (the native host is registered).
    registered: bool,
}

impl Status {
    /// Read from the disk: the extension's notes in the data folder, the browsers' folders. May
    /// wait (#1218): never on the window's thread.
    fn read() -> Status {
        let registration = registration();
        let registered = registration == Registration::Ready;
        Status {
            connected: cdm_ipc::extension::seen(),
            seen: seen_names(),
            registered,
        }
    }
}

/// Whether `row` (a browser as the window lists it) is among the browsers seen (as Options
/// names them). Vivaldi, Chromium, Helium, Thorium, Arc and Cra say they are Chrome (no brand of
/// their own, or Chrome's on purpose): they share Chrome's status. Firefox's forks give their
/// own name (`capture::browser_named`).
fn is_seen(seen: &[String], row: &str) -> bool {
    let named = match row {
        "Brave" => "Brave Browser",
        "Vivaldi" | "Chromium" | "Helium" | "Thorium" | "Arc" | "Cra" => "Google Chrome",
        other => other,
    };
    seen.iter().any(|b| b == named)
}

impl Extension {
    pub fn new() -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        crate::launch::spawn("browsers", move || {
            let _ = tx.send(Self::installed());
        });
        match rx.recv_timeout(FIRST_WAIT) {
            Ok(browsers) => Self::with_reader(browsers, Status::read),
            Err(_) => {
                let mut window = Self::with_reader(vec![(String::new(), None)], Status::read);
                window.finding = Some(rx);
                window
            }
        }
    }

    /// The browsers looked for beside the window's thread, once they are in ([`Extension::new`]).
    fn found(&mut self, repaint: Option<&egui::Context>) {
        use std::sync::mpsc::TryRecvError;
        match self.finding.as_ref().map(|rx| rx.try_recv()) {
            Some(Ok(browsers)) => {
                self.finding = None;
                self.browsers = browsers;
            }
            Some(Err(TryRecvError::Disconnected)) => self.finding = None,
            Some(Err(TryRecvError::Empty)) => {
                if let Some(ctx) = repaint {
                    ctx.request_repaint_after(Duration::from_millis(50));
                }
            }
            None => {}
        }
    }

    /// The browsers installed, name and program, in the table's order: each one's program is
    /// looked for on the disk.
    fn installed() -> Browsers {
        let found = crate::win32::browsers();
        // Chromium browsers only: the extension is loaded unpacked, which Firefox can't keep.
        let mut browsers: Vec<_> = found.into_iter().map(|(n, p)| (n, Some(p))).collect();

        // The table's order (Chrome first, its button the accent one), others after.
        browsers.sort_by_key(|(n, _)| {
            cdm_ipc::browsers::BROWSERS
                .iter()
                .position(|b| b.name == n.as_str())
                .unwrap_or(usize::MAX)
        });
        if browsers.is_empty() {
            browsers.push((String::new(), None));
        }
        browsers
    }

    /// The window for `browsers`, where it stands read by `read`.
    fn with_reader(browsers: Vec<(String, Option<PathBuf>)>, read: fn() -> Status) -> Self {
        Extension {
            browsers,
            status: crate::launch::Asked::default(),
            shown: None,
            read,
            finding: None,
        }
    }

    /// Where it stands, never waiting for the disk (only for the very first read, at most
    /// [`FIRST_WAIT`]): the last read's answer while the next is under way, one at a time, and
    /// None before the first. `repaint` is woken when an answer that differs comes.
    fn follow(&mut self, repaint: Option<&egui::Context>) -> Option<&Status> {
        self.found(repaint);
        let read = self.read;
        if let Some(status) =
            self.status
                .get_or_last(&set_up_runs(), LOOK_EVERY, FIRST_WAIT, repaint, move |_| {
                    read()
                })
        {
            self.shown = Some(status);
        }
        self.shown.as_ref()
    }

    /// Open until closed; Done when "Don't ask again" was pressed.
    pub fn show(&mut self, ctx: &egui::Context) -> Outcome<()> {
        use crate::dialogs::{DIALOG_FOOT, DIALOG_PAD, foot_of};
        use crate::ink::{self, Look};
        // The host marks the extension seen when a browser starts it: look again now and then
        // (each browser's own, as each adds it), beside the window.
        self.follow(Some(ctx));
        ctx.request_repaint_after(LOOK_EVERY);
        // The window is as tall as its words took last frame (a long text, a paragraph
        // of where it stands, macOS's refusal, #1218).
        let key = "extension";
        let h = 14.0 + crate::dialogs::content_h(ctx, key, 250.0) + 12.0 + DIALOG_FOOT;
        window(
            ctx,
            key,
            "Add Custom Download Manager to your browser",
            [W, h],
            false,
            ink::bg(),
            |ui, o| {
                ink::style(ui);
                let room = egui::Rect::from_min_size(
                    o + egui::vec2(DIALOG_PAD, 14.0),
                    egui::vec2(W - 2.0 * DIALOG_PAD, 2000.0),
                );
                let page = ui.scope_builder(egui::UiBuilder::new().max_rect(room), |ui| {
                    ink::heading(ui, headline(), subline());
                    ui.add_space(8.0);
                    self.content(ui)
                });
                crate::dialogs::grow_px(ui.ctx(), key, page.response.rect.height());
                let connected = page.inner;
                let foot = foot_of(o, W, h);
                let (close, never) = ink::footer(ui, foot, |ui| {
                    let close = ink::button_sized(ui, "Close", Look::Solid, 72.0, 28.0).clicked();
                    // Only while no extension has reached CDM.
                    let never = !connected && {
                        ui.add_space(2.0);
                        ink::button_sized(ui, "Don't ask again", Look::Plain, 0.0, 28.0).clicked()
                    };
                    (close, never)
                });
                if never {
                    Outcome::Done(())
                } else if close || winui::enter_pressed(ui) || winui::escape_pressed(ui) {
                    Outcome::Closed
                } else {
                    Outcome::Open
                }
            },
        )
    }

    /// The first start's setup page (setup.rs): the browsers' rows and where it stands, as in
    /// this window.
    pub fn page(&mut self, ui: &mut Ui) {
        // Where it stands, read again now and then beside the window (as `show` does).
        self.follow(Some(ui.ctx()));
        ui.ctx().request_repaint_after(LOOK_EVERY);
        self.content(ui);
    }

    /// A row per browser with the button that adds the extension to it, and where it stands under
    /// them: this window's, or the first start's setup (setup.rs). Whether a browser's extension
    /// has reached CDM.
    fn content(&mut self, ui: &mut Ui) -> bool {
        use crate::ink::{self, Look};
        // What was read last (beside the window); before the first answer, nothing said wrong.
        let status = self.shown.clone();
        let known = status.is_some();
        let Status {
            connected,
            seen,
            registered,
        } = status.unwrap_or(Status {
            registered: true,
            ..Status::default()
        });

        // One row per browser: its name, and the button that opens the steps that load the
        // extension in it (Developer mode, Load unpacked).
        for (k, (name, program)) in self.browsers.iter().enumerate() {
            let shown_name = if name.is_empty() {
                "Your browser"
            } else {
                name.as_str()
            };
            let label = "Show me how";
            let (add, ()) = ink::line(ui, ROW, |ui| {
                ink::trailing(
                    ui,
                    |ui| {
                        let add = ink::button_sized(
                            ui,
                            label,
                            if k == 0 { Look::Accent } else { Look::Plain },
                            0.0,
                            28.0,
                        );
                        // This browser's extension is there already: said, before its button.
                        if is_seen(&seen, name) {
                            ui.add_space(8.0);
                            ink::text_line(ui, "Connected", ink::semi(12.5), ink::amber());
                        }
                        add
                    },
                    |ui, _| {
                        // Its logo before its name (a globe for one CDM has no logo for, and for
                        // "Your browser").
                        let (rc, _) =
                            ui.allocate_exact_size(egui::vec2(ICON, ICON), egui::Sense::hover());
                        winui::browser_icon(
                            ui,
                            &ui.painter().clone(),
                            name,
                            program.as_deref(),
                            rc,
                            ink::mute(),
                        );
                        ui.add_space(4.0);
                        ink::text_line(ui, shown_name, ink::semi(13.0), ink::ink());
                    },
                )
            });
            // The same label on every row: said with its browser's name (#1407), the visible
            // label first so voice control finds it by what it shows. A row for no browser by
            // name ("Your browser") is always the only one, so its label needs no naming.
            if !name.is_empty() {
                let spoken = format!(
                    "Show me how to add the extension to {name}",
                    name = name.as_str()
                );
                winui::name(&add, &spoken);
            }
            if add.clicked() {
                let url = cdm_ipc::extension::INSTALL_HELP;
                match program {
                    Some(program) => crate::win32::open_in(program, url),
                    None => {
                        crate::launch::open(url);
                    }
                }
            }
            if k + 1 < self.browsers.len() {
                ink::rule(ui);
            }
        }

        // Where it stands. Not set up at all (the setup's box unticked): no extension could
        // reach the app, so that comes first, with the fix.
        ui.add_space(8.0);
        if !registered {
            let why = "Browser integration isn't set up on this computer, so no browser can reach Custom Download Manager yet.";
            ui.label(
                egui::RichText::new(why)
                    .font(ink::sans(12.5))
                    .color(ink::err()),
            );
            ui.add_space(6.0);
            if ink::button(ui, "Set it up", Look::Accent).clicked() {
                set_up(ui.ctx());
            }
            return connected;
        }
        let (line, color) = if !known {
            ("Checking...", ink::mute())
        } else if connected {
            (
                "Connected: downloads from your browser now come here.",
                ink::amber(),
            )
        } else {
            ("Once it is added, this window says so.", ink::mute())
        };
        ui.label(egui::RichText::new(line).font(ink::sans(12.5)).color(color));
        connected
    }
}

/// The window's headline (and the setup page's, setup.rs).
pub fn headline() -> &'static str {
    "Catch downloads from your browser"
}

/// The window's subline under its headline.
pub fn subline() -> &'static str {
    "Add the free extension: files you download in your browser come here, and videos get a Download button."
}

/// The browsers whose extension reached the app, by Options' names.
fn seen_names() -> Vec<String> {
    cdm_ipc::extension::seen_browsers()
        .into_iter()
        .map(|(b, _)| b)
        .collect()
}

/// Where browser integration's registration stands on this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Registration {
    /// The browsers find the native host's manifest, and the helper program it names is there.
    Ready,
    /// A browser's folder (or the registry) has no manifest.
    Missing,
    /// A manifest names a helper program that isn't there or can't be run (#253).
    HelperMissing(PathBuf),
    /// The browsers are pointed at a manifest that is gone (Windows' registry), with the copy
    /// that wrote it: one run from inside a zip, whose temporary folder was deleted (#818).
    Gone(PathBuf),
    /// Windows (#1688): the computer's entry in the registry's 32-bit view (this key, under
    /// WOW6432Node), which the browsers read before the 64-bit one, leads nowhere or elsewhere
    /// than it (what it leads to): the right entry is never read.
    InTheWay(String, cdm_ipc::browsers::Holder),
}

/// Where browser integration's registration stands: the native host's manifests where the
/// browsers look, and the helper they name. It reads the browsers' folders, which can take
/// seconds (#1218): never on the window's thread ([`Status::read`], [`Tester`]).
///
/// Off-screen test copies only: CDM_TEST_SLOW_REGISTRATION=<seconds> makes it take that long
/// first (a folder that doesn't answer).
pub fn registration() -> Registration {
    if crate::offscreen()
        && let Some(secs) = std::env::var("CDM_TEST_SLOW_REGISTRATION")
            .ok()
            .and_then(|s| s.trim().parse::<f64>().ok())
            .filter(|s| s.is_finite() && *s > 0.0)
    {
        tracing::info!("browser integration: a slow read ({secs} s, CDM_TEST_SLOW_REGISTRATION)");
        std::thread::sleep(Duration::from_secs_f64(secs.min(600.0)));
    }
    crate::win32::host_registration()
}

/// Why the last registration failed (at a start, or Set it up's), in the native host's words;
/// None once one succeeded.
static REGISTER_ERROR: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Why the last registration failed, if it did (Test browser integration says it).
fn register_error() -> Option<String> {
    REGISTER_ERROR.lock().ok().and_then(|e| e.clone())
}

/// Note how a registration went: logged, and its failure kept for Test browser integration.
pub(crate) fn registered_as(result: &Result<String, String>) {
    match result {
        Ok(said) => tracing::info!("browser integration set up: {said}"),
        Err(e) => tracing::warn!("browser integration not set up: {e}"),
    }
    if let Ok(mut last) = REGISTER_ERROR.lock() {
        *last = result.as_ref().err().cloned();
    }
}

/// The native host `host` run with `arg` (`--register`, `--repair`), waiting up to `limit`:
/// what it says it did, or why it failed.
pub(crate) fn run_host(
    host: &std::path::Path,
    arg: &str,
    limit: Duration,
) -> Result<String, String> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    let mut cmd = Command::new(host);
    cmd.arg(arg)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    crate::win32::no_console(&mut cmd);
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("{}: {e}", host.display()))?;
    let status = crate::launch::wait_within(&mut child, limit);
    // A few lines at most: they fit the pipes, so the helper never waits on them.
    let mut said = String::new();
    if let Some(mut out) = child.stdout.take() {
        let _ = out.read_to_string(&mut said);
    }
    if let Some(mut err) = child.stderr.take() {
        said.push('\n');
        let _ = err.read_to_string(&mut said);
    }
    let said = said.split_whitespace().collect::<Vec<_>>().join(" ");
    match status {
        Some(s) if s.success() => Ok(said),
        Some(s) => Err(format!("{} {arg}: {s}: {said}", host.display())),
        None => Err(format!("{} {arg}: no answer in {limit:?}", host.display())),
    }
}

/// This copy runs from a folder that is deleted later (#818): an archive run without extracting
/// it first (WinRAR, 7-Zip and Windows Explorer extract it to a temporary folder, deleted once it
/// quits), or anything under the temporary folder. It registers nothing with the browsers, which
/// would be left with a helper that is gone.
pub fn temporary_copy() -> bool {
    static TEMPORARY: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *TEMPORARY.get_or_init(|| {
        let program = std::env::current_exe().ok();
        program.is_some_and(|p| cdm_ipc::browsers::in_temporary_folder(&p))
    })
}

/// At each start, on a thread of its own (not in a portable copy, which registers nothing, nor an
/// off-screen test run, whose browsers are the person's): a browser's registration that leads
/// nowhere is repaired for this copy, one that works is left alone, whichever copy it names
/// (#818). Linux and macOS, which have no installer step, also register with a browser that has
/// none yet.
pub fn repair_at_start() {
    // An off-screen test copy repairs nothing, unless a test registry stands in for the real
    // one (#1688, `cdm_ipc::browsers::test_registry`).
    let test_copy = crate::offscreen() && cdm_ipc::browsers::test_registry().is_none();
    if cdm_ipc::portable_dir().is_some() || test_copy {
        return;
    }
    if temporary_copy() {
        tracing::warn!(
            "browser integration: not set up, this copy runs from a temporary folder ({}), \
             deleted once it quits: extract it to a folder of its own",
            std::env::current_exe().unwrap_or_default().display()
        );
        return;
    }
    crate::win32::repair_browsers();
}

/// Set it up's runs finished so far: a window that shows the checks reads them again when this
/// changes ([`set_up_finished`]).
static SET_UP_DONE: AtomicU64 = AtomicU64::new(0);
/// A Set it up is running (a second press waits for it).
static SETTING_UP: AtomicBool = AtomicBool::new(false);
/// How long the native host's `--register` has (it writes a few files, or registry keys).
pub(crate) const SET_UP_LIMIT: Duration = Duration::from_secs(20);

/// Register it now, for a copy installed without it (the setup's box unticked), or to take the
/// browsers back from another copy: the native host's own `--register`, for this user, on a
/// thread of its own (a program waited for on the window's thread freezes it for as long as the
/// program takes, #222). The window repaints when it's done, and [`set_up_finished`] tells the
/// checks to read the result, and why it failed if it did.
pub fn set_up(ctx: &egui::Context) {
    if SETTING_UP.swap(true, Ordering::AcqRel) {
        return;
    }
    let ctx = ctx.clone();
    let started = std::thread::Builder::new()
        .name("set-up".into())
        .spawn(move || {
            registered_as(
                &std::env::current_exe()
                    .map_err(|e| e.to_string())
                    .and_then(|exe| {
                        run_host(
                            &exe.with_file_name("customdownloadmanager-nmhost.exe"),
                            "--register",
                            SET_UP_LIMIT,
                        )
                    }),
            );
            SETTING_UP.store(false, Ordering::Release);
            SET_UP_DONE.fetch_add(1, Ordering::AcqRel);
            ctx.request_repaint();
        });
    if started.is_err() {
        SETTING_UP.store(false, Ordering::Release);
    }
}

/// Set it up's runs finished so far: a window that shows where it stands reads it again when
/// this changes (its read's key).
pub fn set_up_runs() -> u64 {
    SET_UP_DONE.load(Ordering::Acquire)
}

/// One line of Options → General → Test browser integration: what was checked, whether it
/// holds, and the help page's section when it doesn't.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    pub ok: bool,
    pub text: String,
    pub why: Option<&'static str>,
    /// A path the check names, on a line of its own under it: shortened in the middle when it
    /// doesn't fit, whole on hover.
    pub detail: Option<String>,
    /// What to do about it, a paragraph under it (macOS's refusal, #1218).
    pub how: Option<String>,
    /// The browser whose extension connected, as it named itself: its logo before the line
    /// (#2008). None for the other checks, and for an extension that gave no name.
    pub browser: Option<String>,
}

/// Test browser integration's checks, read beside the window (#1218): the browsers' folders can
/// take seconds to answer. Read when it opens, and again once a Set it up finished; the window
/// shows the last ones meanwhile, and "Checking..." before the first.
pub struct Tester {
    asked: crate::launch::Asked<(u64, bool), Vec<Check>>,
    /// Options' "Advanced browser integration" as the window opened (the first check).
    advanced: bool,
    /// What reads them ([`checks`]; a test's slow one).
    read: fn(bool) -> Vec<Check>,
}

impl Tester {
    pub fn new(advanced: bool) -> Self {
        Tester {
            asked: crate::launch::Asked::default(),
            advanced,
            read: checks,
        }
    }

    /// The checks, never waiting for the disk (only for the very first read, at most
    /// [`FIRST_WAIT`]); None before the first answer. `repaint` is woken when they come.
    pub fn checks(&self, repaint: Option<&egui::Context>) -> Option<Vec<Check>> {
        let read = self.read;
        self.asked.get_or_last(
            &(set_up_runs(), self.advanced),
            Duration::MAX,
            FIRST_WAIT,
            repaint,
            move |&(_, advanced)| read(advanced),
        )
    }
}

/// The checks in the order a connection needs them, with Options' "Advanced browser
/// integration" `advanced`; the first failing one is what to fix. It reads the browsers'
/// folders: never on the window's thread ([`Tester`]).
pub fn checks(advanced: bool) -> Vec<Check> {
    let check = |ok: bool, text: &str, why: Option<&'static str>| Check {
        ok,
        text: text.to_owned(),
        why: (!ok).then_some(why).flatten(),
        detail: None,
        how: None,
        browser: None,
    };
    let mut out = vec![
        check(
            advanced,
            "Advanced browser integration is on",
            Some("options"),
        ),
        check(
            cdm_ipc::portable_dir().is_none(),
            "This is the installed copy, not a portable one",
            Some("not-installed"),
        ),
    ];
    if temporary_copy() {
        out.push(check(
            false,
            "This copy runs from a temporary folder that will be deleted",
            Some("not-installed"),
        ));
    }
    let registration = registration();
    out.push(match &registration {
        Registration::Ready | Registration::Missing => check(
            registration == Registration::Ready,
            "The browsers can find Custom Download Manager",
            Some("not-installed"),
        ),
        Registration::HelperMissing(path) => {
            tracing::warn!("browser integration: {} is missing", path.display());
            check(
                false,
                "The helper program the browsers start is missing",
                Some("not-installed"),
            )
        }
        Registration::Gone(manifest) => {
            tracing::warn!("browser integration: {} is gone", manifest.display());
            let folder = manifest.parent().unwrap_or(manifest);
            Check {
                ok: false,
                text: "The browsers are set up for a copy that is gone:".to_owned(),
                why: Some("not-installed"),
                detail: Some(folder.display().to_string()),
                how: None,
                browser: None,
            }
        }
        Registration::InTheWay(entry, read) => {
            use cdm_ipc::browsers::Holder;
            let (Holder::Alive(leads) | Holder::ManifestGone(leads) | Holder::ProgramGone(leads)) =
                read;
            Check {
                ok: false,
                text: "An older registry entry is in the way:".to_owned(),
                why: Some("not-installed"),
                detail: Some(format!("{entry} → {}", leads.display())),
                how: Some(
                    "The browsers read it before the right one, and it leads to another copy of Custom Download Manager or to one that is gone. Set it up gives your account an entry of its own, which the browsers read first."
                    .to_owned(),
                ),
                browser: None,
            }
        }
    });
    let error = (registration != Registration::Ready)
        .then(register_error)
        .flatten();
    if let Some(error) = error {
        out.push(Check {
            ok: false,
            text: format!("Setting it up failed: {error}"),
            why: Some("not-installed"),
            detail: None,
            how: None,
            browser: None,
        });
    }
    let seen = cdm_ipc::extension::seen_browsers();
    if seen.is_empty() {
        out.push(check(
            false,
            "No browser's extension has connected yet",
            None,
        ));
    }
    for (browser, version) in seen {
        // Its logo before the line (a globe for one that gave no name, or one CDM has no logo
        // for).
        let logo = Some(browser.clone());
        let name = if browser.is_empty() {
            "Your browser".to_owned()
        } else {
            browser
        };
        let text = if version.is_empty() {
            format!("{browser}: the extension connected", browser = name)
        } else {
            format!(
                "{browser}: the extension {version} connected",
                browser = name
            )
        };
        out.push(Check {
            ok: true,
            text,
            why: None,
            detail: None,
            how: None,
            browser: logo,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Closed once (its window, or the welcome's step), the offer waits a week; "Don't ask
    /// again" ends it.
    #[test]
    fn a_closed_offer_waits_a_week() {
        let mut s = crate::settings::Settings::default();
        assert!(offer_due(&s, 1_000_000));
        s.extension_offered = Some(1_000_000);
        assert!(!offer_due(&s, 1_000_000 + 3600));
        assert!(!offer_due(&s, 1_000_000 + OFFER_AGAIN - 1));
        assert!(offer_due(&s, 1_000_000 + OFFER_AGAIN));
        s.extension_never_ask = true;
        assert!(!offer_due(&s, 1_000_000 + 10 * OFFER_AGAIN));
    }

    /// #41: Helium says it is Chrome; Zen gives its own name; each row reads its own status.
    #[test]
    fn rows_match_the_names_browsers_report() {
        let seen = vec!["Google Chrome".to_owned(), "Zen Browser".to_owned()];
        assert!(is_seen(&seen, "Helium") && is_seen(&seen, "Google Chrome"));
        assert!(is_seen(&seen, "Cra"));
        assert!(is_seen(&seen, "Zen Browser"));
        assert!(!is_seen(&seen, "Mozilla Firefox") && !is_seen(&seen, "Brave"));
        assert!(is_seen(&["Brave Browser".to_owned()], "Brave"));
    }

    /// Long enough for anything a test waits for to come on the slowest runner: a deadlock
    /// breaker, never a time any check is about.
    const STUCK: Duration = Duration::from_secs(30);
    /// How long the fake slow reads take: far longer than a frame may.
    const SLOW: Duration = Duration::from_millis(1500);

    fn slow_status() -> Status {
        std::thread::sleep(SLOW);
        Status {
            connected: true,
            seen: vec!["Google Chrome".into()],
            registered: true,
        }
    }

    /// #1218: the extension's window never waits for a slow read: before the first answer it
    /// says "Checking..." (None) after a short wait at most, then shows the answer, and keeps
    /// showing it at once while the next read (a second later) is under way.
    #[test]
    fn the_window_never_waits_for_a_slow_read() {
        let mut window = Extension::with_reader(vec![], slow_status);
        let start = std::time::Instant::now();
        assert_eq!(window.follow(None), None);
        assert!(start.elapsed() < SLOW / 2, "{:?}", start.elapsed());
        let start = std::time::Instant::now();
        loop {
            let frame = std::time::Instant::now();
            let shown = window.follow(None).cloned();
            assert!(
                frame.elapsed() < SLOW / 2,
                "a frame waited {:?}",
                frame.elapsed()
            );
            if let Some(shown) = shown {
                assert!(shown.connected && shown.registered);
                break;
            }
            assert!(start.elapsed() < STUCK, "never came");
            std::thread::sleep(Duration::from_millis(10));
        }
        // Over the next reads (each a second after the last came, each 1.5 s long): every
        // frame at once, the last answer shown throughout.
        let start = std::time::Instant::now();
        while start.elapsed() < LOOK_EVERY + SLOW * 2 {
            let frame = std::time::Instant::now();
            assert!(window.follow(None).is_some_and(|s| s.connected));
            assert!(
                frame.elapsed() < SLOW / 2,
                "a frame waited {:?}",
                frame.elapsed()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn slow_checks(advanced: bool) -> Vec<Check> {
        std::thread::sleep(SLOW);
        vec![Check {
            ok: advanced,
            text: "checked".into(),
            why: None,
            detail: None,
            how: None,
            browser: None,
        }]
    }

    /// #1218: Test browser integration's checks, the same way: "Checking..." (None) at once,
    /// then the checks.
    #[test]
    fn test_browser_integration_never_waits_for_a_slow_read() {
        let tester = Tester {
            asked: crate::launch::Asked::default(),
            advanced: true,
            read: slow_checks,
        };
        let start = std::time::Instant::now();
        assert_eq!(tester.checks(None), None);
        assert!(start.elapsed() < SLOW / 2, "{:?}", start.elapsed());
        let start = std::time::Instant::now();
        let checks = loop {
            let frame = std::time::Instant::now();
            let checks = tester.checks(None);
            assert!(
                frame.elapsed() < SLOW / 2,
                "a frame waited {:?}",
                frame.elapsed()
            );
            if let Some(checks) = checks {
                break checks;
            }
            assert!(start.elapsed() < STUCK, "never came");
            std::thread::sleep(Duration::from_millis(10));
        };
        assert!(checks.len() == 1 && checks[0].ok);
    }
}

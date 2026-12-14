//! What draws the windows (#89, #206): OpenGL (eframe's glow), or Direct3D 12 through eframe's
//! wgpu with that one backend only ([`GPU`]). View → Draw with
//! picks one, from the next start. Direct3D is the default (#89).
//!
//! The windows always open: when the chosen way can't start (no driver for it, a virtual
//! machine, Remote Desktop), the next is tried, and the reason is logged. A start with the
//! system's API that ends before its first frame (a crash or a kill inside the driver) is
//! remembered, and so is one whose first frame doesn't come within [`FIRST_FRAME_WITHIN`] (CDM
//! starts again, the next way): the next starts pass over it, and View → Draw with says why,
//! since when and when CDM tries it again. A graphics card lost while CDM runs (a driver update
//! or reset) starts CDM again; a second loss soon after counts as the API failing. OpenGL's too:
//! a paint that fails (eframe couldn't make the context current on a window, #1448) is skipped
//! and tried again, and a window whose paints keep failing is a lost device ([`gl_lost`]). A way
//! that can't start just after a loss isn't remembered ([`after_loss`]): the driver may still be
//! resetting (#1974: Direct3D 12 found only WARP, not the card, and passed the card over for a
//! month).
//!
//! A failure isn't remembered for good (#1205: one slow start just after Windows started kept a
//! laptop on OpenGL from then on). Its file keeps when it happened, on which adapter and driver,
//! and this computer's graphics drivers then ([`drivers`]); the way is tried again after a driver
//! update or another card (the usual fix), after a while that depends on the reason ([`wait`]),
//! or when chosen again in View → Draw with. A try again that fails is remembered again, and
//! waits twice as long, so a way that fails every time (#847's cards) costs a bad start rarely. A
//! first frame late in the first minutes of a start with the session, or while the processors
//! were saturated by other programs, is the busy computer's more likely than the API's: it is
//! tried again at the next start ([`verdict`]). While they are saturated, the wait for the first
//! frame counts a sixth ([`FirstFrameWatch`]): a healthy card on a busy computer drew after more
//! than 10 s, and Direct3D 12, OpenGL and WARP were passed over for a week.
//!
//! A card without Direct3D 12 draws with OpenGL, and with Direct3D 12 on Microsoft's
//! software renderer (WARP) once OpenGL fails here (#847), remembered (`opengl-unfit.txt`, tried
//! again as above): it can't start, it is too old to draw CDM ([`gl_unfit`], #835), its
//! first frame doesn't come within [`FIRST_FRAME_WITHIN`], its last start ended before its first
//! frame, or the window froze or CDM crashed inside its driver ([`gl_driver_frame`],
//! [`gl_crash_frame`]: the crash report's window reads that from the freeze's or the crash's
//! stack; the cards of #847 froze or crashed there while showing a frame, #1659's crashed).
//! WARP draws right on those cards, but keeps the processor busier, so OpenGL comes
//! first. WARP failing too is remembered apart (`direct3d-software-failed.txt`), and OpenGL draws.
//!
//! Testing overrides, in this order: `/renderer <name>` on the command line, then
//! `CDM_RENDERER=<name>`. Names: `opengl` (`gl`); `direct3d` (`d3d`) or `gpu`; `warp` or
//! `software`: Direct3D 12 drawn by Microsoft's software renderer (WARP), as on a computer
//! without a graphics driver. Off-screen test copies also take `CDM_TEST_GL_VERSION=2.1`:
//! the version OpenGL says it is, as an old card's driver does; `CDM_TEST_NO_HARDWARE=1` (no
//! card's driver; debug builds only, `after-loss`: none in a start just after a lost card, as
//! while its driver resets: [`reset_testing`]), `CDM_TEST_NO_SOFTWARE=1` (no software renderer
//! either),
//! `CDM_TEST_NO_FIRST_FRAME=opengl` (only OpenGL's first frame never comes; `direct3d`: only that API's, on any adapter) and
//! `CDM_TEST_GL_STALL=1` (the window stalls once while OpenGL draws, as in a driver's present);
//! debug builds only, `CDM_TEST_GL_CRASH=1` (CDM crashes once while OpenGL draws, as inside its
//! driver: [`gl_crash_testing`]).

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};

/// A choice of View → Draw with, as saved in the settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Api {
    #[serde(rename = "opengl")]
    OpenGl,
    #[serde(rename = "direct3d")]
    Direct3D,
}

impl Api {
    /// Its name in the log and the crash reports (the menu's are in app.rs).
    pub fn name(self) -> &'static str {
        match self {
            Api::OpenGl => "OpenGL",
            Api::Direct3D => "Direct3D 12",
        }
    }

    /// The first part of its files' names in the data folder (`direct3d-failed.txt`…).
    fn key(self) -> &'static str {
        match self {
            Api::OpenGl => "opengl",
            Api::Direct3D => "direct3d",
        }
    }
}

/// The system's own graphics API, through wgpu: Direct3D 12.
pub const GPU: Api = Api::Direct3D;

/// What draws when the user chose nothing (the settings' `renderer: None`): Direct3D (#89).
/// 32-bit Windows draws with OpenGL: there wgpu's Direct3D 12 can't make egui's pipeline
/// ("The parameter is incorrect", tried on an NVIDIA card), and the windows CDM opened after
/// falling back stayed blank.
pub const DEFAULT: Api = if cfg!(not(target_arch = "x86")) {
    Api::Direct3D
} else {
    Api::OpenGl
};

/// What the setting means: the choice, or [`DEFAULT`] when nothing was chosen.
pub fn chosen(setting: Option<Api>) -> Api {
    setting.unwrap_or(DEFAULT)
}

/// How long a watched start with the system's API may take to its first frame before CDM starts
/// again the next way (a driver stuck in its first present, a window that never shows). Generous:
/// a slow computer just after it starts (#57) can take seconds. Time with the processors
/// saturated counts a sixth ([`FirstFrameWatch`]): up to a minute then.
const FIRST_FRAME_WITHIN: std::time::Duration = std::time::Duration::from_secs(10);

/// Which graphics adapters a start with the system's API may use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Adapters {
    /// A graphics card's driver only.
    Hardware,
    /// A software renderer only (Microsoft's WARP).
    Software,
    /// A card first, else a software renderer: the last way to open the windows at all.
    Any,
    /// None at all: the API fails to start (`CDM_RENDERER=gpu-none`, or `direct3d-none`…, in
    /// off-screen test copies, to check the way back to OpenGL).
    Nothing,
}

/// One way to start drawing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Attempt {
    OpenGl,
    /// The system's API ([`GPU`]).
    Gpu(Adapters),
}

impl Attempt {
    pub fn api(self) -> Api {
        match self {
            Attempt::OpenGl => Api::OpenGl,
            Attempt::Gpu(_) => GPU,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Attempt::OpenGl => "OpenGL",
            Attempt::Gpu(Adapters::Software) => "Direct3D 12 (WARP)",
            Attempt::Gpu(_) => GPU.name(),
        }
    }
}

/// A testing override's name.
fn parse(name: &str) -> Option<Attempt> {
    let name = name.trim().to_ascii_lowercase();
    // `<name>-none` (off-screen test copies): that API, with no adapter at all.
    if let Some(base) = name.strip_suffix("-none") {
        return match parse(base) {
            Some(Attempt::Gpu(_)) if crate::offscreen() => Some(Attempt::Gpu(Adapters::Nothing)),
            _ => None,
        };
    }
    let adapters = match name.as_str() {
        "opengl" | "gl" | "glow" => return Some(Attempt::OpenGl),
        "direct3d" | "d3d" | "d3d12" | "dx12" | "gpu" | "wgpu" => Adapters::Hardware,
        "warp" | "software" => Adapters::Software,
        _ => return None,
    };
    Some(Attempt::Gpu(adapters))
}

/// What the data folder remembers about this computer, read as CDM starts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Known {
    /// The system's API failed here on the graphics card (`direct3d-failed.txt`).
    pub card_failed: bool,
    /// ... and on its software renderer (`direct3d-software-failed.txt`: WARP).
    pub software_failed: bool,
    /// OpenGL can't draw CDM here (`opengl-unfit.txt`): it failed to start, is too old
    /// ([`gl_unfit`]), drew no first frame, or froze inside its driver (Windows, #835, #847).
    pub gl_failed: bool,
}

impl Known {
    /// Read as the app starts: a start that left its marker behind ended before its first frame,
    /// and is remembered as that; a failure whose time to be passed over is up, or from before a
    /// driver update, isn't counted: that way is tried again ([`verdict`], #1205).
    pub fn read() -> Known {
        Known {
            card_failed: failed_before(Way::Card),
            software_failed: failed_before(Way::Software),
            gl_failed: failed_before(Way::OpenGl),
        }
    }
}

/// The ways to try, in order, and which of them are watched (see [`run`]).
#[derive(Debug, PartialEq, Eq)]
pub struct Plan {
    pub attempts: Vec<Attempt>,
    /// The starts watched: each one's start is marked until its first frame, which must come in
    /// time, and its failure is remembered, so the next start goes on to the next way. The app's
    /// own plan's only (not an override's, nor the crash report's window's).
    pub watch: Vec<Attempt>,
    /// Why the first way is the one tried first, for the log and the crash reports.
    pub because: Because,
    /// An OpenGL that can't draw CDM ([`gl_unfit`]) ends this start, is remembered, and CDM
    /// starts again without it: the app's own starts (not an override's, nor the crash report's,
    /// which only passes over one already remembered).
    pub gl_checked: bool,
}

#[cfg(test)]
impl Plan {
    /// Is any of its starts watched?
    pub fn watched(&self) -> bool {
        !self.watch.is_empty()
    }
}

/// Why a plan's first way is tried first (#280: a report drawn with OpenGL where Direct3D is the
/// default must say why).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Because {
    /// Chosen in View → Draw with.
    Chosen,
    /// Nothing chosen (or another system's API): this system's default.
    Default,
    /// `/renderer` or `CDM_RENDERER`.
    Override,
    /// The system's API is the choice, but it failed here before on the card: OpenGL until it is
    /// chosen again.
    FailedBefore,
    /// OpenGL can't draw CDM here (remembered): the system's API, on a software renderer if it
    /// failed on the card, until OpenGL is chosen again.
    OpenGlUnfit,
}

impl Because {
    /// Its words after "Drawing with: …" (`api`: the system's API's name): a failure's say when,
    /// and when it is tried again (#1205).
    fn words(self, api: &str) -> String {
        let said = |w: Way| {
            w.record()
                .lock()
                .ok()
                .and_then(|r| r.as_ref().map(|f| f.said(unix_now())))
                .unwrap_or_default()
        };
        match self {
            Because::Chosen => "chosen in the saved settings".into(),
            Because::Default => "the default here".into(),
            Because::Override => "the testing override (/renderer, CDM_RENDERER)".into(),
            Because::OpenGlUnfit => format!("OpenGL can't draw CDM here: {}", said(Way::OpenGl)),
            Because::FailedBefore => format!("{api} failed here before: {}", said(Way::Card)),
        }
    }
}

/// What to try: the override if any (then the other way), else the setting (or [`DEFAULT`]).
/// Only OpenGL where wgpu isn't built.
///
/// The system's API chosen: on the card, unless it failed there before; then OpenGL, and the
/// system's API on a software renderer last (Remote Desktop, a virtual machine: no card's
/// driver, and Windows' own OpenGL 1.1 can't draw CDM). OpenGL chosen: OpenGL, the system's API
/// (card, else software) only if OpenGL can't start.
///
/// `known.gl_failed`: this computer's OpenGL can't draw CDM (remembered, Windows: #835, #847). It
/// becomes the last way, after the system's API on the card (unless that failed here before) and
/// on its software renderer (unless that failed too: then OpenGL first, nothing else drew),
/// whatever the setting; an override still gets it. A card without Direct3D 12 on Windows:
/// `[OpenGL, any]`, then `[WARP, OpenGL]` once OpenGL failed there.
pub fn plan(setting: Option<Api>, overridden: Option<&str>, known: Known) -> Plan {
    let forced = overridden.and_then(|o| {
        let a = parse(o);
        if a.is_none() {
            tracing::warn!("unknown renderer {o:?} (here: opengl, direct3d, software): not used");
        }
        a
    });
    let Known {
        card_failed,
        software_failed,
        gl_failed,
        ..
    } = known;
    let (card, soft, gl, any) = (
        Attempt::Gpu(Adapters::Hardware),
        Attempt::Gpu(Adapters::Software),
        Attempt::OpenGl,
        Attempt::Gpu(Adapters::Any),
    );
    let wants_gpu = chosen(setting) == GPU;
    // OpenGL passed over: it can't draw CDM here, and the software renderer is left to try.
    let skip_gl = gl_failed && !software_failed;
    let as_set = if setting.is_some() {
        Because::Chosen
    } else {
        Because::Default
    };
    let (attempts, because) = match forced {
        // OpenGL last, even one that can't draw CDM: the windows always open.
        Some(a @ Attempt::Gpu(_)) => (vec![a, gl], Because::Override),
        Some(_) => (vec![gl, any], Because::Override),
        None if wants_gpu => {
            let mut ways = Vec::new();
            if !card_failed {
                ways.push(card);
            }
            if skip_gl {
                // OpenGL can't draw CDM here: the software renderer (what drew #835's card
                // right), OpenGL only if that can't start.
                ways.extend([soft, gl]);
            } else if card_failed {
                // Nothing left before OpenGL: then whatever adapter there is.
                ways.extend([gl, any]);
            } else {
                ways.extend([gl, soft]);
            }
            let because = match (card_failed, skip_gl) {
                (false, _) => as_set,
                (true, true) => Because::OpenGlUnfit,
                (true, false) => Because::FailedBefore,
            };
            (ways, because)
        }
        // OpenGL would have drawn first, but can't draw CDM: the system's API instead, on a
        // software renderer when it failed on the card here, else on the card if any.
        None if skip_gl => (
            vec![if card_failed { soft } else { any }, gl],
            Because::OpenGlUnfit,
        ),
        None => (vec![gl, any], as_set),
    };
    let watch = match forced {
        Some(_) => Vec::new(),
        None => attempts
            .iter()
            .copied()
            .filter(|&a| watchable(&attempts, a, known))
            .collect(),
    };
    Plan {
        watch,
        attempts,
        because,
        gl_checked: forced.is_none(),
    }
}

/// Is this way's start watched (in the app's own plan)? Only where remembering its failure
/// changes the next start's plan (else a way that never draws would start CDM again and again):
///
/// - the system's API on the card or on its software renderer, before OpenGL;
/// - OpenGL, not known to fail here, with the system's API on a software
///   renderer, or any adapter, after it (#847).
///
/// Never "any adapter" nor a way after OpenGL: OpenGL would come first again.
fn watchable(attempts: &[Attempt], a: Attempt, known: Known) -> bool {
    let at = |w: Attempt| attempts.iter().position(|&x| x == w);
    let Some((i, gl)) = at(a).zip(at(Attempt::OpenGl)) else {
        return false;
    };
    match a {
        Attempt::Gpu(Adapters::Hardware | Adapters::Software) => i < gl,
        Attempt::OpenGl => {
            !known.gl_failed
                && attempts[gl..]
                    .iter()
                    .any(|w| matches!(w, Attempt::Gpu(Adapters::Software | Adapters::Any)))
        }
        _ => false,
    }
}

/// The testing override: `/renderer <name>` (or `--renderer`) among the arguments, else
/// `CDM_RENDERER`.
pub fn overridden(args: &[String]) -> Option<String> {
    args.iter()
        .position(|a| {
            a.trim_start_matches(['/', '-'])
                .eq_ignore_ascii_case("renderer")
        })
        .and_then(|i| args.get(i + 1).cloned())
        .or_else(|| std::env::var("CDM_RENDERER").ok())
        .filter(|s| !s.trim().is_empty())
}

// ---- Remembering a way that failed ----------------------------------------------------------

/// Written before a watched start with the system's API on the card, removed once its first
/// frame is drawn.
const STARTING: &str = "starting";
/// Why the system's API couldn't draw here on the card; while it is there, the card isn't tried.
const FAILED: &str = "failed.txt";
/// The same two for its software renderer (WARP: `direct3d-software-failed.txt`).
const SOFTWARE_STARTING: &str = "software-starting";
const SOFTWARE_FAILED: &str = "software-failed.txt";
/// The same two for OpenGL: why it can't draw CDM here; while it is there, OpenGL is
/// the last way (#835, #847).
const GL_STARTING: &str = "opengl-starting";
const GL_FAILED: &str = "opengl-unfit.txt";

/// A way whose failure is remembered in the data folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    /// The system's API on the graphics card.
    Card,
    /// The system's API on its software renderer (WARP, lavapipe).
    Software,
    /// OpenGL.
    OpenGl,
}

impl Way {
    /// The way a start is, when its start is one that can be watched.
    fn of(a: Attempt) -> Option<Way> {
        match a {
            Attempt::Gpu(Adapters::Hardware) => Some(Way::Card),
            Attempt::Gpu(Adapters::Software) => Some(Way::Software),
            Attempt::OpenGl => Some(Way::OpenGl),
            Attempt::Gpu(Adapters::Any | Adapters::Nothing) => None,
        }
    }

    /// Its files in the data folder: (starting, failed). None where there is no data folder, or
    /// no system's API for the card's and the software renderer's.
    fn files(self) -> Option<(PathBuf, PathBuf)> {
        match self {
            Way::Card => file(STARTING).zip(file(FAILED)),
            Way::Software => file(SOFTWARE_STARTING).zip(file(SOFTWARE_FAILED)),
            Way::OpenGl => cdm_ipc::data_dir().map(|d| (d.join(GL_STARTING), d.join(GL_FAILED))),
        }
    }

    /// As the log names it.
    fn name(self) -> &'static str {
        match self {
            Way::Card => Attempt::Gpu(Adapters::Hardware).name(),
            Way::Software => Attempt::Gpu(Adapters::Software).name(),
            Way::OpenGl => "OpenGL",
        }
    }

    /// Its failure, as known in this process (remembered, or found in this start).
    fn record(self) -> &'static Mutex<Option<Failure>> {
        match self {
            Way::Card => &CARD_RECORD,
            Way::Software => &SOFTWARE_RECORD,
            Way::OpenGl => &GL_RECORD,
        }
    }

    fn index(self) -> usize {
        match self {
            Way::Card => 0,
            Way::Software => 1,
            Way::OpenGl => 2,
        }
    }
}

/// Why a way couldn't draw here, for View → Draw with's notes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// No adapter for it (no driver; only a software renderer when a card was wanted), or no
    /// way to draw to the window with it.
    NoAdapter,
    /// Its first frame didn't come within [`FIRST_FRAME_WITHIN`].
    NoFirstFrame,
    /// A start with it ended before its first frame (a crash or a kill in the driver).
    EndedEarly,
    /// The graphics card was lost twice within 10 minutes.
    LostTwice,
    /// OpenGL older than CDM can draw with ([`gl_unfit`], #835).
    TooOld,
    /// The window froze inside OpenGL's driver ([`gl_driver_frame`], #847).
    FrozeInDriver,
    /// CDM crashed inside OpenGL's driver ([`gl_crash_frame`], #1659).
    CrashedInDriver,
    /// Anything else (the log has eframe's error).
    Other,
}

impl Why {
    const ALL: [Why; 8] = [
        Why::NoAdapter,
        Why::NoFirstFrame,
        Why::EndedEarly,
        Why::LostTwice,
        Why::TooOld,
        Why::FrozeInDriver,
        Why::CrashedInDriver,
        Why::Other,
    ];

    /// Its first line in the failure file.
    fn key(self) -> &'static str {
        match self {
            Why::NoAdapter => "no-adapter",
            Why::NoFirstFrame => "no-first-frame",
            Why::EndedEarly => "ended-early",
            Why::LostTwice => "lost-twice",
            Why::TooOld => "too-old",
            Why::FrozeInDriver => "froze-in-driver",
            Why::CrashedInDriver => "crashed-in-driver",
            Why::Other => "other",
        }
    }

    /// A failure file's text: its reason's key, then the details on the next line. An older one
    /// (one line of details) is `older`: `Other` from test builds before 0.5.0 (Direct3D's),
    /// `TooOld` from #835's (OpenGL's, which only knew that one).
    fn read(text: &str, older: Why) -> (Why, &str) {
        let (first, rest) = text.trim().split_once('\n').unwrap_or((text.trim(), ""));
        match Why::ALL.into_iter().find(|w| w.key() == first.trim()) {
            Some(w) => (w, rest.trim()),
            None => (older, text.trim()),
        }
    }
}

/// The system's API failed here (before this start, or in it) and wasn't chosen again since:
/// why (the first failure: the card's, when it was tried).
static GPU_FAILED: Mutex<Option<Why>> = Mutex::new(None);
/// OpenGL can't draw CDM here (remembered, or found in this start) and wasn't chosen again since:
/// why.
static GL_FAILED_WHY: Mutex<Option<Why>> = Mutex::new(None);

/// Each way's failure, as its file has it (for the log, the crash reports and View → Draw with).
static CARD_RECORD: Mutex<Option<Failure>> = Mutex::new(None);
static SOFTWARE_RECORD: Mutex<Option<Failure>> = Mutex::new(None);
static GL_RECORD: Mutex<Option<Failure>> = Mutex::new(None);

/// A way's failure, known in this process: the system API's first one is kept (the card's, the
/// one View → Draw with explains), OpenGL's as it comes.
fn set_failed(way: Option<Way>, why: Why, record: Option<Failure>) {
    match way {
        Some(Way::OpenGl) => {
            if let Ok(mut f) = GL_FAILED_WHY.lock() {
                *f = Some(why);
            }
        }
        _ => {
            if let Ok(mut f) = GPU_FAILED.lock() {
                f.get_or_insert(why);
            }
        }
    }
    if let (Some(way), Some(record)) = (way, record)
        && let Ok(mut r) = way.record().lock()
    {
        *r = Some(record);
    }
}

/// The system's API's file `name` in the data folder (`direct3d-failed.txt`,
/// `direct3d-starting`…). None without a data folder.
fn file(name: &str) -> Option<PathBuf> {
    let key = GPU.key();
    cdm_ipc::data_dir().map(|d| d.join(format!("{key}-{name}")))
}

/// Is this way passed over this start? It failed here before, and isn't tried again yet
/// ([`verdict`]). A start that left its marker behind ended before its first frame: that becomes
/// its failure.
fn failed_before(way: Way) -> bool {
    let Some((starting, failed)) = way.files() else {
        return false;
    };
    let name = way.name();
    if starting.exists() {
        let why = format!("the last start with {name} ended before its first frame");
        tracing::warn!("{name}: {why}; passed over");
        // What the marker knew of that start: when, on which adapter and driver.
        let mut f = Failure::new(Why::EndedEarly, &why);
        f.adapter = None;
        f.driver = None;
        f.when = modified(&starting).unwrap_or(f.when);
        f.at_login = false;
        if let Ok(text) = std::fs::read_to_string(&starting) {
            f.fields(&text);
        }
        remember(way, f);
        let _ = std::fs::remove_file(&starting);
    }
    let Some(f) = read_failure(way, &failed) else {
        return false;
    };
    // A start that couldn't start just after a lost card (an older CDM remembered it: #1974):
    // the driver resetting, not this way failing here. Forgotten, so its count starts afresh.
    if after_loss(f.why, f.when, &losses()) {
        tracing::info!(
            "{name} failed here before ({:?}: {}), tried again: it failed just after the graphics card was lost (its driver resetting)",
            f.why,
            f.details
        );
        forget(&[way]);
        return false;
    }
    let now = unix_now();
    // Tried again, drew, and failed no more for a month: forgotten.
    if f.drew.is_some_and(|d| now.saturating_sub(d) >= FINE_FOR) {
        tracing::info!("{name} drew without failing for 30 days: its failure is forgotten");
        forget(&[way]);
        return false;
    }
    let drivers = f.drivers.as_ref().and(drivers(way));
    let said = f.said(now);
    match verdict(&f, now, drivers.as_deref()) {
        Verdict::Pass(_) => {
            tracing::info!("{name} failed here before ({:?}: {said})", f.why);
            set_failed(Some(way), f.why, Some(f));
            true
        }
        Verdict::Retry(again) => {
            let because = match again {
                Retry::Drivers => format!(
                    "the graphics drivers changed: {} then, {} now",
                    f.drivers.as_deref().unwrap_or("?"),
                    drivers.as_deref().unwrap_or("?")
                ),
                Retry::Time => "its time to be passed over is up".into(),
                Retry::Login => "that start was a busy login's".into(),
                Retry::Busy => "the processors were saturated in that start".into(),
                Retry::Drawing => "it drew when tried again".into(),
            };
            tracing::info!(
                "{name} failed here before ({:?}: {}), tried again: {because}",
                f.why,
                f.details
            );
            if let Ok(mut r) = RETRIED.lock() {
                r[way.index()] = true;
            }
            false
        }
    }
}

/// When a file was last written (seconds since 1970).
fn modified(path: &std::path::Path) -> Option<u64> {
    let t = std::fs::metadata(path).ok()?.modified().ok()?;
    t.duration_since(std::time::UNIX_EPOCH)
        .ok()
        .map(|d| d.as_secs())
}

/// The clock, in seconds since 1970.
fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// This way's failure file, read (an older file's time is when it was written).
fn read_failure(way: Way, failed: &std::path::Path) -> Option<Failure> {
    let text = std::fs::read_to_string(failed).ok()?;
    let older = if way == Way::OpenGl {
        Why::TooOld
    } else {
        Why::Other
    };
    Some(Failure::read(
        &text,
        older,
        modified(failed).unwrap_or_else(unix_now),
    ))
}

/// This way couldn't draw here: remembered with its reason, in the data folder and in this
/// process (View → Draw with's notes).
fn remember_failure(way: Way, why: Why, details: &str) {
    remember(way, Failure::new(why, details));
}

/// A failure remembered: a way tried again that failed again counts one more time in a row
/// (and waits twice as long), unless the drivers changed since (a new start of the count).
fn remember(way: Way, mut f: Failure) {
    let before = way
        .files()
        .and_then(|(_, failed)| read_failure(way, &failed));
    if f.drivers.is_none() {
        f.drivers = drivers(way);
    }
    f.tries = match &before {
        Some(b) if b.drivers.is_some() && f.drivers.is_some() && b.drivers != f.drivers => 1,
        Some(b) => b.tries.saturating_add(1),
        None => 1,
    };
    if let Some((_, file)) = way.files() {
        let _ = std::fs::write(file, f.text());
    }
    if way == Way::OpenGl {
        set_failed(Some(way), f.why, Some(f));
    } else if let Ok(mut r) = way.record().lock() {
        *r = Some(f);
    }
}

fn forget(ways: &[Way]) {
    for &way in ways {
        if let Some((starting, failed)) = way.files() {
            let _ = std::fs::remove_file(starting);
            let _ = std::fs::remove_file(failed);
        }
        if let Ok(mut r) = way.record().lock() {
            *r = None;
        }
    }
}

/// The ways tried again this start though they failed here before ([`failed_before`]), by
/// [`Way::index`]: one that draws its first frame is forgotten ([`frame_done`]).
static RETRIED: Mutex<[bool; 4]> = Mutex::new([false; 4]);

/// The watched way this try draws with (see [`run`]), for its marker and its first frame.
static TRYING: Mutex<Option<Way>> = Mutex::new(None);

/// The adapter this start draws on, and its driver, once known ([`started`]): a failure in this
/// start is remembered with them.
static ADAPTER: Mutex<Option<(String, Option<String>)>> = Mutex::new(None);

/// CDM started with the session (#226): set by main before the plan.
static AT_LOGIN: AtomicBool = AtomicBool::new(false);

/// CDM was started with the session (its startup entry): the first minutes of such a start are
/// the computer's ([`LOGIN_GRACE`], #1126, #1154).
pub fn started_with_session(at_login: bool) {
    AT_LOGIN.store(at_login, Ordering::Relaxed);
}

/// This start is one with the session, in its first minutes: a busy computer's (#1205).
fn in_login_rush() -> bool {
    AT_LOGIN.load(Ordering::Relaxed) && since_start() < LOGIN_GRACE.as_millis()
}

/// The way that drew its first frame: tried again after it failed here, it is forgotten; one
/// whose failure comes after the first frame (a freeze or a crash inside OpenGL's driver, the card
/// lost twice) is kept as drawing again until it has drawn for [`FINE_FOR`] without failing.
fn drew_again() {
    let Some(way) = TRYING.lock().ok().and_then(|t| *t) else {
        return;
    };
    let retried = RETRIED.lock().is_ok_and(|r| r[way.index()]);
    let Some((_, failed)) = way.files().filter(|_| retried) else {
        return;
    };
    let Some(mut f) = read_failure(way, &failed) else {
        return;
    };
    let name = way.name();
    if matches!(
        f.why,
        Why::FrozeInDriver | Why::CrashedInDriver | Why::LostTwice
    ) {
        if f.drew.is_none() {
            f.drew = Some(unix_now());
            let _ = std::fs::write(&failed, f.text());
            tracing::info!(
                "{name} drew its first frame again: its failure ({:?}) is forgotten after 30 days without another",
                f.why
            );
        }
    } else {
        tracing::info!(
            "{name} drew its first frame again: its failure ({:?}) is forgotten",
            f.why
        );
        forget(&[way]);
    }
}

/// A watched start's marker learns this start's adapter and driver, and whether the session
/// started it, so a start that ends before its first frame is remembered with them.
fn mark_adapter(adapter: &str, driver: Option<&str>) {
    if let Ok(mut a) = ADAPTER.lock() {
        *a = Some((adapter.to_owned(), driver.map(str::to_owned)));
    }
    let Some(way) = TRYING.lock().ok().and_then(|t| *t) else {
        return;
    };
    let Some((starting, _)) = way.files().filter(|(s, _)| s.exists()) else {
        return;
    };
    let mut f = Failure::new(Why::EndedEarly, "");
    f.drivers = DRIVERS.get().and_then(|_| drivers(way));
    let text = f.text();
    // Only its fields (the marker's own time is when the start began).
    let fields = text.lines().skip(2).filter(|l| !l.starts_with("when="));
    let _ = std::fs::write(starting, fields.collect::<Vec<_>>().join("\n"));
}

// ---- When a way that failed is tried again (#1205) ------------------------------------------

/// A day, in seconds.
const DAY: u64 = 86_400;

/// A way tried again that drew, and failed no more for this long, is forgotten (for a failure
/// after the first frame: a freeze or a crash inside OpenGL's driver, the card lost twice).
const FINE_FOR: u64 = 30 * DAY;

/// A way's failure, as its file remembers it: its reason's key, its details, then a field a
/// line (`when=`, `tries=`, `login=1`, `adapter=`, `driver=`, `drivers=`, `drew=`). An older
/// file has the first two only (or one line of details); its time is when it was written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub why: Why,
    /// For the log and the crash reports.
    pub details: String,
    /// When (seconds since 1970).
    pub when: u64,
    /// How many starts in a row it failed: each try again that fails adds one.
    pub tries: u32,
    /// It came in the first minutes of a start with the session (a busy login, #1154).
    pub at_login: bool,
    /// A first frame late while the processors were saturated most of the time it waited for it
    /// ([`FirstFrameWatch::busy`]): another program's work, more likely than the API's.
    pub busy: bool,
    /// The adapter it failed on, and its driver, when known ("NVIDIA GeForce RTX 4060 Laptop
    /// GPU", "32.0.15.6224"; OpenGL's GL_RENDERER and GL_VERSION).
    pub adapter: Option<String>,
    pub driver: Option<String>,
    /// This computer's graphics drivers then ([`drivers`]): another list now is a driver update
    /// or another card, and the way is tried again.
    pub drivers: Option<String>,
    /// Tried again, it drew its first frame then (a failure that comes after it: see
    /// [`drew_again`]).
    pub drew: Option<u64>,
}

impl Failure {
    /// A failure now, in this start.
    fn new(why: Why, details: &str) -> Failure {
        let (adapter, driver) = ADAPTER
            .lock()
            .ok()
            .and_then(|a| a.clone())
            .map_or((None, None), |(a, d)| (Some(a), d));
        Failure {
            why,
            details: details.to_owned(),
            when: unix_now(),
            tries: 1,
            at_login: in_login_rush(),
            busy: false,
            adapter,
            driver,
            drivers: None,
            drew: None,
        }
    }

    /// A failure file's text; `older`: the reason of a file from before reasons were written,
    /// `modified`: when it was written.
    fn read(text: &str, older: Why, modified: u64) -> Failure {
        let (why, rest) = Why::read(text, older);
        let mut f = Failure {
            why,
            details: String::new(),
            when: modified,
            tries: 1,
            at_login: false,
            busy: false,
            adapter: None,
            driver: None,
            drivers: None,
            drew: None,
        };
        f.details = f.fields(rest).join(" ");
        f
    }

    /// Takes the fields of `text`'s lines; the other lines are returned (the details).
    fn fields<'a>(&mut self, text: &'a str) -> Vec<&'a str> {
        let mut rest = Vec::new();
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let value = |v: &str| Some(v.trim().to_owned()).filter(|v| !v.is_empty());
            match line.split_once('=') {
                Some(("when", v)) => self.when = v.trim().parse().unwrap_or(self.when),
                Some(("tries", v)) => self.tries = v.trim().parse().unwrap_or(1).max(1),
                Some(("login", v)) => self.at_login = v.trim() == "1",
                Some(("busy", v)) => self.busy = v.trim() == "1",
                Some(("adapter", v)) => self.adapter = value(v),
                Some(("driver", v)) => self.driver = value(v),
                Some(("drivers", v)) => self.drivers = value(v),
                Some(("drew", v)) => self.drew = v.trim().parse().ok(),
                _ => rest.push(line),
            }
        }
        rest
    }

    /// Its file's text (an older CDM reads its first two lines as before).
    fn text(&self) -> String {
        let one_line = |s: &str| s.replace(['\r', '\n'], " ");
        let mut s = format!(
            "{}\n{}\nwhen={}\ntries={}",
            self.why.key(),
            one_line(&self.details),
            self.when,
            self.tries
        );
        if self.at_login {
            s.push_str("\nlogin=1");
        }
        if self.busy {
            s.push_str("\nbusy=1");
        }
        for (key, value) in [
            ("adapter", &self.adapter),
            ("driver", &self.driver),
            ("drivers", &self.drivers),
        ] {
            if let Some(v) = value {
                s.push_str(&format!("\n{key}={}", one_line(v)));
            }
        }
        if let Some(d) = self.drew {
            s.push_str(&format!("\ndrew={d}"));
        }
        s
    }

    /// Its words for the log and the crash reports: the details, when, on what, and when it is
    /// tried again ("… (on 2026-11-13, NVIDIA GeForce RTX 4060 Laptop GPU, driver 32.0.15.6224;
    /// tried again from 2026-11-20, or after a driver update)").
    fn said(&self, now: u64) -> String {
        let mut on = vec![format!("on {}", day(self.when))];
        if let Some(a) = &self.adapter {
            on.push(match &self.driver {
                Some(d) => format!("{a}, driver {d}"),
                None => a.clone(),
            });
        }
        if self.at_login {
            on.push("just after the session started".into());
        }
        if self.busy {
            on.push("while the processors were busy".into());
        }
        if self.tries > 1 {
            on.push(format!("{} starts in a row", self.tries));
        }
        let again = match verdict(self, now, None) {
            Verdict::Pass(a) if a.next_start => "tried again at the next start".into(),
            Verdict::Pass(Again {
                at: Some(at),
                on_update,
                ..
            }) => format!(
                "tried again from {}{}",
                day(at),
                if on_update {
                    ", or after a driver update"
                } else {
                    ""
                }
            ),
            Verdict::Pass(Again {
                on_update: true, ..
            }) => "tried again after a driver update".into(),
            Verdict::Pass(_) => "tried again when chosen in the saved settings".into(),
            Verdict::Retry(_) => "tried again at the next start".into(),
        };
        format!("{} ({}; {again})", self.details, on.join(", "))
    }
}

/// A date for the log and the crash reports (UTC): `2026-11-13`.
fn day(secs: u64) -> String {
    chrono::DateTime::from_timestamp(secs.min(i64::MAX as u64) as i64, 0)
        .map_or_else(|| secs.to_string(), |d| d.format("%Y-%m-%d").to_string())
}

/// How long a way that failed for this reason is passed over, at its `tries`th failure in a row:
/// twice as long at each try again that fails, up to a limit. None: until a driver update (or
/// another card), or until it is chosen again.
///
/// - No first frame in time, a start that ended before it, the card lost twice: a week, up to
///   three months. These can be passing (a busy computer, #1205; a shutdown or a kill while CDM
///   started; a driver reset), and a try again costs one slow or failed start: once a week at
///   most, then rarer.
/// - Can't start (no adapter, another error) and a freeze or a crash inside OpenGL's driver: a
///   month, up to half a year. A start that can't start costs nothing (the next way starts at
///   once, in the same start), but its cause rarely goes without a driver change; a freeze or a
///   crash inside the driver (#847's cards, #1659's) costs a frozen or lost window and its report
///   each time.
/// - Too old (OpenGL older than 3.0, #835): never by time. The version a driver says doesn't
///   change without a driver change, which tries it again.
pub fn wait(why: Why, tries: u32) -> Option<u64> {
    let (first, most) = match why {
        Why::NoFirstFrame | Why::EndedEarly | Why::LostTwice => (7 * DAY, 90 * DAY),
        Why::NoAdapter | Why::Other | Why::FrozeInDriver | Why::CrashedInDriver => {
            (30 * DAY, 180 * DAY)
        }
        Why::TooOld => return None,
    };
    let doubled = first.saturating_mul(1u64 << tries.saturating_sub(1).min(16));
    Some(doubled.min(most))
}

/// When a way passed over is tried again (View → Draw with's note, the crash reports).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Again {
    /// Remembered since (seconds since 1970).
    pub since: u64,
    /// Tried again from then (seconds since 1970); None: not by time ([`wait`]).
    pub at: Option<u64>,
    /// ... or after a driver update (the drivers then are known).
    pub on_update: bool,
    /// At the next start (a busy login's first frame, or its time is up).
    pub next_start: bool,
}

/// Why a way that failed here is tried again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Retry {
    /// The graphics drivers changed since (an update, another card).
    Drivers,
    /// Its time to be passed over is up ([`wait`]).
    Time,
    /// Its first frame was late in the first minutes of a start with the session, once: the busy
    /// login's, more likely than the API's.
    Login,
    /// Its first frame was late while the processors were saturated, once: the other programs'
    /// work, more likely than the API's.
    Busy,
    /// Tried again, it drew its first frame; its failure comes after that ([`drew_again`]).
    Drawing,
}

/// What a start does with a way that failed here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Passed over, until then.
    Pass(Again),
    /// Tried again.
    Retry(Retry),
}

/// What a start does with failure `f` at `now` (seconds since 1970), with this computer's
/// graphics drivers `drivers` ([`drivers`], None when unknown): tried again after a driver
/// update or another card, once it has waited ([`wait`]), or, for a first frame late in the
/// first minutes of a start with the session or while the processors were saturated, at the
/// next start a few minutes later (the start again that follows at once still passes over it).
/// A failure remembered more than a day ahead of the clock (the clock was wrong then, or was set
/// back since) has waited.
pub fn verdict(f: &Failure, now: u64, drivers: Option<&str>) -> Verdict {
    if f.drew.is_some() {
        return Verdict::Retry(Retry::Drawing);
    }
    if let (Some(then), Some(now_drivers)) = (f.drivers.as_deref(), drivers)
        && then != now_drivers
    {
        return Verdict::Retry(Retry::Drivers);
    }
    // A busy computer's late first frame, the first in a row: a few minutes on, the busy moment
    // has likely passed. A second in a row counts as any failure.
    let passing = f.why == Why::NoFirstFrame && (f.at_login || f.busy) && f.tries <= 1;
    let at = if passing {
        Some(f.when.saturating_add(LOGIN_GRACE.as_secs()))
    } else {
        wait(f.why, f.tries).map(|w| f.when.saturating_add(w))
    };
    if let Some(at) = at
        && (now >= at || f.when > now.saturating_add(DAY))
    {
        return Verdict::Retry(match (passing, f.at_login) {
            (false, _) => Retry::Time,
            (true, true) => Retry::Login,
            (true, false) => Retry::Busy,
        });
    }
    Verdict::Pass(Again {
        since: f.when,
        at,
        on_update: f.drivers.is_some(),
        next_start: passing,
    })
}

// ---- This computer's graphics drivers ---------------------------------------------------------

/// The graphics drivers (name, version, software), read once on a thread of its own.
static DRIVERS: OnceLock<Option<Vec<(String, String, bool)>>> = OnceLock::new();
static PROBING: AtomicBool = AtomicBool::new(false);

/// This computer's graphics drivers are read on a thread of their own, for a failure to be
/// remembered with (a watched start's, [`run`]).
fn read_drivers_soon() {
    if PROBING.swap(true, Ordering::Relaxed) {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("graphics drivers".into())
        .spawn(|| {
            let _ = DRIVERS.set(system_drivers());
        });
    if spawned.is_err() {
        let _ = DRIVERS.set(None);
    }
}

/// This computer's graphics drivers for `way`, as one line ("NVIDIA GeForce RTX 4060 Laptop GPU
/// 32.0.15.6224; Intel(R) UHD Graphics 32.0.101.6078"): the cards' for the card and for OpenGL
/// (a card's driver brings its OpenGL), the software renderers' for the software renderer. Waits
/// 2 s at most for them (a driver stuck elsewhere doesn't hold CDM here); None when unknown.
fn drivers(way: Way) -> Option<String> {
    read_drivers_soon();
    let until = std::time::Instant::now() + std::time::Duration::from_secs(2);
    let all = loop {
        if let Some(d) = DRIVERS.get() {
            break d.as_ref()?;
        }
        if std::time::Instant::now() >= until {
            return None;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    };
    let software = way == Way::Software;
    let mut list: Vec<String> = all
        .iter()
        .filter(|(_, _, s)| *s == software)
        .map(|(name, version, _)| format!("{name} {version}").trim().to_owned())
        .collect();
    list.sort();
    list.dedup();
    (!list.is_empty()).then(|| list.join("; "))
}

/// The system's graphics drivers: Windows' adapters and their drivers' versions (DXGI, as
/// Direct3D 12 sees them).
fn system_drivers() -> Option<Vec<(String, String, bool)>> {
    crate::win32::graphics_drivers()
}

// ---- An OpenGL that can't draw CDM (#835, #847) ----------------------------------------------

/// What an OpenGL driver says it is (glow's `version()`, read from `GL_VERSION`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GlVersion {
    pub major: u32,
    pub minor: u32,
    /// OpenGL ES.
    pub embedded: bool,
}

/// Why this OpenGL can't draw CDM, if it can't: one rule per line, so the policy can widen.
///
/// - OpenGL older than 3.0 (#835: Intel's first HD Graphics, OpenGL 2.1, drew the
///   windows as garbage, and Direct3D 12 on WARP drew them right).
pub fn gl_unfit(v: GlVersion) -> Option<String> {
    let name = if v.embedded { "OpenGL ES" } else { "OpenGL" };
    if (v.major, v.minor) < (3, 0) {
        return Some(format!("{name} {}.{} is older than 3.0", v.major, v.minor));
    }
    None
}

/// `CDM_TEST_GL_STALL=1` (off-screen test copies): once, a few seconds after the first frame
/// drawn with OpenGL, the window stalls past the freeze watchdog's limit, as in a driver's
/// present (#847's freezes), and the crash report's window takes it for one.
fn stall_test() {
    static DONE: AtomicBool = AtomicBool::new(false);
    if !testing("CDM_TEST_GL_STALL")
        || ACTIVE.get() != Some(&Api::OpenGl)
        || !DRAWN.load(Ordering::Relaxed)
        || since_start() < 5000
        || DONE.swap(true, Ordering::Relaxed)
    {
        return;
    }
    tracing::info!("testing: the window stalls 12 s while OpenGL draws");
    std::thread::sleep(std::time::Duration::from_secs(12));
}

/// `CDM_TEST_GL_CRASH=1` in an off-screen test copy of a debug build: CDM crashes once while
/// OpenGL draws ([`crash_test`]), and the crash report's window takes that crash for one inside
/// OpenGL's driver ([`gl_crash_frame`], #1659). Never in a release build, whatever the
/// environment says.
pub fn gl_crash_testing() -> bool {
    cfg!(debug_assertions) && testing("CDM_TEST_GL_CRASH")
}

/// [`gl_crash_testing`]: a few seconds after the first frame drawn with OpenGL, CDM crashes with
/// an access violation, as #1658's driver did.
fn crash_test() {
    static DONE: AtomicBool = AtomicBool::new(false);
    if !gl_crash_testing()
        || ACTIVE.get() != Some(&Api::OpenGl)
        || !DRAWN.load(Ordering::Relaxed)
        || since_start() < 5000
        || DONE.swap(true, Ordering::Relaxed)
    {
        return;
    }
    tracing::warn!("testing: CDM crashes while OpenGL draws");
    crate::win32::crash_now();
}

/// The version OpenGL says it is; `CDM_TEST_GL_VERSION=2.1` in off-screen test copies, as an old
/// card's driver says.
fn gl_version(gl: &eframe::glow::Context) -> GlVersion {
    use eframe::glow::HasContext as _;
    let v = gl.version();
    let real = GlVersion {
        major: v.major,
        minor: v.minor,
        embedded: v.is_embedded,
    };
    let test = std::env::var("CDM_TEST_GL_VERSION")
        .ok()
        .filter(|_| crate::offscreen())
        .and_then(|t| {
            let (major, minor) = t.trim().split_once('.')?;
            Some(GlVersion {
                major: major.parse().ok()?,
                minor: minor.parse().ok()?,
                embedded: false,
            })
        });
    if let Some(t) = test {
        tracing::info!(
            "testing: OpenGL {}.{} says it is {}.{}",
            real.major,
            real.minor,
            t.major,
            t.minor
        );
    }
    test.unwrap_or(real)
}

/// A start with OpenGL: when it can't draw CDM ([`gl_unfit`]) and that wasn't known yet, it is
/// remembered and CDM starts again without it (as after a start that drew nothing: the next
/// start's plan passes over it). Known already, OpenGL draws as the last way, the others having
/// failed, and goes on: the windows always open. `checked`: the plan's `gl_checked`.
fn check_gl(gl: &eframe::glow::Context, checked: bool, driver: &str) {
    let Some(why) = gl_unfit(gl_version(gl)) else {
        return;
    };
    let known = GL_FAILED_WHY.lock().is_ok_and(|u| u.is_some());
    if known || !checked {
        tracing::warn!("{why}: it may draw CDM wrong, but nothing else could start");
        return;
    }
    let details = format!("{why} ({driver})");
    remember_failure(Way::OpenGl, Why::TooOld, &details);
    // Remembered as this reason, not as a start that ended before its first frame.
    if let Some((starting, _)) = Way::OpenGl.files() {
        let _ = std::fs::remove_file(starting);
    }
    start_again(&format!("OpenGL can't draw CDM here: {details}"));
}

/// A test's failure asked for (`name`=1), honoured only by off-screen test copies.
fn testing(name: &str) -> bool {
    crate::offscreen() && std::env::var_os(name).is_some_and(|v| v == "1")
}

/// CDM_TEST_SLOW_START=<ms> (off-screen test copies): making the app takes that much longer, as
/// on a slow computer just after it starts (#280, the first frame's clock).
pub fn test_slow_start() {
    let ms = std::env::var("CDM_TEST_SLOW_START")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|_| crate::offscreen());
    if let Some(ms) = ms {
        tracing::info!("testing: making the app {ms} ms slower");
        std::thread::sleep(std::time::Duration::from_millis(ms));
    }
}

/// The start of every main-window pass: the system's API's device checked (see `gpu::poll`).
/// The pass itself is CDM's own work, not the API's (see [`FirstFrameClock`]).
pub fn frame_begin() {
    own_work_begin();
    gpu::poll();
    stall_test();
    crash_test();
}

/// OpenGL's hooks in eframe: the paints that failed ([`gl_paint_failed`]).
struct GlHooks;

impl eframe::ViewportHooks for GlHooks {
    fn gl_paint_failed(
        &self,
        viewport: egui::ViewportId,
        error: &str,
        in_a_row: u32,
        failing_for: std::time::Duration,
    ) {
        gl_paint_failed(
            viewport == egui::ViewportId::ROOT,
            error,
            in_a_row,
            failing_for,
        );
    }
}

// ---- An OpenGL that stops drawing (#1448) ---------------------------------------------------

/// When a graphics device (Direct3D's; OpenGL's context) is lost twice this
/// close together, its way counts as failing.
const LOST_AGAIN_WITHIN: std::time::Duration = std::time::Duration::from_secs(600);

/// Is a loss now (`now`, seconds since 1970) the second within [`LOST_AGAIN_WITHIN`], the last one
/// at `last`?
fn lost_again(last: Option<u64>, now: u64) -> bool {
    last.is_some_and(|t| now.saturating_sub(t) < LOST_AGAIN_WITHIN.as_secs())
}

/// When OpenGL last stopped drawing (its time inside), in the data folder.
const GL_LOST: &str = "opengl-lost";

/// When the system's API's device was last lost (its time inside): `direct3d-lost`...
const GPU_LOST: &str = "lost";

/// When the graphics card was last lost here (seconds since 1970), as the system's API and
/// OpenGL each noted it (the first of two close together).
fn losses() -> [Option<u64>; 2] {
    let read = |f: Option<PathBuf>| {
        f.and_then(|f| std::fs::read_to_string(f).ok())
            .and_then(|t| t.trim().parse::<u64>().ok())
    };
    [
        read(file(GPU_LOST)),
        read(cdm_ipc::data_dir().map(|d| d.join(GL_LOST))),
    ]
}

/// Did a way fail for `why` at `at` (seconds since 1970) just after the graphics card was lost
/// (`losses`: when, [`losses`])? Within [`LOST_AGAIN_WITHIN`] of a loss, a way that can't start
/// (no adapter, another error starting) is the driver still resetting or being updated, not this
/// way failing here: CDM starts again at once after a loss, and #1974's Direct3D 12 found only
/// WARP then, its Radeon not yet, and OpenGL only Windows' own 1.1. Such a failure isn't
/// remembered (the next start tries it again), and an older CDM's is forgotten. Every other
/// reason keeps its rules: a crash or a freeze inside a driver (#1659), a first frame that
/// doesn't come, a start that ends before it, the card lost twice, an OpenGL too old (these
/// start CDM again, which a passing reset would keep doing).
fn after_loss(why: Why, at: u64, losses: &[Option<u64>]) -> bool {
    matches!(why, Why::NoAdapter | Why::Other)
        && losses
            .iter()
            .flatten()
            .any(|&t| t <= at && at - t < LOST_AGAIN_WITHIN.as_secs())
}

/// `CDM_TEST_NO_HARDWARE=after-loss` in an off-screen test copy of a debug build: no card's
/// driver in a start just after a lost card (`/show renderer-lost`), as while its driver resets
/// (#1974); the starts after drawing on the card again.
fn reset_testing() -> bool {
    cfg!(debug_assertions)
        && crate::offscreen()
        && std::env::var_os("CDM_TEST_NO_HARDWARE").is_some_and(|v| v == "after-loss")
        && after_loss(Why::NoAdapter, unix_now(), &losses())
}

/// Has a window's OpenGL stopped drawing for good? A paint that fails now and then is passing
/// (#1448's Intel driver failed `wglMakeCurrent` as a window closed: eframe skips that paint and
/// paints again 100 ms later); one that keeps failing is a lost device (a driver reset or update),
/// which OpenGL doesn't come back from. The main window sooner (nothing of CDM draws without
/// it), a dialog later (one being closed or hidden can fail a few times).
fn gl_lost(main: bool, in_a_row: u32, failing_for: std::time::Duration) -> bool {
    let (times, secs) = if main { (5, 2) } else { (10, 5) };
    in_a_row >= times && failing_for >= std::time::Duration::from_secs(secs)
}

/// eframe couldn't paint a window with OpenGL (its context couldn't be made current on it, it
/// has no surface, or its frame couldn't be shown): logged by eframe; once it is lost
/// ([`gl_lost`]), CDM starts again, as after a lost graphics card; a second loss within 10
/// minutes is remembered (the next starts draw with Direct3D 12 on the card or on WARP), and
/// where OpenGL already draws as the last way, CDM goes on as it can rather than start again and
/// again.
fn gl_paint_failed(main: bool, error: &str, in_a_row: u32, failing_for: std::time::Duration) {
    static LOST: AtomicBool = AtomicBool::new(false);
    if !gl_lost(main, in_a_row, failing_for) || LOST.swap(true, Ordering::Relaxed) {
        return;
    }
    let window = if main { "the main window" } else { "a window" };
    let why = format!(
        "OpenGL couldn't draw {window} for {} s ({in_a_row} paints in a row: {error})",
        failing_for.as_secs()
    );
    let now = unix_now();
    let file = cdm_ipc::data_dir().map(|d| d.join(GL_LOST));
    let last = file
        .as_ref()
        .and_then(|f| std::fs::read_to_string(f).ok())
        .and_then(|t| t.trim().parse::<u64>().ok());
    if lost_again(last, now) {
        let details = format!("{why}, twice within 10 minutes");
        // OpenGL that already draws as the last way (known to fail here, nothing else started)
        // would draw again: no start again.
        let known = GL_FAILED_WHY.lock().is_ok_and(|u| u.is_some());
        if known {
            tracing::error!("{details}: not started again (it would draw with OpenGL again)");
            return;
        }
        tracing::warn!("OpenGL can't draw CDM here: {details}; passed over from the next start");
        remember_failure(Way::OpenGl, Why::LostTwice, &details);
    } else if let Some(f) = &file {
        let _ = std::fs::write(f, now.to_string());
    }
    start_again(&why);
}

/// End this copy and start CDM again: the new one waits for this one to be gone (as after
/// an update), and draws as the failure markers now say.
fn start_again(why: &str) {
    tracing::warn!("{why}: starting CDM again");
    // The downloads aren't the window's: those running go on in the next copy (#2278). Each
    // resumes from its last saved state; the list said them stopped at the next start before.
    crate::interrupted::note_running();
    let program = std::env::current_exe().ok();
    let started = program.and_then(|exe| {
        std::process::Command::new(exe)
            .arg(crate::restart::UPDATED)
            // An override would bring the same failure back.
            .env_remove("CDM_RENDERER")
            .spawn()
            .ok()
    });
    if started.is_none() {
        tracing::error!("CDM couldn't start again");
    }
    // The window thread may be stuck in the driver: end at once, without unwinding.
    crate::win32::end_process(std::process::id());
    std::process::exit(1);
}

/// The first frame was drawn (presented).
static DRAWN: AtomicBool = AtomicBool::new(false);

/// The end of every main-window pass. Once a frame has been completed before this one (egui's
/// frame count, not its passes: a first frame can run two), the first was drawn: a watched
/// start made it.
pub fn frame_done(ctx: &egui::Context) {
    own_work_end();
    if DRAWN.load(Ordering::Relaxed) || ctx.cumulative_frame_nr() == 0 {
        return;
    }
    // CDM_TEST_NO_FIRST_FRAME=1 (off-screen test copies): a first frame that never comes (the
    // watchdog's check); `opengl`, `direct3d`, `vulkan`, `metal`: only when that API draws.
    let never = std::env::var("CDM_TEST_NO_FIRST_FRAME")
        .ok()
        .filter(|_| crate::offscreen());
    let drawing = |n: &str| ACTIVE.get().is_some_and(|a| a.key() == n.trim());
    if never.as_deref() == Some("1") || never.as_deref().is_some_and(drawing) {
        return;
    }
    DRAWN.store(true, Ordering::Relaxed);
    // From now on the window's thread reads no file (#1292): fonts are read beside it.
    crate::diskwatch::first_frame();
    crate::theme::beside::start(ctx);
    let api = clock_counted().map_or(String::new(), |d| {
        format!(" ({} ms of it counted for the API)", d.as_millis())
    });
    tracing::info!("first frame drawn, {} ms after start{api}", since_start());
    // The start's markers, and the failure of a way tried again that drew (#1205): files,
    // written beside the window's thread (#1292).
    crate::launch::spawn("renderer files", || {
        for (starting, _) in [Way::Card, Way::Software, Way::OpenGl]
            .into_iter()
            .filter_map(Way::files)
        {
            let _ = std::fs::remove_file(starting);
        }
        drew_again();
    });
}

// ---- The first frame's clock ----------------------------------------------------------------

/// How long a watched start has been the graphics API's to bring its first frame: the time from
/// the start of [`run`] to the first frame, less CDM's own work meanwhile (making the app:
/// loading the list, the fonts, the icons; and its passes' logic and layout), which isn't the
/// API's. A slow computer just after it starts can spend more than [`FIRST_FRAME_WITHIN`] there
/// alone, and that was counted as Direct3D drawing no first frame: CDM started again with OpenGL
/// and kept it (#280).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct FirstFrameClock {
    /// Counted before the stretch now running.
    counted: std::time::Duration,
    /// Since when it runs; None while CDM's own work pauses it.
    since: Option<std::time::Instant>,
}

impl FirstFrameClock {
    fn started(now: std::time::Instant) -> Self {
        FirstFrameClock {
            counted: std::time::Duration::ZERO,
            since: Some(now),
        }
    }

    /// CDM's own work begins: not counted.
    fn pause(&mut self, now: std::time::Instant) {
        if let Some(since) = self.since.take() {
            self.counted += now.saturating_duration_since(since);
        }
    }

    /// CDM's own work is done: the API's turn again.
    fn resume(&mut self, now: std::time::Instant) {
        self.since.get_or_insert(now);
    }

    fn counted(&self, now: std::time::Instant) -> std::time::Duration {
        self.counted
            + self.since.map_or(std::time::Duration::ZERO, |s| {
                now.saturating_duration_since(s)
            })
    }
}

/// The watched start's clock (None when no start is watched).
static CLOCK: Mutex<Option<FirstFrameClock>> = Mutex::new(None);

fn with_clock<R>(f: impl FnOnce(&mut FirstFrameClock, std::time::Instant) -> R) -> Option<R> {
    let mut c = CLOCK.lock().ok()?;
    let now = std::time::Instant::now();
    c.as_mut().map(|c| f(c, now))
}

/// CDM's own work begins (the app being made, a pass's logic and layout): the first-frame clock
/// stops until [`own_work_end`].
pub fn own_work_begin() {
    if !DRAWN.load(Ordering::Relaxed) {
        with_clock(|c, now| c.pause(now));
    }
}

/// CDM's own work is done: the first-frame clock runs again.
pub fn own_work_end() {
    if !DRAWN.load(Ordering::Relaxed) {
        with_clock(|c, now| c.resume(now));
    }
}

/// The time counted for the API so far (a watched start only).
fn clock_counted() -> Option<std::time::Duration> {
    with_clock(|c, now| c.counted(now))
}

/// The processors are saturated when at least this share of their time is busy: the window's
/// thread then waits its turn behind other programs' work, and the API's calls take many times
/// longer than on an idle computer (measured with a release build on a 16-thread processor and
/// an RTX 4060: 0.4 s idle, 0.8–1.3 s beside 16 busy threads, 1.6–5 s beside 32, 4 to more than
/// 10 s beside 64, where Direct3D 12, OpenGL and WARP were passed over for a week).
const SATURATED: f64 = 0.9;

/// While the processors are saturated, the API's time counts this much less toward
/// [`FIRST_FRAME_WITHIN`]: a minute of a saturated computer counts as 10 s. A driver stuck in its
/// first present on an idle computer is still caught within 10 s; on a saturated one, within a
/// minute.
const SATURATED_COUNTS_A: u32 = 6;

/// How busy the processors were between two readings of their counters (idle time, all time:
/// [`processor_times`]), from 0 to 1. None when unknown (no reading, or no time passed).
fn busy_between(before: (u64, u64), after: (u64, u64)) -> Option<f64> {
    let idle = after.0.checked_sub(before.0)?;
    let all = after.1.checked_sub(before.1)?;
    (all > 0).then(|| 1.0 - idle.min(all) as f64 / all as f64)
}

/// The watch over a start's first frame: the API's time ([`FirstFrameClock`]) as the watch
/// sees it grow, each stretch weighed by how busy the processors were meanwhile.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct FirstFrameWatch {
    /// The API's time at the last look.
    counted: std::time::Duration,
    /// What of it passed with the processors saturated.
    saturated: std::time::Duration,
}

impl FirstFrameWatch {
    /// A look: the API's time is `counted` now, and the processors were `busy` since the last
    /// look (None: unknown, counted in full).
    fn look(&mut self, counted: std::time::Duration, busy: Option<f64>) {
        let more = counted.saturating_sub(self.counted);
        self.counted = self.counted.max(counted);
        if busy.is_some_and(|b| b >= SATURATED) {
            self.saturated += more;
        }
    }

    /// What of the API's time counts toward [`FIRST_FRAME_WITHIN`].
    fn weighed(&self) -> std::time::Duration {
        self.counted.saturating_sub(self.saturated) + self.saturated / SATURATED_COUNTS_A
    }

    /// The first frame is late: CDM starts again the next way.
    fn late(&self) -> bool {
        self.weighed() >= FIRST_FRAME_WITHIN
    }

    /// The processors were saturated for most of the API's time: a late first frame is then
    /// the busy computer's more likely than the API's ([`Failure::busy`]).
    fn busy(&self) -> bool {
        !self.saturated.is_zero() && self.saturated * 2 >= self.counted
    }
}

/// The processors' idle time and all their time so far (summed over every processor, in the
/// system's own unit), for how busy they are ([`busy_between`]). None where it can't be read.
fn processor_times() -> Option<(u64, u64)> {
    crate::win32::processor_times()
}

// ---- What draws now ---------------------------------------------------------------------------

static START: OnceLock<std::time::Instant> = OnceLock::new();

/// The program started (first thing in `main`).
pub fn mark_start() {
    let _ = START.set(std::time::Instant::now());
}

fn since_start() -> u128 {
    START.get().map_or(0, |s| s.elapsed().as_millis())
}

/// What draws now (set once the window started), for View → Draw with.
static ACTIVE: OnceLock<Api> = OnceLock::new();

/// Why a start with the system's API failed, from eframe's error: no adapter or surface for it
/// (no driver, `VK_ICD_FILENAMES` pointing at nothing, only a software renderer when a card was
/// wanted), or something else.
fn why_failed(e: &eframe::Error) -> Why {
    {
        use eframe::egui_wgpu::WgpuError;
        if let eframe::Error::Wgpu(
            WgpuError::CustomNativeAdapterSelectionError(_)
            | WgpuError::RequestAdapterError(_)
            | WgpuError::CreateSurfaceError(_),
        ) = e
        {
            return Why::NoAdapter;
        }
    }
    let _ = e;
    Why::Other
}

/// What draws now is a software renderer (WARP, lavapipe), for View → Draw with.
static SOFTWARE: AtomicBool = AtomicBool::new(false);

pub fn software() -> bool {
    SOFTWARE.load(Ordering::Relaxed)
}

/// Run eframe's window with each way of the plan until one starts. `options` makes the window's
/// options (each try needs its own); `creator` makes the app, once (a try that fails before
/// that leaves it for the next). Returns the last try's result.
pub fn run<A: eframe::App + 'static>(
    name: &str,
    plan: &Plan,
    options: impl Fn() -> eframe::NativeOptions,
    creator: impl FnOnce(&eframe::CreationContext<'_>) -> A,
) -> eframe::Result {
    // Windows: the window winit makes with the event loop (eframe's, made on this thread at the
    // first try) is made off the screens, not at the main screen's top left (win32.rs).
    let _off_screen = crate::win32::EventTargetOffScreen::install();
    let creator = std::rc::Rc::new(std::cell::RefCell::new(Some(creator)));
    let mut result = Ok(());
    let mut instead: Option<String> = None;
    for &attempt in &plan.attempts {
        // A watched start (see `watchable`): marked until its first frame (one that ends before
        // is remembered at the next start), which must come in time, or CDM starts again the
        // next way.
        let watched = Way::of(attempt).filter(|_| plan.watch.contains(&attempt));
        if let Some((starting, _)) = watched.and_then(Way::files) {
            let _ = std::fs::write(starting, "");
            // Its failure would be remembered with this computer's drivers (#1205).
            read_drivers_soon();
        }
        if let Ok(mut t) = TRYING.lock() {
            *t = watched;
        }
        {
            let this_try = gpu::next_try();
            // Its own clock (none for a way not watched: a failed one's isn't carried over).
            if let Ok(mut c) = CLOCK.lock() {
                *c = watched.map(|_| FirstFrameClock::started(std::time::Instant::now()));
            }
            if let Some(way) = watched {
                gpu::watch_first_frame(way, this_try);
            }
        }
        let mut opts = options();
        configure(&mut opts, attempt);
        tracing::info!("drawing with {}", attempt.name());
        let make = creator.clone();
        let gl_checked = plan.gl_checked;
        // Why this way: the plan's reason for its first, the last one's failure for another.
        let why_not = match &instead {
            Some(w) => w.clone(),
            None => plan.because.words(GPU.name()),
        };
        result = eframe::run_native(
            name,
            opts,
            Box::new(move |cc| {
                let make = make.borrow_mut().take().ok_or("the app was already made")?;
                started(cc, attempt, why_not, gl_checked);
                // Making the app is CDM's own work, not the API's: off the first frame's clock.
                own_work_begin();
                let app = make(cc);
                own_work_end();
                Ok(Box::new(app))
            }),
        );
        // A failure after the app was made is the app's own (or a later one): no retry.
        let Err(e) = &result else { break };
        if creator.borrow().is_none() {
            break;
        }
        let why = format!("{} didn't start: {e}", attempt.name());
        tracing::warn!("{why}");
        let reason = why_failed(e);
        // Just after a lost card (#1974): the driver resetting, not this way failing here.
        let passing = after_loss(reason, unix_now(), &losses());
        if passing && watched.is_some() {
            tracing::warn!(
                "{} didn't start just after the graphics card was lost (its driver may still be resetting): not remembered, tried again at the next start",
                attempt.name()
            );
        }
        if matches!(attempt, Attempt::Gpu(_)) && !passing {
            set_failed(None, reason, None);
        }
        if let Some(way) = watched {
            if !passing {
                remember_failure(way, reason, &format!("{e}"));
            }
            if let Some((starting, _)) = way.files() {
                let _ = std::fs::remove_file(starting);
            }
        }
        instead = Some(why);
    }
    result
}

/// The window's options for one way of drawing.
fn configure(opts: &mut eframe::NativeOptions, attempt: Attempt) {
    match attempt {
        Attempt::OpenGl => {
            opts.renderer = eframe::Renderer::Glow;
            // CDM_TEST_NO_OPENGL=1 (off-screen test copies): a pixel format no OpenGL has, as on
            // a computer whose only OpenGL is Windows' own 1.1 (Remote Desktop, a VM). A power of
            // two of samples: glutin asserts it in debug builds (255 panicked there).
            if testing("CDM_TEST_NO_OPENGL") {
                opts.multisampling = 128;
                opts.depth_buffer = 255;
                opts.stencil_buffer = 255;
            }
        }
        Attempt::Gpu(adapters) => {
            opts.renderer = eframe::Renderer::Wgpu;
            opts.wgpu_options = gpu::options(adapters);
        }
    }
    // Every OpenGL start: its paints that fail are watched (#1448).
    if attempt == Attempt::OpenGl {
        opts.viewport_hooks = Some(std::sync::Arc::new(GlHooks));
    }
}

/// The app is being made: what draws is known.
/// `why`: why this way (the plan's reason, or why the way before it didn't start).
/// `gl_checked`: the plan's (an OpenGL that can't draw CDM starts CDM again without it).
fn started(cc: &eframe::CreationContext<'_>, attempt: Attempt, why: String, gl_checked: bool) {
    let gpu = cc.wgpu_render_state.as_ref().map(|rs| {
        let info = rs.adapter.get_info();
        let driver = [&info.driver, &info.driver_info]
            .into_iter()
            .filter(|d| !d.is_empty())
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(", ");
        mark_adapter(&info.name, Some(driver.as_str()).filter(|d| !d.is_empty()));
        gpu::describe(&info)
    });
    use crate::win32::gl_driver;
    let detail = gpu
        .or_else(|| {
            cc.gl.as_ref().map(|gl| {
                // "NVIDIA GeForce RTX 4060 Laptop GPU/PCIe/SSE2 (3.3.0 NVIDIA 621.24)": its
                // GL_RENDERER and its GL_VERSION.
                let driver = gl_driver(gl);
                match driver.strip_suffix(')').and_then(|d| d.rsplit_once(" (")) {
                    Some((renderer, version)) => mark_adapter(renderer, Some(version)),
                    None => mark_adapter(&driver, None),
                }
                format!("{} on {driver}", attempt.name())
            })
        })
        .unwrap_or_else(|| attempt.name().to_owned());
    tracing::info!(
        "drawing with {detail}, {} ms after start ({why})",
        since_start()
    );
    // An OpenGL that can't draw CDM: CDM starts again without it (#835).
    if let Some(gl) = &cc.gl {
        check_gl(gl, gl_checked, &gl_driver(gl));
    }
    // A software renderer (WARP, lavapipe), chosen or the only adapter: View → Draw with says so.
    if let Some(rs) = &cc.wgpu_render_state {
        let cpu = rs.adapter.get_info().device_type == eframe::wgpu::DeviceType::Cpu;
        SOFTWARE.store(cpu, Ordering::Relaxed);
    }
    // The crash reports say it, and why ("OpenGL on Intel(R) UHD Graphics 620 (4.6.0 - Build …)
    // — Direct3D 12 failed here before: …").
    // Errors are logged, not panics, and a lost graphics card starts CDM again.
    if let Some(rs) = &cc.wgpu_render_state {
        gpu::watch_device(&rs.device);
    }
    let _ = ACTIVE.set(attempt.api());
}

/// `/show renderer-lost` (off-screen test copies): the system's API's device lost on purpose
/// (CDM starts again).
pub fn test_device_lost() {
    gpu::lose_device();
}

/// Is a panic (`message` at `location`) wgpu's own on a lost device? wgpu-core unwraps some of
/// the driver's results rather than tell the device-lost callback ([`gpu::watch_device`]):
/// #2128's Radeon lost its Direct3D 12 device (`CreateCommandList` failed with
/// DXGI_ERROR_DEVICE_REMOVED) as egui uploaded a texture, and `PendingWrites::activate`
/// panicked with "called `Result::unwrap()` on an `Err` value: Lost" at
/// `wgpu-core-30.0.1\src\device\queue.rs`. Only from wgpu's own code; `testing`
/// (`/show crash-test:wgpu-lost`): CDM's own test panic with that message counts too.
pub fn wgpu_lost_panic(message: &str, location: &str, testing: bool) -> bool {
    // `DeviceError::Lost` debug-printed by an `unwrap`, or shown ("Parent device is lost",
    // wgpu-hal's "Device is lost") by an `expect` or a panic of its own.
    let lost = message.ends_with("`Err` value: Lost")
        || message.to_ascii_lowercase().contains("device is lost");
    let in_wgpu = location
        .split(['/', '\\'])
        .any(|part| part.starts_with("wgpu-core") || part.starts_with("wgpu-hal"));
    lost && (in_wgpu || testing)
}

/// The first three minutes of a start with the session are the computer's: everything else the
/// login starts wants the disk and the processor at the same time. A first frame late then is
/// taken for the busy login's, once (#1205).
pub(crate) const LOGIN_GRACE: std::time::Duration = std::time::Duration::from_secs(180);

/// A panic is wgpu's own on a lost device ([`wgpu_lost_panic`]), in a session drawn with the
/// system's API: handled as the device-lost callback handles a loss (noted; the second within 10
/// minutes remembered as the card failing, so the next start draws with OpenGL), and CDM starts
/// again instead of a crash report: this copy ends here. Otherwise it returns, and the panic is
/// reported as any other.
pub fn lost_panic(message: &str, location: &str) {
    let testing =
        crate::offscreen() && std::env::var_os("CDM_CRASH_TEST").is_some_and(|v| v == "1");
    let drew_gpu = ACTIVE.get().is_some_and(|&a| a == GPU);
    if drew_gpu && wgpu_lost_panic(message, location, testing) {
        gpu::lost(&format!(
            "the graphics card was lost: wgpu panicked ({message} at {location})"
        ));
    }
}

/// eframe's wgpu set up for Direct3D 12 only.
mod gpu {
    use super::{
        Adapters, DRAWN, FIRST_FRAME_WITHIN, Failure, FirstFrameWatch, GPU, GPU_LOST, Way, Why,
        busy_between, clock_counted, file, processor_times, remember, remember_failure,
        start_again, testing,
    };
    use eframe::egui_wgpu::{WgpuConfiguration, WgpuSetup, WgpuSetupCreateNew};
    use eframe::wgpu;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::time::{Duration, SystemTime};

    /// The API's name in the log and the crash reports.
    fn api() -> &'static str {
        GPU.name()
    }

    /// The number of the try under way (a failed one goes on to the next way in the same
    /// process): a try's watch ends when the next begins.
    static TRY: AtomicUsize = AtomicUsize::new(0);

    /// A try begins: its number.
    pub fn next_try() -> usize {
        TRY.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// The first frame of this try (`way`) must come within [`FIRST_FRAME_WITHIN`]; if it doesn't
    /// (a driver stuck in its first present, a window left black), that way is remembered as
    /// failed and CDM starts again, drawing the next way. Time with the processors saturated
    /// counts less ([`FirstFrameWatch`]): a busy computer is slow, not failing.
    pub fn watch_first_frame(way: Way, this_try: usize) {
        let _ = std::thread::Builder::new()
            .name("first frame watch".into())
            .spawn(move || {
                let done =
                    || DRAWN.load(Ordering::Relaxed) || TRY.load(Ordering::Relaxed) != this_try;
                let mut watch = FirstFrameWatch::default();
                let mut times = processor_times();
                while !watch.late() {
                    // Long enough for the processors' counters to tell how busy they were.
                    std::thread::sleep(Duration::from_millis(250));
                    if done() {
                        return;
                    }
                    let now = processor_times();
                    let busy = times.zip(now).and_then(|(a, b)| busy_between(a, b));
                    times = now;
                    // The API's time only: CDM's own work meanwhile isn't counted (#280).
                    if let Some(counted) = clock_counted() {
                        watch.look(counted, busy);
                    }
                }
                if done() {
                    return;
                }
                let busy = watch.busy();
                let saturated = if busy {
                    format!(
                        "; the processors saturated for {} s of the API's {} s, counted a sixth",
                        watch.saturated.as_secs(),
                        watch.counted.as_secs()
                    )
                } else {
                    String::new()
                };
                let why = format!(
                    "{} drew no first frame within {} s ({} s after start{saturated})",
                    way.name(),
                    FIRST_FRAME_WITHIN.as_secs(),
                    super::since_start() / 1000
                );
                let mut f = Failure::new(Why::NoFirstFrame, &why);
                f.busy = busy;
                remember(way, f);
                // Remembered as this reason, not as a start that ended before its first frame.
                if let Some((starting, _)) = way.files() {
                    let _ = std::fs::remove_file(starting);
                }
                start_again(&why);
            });
    }

    /// wgpu's errors go to the log instead of ending CDM (its default handler panics), and a
    /// device lost while CDM runs (a driver update or reset: none of the three APIs recovers
    /// by itself) starts CDM again, with the same API, or the next way after a second loss
    /// within 10 minutes.
    pub fn watch_device(device: &wgpu::Device) {
        device.on_uncaptured_error(Arc::new(|e| {
            tracing::error!("{}: {e}", api());
        }));
        device.set_device_lost_callback(|reason, message| {
            let testing = TEST_LOSS.load(Ordering::Relaxed);
            if reason != wgpu::DeviceLostReason::Unknown && !testing {
                return;
            }
            lost(&format!(
                "the graphics card was lost ({reason:?}: {message})"
            ));
        });
        let _ = DEVICE.set(device.clone());
    }

    /// The device is lost (`why`, for the log): noted, or, the second time within 10 minutes,
    /// remembered as the card (or its software renderer) failing here; then CDM starts again
    /// (this copy ends), drawing as the markers now say.
    pub fn lost(why: &str) {
        let now = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let last = super::losses()[0];
        if super::lost_again(last, now) {
            // The card's, or its software renderer's when that is what drew.
            let way = if super::software() {
                Way::Software
            } else {
                Way::Card
            };
            let details = format!("{why}, twice within 10 minutes");
            remember_failure(way, Why::LostTwice, &details);
        } else if let Some(f) = file(GPU_LOST) {
            let _ = std::fs::write(f, now.to_string());
        }
        start_again(why);
    }

    static DEVICE: std::sync::OnceLock<wgpu::Device> = std::sync::OnceLock::new();

    /// Each main-window pass, before its frame is painted: wgpu notices a lost device here and
    /// calls [`watch_device`]'s callback, before painting with it would fail.
    pub fn poll() {
        if let Some(d) = DEVICE.get() {
            let _ = d.poll(wgpu::PollType::Poll);
        }
    }
    static TEST_LOSS: AtomicBool = AtomicBool::new(false);

    /// `/show renderer-lost` (off-screen test copies): lose the device on purpose.
    pub fn lose_device() {
        if let Some(d) = DEVICE.get() {
            TEST_LOSS.store(true, Ordering::Relaxed);
            d.destroy();
            poll();
        }
    }

    pub fn options(adapters: Adapters) -> WgpuConfiguration {
        let mut setup = WgpuSetupCreateNew::without_display_handle();
        let desc = &mut setup.instance_descriptor;
        // The system's API only, and nothing from WGPU_* variables: what draws is CDM's choice.
        desc.flags = wgpu::InstanceFlags::from_build_config();
        {
            desc.backends = wgpu::Backends::DX12;
            desc.backend_options = wgpu::BackendOptions {
                dx12: wgpu::Dx12BackendOptions {
                    // Windows' own compiler (d3dcompiler_47.dll): no dxcompiler.dll looked for
                    // on the PATH, where any program could have put one.
                    shader_compiler: wgpu::Dx12Compiler::Fxc,
                    ..Default::default()
                },
                ..Default::default()
            };
        }
        setup.power_preference = wgpu::PowerPreference::LowPower;
        setup.native_adapter_selector = Some(Arc::new(move |list, surface| {
            let kinds: Vec<(wgpu::DeviceType, bool)> = list
                .iter()
                .map(|a| {
                    let fits = surface.is_none_or(|s| a.is_surface_supported(s));
                    (a.get_info().device_type, fits)
                })
                .collect();
            match super::choose(&kinds, adapters) {
                Some(i) => Ok(list[i].clone()),
                None => Err(format!(
                    "no {} {} adapter among [{}]",
                    match adapters {
                        Adapters::Hardware => "hardware",
                        Adapters::Software => "software",
                        Adapters::Any => "usable",
                        Adapters::Nothing => "(none wanted)",
                    },
                    api(),
                    list.iter()
                        .map(|a| describe(&a.get_info()))
                        .collect::<Vec<_>>()
                        .join("; ")
                )),
            }
        }));
        setup.device_descriptor = Arc::new(|_adapter| wgpu::DeviceDescriptor {
            label: Some("CDM"),
            required_limits: wgpu::Limits {
                // As eframe asks: windows as large as 4K and more.
                max_texture_dimension_2d: 8192,
                // Direct3D 12 keeps one descriptor heap this large, in the graphics card's memory
                // and a copy in CDM's: wgpu's default (a million, 32 MB each) is for games. egui
                // uses one per texture (icons, fonts, file icons): a few hundred.
                max_non_sampler_bindings: 65_536,
                ..wgpu::Limits::default()
            },
            // Small memory blocks: a download manager's windows need little, and it often sits
            // in the tray.
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..Default::default()
        });
        // A software renderer as a card (CDM_TEST_SOFTWARE_CARD=1) is said in the log.
        if testing("CDM_TEST_SOFTWARE_CARD") {
            tracing::info!("testing: a software renderer counts as a graphics card");
        }
        WgpuConfiguration {
            wgpu_setup: WgpuSetup::CreateNew(setup),
            ..Default::default()
        }
    }

    pub fn describe(info: &wgpu::AdapterInfo) -> String {
        let mut s = format!("{} on {}", api(), info.name);
        let driver = [&info.driver, &info.driver_info]
            .into_iter()
            .filter(|d| !d.is_empty())
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(", ");
        if !driver.is_empty() {
            s.push_str(&format!(" (driver {driver})"));
        }
        if info.device_type == wgpu::DeviceType::Cpu {
            s.push_str(" [software]");
        }
        s
    }
}

/// The adapter to draw with, among (kind, can draw to the window) in the system's order (the
/// one showing the main screen first): the first fitting one of the kinds `adapters` allows.
fn choose(list: &[(eframe::wgpu::DeviceType, bool)], adapters: Adapters) -> Option<usize> {
    use eframe::wgpu::DeviceType;
    // CDM_TEST_NO_HARDWARE=1 (off-screen test copies): no graphics card's driver, only a
    // software renderer, as over Remote Desktop. CDM_TEST_SOFTWARE_CARD=1: the other way, a
    // software renderer taken for a card (lavapipe in the lab's virtual machines, which have no
    // graphics card, to check what a card's start does). CDM_TEST_NO_SOFTWARE=1: no software
    // renderer either (WARP failing, #847: the way on to OpenGL). `after-loss`: no card just
    // after a lost one ([`reset_testing`], #1974).
    let no_card = testing("CDM_TEST_NO_HARDWARE") || reset_testing();
    let soft_card = testing("CDM_TEST_SOFTWARE_CARD");
    let no_soft = testing("CDM_TEST_NO_SOFTWARE");
    let hardware = |t: DeviceType| (t != DeviceType::Cpu || soft_card) && !no_card;
    let software = |t: DeviceType| t == DeviceType::Cpu && !no_soft;
    let first =
        |want: &dyn Fn(DeviceType) -> bool| list.iter().position(|&(t, fits)| fits && want(t));
    let card = || first(&hardware);
    match adapters {
        Adapters::Hardware => card(),
        Adapters::Software => first(&software),
        Adapters::Any => card().or_else(|| first(&software)),
        Adapters::Nothing => None,
    }
}

#[cfg(test)]
#[path = "renderer/tests/tests.rs"]
mod tests;

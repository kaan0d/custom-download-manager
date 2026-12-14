//! The download itself: its handle, shared state, context and run.

#[allow(unused_imports)]
use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub path: PathBuf,
    pub size: u64,
    /// The file doesn't match the checksum its server announced, and is kept all the same
    /// (#2064, [`Snapshot::checksum_warning`]).
    pub checksum_warning: Option<crate::verify::Algo>,
    /// The server never said the file's size, not even asked again: whether all of it arrived
    /// couldn't be checked (#2222; its log says so).
    pub size_unchecked: bool,
}

/// A running download.
pub struct Download {
    pub(super) shared: Arc<Shared>,
    pub(super) cancel: CancellationToken,
    pub(super) task: tokio::task::JoinHandle<Result<Outcome, Error>>,
}

impl Download {
    /// Start downloading in the background. Must be called inside a Tokio runtime.
    pub fn start(req: Request, opts: Options) -> Download {
        Download::start_with(req, opts, None)
    }

    /// `start`, connection 1 reading `kept` (a look's open answer, `probe_kept`) instead of
    /// asking again, when it is the same address's and recent (`KEEP_ANSWER_FOR`).
    pub fn start_with(req: Request, opts: Options, kept: Option<KeptAnswer>) -> Download {
        Download::spawn(req.url.clone(), move |shared, cancel| {
            let sh = shared.clone();
            let body = async move {
                after_clearing(req.dest.folder(), &cancel).await?;
                after_settling(&req.dest, &cancel).await?;
                if crate::ftp::is_ftp(&req.url) {
                    run_fresh_ftp(req, opts, sh, cancel).await
                } else {
                    run_fresh(req, opts, sh, cancel, kept).await
                }
            };
            run(body, shared)
        })
    }

    /// Continue a paused, cancelled or crashed download from its state file
    /// (`state::state_path(dest)`). `headers` are sent on every request (cookies etc. are not
    /// stored in the state file).
    pub fn resume(
        state_file: PathBuf,
        headers: HeaderMap,
        opts: Options,
    ) -> Result<Download, Error> {
        // A removed drive or offline share: say so (the data is still there for later).
        if let Some(dir) = state_file.parent().filter(|d| !d.as_os_str().is_empty())
            && !dir.is_dir()
        {
            return Err(Error::DestinationUnavailable(dir.to_owned()));
        }
        let saved = ResumeState::load(&state_file).map_err(Error::BadState)?;
        // The bytes on disk from the first snapshot, not only once the run has read the state
        // again: a watcher's speed (the command line's) doesn't count them as new (#1872).
        let on_disk = saved.downloaded();
        Ok(Download::spawn_showing(
            saved.url.clone(),
            on_disk,
            move |shared, cancel| {
                run(
                    run_resume(saved, state_file, headers, opts, shared.clone(), cancel),
                    shared,
                )
            },
        ))
    }

    /// [`Download::resume`] when there is a resume state at `state_file`, else `req` from the
    /// start ([`Download::start_with`], `kept` its look's answer), as the download's own task
    /// finds on the disk: the caller never waits for it. A folder on a network share that doesn't
    /// answer, or a drive waking up, holds this download only, not the caller (the app's window:
    /// found with #1170). A state that is there but can't be resumed fails it, as
    /// [`Download::resume`] would, and the data stays for later: it is never started over.
    /// Until the disk has answered, it shows `shown` bytes (what the caller shows of it); a start
    /// from scratch then shows 0, unless its folder isn't there (a drive unplugged: its data may
    /// still be on it).
    pub fn resume_or_start(
        state_file: PathBuf,
        req: Request,
        opts: Options,
        kept: Option<KeptAnswer>,
        shown: u64,
    ) -> Download {
        Download::spawn_showing(req.url.clone(), shown, move |shared, cancel| {
            let sh = shared.clone();
            let body = async move {
                after_clearing(req.dest.folder(), &cancel).await?;
                after_settling(&req.dest, &cancel).await?;
                let look = {
                    let state_file = state_file.clone();
                    tokio::task::spawn_blocking(move || Found::look(&state_file))
                };
                let found = tokio::select! {
                    _ = cancel.cancelled() => return Err(Error::Cancelled),
                    found = look => found.unwrap_or_else(|e| {
                        Found::State(Err(format!("{}: {e}", state_file.display())))
                    }),
                };
                match found {
                    Found::State(Ok(saved)) => {
                        run_resume(*saved, state_file, req.headers, opts, sh, cancel).await
                    }
                    Found::State(Err(e)) => Err(Error::BadState(e)),
                    Found::Unavailable(dir) => Err(Error::DestinationUnavailable(dir)),
                    Found::Nothing { folder } => {
                        if folder {
                            sh.view.lock().unwrap().downloaded = 0;
                        }
                        if crate::ftp::is_ftp(&req.url) {
                            run_fresh_ftp(req, opts, sh, cancel).await
                        } else {
                            run_fresh(req, opts, sh, cancel, kept).await
                        }
                    }
                }
            };
            run(body, shared)
        })
    }

    /// [`Download::start_with`] under a name still to be numbered (`req.dest`, a
    /// [`Destination::Free`]), unless the download was at that name already (#1705): a resume
    /// state at `state_file` for the same address is its own, left by a run whose caller never
    /// got to keep the name it took (CDM killed, or crashed, before its list was saved). It is
    /// resumed then, as [`Download::resume`] would. Numbering the name past its own part file
    /// would start the download over as "name (1)" and leave the part behind.
    ///
    /// Any other state there (another address's, or one that doesn't read) is someone else's,
    /// and the name is numbered past it as before. The disk is looked at on the download's task,
    /// never the caller's (#743). The caller makes sure no other download of its own is at that
    /// name: two downloads of one address would otherwise both take the one state.
    pub fn start_or_resume_own(
        state_file: PathBuf,
        req: Request,
        opts: Options,
        kept: Option<KeptAnswer>,
    ) -> Download {
        Download::spawn(req.url.clone(), move |shared, cancel| {
            let sh = shared.clone();
            let body = async move {
                after_clearing(req.dest.folder(), &cancel).await?;
                after_settling(&req.dest, &cancel).await?;
                let look = {
                    let state_file = state_file.clone();
                    tokio::task::spawn_blocking(move || Found::look(&state_file))
                };
                let found = tokio::select! {
                    _ = cancel.cancelled() => return Err(Error::Cancelled),
                    found = look => found.ok(),
                };
                match found {
                    Some(Found::State(Ok(saved))) if saved.url == req.url => {
                        sh.event("Continuing the download this name was left by");
                        run_resume(*saved, state_file, req.headers, opts, sh, cancel).await
                    }
                    _ if crate::ftp::is_ftp(&req.url) => run_fresh_ftp(req, opts, sh, cancel).await,
                    _ => run_fresh(req, opts, sh, cancel, kept).await,
                }
            };
            run(body, shared)
        })
    }

    pub(super) fn spawn<F, Fut>(url: Url, f: F) -> Download
    where
        F: FnOnce(Arc<Shared>, CancellationToken) -> Fut,
        Fut: Future<Output = Result<Outcome, Error>> + Send + 'static,
    {
        Download::spawn_showing(url, 0, f)
    }

    /// [`Download::spawn`], its snapshot showing `downloaded` bytes until the run says.
    pub(super) fn spawn_showing<F, Fut>(url: Url, downloaded: u64, f: F) -> Download
    where
        F: FnOnce(Arc<Shared>, CancellationToken) -> Fut,
        Fut: Future<Output = Result<Outcome, Error>> + Send + 'static,
    {
        let cancel = CancellationToken::new();
        let shared = Arc::new(Shared {
            view: Mutex::new(Snapshot {
                state: State::Probing,
                url,
                file: None,
                size: None,
                downloaded,
                resumable: None,
                segments: Vec::new(),
                connections: Vec::new(),
                error: None,
                failure: None,
                events: Vec::new(),
                server: None,
                at_service: None,
                finishing: None,
                checksum_warning: None,
            }),
            seen: Default::default(),
            planner: Mutex::new(None),
            limiter: Limiter::new(None),
            limit_changed: Default::default(),
            best_speed: Default::default(),
            received: Default::default(),
            link: Default::default(),
            disk_held: Default::default(),
            flushing: Default::default(),
            ceiling: std::sync::atomic::AtomicU64::new(HOLD_MAX),
            held: Default::default(),
            checked: Default::default(),
            settle: Default::default(),
            sequential: Default::default(),
            keep: CancellationToken::new(),
            kept: Default::default(),
            decode: Default::default(),
            wanted: Default::default(),
        });
        let task = tokio::spawn(f(shared.clone(), cancel.clone()));
        Download {
            shared,
            cancel,
            task,
        }
    }

    pub fn snapshot(&self) -> Snapshot {
        self.shared.snapshot()
    }

    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    /// Stop and keep (#1780): an endless answer ([`Snapshot::endless`]) ends where it is, and
    /// what arrived becomes the finished file, as if the server had ended it there (named, in its
    /// folder, `Done`). Any other download is stopped as [`Download::cancel`] stops it. Whether
    /// it keeps.
    pub fn keep(&self) -> bool {
        if self.shared.view.lock().unwrap().endless() {
            self.shared.keep.cancel();
            true
        } else {
            self.cancel();
            false
        }
    }

    /// Change this download's speed limit (bytes/s, None = unlimited) while it runs.
    pub fn set_speed_limit(&self, rate: Option<u64>) {
        (self.shared.limit_changed).store(true, std::sync::atomic::Ordering::Relaxed);
        self.shared.limiter.set(rate);
    }

    pub fn speed_limit(&self) -> Option<u64> {
        self.shared.limiter.get()
    }

    /// Change how many connections this download keeps open while it runs: lowered, the
    /// highest-numbered ones close once they have written what they received (their parts go to
    /// the others); raised, more open at once, within what its server is known to allow.
    pub fn set_connections(&self, n: u32) {
        let n = n.clamp(1, MAX_CONNECTIONS_UNLOCKED);
        if self.shared.wanted.set(n) {
            self.shared.event(format!(
                "Connections: {n} wanted, changed while downloading"
            ));
        }
    }

    /// Fetch the rest of the file from its start onward (Preview: played while it downloads).
    /// shortcut: not saved in the resume state, so a resumed download goes back to the usual order.
    pub fn set_sequential(&self, on: bool) {
        self.shared.sequential.store(on, Ordering::Relaxed);
        if let Some(p) = self.shared.planner.lock().unwrap().as_mut() {
            p.set_sequential(on);
        }
    }

    pub async fn wait(self) -> Result<Outcome, Error> {
        match self.task.await {
            Ok(r) => r,
            Err(e) if e.is_cancelled() => Err(Error::Cancelled),
            Err(e) => std::panic::resume_unwind(e.into_panic()),
        }
    }
}

/// What [`Download::resume_or_start`] finds on the disk.
pub(super) enum Found {
    /// A resume state, or why the one there doesn't read.
    State(Result<Box<ResumeState>, String>),
    /// A state whose folder isn't there (a removed drive or an offline share).
    Unavailable(PathBuf),
    /// No state: started from scratch. `folder`: its folder is there.
    Nothing { folder: bool },
}

impl Found {
    /// The look [`Download::resume`] and its caller made, on the thread that may wait.
    pub(super) fn look(state_file: &Path) -> Found {
        let dir = state_file.parent().filter(|d| !d.as_os_str().is_empty());
        if !state_file.exists() {
            return Found::Nothing {
                folder: dir.is_none_or(Path::is_dir),
            };
        }
        if let Some(dir) = dir
            && !dir.is_dir()
        {
            return Found::Unavailable(dir.to_owned());
        }
        Found::State(ResumeState::load(state_file).map(Box::new))
    }
}

/// Download `url` to `path` and wait for it: CDM's own downloads that aren't in the list (its
/// helpers, its updates, a crash report's symbols) use the engine like every download. An
/// earlier attempt cut off at `path` resumes; `progress(done, total)` while it runs.
pub async fn fetch(
    url: Url,
    path: &Path,
    opts: Options,
    progress: impl Fn(u64, Option<u64>),
) -> Result<Outcome, Error> {
    let state = crate::state::state_path(path);
    let fresh = || {
        Download::start(
            Request {
                url: url.clone(),
                headers: HeaderMap::new(),
                dest: Destination::File(path.to_owned()),
            },
            opts.clone(),
        )
    };
    // A saved state for another address (an earlier release's file) is not resumed.
    let dl = match crate::state::ResumeState::load(&state) {
        Ok(saved) if saved.url == url => {
            Download::resume(state, HeaderMap::new(), opts.clone()).unwrap_or_else(|_| fresh())
        }
        _ => fresh(),
    };
    loop {
        let s = dl.snapshot();
        progress(s.downloaded, s.size);
        if matches!(s.state, State::Done | State::Failed | State::Cancelled) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
    dl.wait().await
}

pub(super) struct Shared {
    pub(super) view: Mutex<Snapshot>,
    /// What the download's client learnt of its server (#140); the look's when it went on
    /// from the look's answer.
    pub(super) seen: std::sync::OnceLock<Arc<crate::server::ServerSeen>>,
    pub(super) planner: Mutex<Option<Planner>>,
    pub(super) limiter: Limiter,
    /// [`Download::set_speed_limit`] was called: a run starting (again) keeps that limit, not
    /// the one in its options.
    pub(super) limit_changed: std::sync::atomic::AtomicBool,
    /// The best speed one connection of this download sustained (`yardstick`), bytes/s: what a good
    /// connection to this server does, the yardstick for shedding (with `link`, `shed_bar`).
    pub(super) best_speed: std::sync::atomic::AtomicU64,
    /// Bytes every connection of this download received (claimed), for `link`.
    pub(super) received: std::sync::atomic::AtomicU64,
    /// What the connections bring together (`note_link`).
    pub(super) link: Mutex<LinkMeter>,
    /// When a connection last stood still for the disk for `DISK_HELD` or longer (`Pace`).
    pub(super) disk_held: Mutex<Option<std::time::Instant>>,
    /// The resume state's flush is running (`save_state`): it holds the part file's writes, and
    /// the connections may fill up to `ceiling` meanwhile (`hold_budget`).
    pub(super) flushing: std::sync::atomic::AtomicBool,
    /// The most this download holds in memory for the disk (`hold_ceiling`), as of the last
    /// save tick.
    pub(super) ceiling: std::sync::atomic::AtomicU64,
    /// Bytes received and claimed but not yet written, in the connections' buffers: shown as
    /// downloaded (they are), but never saved as such.
    pub(super) held: std::sync::atomic::AtomicU64,
    /// While `Verifying`: the bytes of the finished file checked so far (#736).
    pub(super) checked: Arc<std::sync::atomic::AtomicU64>,
    /// Stopped and still writing (`State::Stopping`): its place waits for it until `run` has
    /// let go of everything (#1328).
    pub(super) settle: Mutex<Option<naming::Settling>>,
    /// Fetch from the start onward (Preview), for a planner made after it was asked.
    pub(super) sequential: std::sync::atomic::AtomicBool,
    /// [`Download::keep`]: an endless answer ends where it is (`single_stream`).
    pub(super) keep: CancellationToken,
    /// It did: what arrived is the file, short of whatever a checksum was for.
    pub(super) kept: std::sync::atomic::AtomicBool,
    /// The content codings its answer came with, undone once every byte is in (#2643,
    /// [`decode_part`]): empty for a file sent as it is (or kept compressed, `coding::plan`).
    pub(super) decode: Mutex<Vec<crate::coding::Coding>>,
    /// How many connections it keeps open, changed while it runs
    /// (`Download::set_connections`), and which are open.
    pub(super) wanted: crate::wanted::Wanted,
}

impl Shared {
    /// A run starts: the limit in its options, unless one was set since the download began.
    pub(super) fn start_limit(&self, rate: Option<u64>) {
        if !self
            .limit_changed
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            self.limiter.set(rate);
        }
    }

    /// Stopped while downloading to `dest` (#1328): the connections are closing, and the download
    /// says so at once; what they received and the resume state are written after, and the
    /// place is held for that long (`naming::settling`).
    pub(super) fn stopping(&self, dest: &Path) {
        let mut v = self.view.lock().unwrap();
        if v.state != State::Downloading {
            return;
        }
        v.state = State::Stopping;
        drop(v);
        *self.settle.lock().unwrap() = Some(naming::settling(dest));
        self.event("Stopped");
    }

    pub(super) fn snapshot(&self) -> Snapshot {
        let mut s = self.view.lock().unwrap().clone();
        s.server = self.seen.get().and_then(|seen| seen.get());
        if let Some(p) = self.planner.lock().unwrap().as_ref() {
            s.downloaded = p.downloaded() + self.held.load(Ordering::Relaxed);
            s.segments = p
                .segments()
                .iter()
                .map(|g| SegmentView {
                    start: g.start,
                    cursor: g.cursor,
                    end: g.end,
                })
                .collect();
        }
        if s.state == State::Verifying
            && let Some(size) = s.size.filter(|n| *n > 0)
        {
            let checked = self.checked.load(Ordering::Relaxed);
            s.finishing = Some((checked as f64 / size as f64).min(1.0));
        }
        s
    }

    pub(super) fn set_state(&self, state: State) {
        self.view.lock().unwrap().state = state;
    }

    /// Every byte is in (#736): while the file is checked and named, no connection shows one
    /// on its way (one stopped with the others still said "Receiving data...").
    pub(super) fn every_byte_in(&self) {
        for c in &mut self.view.lock().unwrap().connections {
            c.finish();
        }
    }

    /// Add to the event log.
    pub(super) fn event(&self, text: impl Into<String>) {
        let mut v = self.view.lock().unwrap();
        let seq = v.events.last().map_or(1, |e| e.seq + 1);
        if v.events.len() >= EVENTS {
            v.events.remove(0);
        }
        v.events.push(Event {
            seq,
            at: std::time::SystemTime::now(),
            text: text.into(),
        });
    }

    pub(super) fn conn(&self, id: WorkerId, f: impl FnOnce(&mut ConnView)) {
        let mut v = self.view.lock().unwrap();
        let i = match v.connections.iter().position(|c| c.id == id) {
            Some(i) => i,
            None => {
                v.connections.push(ConnView {
                    id,
                    downloaded: 0,
                    status: ConnStatus::Connecting,
                    speed: 0,
                });
                v.connections.len() - 1
            }
        };
        f(&mut v.connections[i]);
    }

    pub(super) fn with_planner<T>(&self, f: impl FnOnce(&mut Planner) -> T) -> T {
        f(self
            .planner
            .lock()
            .unwrap()
            .as_mut()
            .expect("planner exists while workers run"))
    }
}

/// The address ranges are fetched from, with the headers for it. `generation` counts switches.
#[derive(Clone)]
pub(super) struct Target {
    pub(super) url: Url,
    pub(super) headers: HeaderMap,
    /// A POST download's body for this address (None: GET; see `post_for`).
    pub(super) post: Option<Bytes>,
    pub(super) generation: u64,
}

/// After asking the original address didn't help, how long until it may be asked again.
pub(super) const REFRESH_EVERY: Duration = Duration::from_secs(120);

/// The refreshes of a download's target so far (`Ctx::refresh_target`).
#[derive(Default)]
pub(super) struct Refreshes {
    /// When asking the origin last failed to help.
    pub(super) failed_at: Option<std::time::Instant>,
    /// When it last gave a new target.
    pub(super) switched_at: Option<std::time::Instant>,
}

/// What every connection needs to fetch a segment.
pub(super) struct Ctx {
    /// The download's client: every connection's requests go through its pool.
    pub(super) client: Client,
    /// The file's version; each range request's `If-Range` is chosen from them.
    pub(super) validators: Mutex<Validators>,
    /// Where ranges come from now (after redirects); switched when it expires.
    pub(super) target: Mutex<Target>,
    /// The address the user gave and its headers, when it redirected, or the page its site gives
    /// the target on (`origin_of`): asked again when the target expires.
    pub(super) origin: Option<(Url, HeaderMap)>,
    /// When asking the origin last failed to help (one refresh at a time; after a failure,
    /// none for `REFRESH_EVERY`), and when it last gave a new target.
    pub(super) refreshed: tokio::sync::Mutex<Refreshes>,
    /// The newest target generation a range request was answered on, plus one (0: none yet):
    /// a target a refresh gave that was refused before answering once isn't refreshed again
    /// at once (`refresh_target`).
    pub(super) answered: std::sync::atomic::AtomicU64,
    pub(super) size: u64,
    pub(super) file: Arc<File>,
    pub(super) opts: Options,
    pub(super) shared: Arc<Shared>,
    /// Stops the connections: a stop asked for (`stop`), every byte in, or a fatal error.
    pub(super) cancel: CancellationToken,
    /// The download asked to stop ([`Download::cancel`]): `cancel`'s parent.
    pub(super) stop: CancellationToken,
    /// `RANGES_*`: learned from the first range answer.
    pub(super) ranges: AtomicU8,
    /// The first answer advertised ranges (`Accept-Ranges: bytes`, or a 206): a full answer to
    /// a range request with the same ETag is then an edge that missed the range this time, not
    /// a server without ranges (#136).
    pub(super) advertised: bool,
    /// Further connections wait for a range answer (`range_answered`): a POST whose server
    /// hasn't shown yet that it takes ranges (`Options::post`).
    pub(super) wait_for_ranges: bool,
    /// Signalled by every 206 answer.
    pub(super) range_answered: tokio::sync::Notify,
    /// Signalled when a download without a digest learns its version's from a validated part
    /// (`digest_agrees`): an answer from another copy waits for it (`await_digest`, #1577).
    pub(super) digest_learned: tokio::sync::Notify,
    /// One comparison of another dated copy with the download's at a time (`vet_dated_copy`,
    /// #2730): the connections that meet it meanwhile wait for its outcome.
    pub(super) vetting: tokio::sync::Mutex<()>,
    /// Where a POST download's redirects turned into GETs (refreshing the target).
    pub(super) as_get: AsGet,
    /// The file itself is a web page; otherwise an HTML answer is a sign-in wall or an error.
    pub(super) web_page_ok: bool,
    /// The file is a kind whose bytes never start as a web page's ([`never_a_page`], #701): a
    /// whole answer that does is the site's page, whatever type it came as.
    pub(super) never_page: bool,
    /// An FTP download's server and its idle sessions (else HTTP through `client`).
    pub(super) ftp: Option<Arc<crate::ftp::Site>>,
    /// The browser-like connection every request goes through instead of `client`, when only it
    /// got past the site's bot check (#668).
    pub(super) browser: Option<Arc<crate::browserlike::Browser>>,
    /// A resumed download has no probe to tell how long the server takes to answer: its first
    /// answer does (`Ctx::answered_in`).
    pub(super) answer_time_unknown: AtomicBool,
}

/// An answer's body coming in: an HTTP response, or an FTP transfer.
pub(crate) enum Body {
    Http(Response),
    Ftp(crate::ftp::Transfer),
    /// An answer to the browser-like connection (#668, `crate::browserlike`).
    #[cfg_attr(not(feature = "browser-connection"), allow(dead_code))]
    Browser(crate::browserlike::Stream),
    /// A body whose first bytes were read already (to know the file's type, #800): they come
    /// first, then the rest.
    Prefixed(Option<bytes::Bytes>, Box<Body>),
}

impl Body {
    /// The next bytes; None at the end.
    pub(super) async fn chunk(&mut self) -> Result<Option<bytes::Bytes>, Error> {
        match self {
            // A body's error carries no address of its own: the answer's, so its words name the
            // server.
            Body::Http(r) => match r.chunk().await {
                Ok(c) => Ok(c),
                Err(e) if e.url().is_none() => Err(e.with_url(r.url().clone()).into()),
                Err(e) => Err(e.into()),
            },
            Body::Ftp(t) => t.chunk().await,
            Body::Browser(b) => b.chunk().await,
            Body::Prefixed(first, rest) => match first.take().filter(|b| !b.is_empty()) {
                Some(b) => Ok(Some(b)),
                None => Box::pin(rest.chunk()).await,
            },
        }
    }

    /// The bytes it will carry, if known.
    pub(super) fn len(&self) -> Option<u64> {
        match self {
            Body::Http(r) => r.content_length(),
            Body::Ftp(t) => t.expected(),
            Body::Browser(b) => b.len(),
            // An HTTP answer's length is what is left of it, so the bytes peeked out of it are
            // added back; the others' stays the whole body's, the peeked bytes in it.
            Body::Prefixed(first, rest) if rest.counts_down() => rest
                .len()
                .map(|n| n.saturating_add(first.as_ref().map_or(0, |b| b.len() as u64))),
            Body::Prefixed(_, rest) => rest.len(),
        }
    }

    /// Does [`Body::len`] fall as the body is read? An HTTP answer's does (hyper counts down
    /// its Content-Length); FTP's and the browser-like connection's are set when it opens.
    pub(super) fn counts_down(&self) -> bool {
        match self {
            Body::Http(_) => true,
            Body::Ftp(_) | Body::Browser(_) => false,
            Body::Prefixed(_, rest) => rest.counts_down(),
        }
    }

    /// Done with it, at its end or before: its connection may serve the next request.
    pub(super) async fn done(self, at_end: bool) {
        match self {
            // Read the end of the body so the connection goes back to the pool.
            Body::Http(mut r) => {
                if !at_end {
                    let _ = r.chunk().await;
                }
            }
            Body::Ftp(t) => t.done(at_end).await,
            // As an HTTP answer's: its connection goes back to be asked again (`browserlike`).
            Body::Browser(mut b) => {
                if !at_end {
                    let _ = b.chunk().await;
                }
            }
            Body::Prefixed(_, rest) => Box::pin(rest.done(at_end)).await,
        }
    }
}

/// What the engine reads of an HTTP answer's head, from either client (reqwest's, or the
/// browser-like one's, #668).
#[derive(Clone, Debug)]
pub(crate) struct Head {
    pub(crate) status: StatusCode,
    pub(crate) headers: HeaderMap,
    /// Where the answer came from, its redirects followed.
    pub(crate) url: Url,
    pub(crate) len: Option<u64>,
    /// The server's address that sent it
    /// (`crate::server`, #954).
    pub(crate) from: Option<std::net::SocketAddr>,
}

impl Head {
    pub(super) fn of(resp: &Response) -> Head {
        Head {
            status: resp.status(),
            headers: resp.headers().clone(),
            url: resp.url().clone(),
            len: resp.content_length(),
            from: resp.remote_addr(),
        }
    }
}

impl Ctx {
    /// A resumed download's first answer came `took` after it was asked: as the probe's does
    /// for a new download, it sets how long a pending connection is given before another takes
    /// its part, and how soon a part is too close to its end to split. Left at its floor, a
    /// resume on a server 150 ms away split its last parts down to slivers.
    pub(super) fn answered_in(&self, took: Duration) {
        if self.answer_time_unknown.swap(false, Ordering::SeqCst) {
            let wait = (took * PREEMPT_TTFB).max(PREEMPT_MIN);
            self.shared.with_planner(|p| p.set_preempt_after(wait));
        }
    }

    pub(super) fn target(&self) -> Target {
        self.target.lock().unwrap().clone()
    }

    /// After `generation`'s address answered as a dead link: ask the original address for
    /// today's target (once for all connections, at most every `REFRESH_EVERY`) and switch to
    /// it if it is the same file. True when there is a newer target to retry with.
    pub(super) async fn refresh_target(&self, generation: u64) -> bool {
        // No original address to ask (the address the user gave is the expired one, and no
        // site's rules know its page): the page it was started from may list it again (#2739).
        if self.origin.is_none() && pages_of(&self.opts, &self.target_headers()).is_empty() {
            return false;
        }
        let mut refreshes = self.refreshed.lock().await;
        if self.target.lock().unwrap().generation != generation {
            return true; // another connection already switched
        }
        // Signed links may live minutes while the download takes hours: refresh as often as
        // that helps, but after an unhelpful refresh wait before asking again.
        if refreshes
            .failed_at
            .is_some_and(|t| t.elapsed() < REFRESH_EVERY)
        {
            return false;
        }
        // The target the last refresh gave, refused before it answered one range: the site
        // gives links it then refuses (an account's limit, a link bound elsewhere). Asking its
        // page again at once would only repeat that, connection after connection: an unhelpful
        // refresh, waited out as one.
        if generation > 0
            && self.answered.load(Ordering::SeqCst) <= generation
            && refreshes
                .switched_at
                .is_some_and(|t| t.elapsed() < REFRESH_EVERY)
        {
            self.shared.event(
                "The fresh address was refused before it gave any of the file; not asking again for now",
            );
            refreshes.failed_at = Some(std::time::Instant::now());
            return false;
        }
        let current = self.target.lock().unwrap().url.clone();
        let mut found = match &self.origin {
            Some((origin, headers)) => refresh_final_url(
                &self.client,
                origin,
                headers,
                self.opts.post.as_ref(),
                self.opts.site_agent(),
                self.size,
                &self.cancel,
                self.opts.unlocker.as_ref(),
                &self.shared,
                self.opts.cookie_jar.as_deref(),
            )
            .await
            .filter(|(u, _)| *u != current)
            .map(|f| (f, false)),
            None => None,
        };
        if found.is_none() && self.opts.post.is_none() {
            found = self
                .fresh_from_page(&current)
                .await
                .filter(|(u, _)| *u != current)
                .map(|f| (f, true));
        }
        let Some(((url, mut headers), from_page)) = found else {
            refreshes.failed_at = Some(std::time::Instant::now());
            return false;
        };
        refreshes.failed_at = None;
        refreshes.switched_at = Some(std::time::Instant::now());
        self.shared.event(if from_page {
            format!(
                "The address stopped working; the page it came from gives the same file at {}",
                url.host_str().unwrap_or("?")
            )
        } else {
            format!(
                "The address stopped working; the original address now leads to {}",
                url.host_str().unwrap_or("?")
            )
        });
        let post = post_for(&self.opts, self.as_get.contains(&url), &mut headers);
        let mut t = self.target.lock().unwrap();
        t.headers = headers;
        t.post = post;
        t.url = url;
        t.generation += 1;
        true
    }

    /// The headers the download asks its target with now.
    fn target_headers(&self) -> HeaderMap {
        self.target.lock().unwrap().headers.clone()
    }

    /// A fresh address for `old`, the expired target, from the page the download was started
    /// from (#2739): the browser's tab, then its Referer (`pages_of`), asked again (its own
    /// cookies only: credentials are scoped to each host). The link it lists to the same file
    /// (`sites::same_file_link`) is taken once it answers with the same file's size
    /// ([`refresh_final_url`]); a page that lists none, or a link to another file, gives nothing.
    async fn fresh_from_page(&self, old: &Url) -> Option<(Url, HeaderMap)> {
        let headers = self.target_headers();
        let jar = self.opts.cookie_jar.as_deref();
        for page in pages_of(&self.opts, &headers) {
            // The original address's own page was asked already (origin).
            if page == *old
                || !matches!(page.scheme(), "http" | "https")
                || self.origin.as_ref().is_some_and(|(o, _)| *o == page)
            {
                continue;
            }
            let at_page = scoped_headers(&headers, old, &page);
            let Some((text, read_at)) =
                page_text(&self.client, &page, at_page, jar, &self.cancel).await
            else {
                continue;
            };
            let Some(link) = sites::same_file_link(&text, &read_at, old) else {
                continue;
            };
            // The download's own headers, scoped from its address to the new link: a link back on
            // the file's host keeps its Authorization, which the page's (another host's) lost.
            let at_link = scoped_headers(&headers, old, &link);
            if let Some(found) = refresh_final_url(
                &self.client,
                &link,
                &at_link,
                None,
                self.opts.site_agent(),
                self.size,
                &self.cancel,
                None,
                &self.shared,
                jar,
            )
            .await
            {
                return Some(found);
            }
        }
        None
    }

    /// Whether ranges work, learned from the first answer that tells; true when this one did.
    pub(super) fn learn_ranges(&self, yes: bool) -> bool {
        let v = if yes { RANGES_YES } else { RANGES_NO };
        let learned = self
            .ranges
            .compare_exchange(RANGES_UNKNOWN, v, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok();
        if learned {
            self.shared.view.lock().unwrap().resumable = Some(yes);
        }
        learned
    }
}

/// What a download asks again for today's target when `target` stops working (`Ctx::origin`),
/// with its headers: `given`, the address the user gave, when it led elsewhere; else the page a
/// site gives `target` on when its file addresses expire (`sites::origin`: MediaFire's, #952;
/// Rapidgator's, one of `pages`), credentials kept to their host. None for a browser-like
/// download: asked again through CDM's own connection, which the site's bot check refuses, it
/// keeps the address it has (#668).
pub(super) fn origin_of(
    given: &Url,
    headers: &HeaderMap,
    target: &Url,
    browser_like: bool,
    pages: &[Url],
) -> Option<(Url, HeaderMap)> {
    if browser_like {
        None
    } else if given != target {
        Some((given.clone(), headers.clone()))
    } else {
        sites::origin(target, pages).map(|page| {
            let headers = scoped_headers(headers, given, &page);
            (page, headers)
        })
    }
}

/// A web page's text, `PAGE_PEEK` bytes of it at most, and where it was answered (after its
/// redirects): for [`Ctx::fresh_from_page`]. None: not a page (another file), or not reachable.
async fn page_text(
    client: &Client,
    page: &Url,
    headers: HeaderMap,
    jar: Option<&crate::cookies::CookieJar>,
    cancel: &CancellationToken,
) -> Option<(String, Url)> {
    let (mut resp, _, _) = get(
        client,
        page.clone(),
        headers,
        None,
        false,
        false,
        jar,
        cancel,
    )
    .await
    .ok()?;
    let html = header_text(resp.headers(), header::CONTENT_TYPE)
        .is_some_and(|t| t.to_ascii_lowercase().contains("html"));
    if !html {
        return None;
    }
    let at = resp.url().clone();
    let mut body = Vec::new();
    while body.len() < PAGE_PEEK
        && let Ok(Some(chunk)) = cancellable(cancel, async { Ok(resp.chunk().await?) }).await
    {
        body.extend_from_slice(&chunk);
    }
    body.truncate(PAGE_PEEK);
    Some((String::from_utf8_lossy(&body).into_owned(), at))
}

/// The web pages a download's file may be given on again (`sites::origin`): the browser's tab
/// it was started from (`Options::page`), then its Referer.
pub(super) fn pages_of(opts: &Options, headers: &HeaderMap) -> Vec<Url> {
    let referer = header_str(headers, header::REFERER).and_then(|r| Url::parse(r).ok());
    let mut pages: Vec<Url> = opts.page.iter().cloned().collect();
    // The browser's tab is often the Referer too: one page is asked once.
    if let Some(r) = referer
        && !pages.contains(&r)
    {
        pages.push(r);
    }
    pages
}

/// How long an idle keep-alive socket is kept: shorter than most servers' keep-alive, so a
/// paused download doesn't come back to sockets the server already closed.
pub(super) const POOL_IDLE: Duration = Duration::from_secs(15);

/// The client for a download of `url`; a POST download's redirects are noted in `as_get`.
pub(super) fn client(
    opts: &Options,
    url: &Url,
    as_get: &AsGet,
    seen: &Arc<crate::server::ServerSeen>,
) -> Result<Client, Error> {
    client_with(opts, url, as_get, seen, true)
}

/// [`client`], following redirects (`follow`) or none at all ([`hop_client`]).
pub(super) fn client_with(
    opts: &Options,
    url: &Url,
    as_get: &AsGet,
    seen: &Arc<crate::server::ServerSeen>,
    follow: bool,
) -> Result<Client, Error> {
    let port = url.port_or_known_default().unwrap_or(443);
    // Downloads connect straight to the server: no proxy, the system's neither.
    let builder = Client::builder().no_proxy();
    let ports = Arc::new(std::sync::Mutex::new(std::collections::HashMap::new()));
    if let Some(h) = url.host_str() {
        crate::tls::HostPort::record(&mut ports.lock().unwrap(), h, port);
    }
    let seen_cert = seen.clone();
    let builder = crate::tls::configure_site(
        builder,
        &opts.extra_roots,
        &opts.allowed_certs,
        ports.clone(),
        port,
        Arc::new(move |info| seen_cert.record_refused_cert(info)),
    );
    let inner = match opts.post {
        Some(_) => as_get.policy(),
        None => get_policy(),
    };
    // The download's cookie jar (#1540) answers every request that carries no Cookie of its
    // own (each one `build` makes, each redirect) and keeps what each answer sets; it hears of
    // every address a redirect left, for its rule that nothing goes from https down to http.
    let (builder, inner) = match opts.cookie_jar.clone() {
        Some(jar) => {
            let builder = builder.cookie_provider(jar.clone());
            let policy = reqwest::redirect::Policy::custom(move |attempt| {
                for at in attempt.previous() {
                    jar.note(at);
                }
                inner.redirect(attempt)
            });
            (builder, policy)
        }
        None => (builder, inner),
    };
    let builder = if !follow {
        builder.redirect(reqwest::redirect::Policy::none())
    } else {
        builder.redirect(reqwest::redirect::Policy::custom(move |attempt| {
            if let Some(h) = attempt.url().host_str() {
                let p = attempt.url().port_or_known_default().unwrap_or(443);
                crate::tls::HostPort::record(&mut ports.lock().unwrap(), h, p);
            }
            inner.redirect(attempt)
        }))
    };
    Ok(builder
        // Keep any Referer the download carries instead of replacing it with the redirecting URL (#2110).
        .referer(false)
        // Each connection's opening timed (#140): the download's own, no extra probe.
        .connector_layer(crate::server::Timed(seen.clone()))
        .dns_resolver(Arc::new(
            dns::Resolver::new(&opts.hosts, port, Some(opts.connect_timeout)).kept_to(&opts.family),
        ))
        .http1_only()
        .user_agent(&opts.user_agent)
        .connect_timeout(opts.connect_timeout)
        .read_timeout(opts.read_timeout)
        .pool_max_idle_per_host(opts.connections() as usize)
        .pool_idle_timeout(POOL_IDLE)
        .tcp_nodelay(true)
        .build()?)
}

/// Runs a download body and records its final state.
pub(super) async fn run(
    body: impl Future<Output = Result<Outcome, Error>>,
    shared: Arc<Shared>,
) -> Result<Outcome, Error> {
    let result = body.await.map_err(|e| {
        shared
            .seen
            .get()
            .map_or(e.clone(), |seen| enrich_cert(e, seen))
    });
    // Said as it stopped (`Shared::stopping`) when it was downloading.
    let said = shared.view.lock().unwrap().state == State::Stopping;
    match &result {
        Ok(o) => shared.event(format!("Complete: {}", o.path.display())),
        Err(Error::Cancelled) if said => {}
        Err(Error::Cancelled) => shared.event("Stopped"),
        Err(e) => shared.event(format!("Failed: {e}")),
    }
    // The body has let go of its place and its part file: whatever waits for them goes on.
    drop(shared.settle.lock().unwrap().take());
    let mut v = shared.view.lock().unwrap();
    v.state = match &result {
        Ok(o) => {
            // Where it really is: `finish` numbers the name when another file took it meanwhile,
            // and whoever reads the view (the app's row) goes by this.
            v.file = Some(o.path.clone());
            State::Done
        }
        Err(Error::Cancelled) => State::Cancelled,
        Err(e) => {
            v.error = Some(e.to_string());
            v.failure = Some(e.clone());
            State::Failed
        }
    };
    drop(v);
    result
}

/// Before a download starts at its place (`Destination::File`): the run stopped there just
/// before has let go of it, its last bytes and its resume state written (#1328: it said it was
/// stopped as its connections closed, and a slow disk may still be writing). Waits on a thread
/// that may wait, unless the download is cancelled meanwhile; at once when nothing settles there.
/// Whether it waited.
pub(super) async fn after_settling(
    dest: &Destination,
    cancel: &CancellationToken,
) -> Result<bool, Error> {
    let Destination::File(place) = dest else {
        return Ok(false);
    };
    if !naming::is_settling(place) {
        return Ok(false);
    }
    let place = place.clone();
    let wait = tokio::task::spawn_blocking(move || naming::wait_settled(&place));
    tokio::select! {
        _ = cancel.cancelled() => Err(Error::Cancelled),
        _ = wait => Ok(true),
    }
}

/// Before a download looks at its folder: the deletes of old files there that it must come
/// after ([`naming::clear`]: a Redownload's, a duplicate overwritten, a restart under the same
/// name) have finished, on a thread that may wait (the disk can take seconds), unless the
/// download is cancelled meanwhile. Nothing being deleted there: at once.
pub(super) async fn after_clearing(dir: &Path, cancel: &CancellationToken) -> Result<(), Error> {
    if !naming::being_cleared(dir) {
        return Ok(());
    }
    let dir = dir.to_owned();
    let wait = tokio::task::spawn_blocking(move || naming::wait_cleared(&dir));
    tokio::select! {
        _ = cancel.cancelled() => Err(Error::Cancelled),
        _ = wait => Ok(()),
    }
}

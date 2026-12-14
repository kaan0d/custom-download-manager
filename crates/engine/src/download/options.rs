//! What a download is asked to do: its options, destination and request.

#[allow(unused_imports)]
use super::*;

#[derive(Clone, Debug)]
pub struct Options {
    /// Max simultaneous connections. IDM's default is 8 (notes/ENGINE.md §4). Read through
    /// [`Options::connections`], which keeps it in `1..=MAX_CONNECTIONS_UNLOCKED`.
    pub max_connections: u32,
    /// Smallest half a split may leave. IDM split pieces down to ≤ 12.6 KB (lab S4, D-007).
    pub min_split: u64,
    pub connect_timeout: Duration,
    /// Max silence on a connection before it is considered dead.
    pub read_timeout: Duration,
    /// Consecutive failures after which a connection gives up (it retires if others are
    /// still working, otherwise the download fails).
    pub max_retries: u32,
    /// The first retry is immediate (as IDM, lab S5); then this delay, doubling, capped at 30 s.
    pub retry_delay: Duration,
    /// How long a server may stay busy (429, 503) while none of our connections is open to it
    /// before the download stops.
    pub busy_give_up: Duration,
    /// The download's User-Agent: by default the automatic one (`agent::automatic`, the default
    /// browser's), else the user's or the one a browser handed over.
    pub user_agent: String,
    /// `user_agent` is CDM's automatic one, not one the user set or a browser handed over: a
    /// site that wants an agent of its own (Google Drive's hosts, `sites::user_agent`) gets it.
    /// [`Options::speak_as`] sets another agent and clears this.
    pub automatic_agent: bool,
    /// Asked with instead of `user_agent` when the server refuses the first request with 403
    /// (#372): a browser's User-Agent on a connection that isn't a browser's trips some sites'
    /// bot checks (Cloudflare, seen on a public PDF), while CDM's own passes. Set when
    /// `user_agent` is the browser's. A later 403 is left to the download.
    pub agent_fallback: Option<String>,
    /// The download's last try at a site whose bot check refused it (`refused_as_a_program`)
    /// and the browser-like connection too (#668): its first request once more, on CDM's own
    /// connection, with this User-Agent instead (#1422). CDM's own name
    /// (`agent::OWN_USER_AGENT`): SourceForge's check lets programs that say what they are
    /// through, and refuses whatever claims to be a browser without connecting like one. The
    /// site is then remembered for the session (`agent::own_for`): its next downloads ask this
    /// way at once. None: no such try (the download's User-Agent is one the user chose, or a
    /// stream's that must stay its resolver's); a User-Agent in the request's own headers is
    /// the caller's choice too, never replaced.
    pub own_agent: Option<String>,
    /// From the browser: the address its own download of this file ended at, its redirects
    /// followed. When the address asked for is refused before any byte (`link_refused`: a
    /// one-time link the browser already spent, whatever status it then answers, #2358; a token
    /// bound to its session, a site that turns away whatever isn't that browser, or answers
    /// with its page, #701; a bot check in front of the link only, #2614), the download and its
    /// look (`probe_kept`) ask there once instead
    /// (#630), the address's cookies and logins going only if it is the same site
    /// (`scoped_headers`).
    /// A form's fallback is a GET; its POST body goes only to the original address.
    /// Never through a service account.
    pub browser_final: Option<Url>,
    /// How often resume state is saved (IDM: "several times per minute").
    pub save_interval: Duration,
    /// Speed limit for this download, bytes/s (IDM's limiter is per file). None = unlimited.
    pub speed_limit: Option<u64>,
    /// Before continuing a segment that already has data on disk, re-fetch up to this many of
    /// its last written bytes and compare them (IDM's resume overlap check; catches changed
    /// files on servers without validators). 0 turns it off.
    pub verify_overlap: u64,
    /// Fixed addresses for host names, like hosts-file entries (tests).
    pub hosts: Vec<(String, Vec<std::net::IpAddr>)>,
    /// Hosts this download asks over one IP family only (IPv4 when true): they refused it with
    /// 403 over the other one (#1660, a link signed for one family's address). The download's
    /// own: every client it makes follows it, and no other download does. Set by the engine.
    pub family: Vec<(String, bool)>,
    /// A service account that unlocks this download's link first (#44, `crate::unlock`): asked
    /// before the first request and when the direct link dies. Not in the resume state (like
    /// the headers): whoever resumes gives it again.
    pub unlocker: Option<Arc<dyn crate::unlock::Unlocker>>,
    /// A limit shared by every download using the same limiter (a global speed cap), on top
    /// of the download's own.
    pub global: Option<Arc<Limiter>>,
    /// The finished file must have this hash (the user's or a published one: `Hash::origin`);
    /// without one, it is checked against the hash its server announces, if any, which only
    /// warns (#2064).
    pub checksum: Option<crate::verify::Hash>,
    /// Connection caps learned per host, shared by the downloads that use the same table.
    pub host_limits: Option<Arc<crate::hosts::HostLimits>>,
    /// The user chose to replace the file already at the destination (#1088: a system Save
    /// dialog's "Replace?" answered Yes): a file there doesn't count as taken, and it is replaced
    /// only as the download completes, so a download that fails or is cancelled leaves it as it
    /// was. One that can't be replaced then (open in another program, read-only) is kept, and
    /// the download takes the next free numbered name. Off: a file there is never replaced.
    /// [`Destination::Dir`] ignores it (the server names that file).
    pub replace_existing: bool,
    /// Certificates (DER) trusted besides the system's for FTPS and HTTPS (tests' own CA).
    pub extra_roots: Vec<Vec<u8>>,
    /// Send every request as POST with this body, the Content-Type coming from the headers (a
    /// browser form's download). Redirects go as in browsers: 301, 302 and 303 turn it into a
    /// GET without the body (and without its Content-Type), 307 and 308 keep both. A POST may
    /// have side effects, so further connections repeat it only once an answer has shown that
    /// the server takes ranges (206 or `Accept-Ranges: bytes`); until then the first
    /// connection takes the whole file alone. Not stored in the resume state (like the
    /// headers): whoever resumes gives it again. HTTP only.
    pub post: Option<Bytes>,
    /// Called with the part file's path right after the engine creates it, before any data
    /// is written: once per new download (`Download::start`, `fetch`), never by a resume, which
    /// writes into the part file it finds. The part file is renamed (never copied) to the final
    /// name, so whatever the hook attaches to it (Windows' Mark of the Web stream) stays with the finished file.
    pub on_file_created: Option<FileHook>,
    /// From the browser: the MIME type its own download had. A web page where it had another
    /// type is the server refusing CDM (a firewall's "The requested URL was rejected"), an error
    /// and never saved as the file (#533, `expects_other_file`).
    pub expected_type: Option<String>,
    /// From the browser: the size its own download announced. A file larger than any waiting
    /// page: a web page in its place is the site's (a countdown, a captcha), never the file
    /// (#701, `expects_other_file`).
    pub expected_size: Option<u64>,
    /// From the browser: the title of the page a media file was played on (#800). A download
    /// the engine names ([`Destination::Dir`]) whose address names nothing (a script, a bare id,
    /// `videoplayback`) is named by it ([`naming::answer_name`]).
    pub page_title: Option<String>,
    /// From the browser (#607): the web page the download was started from, whole (its tab's
    /// address), where the Referer is often the site's address alone. A site whose file
    /// addresses expire and are given on that page (Rapidgator's file page, `sites::origin`) is
    /// asked there again for a fresh one when the address stops working. Not in the resume state
    /// (like the headers): whoever resumes gives it again.
    pub page: Option<Url>,
    /// The most one request asks for (bytes): every request, the first one too, is a range of
    /// at most this many, the next one following on the same connection. For servers that slow
    /// a long answer down (YouTube's media servers serve 10 MB ranges at full speed and a whole
    /// file at a fraction of it: yt-dlp's `http_chunk_size`, #769). None: each connection asks
    /// for its whole part at once. HTTP only, never with a POST.
    pub request_cap: Option<u64>,
    /// Tests and measurements: a disk slower than the network, behind a write cache, whose
    /// flush holds every write to the file (as NTFS's does, #361, #782). None: the real disk.
    #[doc(hidden)]
    pub slow_disk: Option<crate::slowdisk::SlowDisk>,
    /// A site rule says so (#1778): the first request goes the way a browser connects (#668,
    /// `crate::browserlike`) at once, not only once the site has refused CDM's own connection.
    /// When that fails (a build without it, a site that refuses it too), CDM's own connection is
    /// asked as usual. Never for a form's POST or through a service account.
    pub browser_first: bool,
    /// Certificates the user chose to trust for their `(host, port, sha256)` (#1964).
    pub allowed_certs: Vec<crate::tls::AllowedCert>,
    /// The download's cookies (#1540, `crate::cookies`): the browser's for each host it
    /// belongs to (the address's, its redirects', where they ended), and the ones servers set on
    /// the way. Shared by everything one download asks, its look included; none: a jar of its
    /// own is made as it starts. Never two downloads' (each start makes or is given its own).
    pub cookie_jar: Option<Arc<crate::cookies::CookieJar>>,
}

/// A callback given the path of a file the engine created (`Options::on_file_created`).
#[derive(Clone)]
pub struct FileHook(pub Arc<dyn Fn(&Path) + Send + Sync>);

impl FileHook {
    pub fn new(f: impl Fn(&Path) + Send + Sync + 'static) -> Self {
        FileHook(Arc::new(f))
    }
}

impl std::fmt::Debug for FileHook {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FileHook")
    }
}

/// Whether the engine can download `url`: http, https, ftp, ftps (implicit TLS) and ftpes
/// (explicit TLS). Magnet links are the torrent engine's.
pub fn supported(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https") || crate::ftp::is_ftp(url)
}

impl Default for Options {
    fn default() -> Self {
        Options {
            max_connections: 8,
            min_split: 12 * 1024,
            connect_timeout: Duration::from_secs(30),
            read_timeout: Duration::from_secs(30),
            max_retries: 5,
            retry_delay: Duration::from_secs(1),
            busy_give_up: super::BUSY_GIVE_UP,
            user_agent: crate::agent::automatic(),
            automatic_agent: true,
            agent_fallback: None,
            own_agent: None,
            browser_final: None,
            save_interval: Duration::from_secs(2),
            speed_limit: None,
            verify_overlap: 64,
            hosts: Vec::new(),
            family: Vec::new(),
            unlocker: None,
            global: None,
            checksum: None,
            host_limits: None,
            replace_existing: false,
            extra_roots: Vec::new(),
            post: None,
            on_file_created: None,
            expected_type: None,
            expected_size: None,
            page_title: None,
            page: None,
            request_cap: None,
            slow_disk: None,
            browser_first: false,
            allowed_certs: Vec::new(),
            cookie_jar: None,
        }
    }
}

impl Options {
    /// Speak as `agent` (the user's, a browser's) instead of the automatic User-Agent.
    pub fn speak_as(&mut self, agent: String) {
        self.user_agent = agent;
        self.automatic_agent = false;
    }

    /// A site's own User-Agent may replace this download's (`request_agent`): the agent is the
    /// automatic one, or CDM's former one (#372's fallback, D-007), as before #668.
    pub(crate) fn site_agent(&self) -> bool {
        self.automatic_agent || self.user_agent == crate::agent::IE11_USER_AGENT
    }

    /// The connections this download may open: `max_connections` in
    /// `1..=MAX_CONNECTIONS_UNLOCKED` (a hand-edited setting can hold anything).
    pub fn connections(&self) -> u32 {
        self.max_connections.clamp(1, MAX_CONNECTIONS_UNLOCKED)
    }

    /// These options with a cookie jar: the one they have, else a new one (`cookie_jar`).
    pub(super) fn with_jar(&self) -> Options {
        let mut o = self.clone();
        if o.cookie_jar.is_none() {
            o.cookie_jar = Some(Arc::new(crate::cookies::CookieJar::new()));
        }
        o
    }

    /// The same options without their cookie jar: for clients whose callers decide each
    /// request's cookies themselves (`http_client`, `hop_client`).
    pub(super) fn without_jar(&self) -> Options {
        Options {
            cookie_jar: None,
            ..self.clone()
        }
    }

    /// `request_cap`, when it applies: some bytes, without a form's POST.
    pub(super) fn cap(&self) -> Option<u64> {
        self.request_cap.filter(|c| *c > 0 && self.post.is_none())
    }
}

#[derive(Clone, Debug)]
pub enum Destination {
    /// Save into this folder under the name the server/URL suggests (numbered if taken).
    Dir(PathBuf),
    /// Save exactly here.
    File(PathBuf),
    /// Save here, or under the next free numbered name in its folder (`naming::unique_path`)
    /// when this one is taken as the download starts: a name given before its folder was looked
    /// at (#743: a window that waits for a sleeping drive freezes), decided here, beside it.
    Free(PathBuf),
}

impl Destination {
    /// The folder the download is saved in.
    pub fn folder(&self) -> &Path {
        match self {
            Destination::Dir(dir) => dir,
            Destination::File(p) | Destination::Free(p) => p.parent().unwrap_or(Path::new("")),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Request {
    pub url: Url,
    /// Extra headers sent on every request (Referer, Cookie, Authorization …).
    pub headers: HeaderMap,
    pub dest: Destination,
}

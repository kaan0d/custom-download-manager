//! Why a download failed, and how a failure reads.

#[allow(unused_imports)]
use super::*;

/// Cloneable (the network and disk errors it wraps are shared), so a snapshot can carry the
/// failure itself for an interface to word in its own language (`Snapshot::failure`).
#[derive(Clone, Debug, thiserror::Error)]
pub enum Error {
    #[error("{}", describe_http(.0))]
    Http(Arc<reqwest::Error>),
    #[error("server answered {0}")]
    Status(StatusCode),
    /// The site's bot check refused the request: it lets browsers through, not programs (#376).
    /// Cloudflare says so in its answer (`cf-mitigated: challenge`).
    #[error("the site's bot check refused the download")]
    BotCheck,
    /// 429 / 503: the server is busy; retry after its `Retry-After` when it gives one.
    #[error("server busy ({0})")]
    Throttled(StatusCode, Option<Duration>),
    #[error("server sent an unexpected range: {0}")]
    BadRange(String),
    #[error("connection closed before the segment was complete")]
    ShortBody,
    #[error("the file changed on the server")]
    FileChanged,
    /// The server ignores ranges and the probe connection can't take the file back alone.
    #[error("the server does not support ranges")]
    NoRanges,
    #[error("cannot resume: {0}")]
    BadState(String),
    #[error("disk: {0}")]
    Io(Arc<io::Error>),
    /// Checked before starting: the file and a safety margin don't fit on the drive.
    #[error("not enough disk space: {} needed, {} free", disk::human(*needed), disk::human(*free))]
    NoSpace { needed: u64, free: u64 },
    /// The drive filled up while downloading (another program took the space).
    #[error("the disk is full")]
    DiskFull,
    #[error("{} is too big for this {file_system} drive (files up to 4 GB)", disk::human(*size))]
    TooBigForDrive { size: u64, file_system: String },
    #[error("cancelled")]
    Cancelled,
    /// Another download in this process is writing to the same file.
    #[error("already being downloaded: {0}")]
    InUse(PathBuf),
    /// The save folder can't be reached or created (a removed drive, an offline share).
    #[error("the folder {} is not available (drive removed or network share offline?)", .0.display())]
    DestinationUnavailable(PathBuf),
    /// The drive or network share went away while downloading.
    #[error("the drive or network share is no longer available")]
    DriveGone,
    /// Longer than Windows programs can open (MAX_PATH).
    #[error("the path is too long for Windows: {}", .0.display())]
    PathTooLong(PathBuf),
    /// A web page came instead of the file (a file host's countdown or captcha, a sign-in wall,
    /// an expired link's notice, #533, #701): the browser gets past it, CDM doesn't.
    #[error(
        "the site sent a web page instead of the file (a waiting page, a captcha or a sign-in): open the link in your browser, finish there, and the download comes back to CDM"
    )]
    GotWebPage,
    /// The server's answer is no larger than a web page (`sent` bytes) where the browser's own
    /// download of the link was a file of `size` bytes, larger than any page (#1460): an error,
    /// a notice or an empty answer in the file's place (a link that works once, or only in the
    /// browser), never saved as the file.
    #[error(
        "the server sent only {} where the browser's file is {} (a link that works once, or only in the browser): Alt+click the link to let the browser download it",
        disk::human(*sent),
        disk::human(*size)
    )]
    NotTheFile { size: u64, sent: u64 },
    /// A full answer to a range request for the same, unchanged file: the server (or one CDN
    /// edge) didn't serve the range this time. Retried; the file did not change.
    #[error("the server did not send the requested part")]
    RangesUnavailable,
    /// The redirected address stopped working and the original address no longer leads to this
    /// file: the user has to give a fresh address (Refresh download address).
    #[error("the download link has expired (refresh the download address)")]
    LinkExpired,
    /// This connection was far slower than the others: it reconnects for the rest of its
    /// segment (not a failure).
    #[error("much slower than the other connections; reconnecting")]
    SlowConnection,
    /// The finished file doesn't have the expected hash; it stays as the part file.
    #[error("the file's {0} checksum doesn't match (the data is kept; redownload it)")]
    ChecksumMismatch(&'static str),
    /// The server sent the file compressed for the way (`Content-Encoding`, #2643) and what
    /// arrived doesn't uncompress: damaged or cut short. It stays as the part file.
    #[error(
        "the server sent the file compressed ({coding}) and it doesn't uncompress: {detail} (redownload it)"
    )]
    Undecodable {
        coding: &'static str,
        detail: String,
    },
    /// An FTP server's refusal: its reply code and text.
    #[error("the FTP server answered {code} {text}")]
    FtpReply { code: u32, text: String },
    /// A network failure outside HTTP (FTP's sessions): `cause` as the system words it.
    #[error("{}", describe_net(*.kind, .cause))]
    Net { kind: NetKind, cause: String },
    /// A site's own refusal (Google Drive's quota page, its sign-in wall, a folder link, #34):
    /// retrying now won't help, the user has to do something else.
    #[error("{0}")]
    Refused(Refusal),
    /// A secure connection (HTTPS, FTPS) on a system without trusted certificates to check
    /// the server with (#264).
    #[error("{}", crate::tls::NO_ROOTS)]
    NoCertificates,
    /// The server's certificate was refused (expired, not trusted, for another name): what a
    /// browser warns about. Retrying won't help unless the user allows it (#762, #1964).
    #[error("{0}")]
    Certificate(crate::tls::CertRefusal),
}

/// What failed on the network (`Error::Net`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetKind {
    Connect,
    /// The server went quiet.
    Timeout,
    /// The connection broke while receiving.
    Lost,
    /// The secure connection failed (an untrusted certificate, a handshake the server refused).
    Tls,
}

impl Error {
    /// The download stopped because its address no longer gives the file: it expired, or the
    /// server answers it 401, 403, 404 or 410 (a signed link's end), or with a web page (a file
    /// host's, #701). A fresh address for the same file (Refresh download address, the browser's
    /// next download of it) is what helps; the interface waits for one.
    pub fn wants_new_address(&self) -> bool {
        matches!(self, Error::Status(s) if matches!(s.as_u16(), 401 | 403 | 404 | 410))
            || matches!(
                self,
                Error::LinkExpired | Error::GotWebPage | Error::NotTheFile { .. }
            )
    }

    /// The address no longer serves this file (or refuses us): retrying won't help.
    pub(super) fn link_dead(&self) -> bool {
        matches!(self, Error::Status(s) if matches!(s.as_u16(), 401 | 403 | 404 | 410 | 416))
            || matches!(
                self,
                Error::GotWebPage | Error::NotTheFile { .. } | Error::LinkExpired | Error::BotCheck
            )
            // A site's refusal; a service's, unless waiting helps (#44).
            || matches!(self, Error::Refused(r) if !matches!(r, Refusal::Service { fault, .. } if fault.retry_wait().is_some()))
            // Login refused; no such file (or no permission); a name the server won't take.
            || matches!(self, Error::FtpReply { code: 530 | 532 | 550 | 553, .. })
    }

    /// Errors that stop the whole download instead of being retried by a connection.
    pub(super) fn is_fatal(&self) -> bool {
        matches!(
            self,
            Error::FileChanged
                | Error::NoRanges
                | Error::BadState(_)
                | Error::Io(_)
                | Error::NoSpace { .. }
                | Error::DiskFull
                | Error::TooBigForDrive { .. }
                | Error::DestinationUnavailable(_)
                | Error::DriveGone
                | Error::PathTooLong(_)
                | Error::ChecksumMismatch(_)
                | Error::Undecodable { .. }
                | Error::Cancelled
                | Error::InUse(_)
                | Error::NoCertificates
                | Error::Certificate(_)
        )
    }

    /// The server, or the CDN in front of it, is down for now: a server error (500, 502, 504),
    /// Cloudflare's 520-524 and 530 (its server didn't answer). A busy server (429, 503) has its
    /// own wait (`Busy`).
    fn server_down(&self) -> bool {
        matches!(self, Error::Status(s) if matches!(s.as_u16(), 500 | 502 | 504 | 520..=524 | 530))
    }

    /// A failure of the first request that a later try may not have: a busy server (429, 503),
    /// a server that is down (`server_down`), a network that failed to connect or went quiet.
    pub(super) fn transient(&self) -> bool {
        match self {
            Error::Throttled(..) => true,
            Error::Status(_) => self.server_down(),
            Error::Http(h) => h.is_connect() || h.is_timeout() || h.is_request() || h.is_body(),
            Error::ShortBody => true,
            // Too many sessions; no data connection; transfer aborted; file busy; local error.
            Error::FtpReply { code, .. } => matches!(code, 421 | 425 | 426 | 450 | 451),
            Error::Net { kind, .. } => *kind != NetKind::Tls,
            Error::Refused(Refusal::Service { fault, .. }) => fault.retry_wait().is_some(),
            _ => false,
        }
    }

    /// A server turning this connection away while others work: its connection limit. FTP
    /// servers say it at login, with 421 or (vsftpd, ProFTPD) 530.
    pub(super) fn refused(&self) -> bool {
        match self {
            Error::Throttled(..) => true,
            Error::Status(s) => s.as_u16() == 403,
            Error::Http(h) => h.is_connect(),
            Error::FtpReply { code, .. } => matches!(code, 421 | 530),
            Error::Net { kind, .. } => *kind == NetKind::Connect,
            _ => false,
        }
    }
}

/// How long a server that is down is tried again before the download fails: a site behind
/// Cloudflare is often back within minutes.
const DOWN_PATIENCE: Duration = Duration::from_secs(600);

/// Whether try number `failures` is followed by another after `e`, the failures having started
/// at `since`: `max_retries` of them, or for `DOWN_PATIENCE` while the server is down.
pub(super) fn keep_trying(
    opts: &Options,
    failures: u32,
    e: &Error,
    since: Option<std::time::Instant>,
) -> bool {
    failures <= opts.max_retries
        || e.server_down() && since.is_none_or(|t| t.elapsed() < DOWN_PATIENCE)
}

/// How long to wait before try number `failures + 1` after `e`: the first retry at once (IDM
/// reconnects within ~12 ms, lab S5), then `retry_delay` doubling up to 30 s; a busy server's
/// Retry-After wins (capped at a minute). A busy server's answers have their own waits (`Busy`).
pub(super) fn retry_wait(opts: &Options, failures: u32, e: &Error) -> Option<Duration> {
    match e {
        Error::Throttled(_, Some(after)) => Some((*after).min(super::RETRY_AFTER_MAX)),
        _ if failures > 1 => {
            Some((opts.retry_delay * 2u32.pow((failures - 2).min(10))).min(Duration::from_secs(30)))
        }
        _ => None,
    }
}

/// A network error in words a user can act on, with its deepest cause ("connection refused",
/// "dns error: …") but not the address, which the dialog already shows.
pub(super) fn describe_http(e: &reqwest::Error) -> String {
    let what = if e.is_timeout() {
        "the server did not answer in time"
    } else if e.is_connect() {
        "cannot connect to the server"
    } else if e.is_body() || e.is_decode() {
        "the connection was lost while receiving data"
    } else if e.is_redirect() {
        "too many redirects"
    } else {
        "network error"
    };
    let mut cause = None;
    let mut source = std::error::Error::source(e);
    while let Some(s) = source {
        cause = Some(s.to_string());
        source = s.source();
    }
    match cause.map(|c| strip_os_error_code(&c)) {
        Some(c) if !c.is_empty() && !c.contains("://") => format!("{what} ({c})"),
        _ => what.to_owned(),
    }
}

/// A network failure outside HTTP in words a user can act on, with its cause.
pub(super) fn describe_net(kind: NetKind, cause: &str) -> String {
    let what = match kind {
        NetKind::Connect => "cannot connect to the server",
        NetKind::Timeout => "the server did not answer in time",
        NetKind::Lost => "the connection was lost while receiving data",
        NetKind::Tls => "the secure connection failed",
    };
    if cause.is_empty() {
        what.to_owned()
    } else {
        format!("{what} ({cause})")
    }
}

/// "… refused it. (os error 10061)" → "… refused it".
pub(crate) fn strip_os_error_code(s: &str) -> String {
    let s = match s.rfind(" (os error ") {
        Some(i) if s.ends_with(')') => &s[..i],
        _ => s,
    };
    s.trim().trim_end_matches('.').to_owned()
}

pub(super) fn enrich_cert(err: Error, seen: &crate::server::ServerSeen) -> Error {
    match err {
        Error::Certificate(mut refusal) => {
            if refusal.info.is_none() {
                refusal.info = seen.take_refused_cert().map(Box::new);
            }
            Error::Certificate(refusal)
        }
        other => other,
    }
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        // NOT_READY, BAD_NETPATH, DEV_NOT_EXIST, NETNAME_DELETED, BAD_NET_NAME,
        // DEVICE_NOT_CONNECTED: the drive or share is gone, not a disk fault.
        if matches!(e.raw_os_error(), Some(21 | 53 | 55 | 64 | 67 | 1167)) {
            return Error::DriveGone;
        }
        match e.kind() {
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Error::DiskFull,
            _ => Error::Io(Arc::new(e)),
        }
    }
}

impl From<reqwest::Error> for Error {
    fn from(e: reqwest::Error) -> Self {
        if crate::tls::is_no_roots(&e) {
            return Error::NoCertificates;
        }
        if let Some(problem) = crate::tls::certificate_problem(&e) {
            return Error::Certificate(problem.into());
        }
        Error::Http(Arc::new(e))
    }
}

impl From<disk::Refusal> for Error {
    fn from(r: disk::Refusal) -> Self {
        match r {
            disk::Refusal::NoSpace { needed, free } => Error::NoSpace { needed, free },
            disk::Refusal::TooBigForFileSystem { size, file_system } => {
                Error::TooBigForDrive { size, file_system }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_that_is_down_is_waited_out() {
        let o = Options::default();
        let many = o.max_retries + 3;
        let now = std::time::Instant::now();
        let down = Error::Status(StatusCode::from_u16(523).unwrap());
        assert!(down.transient());
        assert!(keep_trying(&o, many, &down, Some(now)));
        if let Some(long_ago) = now.checked_sub(DOWN_PATIENCE) {
            assert!(!keep_trying(&o, many, &down, Some(long_ago)));
        }
        let other = Error::Status(StatusCode::from_u16(501).unwrap());
        assert!(keep_trying(&o, o.max_retries, &other, Some(now)));
        assert!(!keep_trying(&o, o.max_retries + 1, &other, Some(now)));
    }
}

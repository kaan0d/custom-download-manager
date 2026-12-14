//! Why a download failed, in the interface language (every visible text goes through the
//! catalog; D-019). The engine's own English (`Display`) stays for the command line and the
//! event log. Every engine error is named here.

use cdm_engine::{CertProblem, CertRefusal, Error, NetKind, Refusal};

/// The sentence the list and the download window show for `e`.
pub fn describe(e: &Error) -> String {
    match e {
        Error::Http(h) => http(h),
        Error::Status(s) => format!("The server returned an error ({status})", status = s),
        Error::BotCheck => "This site only allows browsers. Alt+click the link to download it in the browser.".to_owned(),
        Error::Throttled(s, _) => format!("The server is busy ({status}). Try again later.", status = s),
        Error::BadRange(what) => format!("The server sent the wrong part of the file ({detail})", detail = what),
        Error::ShortBody => "Connection closed too early".to_owned(),
        Error::FileChanged => "The file changed on the server".to_owned(),
        Error::NoRanges => {
            "The server doesn't support resuming".to_owned()
        }
        Error::BadState(what) => format!("Can't resume: {what}"),
        Error::Io(io) => format!("Disk error: {error}", error = os_text(&io.to_string())),
        Error::NoSpace { needed, free } => format!("Not enough disk space: {needed} needed, {free} free", needed = crate::model::size(*needed), free = crate::model::size(*free)),
        Error::DiskFull => "The disk is full".to_owned(),
        Error::TooBigForDrive { size, file_system } => format!("File is too big for this {file_system} drive ({size}; limit 4 GB)", size = crate::model::size(*size)),
        Error::Cancelled => "cancelled".to_owned(),
        Error::InUse(path) => format!("Already downloading: {path}", path = path.display()),
        Error::DestinationUnavailable(path) => format!("Folder not found: {path}. Is the drive connected?", path = path.display()),
        Error::DriveGone => "The drive or network folder was disconnected".to_owned(),
        Error::PathTooLong(path) => path_too_long(path),
        Error::GotWebPage => "The site sent a web page instead of the file. Open the link in your browser and finish there; CDM takes over the download."
        .to_owned(),
        Error::NotTheFile { size, sent } => format!("The server sent only {sent} of {size}. The link may work only in the browser: Alt+click it.", sent = crate::model::size(*sent), size = crate::model::size(*size)),
        Error::RangesUnavailable => "The server didn't send the requested part".to_owned(),
        Error::LinkExpired => {
            "The link has expired. Get a new link to continue.".to_owned()
        }
        Error::SlowConnection => {
            "Connection too slow; reconnecting".to_owned()
        }
        Error::ChecksumMismatch(algorithm) => format!("The {algorithm} checksum doesn't match. The file is kept; download it again."),
        Error::Undecodable { .. } => "The download arrived damaged. Download it again.".to_owned(),
        Error::FtpReply { code, text } => format!("FTP server error: {code} {reply}", code = code, reply = text),
        Error::Refused(r) => refusal(r),
        Error::NoCertificates => {
            "No certificates found on this computer to verify the server".to_owned()
        }
        Error::Certificate(refusal) => certificate(refusal),
        Error::Net { kind, cause } => {
            let what = match kind {
                NetKind::Connect => "Can't connect to the server",
                NetKind::Timeout => "The server didn't respond",
                NetKind::Lost => "Connection lost",
                NetKind::Tls => "Secure connection failed",
            };
            let cause = os_text(cause);
            if cause.is_empty() {
                what.to_owned()
            } else {
                format!("{problem} ({cause})", problem = what)
            }
        }
    }
}

/// Why a download's path is too long (#1102), with the limit that is passed here: Windows'
/// 259 characters a path while its long paths are off, else a name's 255 characters. The files saved beside it while it downloads count: a part file, a
/// video's streams and yt-dlp's own.
fn path_too_long(path: &std::path::Path) -> String {
    let limits = cdm_engine::naming::Limits::here();
    let path = &path.display().to_string();
    if !cdm_engine::naming::long_paths() {
        return format!(
            "Path too long (limit {limit} characters). Choose a shorter name or folder. ({path})",
            limit = limits.path
        );
    }
    let limit = &limits.name.to_string();
    format!("File name too long (limit {limit} characters). Choose a shorter name. ({path})")
}

/// Why the server's certificate was refused (#762, #1964), in words a user can act on.
pub fn certificate(refusal: &CertRefusal) -> String {
    if let Some(info) = &refusal.info {
        match refusal.problem {
            CertProblem::Expired => {
                if let Some(date) = &info.expired_since {
                    return format!(
                        "The site's certificate expired on {date}. It may not be the real site."
                    );
                }
            }
            CertProblem::Untrusted if info.self_signed => {
                return "The site's certificate is self-signed. It may not be the real site."
                    .to_owned();
            }
            _ => {}
        }
    }
    match refusal.problem {
        CertProblem::Expired => "The site's certificate has expired. It may not be the real site.",
        CertProblem::NotYetValid => {
            "The site's certificate isn't valid yet. Check your computer's date and time."
        }
        CertProblem::Untrusted => {
            "The site's certificate isn't trusted. It may not be the real site."
        }
        CertProblem::WrongName => {
            "The certificate belongs to another site. This may not be the real site."
        }
        CertProblem::Revoked => "The site's certificate was revoked, so CDM blocked it",
        CertProblem::NotForWebsites => {
            "The site's certificate isn't valid for websites. It may not be the real site."
        }
        CertProblem::Other => "The site's certificate was rejected. It may not be the real site.",
    }
    .to_owned()
}

/// A site's refusal to give the file (Google Drive, #34), with what to do about it.
fn refusal(r: &Refusal) -> String {
    match r {
        Refusal::Drive { message } => format!(
            "Google Drive can't provide this file now: {message}. Sign in to Google in your browser, or try later."
        ),
        Refusal::SignIn => {
            "Sign in to Google in your browser, then download this file there".to_owned()
        }
        Refusal::NoAccess => "Your Google account can't download this file".to_owned(),
        Refusal::Folder => "This is a Google Drive folder, not a file".to_owned(),
        Refusal::NeedsBrowser { site } => format!(
            "This {site} link is a web page. Open it in your browser and download from there."
        ),
        Refusal::Expired { site } => {
            format!("This {site} link expired or was deleted. Ask the sender for a new one.")
        }
        Refusal::NotTaken { site } => format!("{site} didn't send the file. Try again shortly."),
        Refusal::Service { service, fault } => format!("{service}: {fault}"),
    }
}

/// Why a torrent couldn't be listed or added, in the interface language. librqbit's own errors
/// (`Engine`) come in its English.
pub fn torrent(e: &cdm_torrent::TorrentError) -> String {
    use cdm_torrent::TorrentError as E;
    match e {
        E::NotATorrent => "Not a magnet link or .torrent file".to_owned(),
        E::BadPieces => "The .torrent file is damaged".to_owned(),
        E::MetadataTimeout => "Couldn't get the torrent's file list: no peers answered".to_owned(),
        E::Unknown => "This torrent isn't in the list".to_owned(),
        E::UnsafeName(u) => format!(
            "Torrent not added: unsafe file name ({name})",
            name = u.path
        ),
        E::Engine(text) => text.clone(),
    }
}

/// Why yt-dlp or ffmpeg couldn't be installed, in the interface language (cdm-tools words its
/// errors in English, for the command line). File and build names stay as they are.
pub fn tools(e: &cdm_tools::Error) -> String {
    use cdm_tools::Error as E;
    // ffmpeg's list says it is the list that couldn't be fetched, then the server and why.
    if !matches!(e, E::FfmpegList(_))
        && let Some((host, fault)) = e.network()
    {
        return reach(&host, fault, cause_of(e).as_deref());
    }
    match e {
        E::Http(e) => http(e),
        E::Io(e) => format!("Couldn't write the torrent's files: {error}", error = e),
        E::BadSignature => {
            "Security check failed: the release isn't signed by its publisher".to_owned()
        }
        E::BadChecksum => {
            "Security check failed: the download doesn't match its signature".to_owned()
        }
        E::Missing(what) => format!("The release has no {what}"),
        E::BadRelease(detail) => format!("Unexpected release information: {detail}"),
        E::Download { error, .. } => describe(error),
        E::NotTheProgram(name) => format!("This file isn't {name}"),
        E::TooOld {
            name,
            version,
            oldest,
        } => format!("{name} {version} is too old. CDM needs {oldest} or newer."),
        E::Busy(name) => format!("{name} is already downloading. Try again shortly."),
        E::FfmpegList(why) => ffmpeg_list(why),
    }
}

/// Why no ffmpeg build could be taken from its release, in the interface language.
fn ffmpeg_list(why: &cdm_tools::ffmpeg::ListError) -> String {
    use cdm_tools::ffmpeg::ListError as L;
    match why {
        L::Unavailable(e) => format!(
            "Couldn't get the ffmpeg version list: {error}",
            error = tools(e)
        ),
        L::NoBuild(_) => "No ffmpeg version for this computer".to_owned(),
        L::NotListed => "The downloaded ffmpeg is damaged, so it wasn't installed".to_owned(),
    }
}

/// Why a helper's server (`host`) couldn't be reached, by the kind of failure (#816). `cause`: the system's words,
/// kept for a failure of no known kind.
fn reach(host: &str, fault: cdm_engine::fault::Fault, cause: Option<&str>) -> String {
    use cdm_engine::fault::Fault as F;
    let text = match fault {
        F::NoSuchHost => "Can't find {host}. Check your internet connection.",
        F::Refused => {
            "{host} refused the connection. A firewall or your network may be blocking it."
        }
        F::Reset => "Connection to {host} was cut. A firewall or your network may be blocking it.",
        F::Unreachable => "Can't reach {host}. Check your connection.",
        F::TimedOut => "{host} didn't respond",
        F::Secure => {
            "Secure connection to {host} failed. An antivirus or proxy may be interfering."
        }
        F::Status(403 | 429) => {
            "{host} is limiting requests from your network ({status}). Try later."
        }
        F::Status(_) => "{host} returned an error ({status})",
        F::CutShort => "Download from {host} was interrupted",
        F::Other => match cause {
            Some(cause) => {
                return format!("Can't reach {host} ({cause})");
            }
            None => "Can't reach {host}",
        },
    };
    let status = match fault {
        F::Status(code) => {
            reqwest::StatusCode::from_u16(code).map_or_else(|_| code.to_string(), |s| s.to_string())
        }
        _ => String::new(),
    };
    text.replace("{host}", host).replace("{status}", &status)
}

/// The system's words for a network failure of `e` (its deepest cause), without an address.
fn cause_of(e: &cdm_tools::Error) -> Option<String> {
    let cdm_tools::Error::Http(e) = e else {
        return None;
    };
    let mut cause = None;
    let mut source = std::error::Error::source(e);
    while let Some(s) = source {
        cause = Some(s.to_string());
        source = s.source();
    }
    cause
        .map(|c| os_text(&c))
        .filter(|c| !c.is_empty() && !c.contains("://"))
}

/// What to do when helper `name` (yt-dlp, ffmpeg) couldn't be downloaded (#816), for
/// why; None when its message says it all (a disk's error, a release not as expected).
pub fn tools_advice(e: &cdm_tools::Error, name: &str) -> Option<String> {
    use cdm_engine::fault::Fault as F;
    use cdm_tools::ffmpeg::ListError;
    let fault = match e {
        cdm_tools::Error::BadChecksum => F::CutShort,
        // ffmpeg's list: what the failure to fetch it calls for, else another try later.
        cdm_tools::Error::FfmpegList(ListError::Unavailable(e)) => return tools_advice(e, name),
        cdm_tools::Error::FfmpegList(_) => F::CutShort,
        _ => e.network()?.1,
    };
    let text = match fault {
        F::Status(403 | 429) => {
            "Try again in an hour, or download {name} yourself and select it in {helpers} → {other}."
        }
        F::Status(_) | F::CutShort => {
            "Try again later, or download {name} yourself and choose it in {helpers} → {other}."
        }
        _ => {
            "Check the connection, or download {name} yourself and choose it in {helpers} → {other}."
        }
    };
    let label = |s: &str| s.trim_end_matches(['.', '…']).to_owned();
    Some(
        text.replace("{name}", name)
            .replace("{helpers}", &label("Video tools..."))
            .replace("{other}", &label("Use another program...")),
    )
}

/// [`tools`], then [`tools_advice`] when there is some: one text for a window that has room for
/// it (or shows it whole on hover).
pub fn tools_and_advice(e: &cdm_tools::Error, name: &str) -> String {
    let problem = tools(e);
    match tools_advice(e, name) {
        Some(advice) => format!("{problem}. {advice}"),
        None => problem,
    }
}

/// A network error in words a user can act on: the server, what happened and Windows' own
/// description of the cause (in its display language).
fn http(e: &reqwest::Error) -> String {
    let f = cdm_engine::fault::http_failure(e);
    f.words(f.cause.as_deref().map(os_text).as_deref())
}

/// An OS message without its "(os error N)" tail and final period.
fn os_text(s: &str) -> String {
    const TAIL: &str = " (os error "; // Rust's own wording, parsed
    let s = match s.rfind(TAIL) {
        Some(i) if s.ends_with(')') => &s[..i],
        _ => s,
    };
    s.trim().trim_end_matches('.').to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_carry_their_data() {
        assert!(describe(&Error::Status(reqwest::StatusCode::NOT_FOUND)).contains("404"));
        let quota = Error::Refused(Refusal::Drive {
            message: "Too many users".into(),
        });
        assert!(describe(&quota).contains("Too many users"));
        // #1460: both sizes, the server's answer's and the browser's file's.
        let short = describe(&Error::NotTheFile {
            size: 123_365_000,
            sent: 4_762,
        });
        assert!(short.contains("117.65 MB") && short.contains("4.65 KB"));
        assert_eq!(
            os_text("Access is denied. (os error 5)"),
            "Access is denied"
        );
    }

    /// #1102: a path too long says so, with this system's limit and the path.
    #[test]
    fn a_path_too_long_says_the_limit() {
        let path = std::path::PathBuf::from(format!("{}.mp4", "v".repeat(250)));
        let said = describe(&Error::PathTooLong(path));
        let limit = { "259" };
        assert!(said.contains(limit), "{said}");
        assert!(said.contains(&"v".repeat(250)), "{said}");
    }

    /// #762: a refused certificate says it is the certificate, and what is wrong with it.
    #[test]
    fn a_refused_certificate_is_named() {
        use cdm_engine::CertProblem as P;
        let all = [
            P::Expired,
            P::NotYetValid,
            P::Untrusted,
            P::WrongName,
            P::Revoked,
            P::NotForWebsites,
            P::Other,
        ];
        let said: Vec<String> = all
            .iter()
            .map(|p| describe(&Error::Certificate((*p).into())))
            .collect();
        for (p, s) in all.iter().zip(&said) {
            assert!(s.contains("certificate"), "{p:?}: {s}");
        }
        assert!(said[0].contains("expired"));
        assert!(said[2].contains("isn't trusted"), "{}", said[2]);
        assert!(said[3].contains("belongs to another site"));
        assert!(said[5].contains("isn't valid for websites"));
        let distinct: std::collections::HashSet<_> = said.iter().collect();
        assert_eq!(distinct.len(), all.len());

        let expired = describe(&Error::Certificate(CertRefusal {
            problem: P::Expired,
            info: Some(Box::new(cdm_engine::CertInfo {
                host: "nas.local".into(),
                port: 8443,
                sha256: "ab".repeat(32),
                problem: P::Expired,
                expired_since: Some("2021-05-25".into()),
                self_signed: false,
                issuer: None,
                subject_cn: None,
                san: Vec::new(),
                not_before: None,
                not_after: Some("2021-05-25".into()),
            })),
        }));
        assert!(expired.contains("2021-05-25"));

        let self_signed = describe(&Error::Certificate(CertRefusal {
            problem: P::Untrusted,
            info: Some(Box::new(cdm_engine::CertInfo {
                host: "nas.local".into(),
                port: 8443,
                sha256: "cd".repeat(32),
                problem: P::Untrusted,
                expired_since: None,
                self_signed: true,
                issuer: None,
                subject_cn: None,
                san: Vec::new(),
                not_before: None,
                not_after: None,
            })),
        }));
        assert!(self_signed.contains("self-signed"));
    }

    /// #816: a helper that couldn't be downloaded names the server and why, and says what to do.
    #[test]
    fn a_helper_failure_names_its_server() {
        let e = cdm_tools::Error::Download {
            host: "api.github.com".into(),
            error: Error::Status(reqwest::StatusCode::FORBIDDEN),
        };
        let text = tools(&e);
        assert!(
            text.contains("api.github.com") && text.contains("403"),
            "{text}"
        );
        let advice = tools_advice(&e, "yt-dlp").unwrap();
        assert!(
            advice.contains("yt-dlp") && advice.contains("Use another program"),
            "{advice}"
        );
        let cut = cdm_tools::Error::Download {
            host: "github.com".into(),
            error: Error::ShortBody,
        };
        assert!(
            tools(&cut).contains("Download from github.com was interrupted"),
            "{}",
            tools(&cut)
        );
        let disk = cdm_tools::Error::Io(std::io::Error::other("full"));
        assert!(tools_advice(&disk, "yt-dlp").is_none());
    }

    /// ffmpeg's release: each refusal says the list (or the build) is why, and
    /// what to do; one that couldn't be fetched names the server and why, as any helper's does.
    #[test]
    fn ffmpeg_refused_by_its_list_says_why() {
        use cdm_tools::ffmpeg::ListError as L;
        let list = |why| cdm_tools::Error::FfmpegList(why);
        let gone = list(L::Unavailable(Box::new(cdm_tools::Error::Download {
            host: "github.com".into(),
            error: Error::Status(reqwest::StatusCode::NOT_FOUND),
        })));
        let text = tools(&gone);
        assert!(
            text.starts_with("Couldn't get the ffmpeg version list")
                && text.contains("github.com")
                && text.contains("404"),
            "the list's download failure isn't worded as expected"
        );
        assert!(tools_advice(&gone, "ffmpeg").unwrap().contains("ffmpeg"));
        for (why, says) in [
            (
                L::NoBuild("windows x86".into()),
                "No ffmpeg version for this computer",
            ),
            (L::NotListed, "The downloaded ffmpeg is damaged"),
        ] {
            let e = list(why);
            // Fixed words in the failure message: the error's own text never goes to a log.
            assert!(tools(&e).contains(says), "{says:?} isn't said");
            let advice = tools_advice(&e, "ffmpeg").unwrap();
            assert!(
                advice.contains("Use another program"),
                "no advice for {says:?}"
            );
        }
    }
}

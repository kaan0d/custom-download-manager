//! Why a download failed, in the interface language (every visible text goes through the
//! catalog; D-019). The engine's own English (`Display`) stays for the command line and the
//! event log. Every engine error is named here, so a new one can't reach the list untranslated.

use mdm_engine::{CertProblem, CertRefusal, Error, NetKind, Refusal};

/// The sentence the list, the progress window and Properties show for `e`.
pub fn describe(e: &Error) -> String {
    match e {
        Error::Http(h) => http(h),
        Error::Status(s) => format!("the server answered {status}", status = (&s.to_string())),
        Error::BotCheck => "this site lets only browsers through; Alt+click the link".to_owned(),
        Error::Throttled(s, _) => format!("the server is busy ({status}); try again later", status = (&s.to_string())),
        Error::BadRange(what) => format!("the server sent an unexpected part of the file ({detail})", detail = what),
        Error::ShortBody => "the connection closed before the part was complete".to_owned(),
        Error::FileChanged => "the file changed on the server".to_owned(),
        Error::NoRanges => {
            "the server can't send parts of the file, so it can't be resumed".to_owned()
        }
        Error::BadState(what) => format!("cannot resume: {what}"),
        Error::Io(io) => format!("disk error: {error}", error = os_text(&io.to_string())),
        Error::NoSpace { needed, free } => format!("not enough disk space: {needed} needed, {free} free", needed = crate::model::size(*needed), free = crate::model::size(*free)),
        Error::DiskFull => "the disk is full".to_owned(),
        Error::TooBigForDrive { size, file_system } => format!("{size} is too big for this {file_system} drive (files up to 4 GB)", size = crate::model::size(*size)),
        Error::Cancelled => "cancelled".to_owned(),
        Error::Adapter(e) => adapter(e),
        Error::InUse(path) => format!("already being downloaded: {path}", path = (&path.display().to_string())),
        Error::DestinationUnavailable(path) => format!("the folder {path} is not available (drive removed or network share offline?)", path = (&path.display().to_string())),
        Error::DriveGone => "the drive or network share is no longer available".to_owned(),
        Error::PathTooLong(path) => path_too_long(path),
        Error::GotWebPage => "the site sent a web page instead of the file (a waiting page, a captcha or a sign-in): open the link in your browser, finish there, and the download comes back to CDM"
        .to_owned(),
        Error::NotTheFile { size, sent } => format!("the server sent only {sent} where the browser's file is {size} (a link that works once, or only in the browser): Alt+click the link to let the browser download it", sent = crate::model::size(*sent), size = crate::model::size(*size)),
        Error::RangesUnavailable => "the server did not send the requested part".to_owned(),
        Error::LinkExpired => {
            "the download link has expired (refresh the download address)".to_owned()
        }
        Error::SlowConnection => {
            "much slower than the other connections; reconnecting".to_owned()
        }
        Error::ChecksumMismatch(algorithm) => format!("the file's {algorithm} checksum doesn't match (the data is kept; redownload it)"),
        Error::FtpReply { code, text } => format!("the FTP server answered {code} {reply}", code = (&code.to_string()), reply = text),
        Error::Refused(r) => refusal(r),
        Error::NoCertificates => {
            "this computer has no certificates to check the server with: install the ca-certificates package, then try again".to_owned()
        }
        Error::Certificate(refusal) => certificate(refusal),
        Error::Net { kind, cause } => {
            let what = match kind {
                NetKind::Connect => "cannot connect to the server",
                NetKind::Timeout => "the server did not answer in time",
                NetKind::Lost => "the connection was lost while receiving data",
                NetKind::Tls => "the secure connection failed",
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
/// 259 characters a path while its long paths are off, else a name's 255 (characters on Windows,
/// bytes on Linux and macOS). The files saved beside it while it downloads count: a part file, a
/// video's streams and yt-dlp's own.
fn path_too_long(path: &std::path::Path) -> String {
    let limits = mdm_engine::naming::Limits::here();
    let path = &path.display().to_string();
    if true && !mdm_engine::naming::long_paths() {
        return format!(
            "the path is too long for Windows: at most {limit} characters with the files saved while it downloads. Choose a shorter file name or folder ({path})",
            limit = (&limits.path.to_string())
        );
    }
    let limit = &limits.name.to_string();
    if limits.bytes {
        format!(
            "the file name is too long: at most {limit} bytes with the files saved while it downloads. Choose a shorter name ({path})"
        )
    } else {
        format!(
            "the file name is too long: at most {limit} characters with the files saved while it downloads. Choose a shorter name ({path})"
        )
    }
}

/// Why the server's certificate was refused (#762, #1964), in words a user can act on.
pub fn certificate(refusal: &CertRefusal) -> String {
    if let Some(info) = &refusal.info {
        match refusal.problem {
            CertProblem::Expired => {
                if let Some(date) = &info.expired_since {
                    return format!(
                        "the site's security certificate expired on {date}, so CDM can't be sure it's the real site (your browser warns about it too)"
                    );
                }
            }
            CertProblem::Untrusted if info.self_signed => {
                return "the site's security certificate is self-signed, so CDM can't be sure it's the real site (your browser warns about it too)"
                .to_owned();
            }
            _ => {}
        }
    }
    match refusal.problem {
        CertProblem::Expired => "the site's security certificate has expired, so CDM can't be sure it's the real site (your browser warns about it too)",
        CertProblem::NotYetValid => "the site's security certificate isn't valid yet: check this computer's date and time",
        CertProblem::Untrusted => "the site's security certificate isn't trusted (it's self-signed or from an unknown issuer), so CDM can't be sure it's the real site (your browser warns about it too)",
        CertProblem::WrongName => "the site's security certificate is for another site name, so CDM can't be sure it's the real site (your browser warns about it too)",
        CertProblem::Revoked => {
            "the site's security certificate was revoked by its issuer, so CDM won't trust it"
        }
        CertProblem::NotForWebsites => "the site's security certificate isn't made for websites, so CDM can't be sure it's the real site",
        CertProblem::Other => "the site's security certificate was refused, so CDM can't be sure it's the real site",
    }
    .to_owned()
}

/// A site's refusal to give the file (Google Drive, #34), with what to do about it.
fn refusal(r: &Refusal) -> String {
    match r {
        Refusal::Drive { message } => format!("Google Drive won't give this file now: {message} (signing in to Google in your browser often helps; otherwise, try again later)"),
        Refusal::SignIn => {
            "this Google Drive file needs you to sign in: sign in to Google in your browser, then download it from there"
                .to_owned()
        }
        Refusal::NoAccess => {
            "your Google account has no access to this file, or its owner turned off downloading"
                .to_owned()
        }
        Refusal::Folder => {
            "this is a Google Drive folder, not a file".to_owned()
        }
        Refusal::NeedsBrowser { site } => format!("this {site} link is a web page, not the file: open it in your browser and download from there"),
        Refusal::NotTaken { site } => format!("{site} didn't give the file this time: try again in a moment"),
        Refusal::Service { service, fault } => format!("{service}: {fault}"),
    }
}

/// Why a torrent couldn't be listed or added, in the interface language. librqbit's own errors
/// (`Engine`) come in its English.
pub fn torrent(e: &mdm_torrent::TorrentError) -> String {
    use mdm_torrent::TorrentError as E;
    match e {
        E::NotATorrent => "this is not a magnet link or a .torrent file".to_owned(),
        E::BadPieces => {
            "this .torrent file is damaged: its pieces don't match its files".to_owned()
        }
        E::MetadataTimeout => "no peer sent the torrent's file list in time".to_owned(),
        E::Unknown => "this torrent is not in the list".to_owned(),
        E::UnsafeName(u) => format!(
            "this torrent has a file name that isn't safe to write, so it wasn't added: {name}",
            name = &&u.path
        ),
        E::Engine(text) => text.clone(),
    }
}

/// Why the chosen network adapter (#35) didn't let a connection open, in the interface language.
pub fn adapter(e: &mdm_engine::NetError) -> String {
    use mdm_engine::NetError as N;
    match e {
        N::Down { label } => format!(
            "the network adapter {adapter} is not connected",
            adapter = label
        ),
        N::Family { label, ip } => format!(
            "{ip} can't be reached through {adapter}: it has no address of that kind (IPv4 or IPv6)",
            ip = (&ip.to_string()),
            adapter = label
        ),
        N::Unbound { label } => format!(
            "a server on this computer sent the download elsewhere, which would not go through {adapter}",
            adapter = label
        ),
        N::NotSupported { label, what } => format!(
            "{what} can't go through a chosen network adapter ({adapter}) yet",
            adapter = label
        ),
    }
}

/// Why yt-dlp or ffmpeg couldn't be installed, in the interface language (mdm-tools words its
/// errors in English, for the command line). File and build names stay as they are.
pub fn tools(e: &mdm_tools::Error) -> String {
    use mdm_tools::Error as E;
    // ffmpeg's list says it is the list that couldn't be fetched, then the server and why.
    if !matches!(e, E::FfmpegList(_) | E::MesaList(_))
        && let Some((host, fault)) = e.network()
    {
        return reach(&host, fault, cause_of(e).as_deref());
    }
    match e {
        E::Http(e) => http(e),
        E::Io(e) => format!(
            "its files could not be written: {error}",
            error = e.to_string()
        ),
        E::BadSignature => {
            "the release's checksum list is not signed by its publisher's key".to_owned()
        }
        E::BadChecksum => "the downloaded program doesn't match its signed checksum".to_owned(),
        E::Missing(what) => format!("the release has no {what}"),
        E::BadRelease(detail) => format!("its release information is not as expected: {detail}"),
        E::Download { error, .. } => describe(error),
        E::Adapter(e) => adapter(e),
        E::NotTheProgram(name) => format!("this program isn't {name}"),
        E::TooOld {
            name,
            version,
            oldest,
        } => format!("{name} {version} is too old: CDM needs {oldest} or newer"),
        E::Busy(name) => format!("{name} is being downloaded already: try again in a moment"),
        E::FfmpegList(why) => ffmpeg_list(why),
        E::MesaList(why) => mesa_list(why),
    }
}

/// Why MDM's list of the software renderers it checked (Mesa's llvmpipe, #476) let none in, in
/// the interface language.
fn mesa_list(why: &mdm_tools::ffmpeg::ListError) -> String {
    use mdm_tools::ffmpeg::ListError as L;
    match why {
        L::Unavailable(e) => format!("CDM's list of checked software renderers could not be downloaded: {error}", error = tools(e)),
        L::Unsigned => "CDM's list of checked software renderers isn't signed by CDM's key, so nothing was installed"
        .to_owned(),
        L::Older { .. } => "CDM's list of checked software renderers is older than one already used, so nothing was installed"
        .to_owned(),
        L::Unreadable(detail) => format!("CDM's list of checked software renderers can't be read ({detail})"),
        L::NoBuild(_) => "CDM's list of checked software renderers has none for this computer"
        .to_owned(),
        L::NotListed => "the downloaded software renderer isn't the build CDM's list of checked builds names, so it wasn't installed"
        .to_owned(),
    }
}

/// Why MDM's list of the ffmpeg builds it checked let none in, in the interface language.
fn ffmpeg_list(why: &mdm_tools::ffmpeg::ListError) -> String {
    use mdm_tools::ffmpeg::ListError as L;
    match why {
        L::Unavailable(e) => format!("CDM's list of checked ffmpeg builds could not be downloaded: {error}", error = tools(e)),
        L::Unsigned => "CDM's list of checked ffmpeg builds isn't signed by CDM's key, so ffmpeg wasn't installed"
        .to_owned(),
        L::Older { .. } => "CDM's list of checked ffmpeg builds is older than one already used, so ffmpeg wasn't installed"
        .to_owned(),
        L::Unreadable(detail) => format!("CDM's list of checked ffmpeg builds can't be read ({detail})"),
        L::NoBuild(_) => "CDM's list of checked ffmpeg builds has none for this computer".to_owned(),
        L::NotListed => "the downloaded ffmpeg isn't the build CDM's list of checked builds names, so it wasn't installed"
        .to_owned(),
    }
}

/// Why a helper's server (`host`) couldn't be reached, by the kind of failure (#816): a failed
/// connection through the proxy set in Options is that proxy's. `cause`: the system's words,
/// kept for a failure of no known kind.
fn reach(host: &str, fault: mdm_engine::fault::Fault, cause: Option<&str>) -> String {
    use mdm_engine::fault::Fault as F;
    if connecting(fault)
        && let Some(proxy) = own_proxy()
    {
        return format!(
            "could not connect through the proxy {proxy}",
            proxy = &&proxy
        );
    }
    let text = match fault {
        F::NoSuchHost => "{host} could not be found: no connection, or a network that blocks it",
        F::Refused => "{host} refused the connection: a firewall, or a network that blocks it",
        F::Reset => "the connection to {host} was cut: a firewall, or a network that blocks it",
        F::Unreachable => "{host} could not be reached: check the connection",
        F::TimedOut => "{host} did not answer in time",
        F::Secure => {
            "the secure connection to {host} failed: an antivirus's web filter or a proxy may be reading HTTPS"
        }
        F::Status(403 | 429) => {
            "{host} refused the request ({status}): too many requests from your network for now"
        }
        F::Status(_) => "{host} answered {status}",
        F::CutShort => "the download from {host} was cut short",
        F::Other => match cause {
            Some(cause) => {
                return format!("could not reach {host} ({cause})");
            }
            None => "could not reach {host}",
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

/// Whether `fault` is a connection that didn't open (through a proxy, the proxy's).
fn connecting(fault: mdm_engine::fault::Fault) -> bool {
    use mdm_engine::fault::Fault as F;
    matches!(
        fault,
        F::NoSuchHost | F::Refused | F::Reset | F::Unreachable | F::TimedOut
    )
}

/// The address (`host:port`) of the proxy Options → Proxy / Socks sets by hand for secure
/// connections, which the helpers' all are.
fn own_proxy() -> Option<String> {
    match crate::settings::own_net().proxy {
        mdm_engine::Proxy::Manual {
            url, https: true, ..
        } => {
            let u = url::Url::parse(&url).ok()?;
            let host = u.host_str()?;
            Some(match u.port_or_known_default() {
                Some(port) => format!("{host}:{port}"),
                None => host.to_owned(),
            })
        }
        _ => None,
    }
}

/// The system's words for a network failure of `e` (its deepest cause), without an address.
fn cause_of(e: &mdm_tools::Error) -> Option<String> {
    let mdm_tools::Error::Http(e) = e else {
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
pub fn tools_advice(e: &mdm_tools::Error, name: &str) -> Option<String> {
    use mdm_engine::fault::Fault as F;
    use mdm_tools::ffmpeg::ListError;
    let fault = match e {
        mdm_tools::Error::BadChecksum => F::CutShort,
        // ffmpeg's list: what the failure to fetch it calls for, else another try later.
        mdm_tools::Error::FfmpegList(ListError::Unavailable(e))
        | mdm_tools::Error::MesaList(ListError::Unavailable(e)) => return tools_advice(e, name),
        mdm_tools::Error::FfmpegList(_) | mdm_tools::Error::MesaList(_) => F::CutShort,
        _ => e.network()?.1,
    };
    let text = match fault {
        f if connecting(f) && own_proxy().is_some() => {
            "Check the proxy in Options → {proxy}, or download {name} yourself and choose it in {helpers} → {other}."
        }
        F::Status(403 | 429) => {
            "Try again in an hour, or download {name} yourself and choose it in {helpers} → {other}."
        }
        F::Status(_) | F::CutShort => {
            "Try again later, or download {name} yourself and choose it in {helpers} → {other}."
        }
        _ => {
            "If you use a proxy, set it in Options → {proxy}. Or download {name} yourself and choose it in {helpers} → {other}."
        }
    };
    let label = |s: &str| s.trim_end_matches(['.', '…']).to_owned();
    Some(
        text.replace("{name}", name)
            .replace("{proxy}", &label("Proxy / Socks"))
            .replace("{helpers}", &label("Helpers..."))
            .replace("{other}", &label("Use another program...")),
    )
}

/// [`tools`], then [`tools_advice`] when there is some: one text for a window that has room for
/// it (or shows it whole on hover).
pub fn tools_and_advice(e: &mdm_tools::Error, name: &str) -> String {
    let problem = tools(e);
    match tools_advice(e, name) {
        Some(advice) => format!("{problem}. {advice}"),
        None => problem,
    }
}

/// A network error in words a user can act on, with Windows' own description of the cause
/// (Windows words it in its display language) but not the address, which the window shows.
fn http(e: &reqwest::Error) -> String {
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
    match cause.map(|c| os_text(&c)) {
        Some(c) if !c.is_empty() && !c.contains("://") => {
            format!("{problem} ({cause})", problem = what, cause = c)
        }
        _ => what.to_owned(),
    }
}

/// An OS message without its "(os error N)" tail and final period.
fn os_text(s: &str) -> String {
    const TAIL: &str = " (os error "; // not translated: Rust's own wording, parsed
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
        use mdm_engine::CertProblem as P;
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
        assert!(said[2].contains("self-signed"));
        assert!(said[3].contains("another site name"));
        assert!(said[5].contains("isn't made for websites"));
        let distinct: std::collections::HashSet<_> = said.iter().collect();
        assert_eq!(distinct.len(), all.len());

        let expired = describe(&Error::Certificate(CertRefusal {
            problem: P::Expired,
            info: Some(Box::new(mdm_engine::CertInfo {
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
            info: Some(Box::new(mdm_engine::CertInfo {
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
        let e = mdm_tools::Error::Download {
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
        let cut = mdm_tools::Error::Download {
            host: "github.com".into(),
            error: Error::ShortBody,
        };
        assert!(tools(&cut).contains("cut short"));
        let disk = mdm_tools::Error::Io(std::io::Error::other("full"));
        assert!(tools_advice(&disk, "yt-dlp").is_none());
    }

    /// ffmpeg's list of checked builds: each refusal says the list (or the build) is why, and
    /// what to do; one that couldn't be fetched names the server and why, as any helper's does.
    #[test]
    fn ffmpeg_refused_by_its_list_says_why() {
        use mdm_tools::ffmpeg::ListError as L;
        let list = |why| mdm_tools::Error::FfmpegList(why);
        let gone = list(L::Unavailable(Box::new(mdm_tools::Error::Download {
            host: "github.com".into(),
            error: Error::Status(reqwest::StatusCode::NOT_FOUND),
        })));
        let text = tools(&gone);
        assert!(
            text.starts_with("CDM's list of checked ffmpeg builds could not be downloaded")
                && text.contains("github.com")
                && text.contains("404"),
            "the list's download failure isn't worded as expected"
        );
        assert!(tools_advice(&gone, "ffmpeg").unwrap().contains("ffmpeg"));
        for (why, says) in [
            (L::Unsigned, "isn't signed by CDM's key"),
            (
                L::Older { got: 4, seen: 5 },
                "is older than one already used",
            ),
            (L::Unreadable("x".into()), "can't be read (x)"),
            (
                L::NoBuild("windows x86".into()),
                "has none for this computer",
            ),
            (L::NotListed, "the downloaded ffmpeg isn't the build"),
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

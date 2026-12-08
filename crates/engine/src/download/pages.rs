//! Telling a web page or a bot check from the file.

#[allow(unused_imports)]
use super::*;

/// A site's bot check turning the request away: Cloudflare's, which marks it
/// (`cf-mitigated: challenge`, #376), or Akamai's, whose edge answers a connection it takes for a
/// program's with its own 403 page ("Access Denied", served by `AkamaiGHost`, #771), where a
/// browser gets the file. The site's own 403 behind Akamai comes from its servers, not the edge's
/// page, and stays a plain refusal.
pub(crate) fn is_bot_check(status: StatusCode, h: &HeaderMap) -> bool {
    status == StatusCode::FORBIDDEN
        && (h
            .get("cf-mitigated")
            .is_some_and(|v| v.as_bytes().eq_ignore_ascii_case(b"challenge"))
            || (header_str(h, header::SERVER)
                .is_some_and(|s| s.trim().eq_ignore_ascii_case("AkamaiGHost"))
                && is_web_page(h)))
}

#[cfg(test)]
#[path = "tests/bot_check_tests.rs"]
pub(super) mod bot_check_tests;

pub(crate) fn is_web_page(h: &HeaderMap) -> bool {
    h.get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(is_web_page_type)
}

/// Computes `Sec-Fetch-Site` (`same-origin`, `same-site`, `cross-site`, or `none`) by comparing
/// the `Referer` / page URL against `target`.
pub fn sec_fetch_site(origin: Option<&Url>, target: &Url) -> &'static str {
    let Some(from) = origin else {
        return "none";
    };
    let (Some(fh), Some(th)) = (from.host_str(), target.host_str()) else {
        return "cross-site";
    };
    let fh = fh.to_ascii_lowercase();
    let th = th.to_ascii_lowercase();
    if from.scheme() == target.scheme()
        && fh == th
        && from.port_or_known_default() == target.port_or_known_default()
    {
        return "same-origin";
    }
    if matches!(from.scheme(), "http" | "https")
        && from.scheme() == target.scheme()
        && registrable_domain(&fh) == registrable_domain(&th)
    {
        return "same-site";
    }
    "cross-site"
}

/// Best-effort registrable domain (`eTLD+1`) for `Sec-Fetch-Site` comparison.
pub(super) fn registrable_domain(host: &str) -> &str {
    let host = host.trim_end_matches('.');
    let mut parts = host.rsplit('.');
    let Some(tld) = parts.next() else {
        return host;
    };
    let Some(sld) = parts.next() else {
        return host;
    };
    let two_part_tld =
        tld.len() == 2 && matches!(sld, "co" | "com" | "org" | "net" | "edu" | "gov" | "ac");
    let keep = if two_part_tld { 3 } else { 2 };
    let mut dots = 0;
    for (idx, b) in host.bytes().enumerate().rev() {
        if b == b'.' {
            dots += 1;
            if dots == keep {
                return &host[idx + 1..];
            }
        }
    }
    host
}

/// Clones `headers` and adds browser `Sec-Fetch-*` headers for a media/subresource request.
pub(super) fn with_media_sec_fetch(
    headers: &HeaderMap,
    page: Option<&Url>,
    target: &Url,
) -> HeaderMap {
    let mut out = headers.clone();
    let referer = header_str(headers, header::REFERER).and_then(|r| Url::parse(r).ok());
    let site = sec_fetch_site(referer.as_ref().or(page), target);
    if !out.contains_key("sec-fetch-site") {
        out.insert(
            header::HeaderName::from_static("sec-fetch-site"),
            HeaderValue::from_static(site),
        );
    }
    if !out.contains_key("sec-fetch-mode") {
        out.insert(
            header::HeaderName::from_static("sec-fetch-mode"),
            HeaderValue::from_static("no-cors"),
        );
    }
    if !out.contains_key("sec-fetch-dest") {
        out.insert(
            header::HeaderName::from_static("sec-fetch-dest"),
            HeaderValue::from_static("video"),
        );
    }
    out
}

pub(super) fn is_web_page_type(content_type: &str) -> bool {
    let mime = content_type.split(';').next().unwrap_or("").trim();
    mime.eq_ignore_ascii_case("text/html") || mime.eq_ignore_ascii_case("application/xhtml+xml")
}

/// The server names what it sends (`Content-Disposition`): its own file, page or not.
pub(crate) fn named(h: &HeaderMap) -> bool {
    h.contains_key(header::CONTENT_DISPOSITION)
}

/// Where a download is saved under a name of its own (the browser's, the user's), that name.
pub(super) fn dest_name(dest: &Destination) -> Option<&str> {
    match dest {
        Destination::File(p) | Destination::Free(p) => p.file_name().and_then(|n| n.to_str()),
        Destination::Dir(_) => None,
    }
}

/// Types of file a web page never is, by extension: documents, archives, programs, disk images,
/// audio, video and pictures. A name without one of these (a page's `.php`, no extension at all)
/// says nothing.
pub(super) const FILE_EXTENSIONS: &[&str] = &[
    "doc",
    "docx",
    "docm",
    "dot",
    "dotx",
    "xls",
    "xlsx",
    "xlsm",
    "xlsb",
    "ppt",
    "pptx",
    "pps",
    "ppsx",
    "odt",
    "ods",
    "odp",
    "rtf",
    "pdf",
    "epub",
    "mobi",
    "djvu",
    "zip",
    "rar",
    "7z",
    "gz",
    "tgz",
    "bz2",
    "xz",
    "zst",
    "tar",
    "cab",
    "arj",
    "lz",
    "lzh",
    "exe",
    "msi",
    "msix",
    "msixbundle",
    "appx",
    "apk",
    "deb",
    "rpm",
    "appimage",
    "dmg",
    "pkg",
    "jar",
    "iso",
    "img",
    "vhd",
    "vhdx",
    "mp3",
    "m4a",
    "aac",
    "flac",
    "wav",
    "wma",
    "ogg",
    "opus",
    "mp4",
    "m4v",
    "mkv",
    "avi",
    "mov",
    "wmv",
    "flv",
    "webm",
    "mpg",
    "mpeg",
    "jpg",
    "jpeg",
    "png",
    "gif",
    "bmp",
    "webp",
    "tif",
    "tiff",
    "psd",
    "torrent",
];

/// Of [`FILE_EXTENSIONS`], the ones programs also save web pages under (a report "exported to
/// Excel" is an HTML table named `.xls`; Word opens a page named `.doc`): their bytes may be a
/// page's and still be the file.
pub(super) const PAGE_LIKE_EXTENSIONS: &[&str] = &["doc", "dot", "xls", "ppt", "pps"];

/// A web page's own names.
pub(super) const PAGE_EXTENSIONS: &[&str] = &["htm", "html", "xhtml", "shtml"];

pub(super) fn extension_in(name: &str, list: &[&str]) -> bool {
    Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| list.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// The download expects a kind of file a web page isn't (#533): the browser's own download had
/// another type (`expected_type`), or its name (`name`, else the address's) is a file's, or the
/// browser announced a size no waiting page has (`expected_size`, #701). A web page in its
/// place, without a name of the server's, is an error (`Error::GotWebPage`). A page the browser
/// saved as one (`text/html`), a `.html` link, or a server's own type for the file
/// (`application/octet-stream`) are downloads like any other.
pub(super) fn expects_other_file(
    expected_type: Option<&str>,
    expected_size: Option<u64>,
    name: Option<&str>,
    url: &Url,
) -> bool {
    if let Some(t) = expected_type.map(str::trim).filter(|t| !t.is_empty()) {
        return !is_web_page_type(t);
    }
    let name = name.map_or_else(|| naming::file_name(None, url), str::to_owned);
    extension_in(&name, FILE_EXTENSIONS)
        || (expected_size.is_some_and(|n| n > PAGE_PEEK as u64)
            && !extension_in(&name, PAGE_EXTENSIONS))
}

/// Types the browser gives files whose bytes never start as a web page's (besides every
/// picture but SVG, audio and video, and the Office and OpenDocument formats, which are zips).
pub(super) const FILE_TYPES: &[&str] = &[
    "application/zip",
    "application/x-zip-compressed",
    "application/x-rar-compressed",
    "application/x-rar",
    "application/vnd.rar",
    "application/x-7z-compressed",
    "application/gzip",
    "application/x-gzip",
    "application/x-tar",
    "application/x-bzip2",
    "application/x-xz",
    "application/zstd",
    "application/x-zstd",
    "application/pdf",
    "application/epub+zip",
    "application/x-msdownload",
    "application/x-msdos-program",
    "application/x-dosexec",
    "application/vnd.microsoft.portable-executable",
    "application/x-msi",
    "application/x-ms-installer",
    "application/vnd.android.package-archive",
    "application/x-iso9660-image",
    "application/x-cd-image",
    "application/x-apple-diskimage",
    "application/vnd.debian.binary-package",
    "application/x-debian-package",
    "application/x-rpm",
    "application/x-redhat-package-manager",
    "application/java-archive",
    "application/x-bittorrent",
];

/// Whether the download is a kind of file whose bytes never start as a web page's (#701): an
/// archive, a program, a disk image, a PDF, a picture, audio or video, by its name (`name`) or,
/// when that names no such kind, the browser's own type for it (`expected_type`). Its first
/// bytes reading as HTML are then the site's page in its place (a countdown, a captcha), whatever
/// type the server sent them as. Never a download the browser had as a page, nor the old Office
/// formats ([`PAGE_LIKE_EXTENSIONS`]).
pub(super) fn never_a_page(expected_type: Option<&str>, name: &str) -> bool {
    let expected = expected_type.map(str::trim).filter(|t| !t.is_empty());
    if expected.is_some_and(is_web_page_type) {
        return false;
    }
    if extension_in(name, FILE_EXTENSIONS) {
        return !extension_in(name, PAGE_LIKE_EXTENSIONS);
    }
    !extension_in(name, PAGE_EXTENSIONS)
        && expected.is_some_and(|t| {
            let mime = t
                .split(';')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            match mime.split_once('/') {
                Some(("image", sub)) => sub != "svg+xml",
                Some(("audio" | "video", _)) => true,
                _ => {
                    FILE_TYPES.contains(&mime.as_str())
                        || mime.starts_with("application/vnd.openxmlformats-officedocument.")
                        || mime.starts_with("application/vnd.oasis.opendocument.")
                }
            }
        })
}

/// How many first bytes [`not_a_page`] reads: enough for a page's blank lines before its tag.
pub(super) const PAGE_SNIFF_BYTES: usize = 1024;

/// The body, its first bytes (up to `want`, fewer at its end) read already and still first.
pub(super) async fn peek(
    mut body: Body,
    want: usize,
    cancel: &CancellationToken,
) -> Result<(Body, Bytes), Error> {
    let mut seen: Vec<u8> = Vec::new();
    while seen.len() < want {
        let next = tokio::select! {
            _ = cancel.cancelled() => return Err(Error::Cancelled),
            n = body.chunk() => n?,
        };
        match next {
            Some(c) => seen.extend_from_slice(&c),
            None => break,
        }
    }
    let seen = Bytes::from(seen);
    Ok((Body::Prefixed(Some(seen.clone()), Box::new(body)), seen))
}

/// `Error::GotWebPage` when the body's first bytes are a web page's (#701), else the body, those
/// bytes still first. For a file [`never_a_page`] says isn't one, from its start.
pub(super) async fn not_a_page(body: Body, cancel: &CancellationToken) -> Result<Body, Error> {
    let (body, first) = peek(body, PAGE_SNIFF_BYTES, cancel).await?;
    if sniffs_as_html(&first) {
        return Err(Error::GotWebPage);
    }
    Ok(body)
}

/// Bytes that start as an HTML document (after a byte order mark and white space).
pub(super) fn sniffs_as_html(body: &[u8]) -> bool {
    let body = body.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(body);
    let start = body
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .unwrap_or(body.len());
    let head: Vec<u8> = body[start..]
        .iter()
        .take(16)
        .map(u8::to_ascii_lowercase)
        .collect();
    [
        "<!doctype html",
        "<html",
        "<head",
        "<body",
        "<title",
        "<meta",
        "<script",
        "<!--",
    ]
    .iter()
    .any(|t| head.starts_with(t.as_bytes()))
}

/// Whether the download is itself a web page (it was served as one, or is named like one).
pub(super) fn expects_web_page(dest: &Path, content_type: Option<&str>) -> bool {
    content_type.is_some_and(is_web_page_type)
        || dest
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| extension_in(n, PAGE_EXTENSIONS))
}

#[cfg(test)]
#[path = "tests/web_page_tests.rs"]
pub(super) mod web_page_tests;

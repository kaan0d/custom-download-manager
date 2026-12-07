use super::*;

fn url(u: &str) -> Url {
    u.parse().unwrap()
}

/// #533, #701: what says a file is expected where a web page came.
#[test]
fn a_file_is_expected_by_type_name_or_announced_size() {
    let link = url("https://drop.example/dl/AbC123");
    // The browser's own type for it, whichever its name.
    assert!(expects_other_file(
        Some("application/zip"),
        None,
        None,
        &link
    ));
    assert!(!expects_other_file(
        Some("text/html; charset=utf-8"),
        Some(300 << 20),
        Some("KtK.zip"),
        &link
    ));
    // Its name (the browser's, else the address's).
    assert!(expects_other_file(None, None, Some("KtK.zip"), &link));
    assert!(expects_other_file(
        None,
        None,
        None,
        &url("https://host.example/cedbo/hwinfo_8.60.zip")
    ));
    assert!(!expects_other_file(None, None, None, &link));
    // A size the browser announced, larger than any waiting page; never for a page's name.
    assert!(expects_other_file(None, Some(320 << 20), None, &link));
    assert!(!expects_other_file(None, Some(40 << 10), None, &link));
    assert!(!expects_other_file(
        None,
        Some(320 << 20),
        Some("big.html"),
        &link
    ));
}

/// #701: the kinds of file whose bytes never start as a page's, by name, else by type.
#[test]
fn archives_programs_and_media_are_never_pages() {
    for name in [
        "KtK.zip",
        "a.RAR",
        "x.7z",
        "setup.exe",
        "disk.iso",
        "v.mp4",
        "b.pdf",
    ] {
        assert!(never_a_page(None, name), "{name}");
    }
    // Programs write pages as old Office files; a page is a page; a name saying nothing.
    for name in [
        "report.xls",
        "letter.doc",
        "deck.ppt",
        "page.html",
        "AbC123",
        "x.bin",
    ] {
        assert!(!never_a_page(None, name), "{name}");
    }
    // The browser's type when the name says nothing.
    for t in [
        "application/zip",
        "application/x-rar-compressed",
        "video/mp4",
        "image/png",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
    ] {
        assert!(never_a_page(Some(t), "AbC123"), "{t}");
    }
    for t in [
        "application/octet-stream",
        "image/svg+xml",
        "text/plain",
        "",
    ] {
        assert!(!never_a_page(Some(t), "AbC123"), "{t}");
    }
    // The browser had it as a page: a page it is.
    assert!(!never_a_page(Some("text/html"), "KtK.zip"));
    // An old Office name, even with a file's type, may hold a page.
    assert!(!never_a_page(
        Some("application/vnd.ms-excel"),
        "report.xls"
    ));
}

#[test]
fn a_pages_first_bytes_are_told_from_a_files() {
    for page in [
        &b"<!DOCTYPE html><html>"[..],
        b"\r\n\r\n   <html lang=ru>",
        b"\xEF\xBB\xBF<!-- generated --><!doctype html>",
        b"<HEAD><meta charset=utf-8>",
        b"<script>location='x'</script>",
    ] {
        assert!(sniffs_as_html(page), "{page:?}");
    }
    for file in [
        &b"PK\x03\x04\x14\0"[..],
        b"Rar!\x1a\x07\x01\0",
        b"MZ\x90\0",
        b"%PDF-1.7",
        b"",
        b"   ",
        b"<?xml version=\"1.0\"?><svg",
    ] {
        assert!(!sniffs_as_html(file), "{file:?}");
    }
}

/// A body as a server's answer sends it, in `chunks`.
fn answer(chunks: &[&'static [u8]]) -> Body {
    let stream = futures::stream::iter(
        chunks
            .iter()
            .map(|c| Ok::<_, std::io::Error>(Bytes::from_static(c)))
            .collect::<Vec<_>>(),
    );
    let resp = http::Response::new(reqwest::Body::wrap_stream(stream));
    Body::Http(Response::from(resp))
}

async fn all(mut body: Body) -> Vec<u8> {
    let mut out = Vec::new();
    while let Some(c) = body.chunk().await.unwrap() {
        out.extend_from_slice(&c);
    }
    out
}

/// A body whose first bytes are a page's is refused, even after blank lines in chunks of
/// their own; a file's comes whole, its first bytes still first.
#[tokio::test]
async fn not_a_page_keeps_a_files_bytes() {
    let cancel = CancellationToken::new();
    let page = answer(&[
        b"\r\n",
        b"\r\n  ",
        b"<!doctype html><title>Wait 30 s</title>",
    ]);
    assert!(matches!(
        not_a_page(page, &cancel).await,
        Err(Error::GotWebPage)
    ));
    let mut file: Vec<u8> = (0..5000u32).map(|i| (i % 251) as u8).collect();
    file[..4].copy_from_slice(b"PK\x03\x04");
    let leaked: &'static [u8] = Box::leak(file.clone().into_boxed_slice());
    let body = answer(&[&leaked[..4], &leaked[4..700], &leaked[700..]]);
    let kept = not_a_page(body, &cancel).await.unwrap();
    assert_eq!(all(kept).await, file);
    // A file shorter than what is looked at.
    let short = not_a_page(answer(&[b"Rar!"]), &cancel).await.unwrap();
    assert_eq!(all(short).await, b"Rar!");
}

/// #1460: an answer no larger than a page where the browser's file is larger than any is
/// not the file; sizes that differ less, or no size from the browser, are left alone.
#[test]
fn an_answer_far_smaller_than_the_browsers_file_is_not_it() {
    let page = PAGE_PEEK as u64;
    // The report's: 117.65 MB announced, 4.65 KB sent.
    let report = 123_365_000;
    assert!(matches!(
        not_the_file(Some(report), 4_762),
        Err(Error::NotTheFile {
            size: 123_365_000,
            sent: 4_762
        })
    ));
    assert!(not_the_file(Some(report), 0).is_err(), "an empty answer");
    assert!(not_the_file(Some(page + 1), page).is_err());
    // The file, a file a little different (changed, re-encoded), or a larger one.
    assert!(not_the_file(Some(report), report).is_ok());
    assert!(not_the_file(Some(report), report - (5 << 20)).is_ok());
    assert!(not_the_file(Some(page + 1), page + 1).is_ok());
    // A browser's file no larger than a page: a small file is a small file.
    assert!(not_the_file(Some(page), 10).is_ok());
    assert!(not_the_file(Some(40 << 10), 4_762).is_ok());
    // Nothing announced (a link added by hand, Link grabber).
    assert!(not_the_file(None, 0).is_ok());
}

/// #1460: the size an answer gives, by its status.
#[test]
fn an_answers_size_by_its_status() {
    let mut h = HeaderMap::new();
    assert_eq!(answer_size(StatusCode::OK, &h, Some(4_762)), Some(4_762));
    assert_eq!(answer_size(StatusCode::OK, &h, None), None);
    h.insert(
        header::CONTENT_RANGE,
        HeaderValue::from_static("bytes 0-1023/123365000"),
    );
    assert_eq!(
        answer_size(StatusCode::PARTIAL_CONTENT, &h, Some(1024)),
        Some(123_365_000)
    );
    h.insert(
        header::CONTENT_RANGE,
        HeaderValue::from_static("bytes 0-1023/*"),
    );
    assert_eq!(
        answer_size(StatusCode::PARTIAL_CONTENT, &h, Some(1024)),
        None
    );
    assert_eq!(answer_size(StatusCode::NO_CONTENT, &h, Some(0)), None);
}

/// #1460: a chunked answer that ends before a page's size, where the browser's file is
/// larger, is refused; a longer one comes whole, its first bytes still first; nothing is read
/// without a larger file announced.
#[tokio::test]
async fn a_chunked_answer_is_read_as_far_as_a_page() {
    let cancel = CancellationToken::new();
    let big = Some(123_365_000);
    let json: &'static [u8] = b"{\"zt\":0,\"info\":\"link expired\"}";
    assert!(matches!(
        not_short(answer(&[&json[..5], &json[5..]]), big, &cancel).await,
        Err(Error::NotTheFile { sent: 30, .. })
    ));
    assert!(matches!(
        not_short(answer(&[]), big, &cancel).await,
        Err(Error::NotTheFile { sent: 0, .. })
    ));
    let file: Vec<u8> = (0..(PAGE_PEEK as u32 + 5000))
        .map(|i| (i % 251) as u8)
        .collect();
    let leaked: &'static [u8] = Box::leak(file.clone().into_boxed_slice());
    let body = answer(&[&leaked[..100], &leaked[100..70_000], &leaked[70_000..]]);
    let kept = not_short(body, big, &cancel).await.unwrap();
    assert_eq!(all(kept).await, file);
    let small = not_short(answer(&[json]), Some(40 << 10), &cancel)
        .await
        .unwrap();
    assert_eq!(all(small).await, json);
    let none = not_short(answer(&[json]), None, &cancel).await.unwrap();
    assert_eq!(all(none).await, json);
}

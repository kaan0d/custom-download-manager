use super::*;

fn headers(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
    let mut h = HeaderMap::new();
    for (k, v) in pairs {
        h.insert(*k, header::HeaderValue::from_static(v));
    }
    h
}

/// Cloudflare's challenge and Akamai's edge refusal (#771) are bot checks; a 403 from the site
/// itself, or Akamai's edge sending something other than its page, is not.
#[test]
fn bot_checks_are_cloudflares_challenge_and_akamais_edge_page() {
    let forbidden = StatusCode::FORBIDDEN;
    assert!(is_bot_check(
        forbidden,
        &headers(&[("cf-mitigated", "challenge")])
    ));
    let akamai = headers(&[("server", "AkamaiGHost"), ("content-type", "text/html")]);
    assert!(is_bot_check(forbidden, &akamai));
    assert!(!is_bot_check(StatusCode::NOT_FOUND, &akamai));
    assert!(!is_bot_check(
        forbidden,
        &headers(&[
            ("server", "AkamaiGHost"),
            ("content-type", "application/pdf")
        ])
    ));
    assert!(!is_bot_check(
        forbidden,
        &headers(&[("server", "nginx"), ("content-type", "text/html")])
    ));
    assert!(!is_bot_check(forbidden, &HeaderMap::new()));
}

#[test]
fn sec_fetch_site_classifies_origin_site_and_cross() {
    let target = Url::parse("https://video.cizgivedizi.net/abc").unwrap();
    let same_site = Url::parse("https://cizgivedizi.net/dizi/bluey").unwrap();
    let same_origin = Url::parse("https://video.cizgivedizi.net/player").unwrap();
    let cross_site = Url::parse("https://example.com/watch").unwrap();

    assert_eq!(sec_fetch_site(Some(&same_origin), &target), "same-origin");
    assert_eq!(sec_fetch_site(Some(&same_site), &target), "same-site");
    assert_eq!(sec_fetch_site(Some(&cross_site), &target), "cross-site");
    assert_eq!(sec_fetch_site(None, &target), "none");
}

#[test]
fn with_media_sec_fetch_sets_browser_media_headers() {
    let target = Url::parse("https://video.cizgivedizi.net/abc").unwrap();
    let mut h = HeaderMap::new();
    h.insert(
        header::REFERER,
        HeaderValue::from_static("https://cizgivedizi.net/dizi/bluey"),
    );
    let out = with_media_sec_fetch(&h, None, &target);
    assert_eq!(out.get("sec-fetch-site").unwrap(), "same-site");
    assert_eq!(out.get("sec-fetch-mode").unwrap(), "no-cors");
    assert_eq!(out.get("sec-fetch-dest").unwrap(), "video");
}

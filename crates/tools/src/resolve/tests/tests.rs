#[test]
fn a_title_that_is_only_the_address() {
    let hash =
        "SFp1NUcrZFRkRUVrUWlqM3paMitkakJIUW9JSFhOeEZkd0ZMNEc5UHpnZm5hRkY4Vis5MjlJU00xdDVqTk1vaw";
    let page = format!("https://cdn.example/v/{hash}.mp4?sig=1");
    assert!(named_after_address(hash, &page));
    assert!(!named_after_address("A real title", &page));
    assert!(!named_after_address("watch", "not an address"));
    assert!(named_after_address(
        "my clip",
        "https://x.example/my%20clip.mp4"
    ));
}

use super::*;

const PORTRAIT: &str = include_str!("../../../tests/fixtures/youtube-4k60-portrait.json");
const HDR: &str = include_str!("../../../tests/fixtures/youtube-4k60-hdr.json");

/// The choices but the most compatible one (#1439).
fn without_compatible(c: Vec<Choice>) -> Vec<Choice> {
    c.into_iter().filter(|c| !is_compatible(c)).collect()
}

/// The page's own pick (`format_id` beside the formats: yt-dlp's `bv*+ba` with ffmpeg).
fn ytdlp_pick(page: &str) -> String {
    let v: serde_json::Value = serde_json::from_str(page).unwrap();
    v["format_id"].as_str().unwrap().to_owned()
}

/// #801: YouTube's portrait 4K60 video (yt-dlp 2026.08.19): its 3840 lines were one, sized
/// from the HLS VP9 variant's peak bitrate (3.79 GB), while yt-dlp downloaded AV1 + Opus
/// (532 MB). Each line is now the very formats it downloads, sized from their bytes.
#[test]
fn the_size_shown_is_the_size_that_comes() {
    let v = parse(PORTRAIT.as_bytes()).unwrap();
    // The most compatible line (#1439) has its own test.
    let c = without_compatible(choices(&v, true));
    assert_eq!(c[0].label, "3840p MP4 · AV1 · 60 fps");
    assert!(
        c[0].selector
            .starts_with(&format!("{}/", ytdlp_pick(PORTRAIT)))
    );
    assert_eq!(
        c[0].selector,
        "401+251/bv*[height=3840][vcodec^=av01]+ba/bv*[height=3840]+ba/b[height=3840]"
    );
    assert_eq!(c[0].size, Some(555_978_141 + 2_113_634));
    assert!(!c[0].approx);
    // The VP9 one of that height is its own line, from the file (315), not the HLS
    // variant's estimate (628).
    assert_eq!(c[1].label, "3840p MP4 · VP9 · 60 fps");
    assert_eq!(
        c[1].selector,
        "315+251/bv*[height=3840][vcodec^=vp9]+ba/bv*[height=3840]+ba/b[height=3840]"
    );
    assert_eq!(c[1].size, Some(1_144_096_984 + 2_113_634));
    assert!(c.iter().all(|c| !c.selector.starts_with("628")));
    // One line for each height, frame rate and codec; every one exact but a variant that
    // only comes as HLS (602, VP9 at 15 fps), said to be about.
    let videos: Vec<&Choice> = c.iter().filter(|c| c.height.is_some()).collect();
    assert_eq!(videos.len(), 23);
    let about: Vec<&str> = videos
        .iter()
        .filter(|c| c.approx)
        .map(|c| c.label.as_str())
        .collect();
    assert_eq!(about, ["256p MP4 · VP9 · 15 fps"]);
    let mut seen = std::collections::HashSet::new();
    assert!(
        videos.iter().all(|c| seen.insert(&c.label)),
        "no twin lines"
    );
    // The sound as the site has it: YouTube's Opus (what `ba` takes), then its AAC.
    let sound: Vec<(&str, &str, Option<u32>)> = c
        .iter()
        .filter(|c| original_sound(&c.selector))
        .map(|c| (c.label.as_str(), c.selector.as_str(), c.kbps))
        .collect();
    assert_eq!(
        sound,
        [
            ("Audio only original WEBM", "251/ba", Some(93)),
            ("Audio only original M4A", "140/ba", Some(130))
        ]
    );
    // Conversions are estimates.
    assert!(
        c.iter()
            .filter(|c| audio_conversion(&c.selector).is_some())
            .all(|c| c.approx)
    );
}

/// #755: a 4K60 HDR video: AV1 and VP9 in HDR, VP9 in SDR, each its own line, the one
/// yt-dlp picks by itself first; SDR said where the height has HDR too. DRC sounds (YouTube's
/// quieter copies) are never the one merged.
#[test]
fn codec_frame_rate_and_hdr_lines() {
    let v = parse(HDR.as_bytes()).unwrap();
    let c = without_compatible(choices(&v, true));
    let top: Vec<(&str, &str)> = c
        .iter()
        .take(3)
        .map(|c| (c.label.as_str(), c.selector.as_str()))
        .collect();
    assert_eq!(
        top,
        [
            (
                "2160p MP4 · AV1 · 60 fps · HDR",
                "701+251/bv*[height=2160][vcodec^=av01]+ba/bv*[height=2160]+ba/b[height=2160]"
            ),
            (
                "2160p MP4 · VP9 · 60 fps · HDR",
                "337+251/bv*[height=2160][vcodec^=vp9]+ba/bv*[height=2160]+ba/b[height=2160]"
            ),
            (
                "2160p MP4 · VP9 · 60 fps · SDR",
                "315+251/bv*[height=2160][vcodec^=vp9]+ba/bv*[height=2160]+ba/b[height=2160]"
            ),
        ]
    );
    assert!(c[0].selector.starts_with(&format!("{}/", ytdlp_pick(HDR))));
    assert_eq!(
        (c[0].codec.as_deref(), c[0].fps, c[0].range.as_deref()),
        (Some("AV1"), Some(60), Some("HDR"))
    );
    assert_eq!(c[2].range.as_deref(), Some("SDR"));
    assert_eq!(c[0].size, Some(303_941_999 + 1_612_962));
    assert!(c.iter().all(|c| !c.selector.contains("-drc")));
    let h264: Vec<&str> = c
        .iter()
        .filter(|c| c.codec.as_deref() == Some("H.264"))
        .map(|c| c.label.as_str())
        .collect();
    assert_eq!(h264[0], "1080p MP4 · H.264 · 60 fps · SDR");
    // Without ffmpeg YouTube has no format with both: only the sound.
    assert!(choices(&v, false).iter().all(|c| c.height.is_none()));
}

#[test]
fn codecs_as_people_name_them() {
    let n = |c: &str| codec_name(Some(c));
    assert_eq!(n("av01.0.13M.10.0.110.09.16.09.0"), Some("AV1"));
    assert_eq!(n("vp09.02.51.10.01.09.16.09.00"), Some("VP9"));
    assert_eq!(n("vp9"), Some("VP9"));
    assert_eq!(n("avc1.64002A"), Some("H.264"));
    assert_eq!(n("hvc1.2.4.L153"), Some("H.265"));
    assert_eq!(n("dvh1.08.06"), Some("H.265"));
    assert_eq!(n("vp8"), Some("VP8"));
    assert_eq!(n("none"), None);
    assert_eq!(n("something"), None);
    assert_eq!(codec_name(None), None);
    assert_eq!(range_name(Some("HDR10")), Some("HDR"));
    assert_eq!(range_name(Some("HLG")), Some("HDR"));
    assert_eq!(range_name(Some("DV")), Some("Dolby Vision"));
    assert_eq!(range_name(Some("SDR")), None);
    // What a codec-bound selector takes (#1465).
    let f = |c: &'static str| vcodec_family(Some(c));
    assert_eq!(f("av01.0.13M.10.0.110.09.16.09.0"), Some("av01"));
    assert_eq!(f("vp09.02.51.10.01.09.16.09.00"), Some("vp09"));
    assert_eq!(f("vp9"), Some("vp9"));
    assert_eq!(f("avc1.64002A"), Some("avc1"));
    assert_eq!(f("hev1.1.6.L150.90"), Some("hev1"));
    assert_eq!(f("none"), None);
    assert_eq!(f("a b"), None);
    assert_eq!(f(""), None);
    assert_eq!(vcodec_family(None), None);
}

/// #1465: every video line says the codec of the picture it downloads, after the file it
/// makes (`1080p MP4 · AV1`): the codec of the very format its selector names first and,
/// should the page no longer offer that one, of every format yt-dlp's nearest of that height
/// (`bv*[height=1080][vcodec^=av01]`) could take. From real yt-dlp look-ups (YouTube's 4K60
/// portrait and HDR videos) and a Bilibili one with AV1, H.265 and H.264 of one height.
#[test]
fn each_line_says_the_codec_it_downloads() {
    for page in [PORTRAIT, HDR, BILIBILI] {
        let v = parse(page.as_bytes()).unwrap();
        let lines = choices(&v, true);
        let videos: Vec<&Choice> = lines
            .iter()
            .filter(|c| c.height.is_some() && !is_compatible(c))
            .collect();
        assert!(videos.len() > 3);
        for c in videos {
            let h = c.height.unwrap();
            let codec = c.codec.as_deref().expect("the page names every codec");
            assert!(
                c.label.starts_with(&format!("{h}p MP4 · {codec}")),
                "{}",
                c.label
            );
            let alts: Vec<&str> = c.selector.split('/').collect();
            let id = alts[0].split('+').next().unwrap();
            let exact = v.formats.iter().find(|f| f.id == id).unwrap();
            assert_eq!(
                codec_name(exact.vcodec.as_deref()),
                Some(codec),
                "{}",
                c.label
            );
            let family = alts[1]
                .strip_prefix(&format!("bv*[height={h}][vcodec^="))
                .and_then(|r| r.strip_suffix("]+ba"))
                .unwrap_or_else(|| panic!("{}", c.selector));
            let could: Vec<&Format> = v
                .formats
                .iter()
                .filter(|f| f.video && f.height == Some(h))
                .filter(|f| f.vcodec.as_deref().is_some_and(|v| v.starts_with(family)))
                .collect();
            assert!(could.iter().any(|f| f.id == id), "{}", c.label);
            assert!(
                could
                    .iter()
                    .all(|f| codec_name(f.vcodec.as_deref()) == Some(codec)),
                "{}",
                c.label
            );
        }
    }
    // As the issue found it (#1465): YouTube's 1080p comes in AV1, VP9 and H.264, each its
    // own line saying so.
    let v = parse(HDR.as_bytes()).unwrap();
    let labels: Vec<String> = choices(&v, true).into_iter().map(|c| c.label).collect();
    let at = |p: &str| -> Vec<String> {
        labels
            .iter()
            .filter(|l| l.starts_with(p))
            .cloned()
            .collect()
    };
    assert_eq!(
        at("1080p "),
        [
            "1080p MP4 · AV1 · 60 fps · HDR",
            "1080p MP4 · VP9 · 60 fps · HDR",
            "1080p MP4 · VP9 · 60 fps · SDR",
            "1080p MP4 · H.264 · 60 fps · SDR"
        ]
    );
}

/// Only an ID yt-dlp's `-f` reads as that ID is named; else the line keeps the selector by
/// height, and its size is about.
#[test]
fn ids_named_only_when_plain() {
    for id in ["401", "251-drc", "hls-1080p", "dash_v.1"] {
        assert!(plain_id(id), "{id}");
    }
    for id in [
        "",
        "mp4",
        "best",
        "b",
        "a+b",
        "a/b",
        "x[height=1]",
        "v,a",
        "a b",
    ] {
        assert!(!plain_id(id), "{id}");
    }
    let page = r#"{"title": "T", "formats": [
        {"format_id": "a/b", "ext": "mp4", "height": 720, "vcodec": "avc1", "acodec": "none", "filesize": 10},
        {"format_id": "140", "ext": "m4a", "vcodec": "none", "acodec": "mp4a", "filesize": 1}]}"#;
    let c = choices(&parse(page.as_bytes()).unwrap(), true);
    assert_eq!(
        c[0].selector,
        "bv*[height=720][vcodec^=avc1]+ba/bv*[height=720]+ba/b[height=720]"
    );
    assert!(c[0].approx);
}

/// The size is about when the site only guesses it (`filesize_approx`), or it comes from
/// the bitrate; exact from `filesize`, or the server's word for a plain file.
#[test]
fn about_sizes_are_marked() {
    let page = r#"{"title": "T", "duration": 10, "formats": [
        {"format_id": "1", "ext": "mp4", "height": 720, "vcodec": "avc1", "acodec": "none", "filesize_approx": 1000},
        {"format_id": "2", "ext": "mp4", "height": 480, "vcodec": "avc1", "acodec": "none", "filesize": 500},
        {"format_id": "3", "ext": "mp4", "height": 360, "vcodec": "avc1", "acodec": "none", "tbr": 100},
        {"format_id": "4", "ext": "m4a", "vcodec": "none", "acodec": "mp4a", "filesize": 50}]}"#;
    let v = parse(page.as_bytes()).unwrap();
    let c = choices(&v, true);
    let sized: Vec<(Option<u64>, bool)> = c.iter().take(3).map(|c| (c.size, c.approx)).collect();
    assert_eq!(
        sized,
        [
            (Some(1050), true),
            (Some(550), false),
            (Some(125_050), true)
        ]
    );
    let mut direct = parse(
        br#"{"title": "f", "direct": true, "formats": [{"format_id": "mp4", "ext": "mp4"}]}"#,
    )
    .unwrap();
    direct.set_size(9);
    assert!(!direct.formats[0].approx);
}

/// Wikimedia Commons' transcodes say a negative size (#769's Commons check): read as none,
/// not as a page with no video.
#[test]
fn a_negative_size_is_no_size() {
    let page = br#"{"title": "Clip", "duration": 10.0, "formats": [
        {"format_id": "2", "ext": "webm", "height": 480, "vcodec": "vp9", "acodec": "opus",
         "filesize_approx": -79319, "tbr": 1218},
        {"format_id": "source", "ext": "webm", "filesize": 2964839055}]}"#;
    let v = parse(page).expect("a video");
    assert_eq!(v.formats.len(), 2);
    assert_ne!(v.formats[0].size, Some(0));
    assert_eq!(v.formats[1].size, Some(2964839055));
}

#[test]
fn a_streams_variants_by_bitrate() {
    let fmt = |id: &str, tbr: f64| Format {
        id: id.into(),
        ext: "mp4".into(),
        height: None,
        fps: None,
        video: true,
        audio: true,
        size: None,
        tbr: Some(tbr),
        ..Default::default()
    };
    let v = Video {
        title: "t".into(),
        duration: None,
        formats: vec![
            fmt("hls-640", 640.0),
            fmt("hls-1280", 1280.0),
            fmt("hls-1280b", 1280.0),
        ],
        subtitles: Vec::new(),
        automatic: Vec::new(),
        language: None,
        direct: false,
        needs_js_runtime: false,
        page_titled: false,
        picked: Vec::new(),
    };
    let labels: Vec<String> = choices(&v, true)
        .into_iter()
        .map(|c| c.label)
        .filter(|l| !l.starts_with("Audio only"))
        .collect();
    assert_eq!(
        labels,
        ["MP4 1280 kbps", "MP4 640 kbps"],
        "best first, twins once"
    );
}

const SAMPLE: &str = r#"{
    "title": "A talk", "duration": 61.5,
    "formats": [
        {"format_id": "140", "ext": "m4a", "vcodec": "none", "acodec": "mp4a", "filesize": 1000000},
        {"format_id": "18", "ext": "mp4", "height": 360, "vcodec": "avc1", "acodec": "mp4a", "filesize": 5000000},
        {"format_id": "136", "ext": "mp4", "height": 720, "fps": 30, "vcodec": "avc1", "acodec": "none", "filesize": 20000000},
        {"format_id": "299", "ext": "mp4", "height": 1080, "fps": 60, "vcodec": "avc1", "acodec": "none", "filesize_approx": 60000000}
    ]}"#;

/// An HLS master playlist as yt-dlp reads it (checked with yt-dlp 2026.10.26): each variant's
/// bitrate and the duration, no size; sized as bitrate × duration. A live one stays unsized.
#[test]
fn hls_variants_are_sized_from_their_bitrate() {
    const HLS: &str = r#"{"title": "master", "duration": 600, "formats": [
        {"format_id": "800", "ext": "mp4", "height": 360, "tbr": 800.0, "protocol": "m3u8_native"},
        {"format_id": "2500", "ext": "mp4", "height": 720, "tbr": 2500.0, "protocol": "m3u8_native"}]}"#;
    let v = parse(HLS.as_bytes()).unwrap();
    let sizes: Vec<_> = choices(&v, true)
        .into_iter()
        .filter(|c| !c.label.starts_with("Audio only"))
        .map(|c| (c.label, c.size))
        .collect();
    assert_eq!(
        sizes,
        [
            ("720p MP4".to_owned(), Some(187_500_000)),
            ("360p MP4".to_owned(), Some(60_000_000))
        ]
    );
    let live = HLS.replace(r#""duration": 600, "#, "");
    let v = parse(live.as_bytes()).unwrap();
    assert!(v.formats.iter().all(|f| f.size.is_none()), "live: no size");
    // A size yt-dlp gives wins over the estimate.
    let given = HLS.replace(r#""tbr": 800.0"#, r#""tbr": 800.0, "filesize": 123"#);
    let v = parse(given.as_bytes()).unwrap();
    assert_eq!(v.formats[0].size, Some(123));
    // A plain file's size is its server's to say (#320), never estimated.
    let direct = HLS.replace(
        r#""duration": 600, "#,
        r#""duration": 600, "direct": true, "#,
    );
    assert!(parse(direct.as_bytes()).unwrap().needs_size());
    // Wikimedia Commons' extractor says `"direct": null`: a page like any other, not "no
    // video information".
    let commons = HLS.replacen(
        r#""duration": 600, "#,
        r#""duration": 600, "direct": null, "#,
        1,
    );
    let v = parse(commons.as_bytes()).expect("a direct of null");
    assert!(!v.direct);
    // …and an estimate below zero for a size: none.
    let odd = HLS.replacen(
        r#""tbr": 800.0"#,
        r#""tbr": 800.0, "filesize_approx": -79319"#,
        1,
    );
    let v = parse(odd.as_bytes()).expect("a size below zero");
    assert!(v.formats.iter().all(|f| f.size != Some(0)));
}

#[test]
fn sizes_past_a_u64_stay_the_most_one_holds() {
    let json = format!(
        r#"{{"title": "t", "duration": 10, "formats": [
            {{"format_id": "137", "ext": "mp4", "height": 1080, "vcodec": "avc1.640028",
              "acodec": "none", "filesize": {max}}},
            {{"format_id": "140", "ext": "m4a", "vcodec": "none", "acodec": "mp4a.40.2",
              "filesize": 10}}]}}"#,
        max = u64::MAX
    );
    let v = parse(json.as_bytes()).unwrap();
    let merged = choices(&v, true);
    assert_eq!(merged[0].height, Some(1080));
    assert_eq!(merged[0].size, Some(u64::MAX));
}

#[test]
fn choices_with_and_without_merging() {
    let v = parse(SAMPLE.as_bytes()).unwrap();
    assert_eq!(v.title, "A talk");
    let merged = choices(&v, true);
    let labels: Vec<&str> = merged.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(
        labels,
        [
            "1080p MP4 · H.264 · 60 fps",
            "720p MP4 · H.264 · 30 fps",
            "360p MP4 · H.264",
            "Audio only original M4A",
            "Audio only MP3 VBR",
            "Audio only MP3 320 kbps",
            "Audio only MP3 256 kbps",
            "Audio only MP3 192 kbps",
            "Audio only MP3 128 kbps",
            "Audio only OPUS",
            "Audio only FLAC",
        ]
    );
    // Opus from M4A is encoded (160 kbit/s); FLAC about 900 kbit/s (61.5 s).
    let opus = &merged[merged.len() - 2];
    assert_eq!((opus.selector.as_str(), opus.size), (OPUS, Some(1_230_000)));
    let flac = &merged[merged.len() - 1];
    assert_eq!((flac.selector.as_str(), flac.size), (FLAC, Some(6_918_750)));
    assert_eq!(merged[0].size, Some(61_000_000), "video + best audio");
    // MP3 (#32): converted from the best sound, sized from the duration (61.5 s).
    let mp3 = &merged[5];
    assert_eq!(
        (mp3.selector.as_str(), mp3.ext.as_str()),
        ("mp3:320", "mp3")
    );
    assert_eq!(mp3.size, Some(2_460_000));
    // Without ffmpeg only the format that has both survives, and no MP3 (it converts).
    let plain = choices(&v, false);
    let labels: Vec<&str> = plain.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(labels, ["360p MP4 · H.264", "Audio only original M4A"]);
    assert_eq!(
        plain[0].selector,
        "18/b[height=360][vcodec^=avc1]/b[height=360]"
    );
}

/// Live (#352): `CDM_LIVE_YTDLP=<yt-dlp> CDM_LIVE_PAGE=<video page> cargo test -p cdm-tools
/// live_look_up -- --ignored --nocapture`. A look-up given cookies; with a yt-dlp that fails
/// the way a signed-in session does (a wrapper forcing `web_embedded,tv_samsung,web` when it
/// sees `--cookies`), the second look-up, without them, lists the page's videos.
#[test]
#[ignore]
fn live_look_up_with_cookies() {
    let exe = std::path::PathBuf::from(std::env::var("CDM_LIVE_YTDLP").expect("CDM_LIVE_YTDLP"));
    let page = std::env::var("CDM_LIVE_PAGE").expect("CDM_LIVE_PAGE");
    let browser = proc::FromBrowser {
        cookies: Some("YSC=test".into()),
        ..Default::default()
    };
    let (mut args, _file) = browser.args(&page).unwrap();
    args.insert(0, "-J".to_owned());
    args.push("--no-playlist".to_owned());
    let out = proc::look_up(&exe, &args, &page, Duration::from_secs(120)).unwrap();
    let v = parse(&out.json).unwrap();
    let heights: std::collections::BTreeSet<u32> = v
        .formats
        .iter()
        .filter(|f| f.video)
        .filter_map(|f| f.height)
        .collect();
    println!(
        "without_cookies: {}, {} formats, video heights {heights:?}",
        out.without_cookies,
        v.formats.len()
    );
    assert!(!heights.is_empty(), "no video in {:?}", v.title);
}

/// #695: a plain file a server's program sends (`stream.php`), as yt-dlp's generic reader
/// answers for it: the format id is the type's subtype, the extension the address's. It gets
/// its file's type: the `file=` value's, else the type's; a real one stays.
#[test]
fn a_scripts_file_gets_its_real_type() {
    let answer = |url: &str, id: &str, vcodec: &str| {
        format!(
            r#"{{"title": "stream", "direct": true, "ext": "php", "url": "{url}",
            "format_id": "{id}", "vcodec": {vcodec}, "formats": [{{"format_id": "{id}",
            "ext": "php", "url": "{url}", "vcodec": {vcodec}, "protocol": "https"}}]}}"#
        )
    };
    let ext = |json: &[u8]| {
        let v: serde_json::Value = serde_json::from_slice(json).unwrap();
        (
            v["ext"].as_str().unwrap().to_owned(),
            v["formats"][0]["ext"].as_str().unwrap().to_owned(),
        )
    };
    let fixed = typed_scripts(
        answer(
            "https://u.test/stream.php?file=FL262-1E01-4.mp4&t=1",
            "mp4",
            "null",
        )
        .into_bytes(),
    );
    assert_eq!(ext(&fixed), ("mp4".into(), "mp4".into()));
    assert_eq!(parse(&fixed).unwrap().formats[0].ext, "mp4");
    // No file name in the address: the server's type, read as a sound's when it has no
    // picture (audio/mpeg is an MP3, video/mpeg an MPG).
    let fixed = typed_scripts(
        answer("https://u.test/remote_control.php?id=3", "webm", "null").into_bytes(),
    );
    assert_eq!(ext(&fixed), ("webm".into(), "webm".into()));
    let fixed = typed_scripts(answer("https://u.test/a.php", "mpeg", r#""none""#).into_bytes());
    assert_eq!(ext(&fixed).1, "mp3");
    // yt-dlp 2026.10 names it `f` and the subtype (its answer for the lab's /stream.php).
    let fixed =
        typed_scripts(answer("https://u.test/stream.php?id=1", "fmp4", "null").into_bytes());
    assert_eq!(ext(&fixed), ("mp4".into(), "mp4".into()));
    let fixed = typed_scripts(answer("https://u.test/a.php", "flac", r#""none""#).into_bytes());
    assert_eq!(ext(&fixed).1, "flac");
    // Nothing says what it is: as it came. A real extension is never touched.
    let unknown = answer("https://u.test/a.php", "x-unknown", "null").into_bytes();
    assert_eq!(typed_scripts(unknown.clone()), unknown);
    let real = br#"{"title": "t", "ext": "mp4", "formats": [{"format_id": "18", "ext": "mp4", "url": "https://u.test/v.php"}]}"#.to_vec();
    assert_eq!(typed_scripts(real.clone()), real);
    assert_eq!(typed_scripts(b"not json".to_vec()), b"not json".to_vec());
    // A program's type is never one: application/x-msdownload stays as it came.
    let program = answer(
        "https://u.test/a.php?file=setup.exe",
        "x-msdownload",
        "null",
    )
    .into_bytes();
    assert_eq!(typed_scripts(program.clone()), program);
}

#[test]
fn a_scripts_video_with_non_mime_format_id_gets_its_real_type() {
    let with_video_ext = br#"{
        "title": "clip",
        "ext": "php",
        "format_id": "720p",
        "video_ext": "mp4",
        "url": "https://u.test/remote_control.php?id=3",
        "formats": [{"format_id": "720p", "ext": "php", "video_ext": "mp4", "url": "https://u.test/remote_control.php?id=3"}],
        "requested_downloads": [{"format_id": "720p", "ext": "php", "video_ext": "mp4", "url": "https://u.test/remote_control.php?id=3"}]
    }"#;
    let fixed: serde_json::Value =
        serde_json::from_slice(&typed_scripts(with_video_ext.to_vec())).unwrap();
    assert_eq!(fixed["ext"], "mp4");
    assert_eq!(fixed["formats"][0]["ext"], "mp4");
    assert_eq!(fixed["requested_downloads"][0]["ext"], "mp4");

    let with_hls = br#"{"title": "live", "ext": "php", "format_id": "0", "protocol": "m3u8_native", "url": "https://u.test/play.php?id=1"}"#;
    let fixed: serde_json::Value =
        serde_json::from_slice(&typed_scripts(with_hls.to_vec())).unwrap();
    assert_eq!(fixed["ext"], "mp4");

    let with_vp9 = br#"{"title": "v", "ext": "php", "format_id": "hd", "vcodec": "vp9", "url": "https://u.test/play.php"}"#;
    let fixed: serde_json::Value =
        serde_json::from_slice(&typed_scripts(with_vp9.to_vec())).unwrap();
    assert_eq!(fixed["ext"], "webm");

    let audio_only = br#"{"title": "a", "ext": "php", "format_id": "0", "vcodec": "none", "acodec": "mp4a.40.2", "url": "https://u.test/play.php"}"#;
    let fixed: serde_json::Value =
        serde_json::from_slice(&typed_scripts(audio_only.to_vec())).unwrap();
    assert_eq!(fixed["ext"], "m4a");

    let with_height = br#"{"title": "v", "ext": "php", "format_id": "720p", "height": 720, "url": "https://u.test/play.php"}"#;
    let fixed: serde_json::Value =
        serde_json::from_slice(&typed_scripts(with_height.to_vec())).unwrap();
    assert_eq!(fixed["ext"], "mp4");
}

/// #320: yt-dlp's answer for a plain file (real output, 2026.10.26) says `direct` and no size.
#[test]
fn a_direct_file_takes_the_size_the_server_said() {
    let json = r#"{"title": "clip", "direct": true, "ext": "mp4", "formats": [
        {"format_id": "mp4", "ext": "mp4", "vcodec": null, "acodec": null}]}"#;
    let mut v = parse(json.as_bytes()).unwrap();
    assert!(v.needs_size());
    assert_eq!(choices(&v, true)[0].size, None);
    v.set_size(430_019_588);
    assert!(!v.needs_size());
    assert_eq!(choices(&v, true)[0].size, Some(430_019_588));
    // A page's video: no such look (its sizes are the site's to say, or estimated).
    let page = r#"{"title": "t", "formats": [{"format_id": "18", "ext": "mp4"}]}"#;
    assert!(!parse(page.as_bytes()).unwrap().needs_size());
    // A file whose size yt-dlp said keeps it.
    let sized =
        r#"{"title": "t", "direct": true, "formats": [{"format_id": "mp4", "filesize": 9}]}"#;
    assert!(!parse(sized.as_bytes()).unwrap().needs_size());
}

/// #2199: an Instagram reel's formats (yt-dlp's shape, addresses made up): plain files with
/// no size, whose servers are asked, with the headers yt-dlp sends; a stream's and a sized
/// one's are not.
#[test]
fn plain_files_without_a_size_are_asked_of_their_servers() {
    let json = r#"{"title": "reel", "duration": 12.5, "formats": [
        {"format_id": "8", "ext": "mp4", "height": 1280, "width": 720, "vcodec": "avc1",
         "acodec": "mp4a", "protocol": "https", "url": "https://cdn.test/v/8.mp4?sig=1",
         "http_headers": {"User-Agent": "Mozilla/5.0", "Referer": "https://site.test/"}},
        {"format_id": "hls-1", "ext": "mp4", "height": 720, "vcodec": "avc1",
         "acodec": "mp4a", "protocol": "m3u8_native", "url": "https://cdn.test/v.m3u8"},
        {"format_id": "9", "ext": "mp4", "height": 640, "vcodec": "avc1", "acodec": "mp4a",
         "protocol": "https", "url": "https://cdn.test/v/9.mp4", "filesize": 1000},
        {"format_id": "10", "ext": "mp4", "height": 480, "vcodec": "avc1",
         "acodec": "mp4a", "url": "ftp://cdn.test/v/10.mp4"}]}"#;
    let mut v = parse(json.as_bytes()).unwrap();
    let asks = v.sizes_to_ask();
    assert_eq!(asks.len(), 1, "{asks:?}");
    let (index, address, headers) = &asks[0];
    assert_eq!(v.formats[*index].id, "8");
    assert_eq!(address, "https://cdn.test/v/8.mp4?sig=1");
    assert!(headers.contains(&("Referer".into(), "https://site.test/".into())));
    assert_eq!(v.formats[*index].size, None);
    v.set_format_size(*index, 2_345_678);
    assert!(v.sizes_to_ask().is_empty());
    let f = &v.formats[*index];
    assert_eq!((f.size, f.approx), (Some(2_345_678), false));
}

/// #1458: yt-dlp's answer for a plain file whose server sends it as
/// `application/octet-stream` (real output, 2026.08.19, trimmed: a short video site's
/// address): no `formats` list, the one file described by the answer itself. That file is
/// offered (its MP4, the size its server says, MP3 from it with ffmpeg), downloaded by its
/// own format id.
#[test]
fn a_file_yt_dlp_lists_as_the_answer_itself_is_offered() {
    let json = r#"{"id": "BMjAy_b_B5b72", "title": "BMjAy_b_B5b72", "timestamp": null,
        "direct": true, "url": "https://cdn.test/upic/v/BMjAy_b_B5b72.mp4?tag=1-1795051555-s-0",
        "ext": "mp4", "webpage_url": "https://cdn.test/upic/v/BMjAy_b_B5b72.mp4?tag=1-1795051555-s-0",
        "extractor": "generic", "extractor_key": "Generic", "playlist": null,
        "protocol": "https", "video_ext": "mp4", "audio_ext": "none", "vbr": null, "abr": null,
        "tbr": null, "resolution": null, "dynamic_range": "SDR", "aspect_ratio": null,
        "filesize_approx": null, "format_id": "0", "format": "0 - unknown", "_type": "video"}"#;
    let mut v = parse(json.as_bytes()).unwrap();
    assert_eq!(v.formats.len(), 1);
    let f = &v.formats[0];
    assert_eq!((f.id.as_str(), f.ext.as_str()), ("0", "mp4"));
    assert!(f.video && f.audio, "codecs unknown: a video with its sound");
    assert!(v.needs_size());
    v.set_size(4_870_897);
    for merge in [false, true] {
        let c = choices(&v, merge);
        assert_eq!(
            (c[0].label.as_str(), c[0].selector.as_str(), c[0].size),
            ("MP4", "0", Some(4_870_897))
        );
    }
    // A listed format still comes from the list, never from the answer's own fields (the
    // chosen format's, which yt-dlp copies there).
    let listed = r#"{"title": "t", "url": "https://cdn.test/a.mp4", "format_id": "x",
        "formats": [{"format_id": "18", "ext": "mp4"}]}"#;
    let v = parse(listed.as_bytes()).unwrap();
    assert_eq!(
        v.formats.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(),
        ["18"]
    );
    // An answer with neither (a list's, an extractor's empty one): no format, as before.
    let none = parse(br#"{"title": "t", "formats": []}"#).unwrap();
    assert!(none.formats.is_empty());
    assert!(parse(br#"{"title": "t"}"#).unwrap().formats.is_empty());
}

/// #351: what yt-dlp lists on YouTube with no JavaScript runtime (real output, 2026.10.26):
/// video-only streams and sound, nothing carrying both. Without ffmpeg only the sound is
/// offered, and the window has to say that ffmpeg brings the qualities.
#[test]
fn only_the_sound_without_ffmpeg_and_a_muxed_format() {
    let json = r#"{"title": "T", "formats": [
        {"format_id": "sb0", "ext": "mhtml", "vcodec": "none", "acodec": "none"},
        {"format_id": "140-0", "ext": "m4a", "vcodec": "none", "acodec": "mp4a.40.2", "filesize": 900},
        {"format_id": "312", "ext": "mp4", "height": 1080, "vcodec": "avc1.64002A", "acodec": "none", "filesize": 9000},
        {"format_id": "230", "ext": "mp4", "height": 360, "vcodec": "avc1.4D401E", "acodec": "none", "filesize": 1000}]}"#;
    let v = parse(json.as_bytes()).unwrap();
    let without: Vec<String> = choices(&v, false).into_iter().map(|c| c.label).collect();
    assert_eq!(without, ["Audio only original M4A"]);
    assert!(needs_merging(&v));
    let with: Vec<String> = choices(&v, true).into_iter().map(|c| c.label).collect();
    assert_eq!(&with[..2], ["1080p MP4 · H.264", "360p MP4 · H.264"]);
    // A format carrying both, as good as any video: nothing more to get from merging.
    let muxed = r#"{"title": "T", "formats": [
        {"format_id": "18", "ext": "mp4", "height": 360, "vcodec": "avc1", "acodec": "mp4a"},
        {"format_id": "230", "ext": "mp4", "height": 360, "vcodec": "avc1", "acodec": "none"}]}"#;
    assert!(!needs_merging(&parse(muxed.as_bytes()).unwrap()));
    // Sound alone: nothing to merge.
    let sound = r#"{"title": "T", "formats": [
        {"format_id": "140", "ext": "m4a", "vcodec": "none", "acodec": "mp4a"}]}"#;
    assert!(!needs_merging(&parse(sound.as_bytes()).unwrap()));
}

/// #569: YouTube on a Mac with neither ffmpeg nor a JavaScript runtime: its sound as HLS
/// streams (the larger) and as a file. Without ffmpeg the file is the choice, and yt-dlp is
/// asked for a file first; with ffmpeg the best, HLS or not (ffmpeg makes it a proper file).
#[test]
fn without_ffmpeg_a_sound_that_comes_as_a_file() {
    let json = r#"{"title": "T", "formats": [
        {"format_id": "233", "ext": "mp4", "vcodec": "none", "acodec": "mp4a.40.2", "protocol": "m3u8_native", "filesize_approx": 2000},
        {"format_id": "140", "ext": "m4a", "vcodec": "none", "acodec": "mp4a.40.2", "protocol": "https", "filesize": 900}]}"#;
    let v = parse(json.as_bytes()).unwrap();
    assert!(v.formats[0].hls && !v.formats[1].hls);
    let without = choices(&v, false);
    assert_eq!(without[0].label, "Audio only original M4A");
    assert_eq!(without[0].size, Some(900));
    assert_eq!(choices(&v, true)[0].size, Some(2000));
    assert_eq!(without_remuxing("ba"), "ba[protocol!*=m3u8]/ba");
    assert_eq!(
        without_remuxing("b[height=360]"),
        "b[height=360][protocol!*=m3u8]/b[height=360]"
    );
    assert_eq!(
        without_remuxing("bv*[height=720]+ba/b[height=720]"),
        "bv*[height=720]+ba/b[height=720][protocol!*=m3u8]/b[height=720]"
    );
    // A format by its ID, and one already choosing its way, as they are.
    assert_eq!(without_remuxing("hls-1280"), "hls-1280");
    assert_eq!(without_remuxing("18"), "18");
    assert_eq!(without_remuxing("ba[protocol=https]"), "ba[protocol=https]");
    // Only HLS sound: still offered (it is saved for what it is, video.rs).
    let hls_only = r#"{"title": "T", "formats": [
        {"format_id": "233", "ext": "mp4", "vcodec": "none", "acodec": "mp4a.40.2", "protocol": "m3u8_native"}]}"#;
    let only = choices(&parse(hls_only.as_bytes()).unwrap(), false);
    assert_eq!(only[0].selector, "233/ba");
}

/// #70: what each audio choice converts to; the original and videos convert nothing.
#[test]
fn audio_conversions() {
    let c = |s: &str| audio_conversion(s).map(|a| (a.format, a.quality));
    assert_eq!(c("mp3:320"), Some(("mp3", Some("320K".into()))));
    assert_eq!(c(OPUS), Some(("opus", None)));
    assert_eq!(c(FLAC), Some(("flac", None)));
    assert_eq!(c("ba"), None);
    assert_eq!(c("bv*[height=720]+ba/b[height=720]"), None);
    assert_eq!(c("opus:x"), None);
    let flac = Choice {
        label: "x".into(),
        selector: FLAC.into(),
        ext: "flac".into(),
        ..Default::default()
    };
    assert!(is_audio(&flac));
}

#[test]
fn mp3_selectors_are_the_offered_ones_only() {
    assert_eq!(mp3_quality("mp3:0").as_deref(), Some("0"));
    assert_eq!(mp3_quality("mp3:192").as_deref(), Some("192K"));
    for other in [
        "mp3:64",
        "mp3:",
        "mp3:-1",
        "mp3:320; rm",
        "mp3:+192",
        "mp3:0320",
        "mp3:000",
        "mp3: 192",
        "MP3:192",
        "ba",
        "b[height=360]",
    ] {
        assert_eq!(mp3_quality(other), None, "{other}");
    }
}

#[test]
fn plain_files_without_codec_or_resolution() {
    let json = r#"{"title": "Bunny", "formats": [
        {"format_id": "ogv", "ext": "ogv", "filesize": 100},
        {"format_id": "mp4", "ext": "mp4", "filesize": 200}]}"#;
    let v = parse(json.as_bytes()).unwrap();
    let c = choices(&v, false);
    let labels: Vec<&str> = c.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(labels, ["OGV", "MP4"]);
    assert_eq!(c[1].selector, "mp4");
}

#[test]
fn audio_without_codec_info_is_not_a_video_choice() {
    let json = r#"{"title": "T", "formats": [
        {"format_id": "773", "ext": "m4a", "filesize": 100},
        {"format_id": "140", "ext": "m4a", "vcodec": "none", "acodec": "mp4a", "filesize": 90},
        {"format_id": "18", "ext": "mp4", "height": 360, "vcodec": "avc1", "acodec": "mp4a", "filesize": 500}]}"#;
    let v = parse(json.as_bytes()).unwrap();
    let labels: Vec<String> = choices(&v, false).into_iter().map(|c| c.label).collect();
    assert_eq!(labels, ["360p MP4 · H.264", "Audio only original M4A"]);
}

/// A page's subtitles (#68), as yt-dlp -J lists them: the uploader's by name, the chat
/// replay left out; of the automatic ones only the spoken language's and the translations
/// into the interface language and English, and none the uploader already has.
#[test]
fn subtitle_languages_worth_offering() {
    let json = r#"{"title": "T", "language": "en", "formats": [],
        "subtitles": {
            "live_chat": [{"ext": "json"}],
            "fr": [{"ext": "vtt", "name": "French"}, {"ext": "srt", "name": "French"}],
            "de": [{"ext": "vtt"}],
            "empty": []
        },
        "automatic_captions": {
            "en-orig": [{"ext": "vtt", "name": "English (Original)"}],
            "en": [{"ext": "vtt", "name": "English"}],
            "fr": [{"ext": "vtt", "name": "French"}],
            "ar": [{"ext": "vtt", "name": "Arabic"}],
            "ja": [{"ext": "vtt", "name": "Japanese"}],
            "zu": [{"ext": "vtt", "name": "Zulu"}]
        }}"#;
    let v = parse(json.as_bytes()).unwrap();
    let names: Vec<&str> = v.subtitles.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["de", "French"], "by name; no name: the code");
    assert_eq!(v.language.as_deref(), Some("en"));
    let offered: Vec<(String, bool)> = sub_choices(&v, "ar")
        .into_iter()
        .map(|c| (c.code, c.automatic))
        .collect();
    let want: Vec<(String, bool)> = [
        ("de", false),
        ("fr", false),
        ("ar", true),
        ("en", true),
        ("en-orig", true),
    ]
    .iter()
    .map(|(c, a)| (c.to_string(), *a))
    .collect();
    assert_eq!(offered, want);
    // A page without any: nothing to offer.
    let none = parse(br#"{"title": "T", "formats": []}"#).unwrap();
    assert!(sub_choices(&none, "en").is_empty());
}

#[test]
fn junk_is_not_a_video() {
    assert!(parse(b"not json").is_none());
}

/// A page like Bilibili's: every picture and every sound its own format, none with both,
/// each height in several codecs (#1240: `video-get` asked for `b`, a file with both, and
/// yt-dlp said "Requested format is not available").
const BILIBILI: &str = r#"{"title": "A video", "duration": 300, "formats": [
    {"format_id": "30280", "ext": "m4a", "vcodec": "none", "acodec": "mp4a.40.2", "tbr": 320, "filesize": 12000000},
    {"format_id": "30232", "ext": "m4a", "vcodec": "none", "acodec": "mp4a.40.2", "tbr": 128, "filesize": 4800000},
    {"format_id": "30216", "ext": "m4a", "vcodec": "none", "acodec": "mp4a.40.2", "tbr": 64, "filesize": 2400000},
    {"format_id": "100026", "ext": "mp4", "height": 1080, "fps": 30, "vcodec": "av01.0.08M.08", "acodec": "none", "filesize": 60000000},
    {"format_id": "30077", "ext": "mp4", "height": 1080, "fps": 30, "vcodec": "hev1.1.6.L150.90", "acodec": "none", "filesize": 70000000},
    {"format_id": "30080", "ext": "mp4", "height": 1080, "fps": 30, "vcodec": "avc1.640032", "acodec": "none", "filesize": 90000000},
    {"format_id": "30064", "ext": "mp4", "height": 720, "fps": 30, "vcodec": "avc1.640028", "acodec": "none", "filesize": 50000000},
    {"format_id": "30032", "ext": "mp4", "height": 480, "fps": 30, "vcodec": "avc1.64001F", "acodec": "none", "filesize": 25000000},
    {"format_id": "30016", "ext": "mp4", "height": 360, "fps": 30, "vcodec": "avc1.64001E", "acodec": "none", "filesize": 15000000}]}"#;

/// #1240: with nothing asked, the window's first choice: the best picture merged with the
/// best sound, never a file with both that the page doesn't have.
#[test]
fn the_best_of_separate_pictures_and_sounds() {
    let v = parse(BILIBILI.as_bytes()).unwrap();
    let c = choices(&v, true);
    let p = pick(&c, None).unwrap();
    assert_eq!((p.index, p.instead_of), (0, None));
    assert_eq!(p.choice.height, Some(1080));
    assert_eq!(p.choice.codec.as_deref(), Some("AV1"));
    assert_eq!(
        p.choice.selector,
        "100026+30280/bv*[height=1080][vcodec^=av01]+ba/bv*[height=1080]+ba/b[height=1080]"
    );
    assert_eq!(p.choice.ext, "mp4");
    assert_eq!(p.choice.size, Some(60_000_000 + 12_000_000));
    // A height it has: its best line.
    let p = pick(&c, Some(720)).unwrap();
    assert_eq!(p.instead_of, None);
    assert_eq!(
        p.choice.selector,
        "30064+30280/bv*[height=720][vcodec^=avc1]+ba/bv*[height=720]+ba/b[height=720]"
    );
}

/// #1240: a height the page doesn't offer: the nearest below it, said; below every one, the
/// nearest above.
#[test]
fn a_height_not_offered_takes_the_nearest_below() {
    let v = parse(BILIBILI.as_bytes()).unwrap();
    let c = choices(&v, true);
    let p = pick(&c, Some(4320)).unwrap();
    assert_eq!(p.instead_of, Some(4320));
    assert_eq!((p.index, p.choice.height), (0, Some(1080)));
    assert_eq!(p.choice.codec.as_deref(), Some("AV1"));
    let p = pick(&c, Some(600)).unwrap();
    assert_eq!((p.choice.height, p.instead_of), (Some(480), Some(600)));
    assert!(p.choice.selector.starts_with("30032+30280/"));
    let p = pick(&c, Some(144)).unwrap();
    assert_eq!((p.choice.height, p.instead_of), (Some(360), Some(144)));
    // Nothing listed: nothing picked.
    assert_eq!(pick(&[], None), None);
    assert_eq!(pick(&[], Some(720)), None);
}

/// #1240: without ffmpeg such a page has no video to give with its sound: only the sound
/// is listed, and a height finds nothing.
#[test]
fn separate_pictures_need_ffmpeg() {
    let v = parse(BILIBILI.as_bytes()).unwrap();
    assert!(needs_merging(&v));
    let c = choices(&v, false);
    assert!(is_audio(pick(&c, None).unwrap().choice));
    assert_eq!(pick(&c, Some(1080)), None);
}

/// `page`'s yt-dlp answer with only the formats `keep` keeps.
fn only(page: &str, keep: impl Fn(&serde_json::Value) -> bool) -> Video {
    let mut v: serde_json::Value = serde_json::from_str(page).unwrap();
    let formats: Vec<serde_json::Value> = v["formats"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| keep(f))
        .cloned()
        .collect();
    v["formats"] = serde_json::Value::Array(formats);
    parse(&serde_json::to_vec(&v).unwrap()).unwrap()
}

/// The codec yt-dlp names for a format's picture or sound (`""` when it says none).
fn codec<'a>(f: &'a serde_json::Value, key: &str) -> &'a str {
    f[key].as_str().unwrap_or("")
}

/// #1439: YouTube's answers (yt-dlp 2026.08.19): after the best (AV1), the tallest H.264
/// picture with the AAC sound, the very formats yt-dlp is asked for, sized from their bytes,
/// then, should the page no longer offer them, the nearest H.264 and AAC at or below that
/// height. The same in the HDR video: its H.264 is SDR, and its AAC is the sound, not the
/// quieter DRC copy.
#[test]
fn the_most_compatible_is_h264_with_aac() {
    let v = parse(PORTRAIT.as_bytes()).unwrap();
    let c = choices(&v, true);
    assert_eq!(c[0].label, "3840p MP4 · AV1 · 60 fps");
    let m = &c[1];
    assert!(is_compatible(m));
    assert_eq!(m.label, "Most compatible (H.264 + AAC) · 1920p");
    assert_eq!(
        m.selector,
        "299+140/bv[vcodec^=avc][height<=1920]+ba[acodec^=mp4a]\
         /b[vcodec^=avc][acodec^=mp4a][height<=1920]"
    );
    assert_eq!(m.size, Some(117_587_291 + 2_934_637));
    assert!(!m.approx);
    assert_eq!(
        (m.height, m.fps, m.codec.as_deref(), m.range.as_deref()),
        (Some(1920), Some(60), Some("H.264"), None)
    );
    assert_eq!(m.ext, "mp4");
    assert!(!is_audio(m) && holds_subtitles(m));
    assert_eq!(c.iter().filter(|c| is_compatible(c)).count(), 1);
    // Its formats are an H.264 picture and AAC sound, as yt-dlp lists them.
    let raw: serde_json::Value = serde_json::from_str(PORTRAIT).unwrap();
    let format = |id: &str| {
        raw["formats"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["format_id"] == id)
            .unwrap()
            .clone()
    };
    assert!(codec(&format("299"), "vcodec").starts_with("avc1."));
    assert_eq!(codec(&format("299"), "acodec"), "none");
    assert!(codec(&format("140"), "acodec").starts_with("mp4a."));

    let v = parse(HDR.as_bytes()).unwrap();
    let c = choices(&v, true);
    assert_eq!(c[0].codec.as_deref(), Some("AV1"));
    assert_eq!(c[1].label, "Most compatible (H.264 + AAC) · 1080p");
    assert!(c[1].selector.starts_with("299+140/"), "{}", c[1].selector);
    assert_eq!(c[1].size, Some(57_607_872 + 1_640_706));

    // Without ffmpeg YouTube has no file of both: no such line.
    assert!(!choices(&v, false).iter().any(is_compatible));
}

/// #1439: a page without an H.264 picture, or without AAC sound, has no most compatible line:
/// nothing is converted.
#[test]
fn no_h264_with_aac_no_most_compatible() {
    let h264 = |f: &serde_json::Value| codec(f, "vcodec").starts_with("avc");
    let aac = |f: &serde_json::Value| codec(f, "acodec").starts_with("mp4a");
    for page in [PORTRAIT, HDR] {
        // AV1 and VP9 with Opus only.
        let v = only(page, |f| !h264(f) && !aac(f));
        let c = choices(&v, true);
        assert!(c.iter().any(|c| c.height.is_some()), "videos are listed");
        assert!(!c.iter().any(is_compatible));
        // H.264 with Opus only; AAC with AV1 and VP9 only.
        assert!(
            !choices(&only(page, |f| !aac(f)), true)
                .iter()
                .any(is_compatible)
        );
        assert!(
            !choices(&only(page, |f| !h264(f)), true)
                .iter()
                .any(is_compatible)
        );
    }
    // An HDR H.264 picture isn't one, nor Dolby Vision's on H.264.
    let json = r#"{"title": "T", "formats": [
        {"format_id": "a", "ext": "m4a", "vcodec": "none", "acodec": "mp4a.40.2", "filesize": 10},
        {"format_id": "h", "ext": "mp4", "height": 1080, "vcodec": "avc1.640028", "acodec": "none", "dynamic_range": "HDR10", "filesize": 100},
        {"format_id": "d", "ext": "mp4", "height": 1080, "vcodec": "dva1.10.09", "acodec": "none", "filesize": 100}]}"#;
    assert!(
        !choices(&parse(json.as_bytes()).unwrap(), true)
            .iter()
            .any(is_compatible)
    );
}

/// #1439: a file of both, H.264 and AAC in an MP4 (a stream's variants, YouTube's 360p), is
/// one with or without ffmpeg; one in another container only once ffmpeg makes it an MP4.
#[test]
fn the_most_compatible_file_of_both() {
    let json = r#"{"title": "T", "formats": [
        {"format_id": "hls-720", "ext": "mp4", "height": 720, "vcodec": "avc1.4D401F", "acodec": "mp4a.40.2", "protocol": "m3u8_native", "tbr": 2500},
        {"format_id": "flv-1080", "ext": "flv", "height": 1080, "vcodec": "avc1.640028", "acodec": "mp4a.40.2", "filesize": 900},
        {"format_id": "av1-1080", "ext": "mp4", "height": 1080, "vcodec": "av01.0.08M.08", "acodec": "opus", "filesize": 800}]}"#;
    let v = parse(json.as_bytes()).unwrap();
    let with = choices(&v, true);
    let m = with.iter().find(|c| is_compatible(c)).unwrap();
    assert_eq!(m.label, "Most compatible (H.264 + AAC) · 1080p");
    assert!(m.selector.starts_with("flv-1080/"), "{}", m.selector);
    let without = choices(&v, false);
    let m = without.iter().find(|c| is_compatible(c)).unwrap();
    assert_eq!(m.label, "Most compatible (H.264 + AAC) · 720p");
    assert_eq!(
        m.selector,
        "hls-720/b[vcodec^=avc][acodec^=mp4a][height<=720]"
    );
    assert_eq!(m.ext, "mp4");
}

/// #1439: YouTube's surround AAC (258, 5.1) is the best sound of some videos (Big Buck
/// Bunny's, live 2026-11-18); the most compatible takes the stereo one (140), which every
/// player takes.
#[test]
fn the_most_compatible_sound_is_stereo() {
    let page = r#"{"title": "T", "formats": [
        {"format_id": "140", "ext": "m4a", "vcodec": "none", "acodec": "mp4a.40.2", "audio_channels": 2, "quality": 3, "filesize": 10},
        {"format_id": "258", "ext": "m4a", "vcodec": "none", "acodec": "mp4a.40.2", "audio_channels": 6, "quality": 3, "filesize": 30},
        {"format_id": "401", "ext": "mp4", "height": 2160, "vcodec": "av01.0.13M.08", "acodec": "none", "filesize": 300},
        {"format_id": "299", "ext": "mp4", "height": 1080, "vcodec": "avc1.64002a", "acodec": "none", "filesize": 100}]}"#;
    let c = choices(&parse(page.as_bytes()).unwrap(), true);
    assert!(c[0].selector.starts_with("401+258/"), "{}", c[0].selector);
    assert!(c[1].selector.starts_with("299+140/"), "{}", c[1].selector);
    assert_eq!(c[1].size, Some(110));
    // Only surround: that one.
    let surround = page.replace(r#""audio_channels": 2"#, r#""audio_channels": 6"#);
    let c = choices(&parse(surround.as_bytes()).unwrap(), true);
    assert!(is_compatible(&c[1]) && c[1].selector.starts_with("299+258/"));
}

/// #1439: a page whose best is H.264 with AAC already has no second line for it; the command
/// line's `-q compatible` takes the best then.
#[test]
fn the_most_compatible_is_not_listed_twice() {
    let page = r#"{"title": "T", "formats": [
        {"format_id": "140", "ext": "m4a", "vcodec": "none", "acodec": "mp4a.40.2", "filesize": 10},
        {"format_id": "137", "ext": "mp4", "height": 1080, "vcodec": "avc1.640028", "acodec": "none", "filesize": 100},
        {"format_id": "136", "ext": "mp4", "height": 720, "vcodec": "avc1.4d401f", "acodec": "none", "filesize": 50}]}"#;
    let v = parse(page.as_bytes()).unwrap();
    let c = choices(&v, true);
    assert!(!c.iter().any(is_compatible));
    assert!(c[0].selector.starts_with("137+140/"));
}

/// #1439: the most compatible line is never a height's pick: `-q 1080` and the window's
/// default take the video lines as before.
#[test]
fn a_height_never_picks_the_most_compatible() {
    let v = parse(HDR.as_bytes()).unwrap();
    let c = choices(&v, true);
    assert_eq!(pick(&c, None).unwrap().index, 0);
    let p = pick(&c, Some(1080)).unwrap();
    assert!(!is_compatible(p.choice));
    assert_eq!(p.choice.height, Some(1080));
    assert_eq!(p.instead_of, None);
}

/// #1439: the selector for every video of a playlist, and a choice's nearest.
#[test]
fn the_most_compatible_selector() {
    assert_eq!(
        compatible_selector(true, None),
        "bv[vcodec^=avc]+ba[acodec^=mp4a]/b[vcodec^=avc][acodec^=mp4a]"
    );
    assert_eq!(
        compatible_selector(false, Some(720)),
        "b[vcodec^=avc][acodec^=mp4a][height<=720]"
    );
    // A choice that names no exact height isn't moved to another one (video.rs, #94).
    assert!(!compatible_selector(true, Some(1080)).contains("[height="));
}
/// #1961: a YouTube video with dubbed tracks (yt-dlp 2026.08: each sound format once per
/// language, `251-0`…, the original's `language_preference` 10), cut down.
const DUBBED: &str = r#"{"title": "T", "duration": 272, "language": "en", "formats": [
    {"format_id": "251-0", "ext": "webm", "vcodec": "none", "acodec": "opus", "language": "fr", "language_preference": -1, "filesize": 4537616, "tbr": 133},
    {"format_id": "251-1", "ext": "webm", "vcodec": "none", "acodec": "opus", "language": "de", "language_preference": -1, "filesize": 4674698, "tbr": 137},
    {"format_id": "251-7", "ext": "webm", "vcodec": "none", "acodec": "opus", "language": "en", "language_preference": 10, "filesize": 4235275, "tbr": 124},
    {"format_id": "140-0", "ext": "m4a", "vcodec": "none", "acodec": "mp4a.40.2", "language": "de", "language_preference": -1, "filesize": 4406590},
    {"format_id": "140-2", "ext": "m4a", "vcodec": "none", "acodec": "mp4a.40.2", "language": "fr", "language_preference": -1, "filesize": 4406590},
    {"format_id": "140-7", "ext": "m4a", "vcodec": "none", "acodec": "mp4a.40.2", "language": "en", "language_preference": 10, "filesize": 4406215},
    {"format_id": "233-1", "ext": "mp4", "vcodec": "none", "acodec": null, "language": "de\"]/b", "protocol": "m3u8_native"},
    {"format_id": "18", "ext": "mp4", "height": 360, "vcodec": "avc1.42001E", "acodec": "mp4a.40.2", "language": "en", "filesize": 9000000},
    {"format_id": "399", "ext": "mp4", "height": 1080, "fps": 30, "vcodec": "av01.0.08M.08", "acodec": "none", "filesize": 40000000},
    {"format_id": "137", "ext": "mp4", "height": 1080, "fps": 30, "vcodec": "avc1.640028", "acodec": "none", "filesize": 60000000}]}"#;

#[test]
fn a_videos_sound_languages_the_original_first() {
    let v = parse(DUBBED.as_bytes()).unwrap();
    let langs = sound_languages(&v);
    let codes: Vec<(&str, bool)> = langs
        .iter()
        .map(|l| (l.code.as_str(), l.original))
        .collect();
    // A language a selector can't name is none (the HLS one's here).
    assert_eq!(codes, [("en", true), ("de", false), ("fr", false)]);
    assert_eq!(pick_language(&langs, "DE").map(|l| &*l.code), Some("de"));
    assert_eq!(pick_language(&langs, "fr-CA").map(|l| &*l.code), Some("fr"));
    assert_eq!(pick_language(&langs, "ja"), None);
    // One language: nothing to choose, the choices as before.
    let one = parse(PORTRAIT.as_bytes()).unwrap();
    assert!(sound_languages(&one).is_empty());
    assert_eq!(choices_in(&one, true, Some("de")), choices(&one, true));
    assert!(choices(&one, true).iter().all(|c| c.language.is_none()));
}

/// #1961: a page that doesn't say its language (an HLS stream's sounds, as yt-dlp's generic
/// reader lists them): the original is the one yt-dlp picks by default (`DEFAULT=YES`).
#[test]
fn the_original_of_a_stream_is_yt_dlps_pick() {
    let page = |picked: &str| {
        format!(
            r#"{{"title": "T", "duration": 20, "format_id": "{picked}", "formats": [
            {{"format_id": "hls-group_aud-audio_2", "ext": "mp4", "vcodec": "none", "language": "de", "protocol": "m3u8_native"}},
            {{"format_id": "hls-group_aud-audio_1", "ext": "mp4", "vcodec": "none", "language": "en", "protocol": "m3u8_native"}},
            {{"format_id": "hls-764", "ext": "mp4", "height": 360, "vcodec": "avc1.64001e", "acodec": "none", "protocol": "m3u8_native"}}]}}"#
        )
    };
    let langs = |picked: &str| -> Vec<(String, bool)> {
        sound_languages(&parse(page(picked).as_bytes()).unwrap())
            .into_iter()
            .map(|l| (l.code, l.original))
            .collect()
    };
    assert_eq!(
        langs("hls-764+hls-group_aud-audio_1"),
        [("en".to_owned(), true), ("de".to_owned(), false)]
    );
    assert_eq!(
        langs("hls-764+hls-group_aud-audio_2"),
        [("de".to_owned(), true), ("en".to_owned(), false)]
    );
    // Nothing says which: none marked, by code.
    assert_eq!(
        langs("hls-764"),
        [("de".to_owned(), false), ("en".to_owned(), false)]
    );
}

#[test]
fn the_choices_in_a_dubbed_language_take_its_sound() {
    let v = parse(DUBBED.as_bytes()).unwrap();
    let de = choices_in(&v, true, Some("de"));
    assert!(de.iter().all(|c| c.language.as_deref() == Some("de")));
    let by = |label: &str| {
        de.iter()
            .find(|c| c.label == label)
            .unwrap_or_else(|| panic!("{label}"))
    };
    // The picture with that language's best sound, sized with it; should the page no longer
    // offer them, the nearest in that language, else the original's.
    let av1 = by("1080p MP4 · AV1 · 30 fps");
    assert_eq!(
        av1.selector,
        "399+251-1/bv*[height=1080][vcodec^=av01]+ba[language=de]/bv*[height=1080][vcodec^=av01]+ba/bv*[height=1080]+ba[language=de]/bv*[height=1080]+ba/b[height=1080]"
    );
    assert_eq!(av1.size, Some(40000000 + 4674698));
    // The 360p that carries the English sound isn't a German line.
    assert!(!de.iter().any(|c| c.height == Some(360)));
    let compatible = de.iter().find(|c| is_compatible(c)).unwrap();
    assert!(
        compatible
            .selector
            .starts_with("137+140-0/bv[vcodec^=avc][height<=1080]+ba[language=de][acodec^=mp4a]/"),
        "{}",
        compatible.selector
    );
    assert_eq!(
        by("Audio only original WEBM").selector,
        "251-1/ba[language=de]/ba"
    );
    assert_eq!(
        by("Audio only original M4A").selector,
        "140-0/ba[language=de]/ba"
    );
    let mp3 = by("Audio only MP3 320 kbps");
    assert_eq!(mp3.selector, "mp3:320[language=de]");
    assert!(original_sound(&by("Audio only original M4A").selector));
    // Converted from that language's sound, else the original's.
    assert_eq!(
        audio_conversion(&mp3.selector),
        Some(AudioOut {
            format: "mp3",
            quality: Some("320K".into()),
            sound: "ba[language=de]/ba/b".into(),
        })
    );
    assert_eq!(
        audio_conversion("opus:[language^=pt]").map(|a| a.sound),
        Some("ba[language^=pt]/ba/b".into())
    );
    // Without a language, as before; anything else after it isn't a conversion.
    assert_eq!(
        audio_conversion("flac:").map(|a| a.sound),
        Some("ba/b".into())
    );
    assert_eq!(audio_conversion("mp3:320[height=1]"), None);
    assert_eq!(audio_conversion("mp3:320[language=de]/b"), None);
    // The original is the default, and a language the page doesn't have is it too.
    assert_eq!(choices_in(&v, true, None), choices_in(&v, true, Some("en")));
    assert_eq!(
        choices_in(&v, true, Some("ja")),
        choices_in(&v, true, Some("en"))
    );
    let en = choices_in(&v, true, None);
    assert!(en.iter().any(|c| c.height == Some(360)));
}

#[test]
fn one_list_for_every_language() {
    let v = parse(DUBBED.as_bytes()).unwrap();
    let all = choices_by_language(&v, true, Some("de"));
    let sounds: Vec<(&str, &str)> = all
        .iter()
        .filter(|c| original_sound(&c.selector))
        .map(|c| (c.selector.as_str(), c.language.as_deref().unwrap()))
        .collect();
    // Options' language's first, then each other's best sound as the site has it.
    assert_eq!(
        sounds,
        [
            ("251-1/ba[language=de]/ba", "de"),
            ("140-0/ba[language=de]/ba", "de"),
            ("251-7/ba[language=en]/ba", "en"),
            ("251-0/ba[language=fr]/ba", "fr"),
        ]
    );
    assert!(all[0].selector.starts_with("399+251-1/"));
    // The conversions after them, in Options' language.
    assert_eq!(all.last().unwrap().selector, "flac:[language=de]");
    // No language in Options (or one the video doesn't have): the original's first.
    assert!(
        choices_by_language(&v, true, None)[0]
            .selector
            .starts_with("399+251-7/")
    );
    assert!(
        choices_by_language(&v, true, Some("ja"))[0]
            .selector
            .starts_with("399+251-7/")
    );
}

#[test]
fn a_selector_prefers_a_language_its_sound_falls_back_from() {
    let de = language_filter("de", true).unwrap();
    assert_eq!(de, "[language^=de]");
    assert_eq!(language_filter("pt-BR", false).unwrap(), "[language=pt-BR]");
    assert_eq!(language_filter("pt-BR", true).unwrap(), "[language^=pt]");
    for bad in ["", "und", "de]/b", "de\"", "-x", "a b"] {
        assert_eq!(language_filter(bad, true), None, "{bad}");
    }
    // A playlist's qualities (#69): each takes the best sound in that language, else the
    // one it took before.
    assert_eq!(
        with_language("bv*+ba/b", &de),
        "bv*+ba[language^=de]/bv*+ba/b"
    );
    assert_eq!(
        with_language("bv*[height<=1080]+ba/b[height<=1080]", &de),
        "bv*[height<=1080]+ba[language^=de]/bv*[height<=1080]+ba/b[height<=1080]"
    );
    assert_eq!(
        with_language(&compatible_selector(true, None), &de),
        "bv[vcodec^=avc]+ba[language^=de][acodec^=mp4a]/bv[vcodec^=avc]+ba[acodec^=mp4a]/b[vcodec^=avc][acodec^=mp4a]"
    );
    assert_eq!(with_language("ba", &de), "ba[language^=de]/ba");
    assert_eq!(with_language("b", &de), "b");
    assert_eq!(with_language("mp3:320", &de), "mp3:320[language^=de]");
    assert_eq!(with_language("opus:", &de), "opus:[language^=de]");
    // Once only, and never with a filter that isn't a language's.
    assert_eq!(
        with_language("ba[language^=de]/ba", &de),
        "ba[language^=de]/ba"
    );
    assert_eq!(with_language("bv*+ba", "[height=1]"), "bv*+ba");
    assert!(sound_only(&with_language("ba", &de), ""));
    assert!(sound_only(&with_language("flac:", &de), ""));
}

#[test]
fn sec_fetch_args_computes_site_from_referer() {
    let args = sec_fetch_args(
        "https://video.cizgivedizi.net/abc",
        Some("https://cizgivedizi.net/dizi/bluey"),
    )
    .unwrap();
    assert_eq!(
        args,
        vec![
            "--add-header",
            "Sec-Fetch-Site:same-site",
            "--add-header",
            "Sec-Fetch-Mode:no-cors",
            "--add-header",
            "Sec-Fetch-Dest:video",
        ]
    );
    assert!(is_forbidden_lookup("HTTP Error 403: Forbidden"));
    assert!(!is_forbidden_lookup("HTTP Error 404: Not Found"));
    assert!(!is_forbidden_lookup("[youtube] a403b: Video unavailable"));
}

/// YouTube as it answers: the page's `language` is the picked file's, which can be a dub's, and
/// its one file with picture and sound says `en` where the original sound says `en-US`.
#[test]
fn the_sites_original_beats_the_page_language() {
    let page = |language: &str, rank: &str| {
        parse(
            format!(
                r#"{{"title": "t", "language": "{language}", "formats": [
                {{"format_id": "1", "ext": "m4a", "vcodec": "none", "acodec": "mp4a.40.2", "language": "ar", "language_preference": -1}},
                {{"format_id": "2", "ext": "m4a", "vcodec": "none", "acodec": "mp4a.40.2", "language": "en-US", "language_preference": {rank}}},
                {{"format_id": "18", "ext": "mp4", "vcodec": "avc1", "acodec": "mp4a.40.2", "height": 360, "language": "en", "language_preference": -1}}
                ]}}"#
            )
            .as_bytes(),
        )
        .unwrap()
    };
    let codes = |v: &Video| {
        sound_languages(v)
            .into_iter()
            .map(|l| (l.code, l.original))
            .collect::<Vec<_>>()
    };
    let english_first = vec![("en-US".to_owned(), true), ("ar".to_owned(), false)];
    assert_eq!(codes(&page("ar", "10")), english_first);
    assert_eq!(codes(&page("en", "10")), english_first);
}

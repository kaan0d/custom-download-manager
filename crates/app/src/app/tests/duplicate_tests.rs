use super::*;
use cdm_tools::video::{InfoSlot, Preloaded};

const SELECTOR: &str = "bv*[height=720]+ba/b[height=720]";

fn page() -> url::Url {
    url::Url::parse("https://videos.test/watch?v=1").unwrap()
}

/// A choice from the quality menu, holding (a clone of) `slot`, the menu's look-up.
fn choice(slot: &InfoSlot) -> crate::videodlg::VideoAdd {
    crate::videodlg::VideoAdd {
        page: page(),
        selector: SELECTOR.into(),
        dest: PathBuf::from("Clip.mp4"),
        size: None,
        start_now: true,
        context: Default::default(),
        subs: Default::default(),
        remember: None,
        preloaded: Some(Preloaded {
            slot: slot.clone(),
            selector: SELECTOR.into(),
            label: "720p".into(),
            merge: true,
        }),
        named: false,
        duration: None,
        part: None,
    }
}

/// [`same_video`] found it, either way.
fn is_same(
    item: &Item,
    address: &url::Url,
    page: Option<&str>,
    duration: Option<u32>,
    selector: &str,
) -> bool {
    same_video(item, address, page, duration, selector).is_some()
}

/// A video is the same download only on the same page in the same quality; a plain download
/// of that address is not a video's duplicate.
#[test]
fn a_video_is_a_duplicate_in_the_same_quality_only() {
    let mut item = Item::new(1, page(), PathBuf::from("Clip.mp4"));
    assert!(
        !is_same(&item, &page(), None, None, SELECTOR),
        "not a video"
    );
    item.video = Some(model::VideoSpec {
        selector: SELECTOR.into(),
        subs: Default::default(),
        parts: Vec::new(),
        named: false,
        chapter_files: Vec::new(),
        duration: None,
        part: None,
    });
    assert!(is_same(&item, &page(), None, None, SELECTOR));
    assert!(!is_same(
        &item,
        &page(),
        None,
        None,
        "bv*[height=360]+ba/b[height=360]"
    ));
    let other = url::Url::parse("https://videos.test/watch?v=2").unwrap();
    assert!(!is_same(&item, &other, None, None, SELECTOR));
}

/// A page's stream signed for each load: the same video picked in another tab of the same
/// page is a duplicate by its page and its stream's path, whatever its signature or server;
/// another video of that page (another stream), or the same path from another page, is not.
#[test]
fn a_stream_signed_for_each_load_is_a_duplicate_by_its_page() {
    const TAB: &str = "https://videos.test/video/123/a-clip";
    let stream = |s: &str| url::Url::parse(s).unwrap();
    let first = stream("https://cdn-1.videos.test/hls/123/master.m3u8?hash=a&expires=1");
    let mut item = Item::new(1, first.clone(), PathBuf::from("Clip.mp4"));
    item.video = Some(model::VideoSpec {
        selector: SELECTOR.into(),
        subs: Default::default(),
        parts: Vec::new(),
        named: false,
        chapter_files: Vec::new(),
        duration: None,
        part: None,
    });
    item.page = Some(TAB.into());
    let again = stream("https://cdn-7.videos.test/hls/123/master.m3u8?hash=b&expires=2");
    assert!(
        is_same(&item, &again, Some(TAB), None, SELECTOR),
        "another tab"
    );
    assert!(
        !is_same(
            &item,
            &again,
            Some(TAB),
            None,
            "bv*[height=360]+ba/b[height=360]"
        ),
        "another quality"
    );
    let next = stream("https://cdn-1.videos.test/hls/456/master.m3u8?hash=c&expires=3");
    assert!(
        !is_same(&item, &next, Some(TAB), None, SELECTOR),
        "another video of the page"
    );
    assert!(
        !is_same(
            &item,
            &again,
            Some("https://videos.test/video/9"),
            None,
            SELECTOR
        ),
        "another page"
    );
    assert!(
        !is_same(&item, &again, None, None, SELECTOR),
        "no page known"
    );
    assert!(
        is_same(
            &item,
            &again,
            Some(&format!("{TAB}#comments")),
            None,
            SELECTOR
        ),
        "the page's #part aside"
    );
    let elsewhere = stream("https://cdn-1.other.test/hls/123/master.m3u8?hash=a&expires=1");
    assert!(
        !is_same(&item, &elsewhere, Some(TAB), None, SELECTOR),
        "another site's server"
    );
    // A path every video of the page shares: the query names the video, the signature aside.
    let generic = |q: &str| stream(&format!("https://cdn-1.videos.test/master.m3u8?{q}"));
    item.url = generic("id=1&hash=a&expires=1");
    assert!(
        is_same(
            &item,
            &generic("expires=2&id=1&hash=b"),
            Some(TAB),
            None,
            SELECTOR
        ),
        "the same video, signed again"
    );
    assert!(
        !is_same(
            &item,
            &generic("id=2&hash=a&expires=1"),
            Some(TAB),
            None,
            SELECTOR
        ),
        "another video by the same path"
    );
    assert!(
        !is_same(
            &item,
            &generic("hash=a&expires=1"),
            Some(TAB),
            None,
            SELECTOR
        ),
        "one names its video, the other doesn't"
    );
    item.url = first.clone();
    item.page = None;
    assert!(
        !is_same(&item, &again, Some(TAB), None, SELECTOR),
        "listed before pages were kept: its address only"
    );
    assert!(is_same(&item, &first, Some(TAB), None, SELECTOR));
}

/// A stream signed in its path for each load (`/<signature>/<video>/hls.m3u8`): the same
/// video picked in another tab of its page is known by its length, within a second; another
/// length, or one not known, is another video.
#[test]
fn a_stream_signed_in_its_path_is_a_duplicate_by_its_length() {
    const TAB: &str = "https://videos.test/video.abc/a-clip";
    let stream = |sig: &str| {
        url::Url::parse(&format!(
            "https://hls.cdn.test/{sig}-1700000000/v/ab/cd/hls.m3u8"
        ))
        .unwrap()
    };
    let mut item = Item::new(1, stream("q1w2e3"), PathBuf::from("Clip.mp4"));
    item.video = Some(model::VideoSpec {
        selector: SELECTOR.into(),
        subs: Default::default(),
        parts: Vec::new(),
        named: false,
        chapter_files: Vec::new(),
        duration: Some(754),
        part: None,
    });
    item.page = Some(TAB.into());
    let again = stream("z9y8x7");
    assert!(
        is_same(&item, &again, Some(TAB), Some(754), SELECTOR),
        "another tab"
    );
    assert!(
        is_same(&item, &again, Some(TAB), Some(755), SELECTOR),
        "a length rounded otherwise"
    );
    assert!(
        !is_same(&item, &again, Some(TAB), Some(756), SELECTOR),
        "another length: another video of the page"
    );
    assert!(
        !is_same(&item, &again, Some(TAB), None, SELECTOR),
        "a length not known"
    );
    assert!(
        !is_same(
            &item,
            &again,
            Some("https://videos.test/video.xyz/b"),
            Some(754),
            SELECTOR
        ),
        "another page"
    );
    assert!(
        !is_same(
            &item,
            &again,
            Some(TAB),
            Some(754),
            "bv*[height=360]+ba/b[height=360]"
        ),
        "another quality"
    );
    assert_eq!(crate::videodlg::whole_seconds(Some(754.4)), Some(754));
    assert_eq!(
        crate::videodlg::whole_seconds(Some(0.4)),
        None,
        "no length to tell by"
    );
    assert_eq!(crate::videodlg::whole_seconds(Some(f64::NAN)), None);
    assert_eq!(crate::videodlg::whole_seconds(Some(f64::INFINITY)), None);
    assert_eq!(crate::videodlg::whole_seconds(Some(-5.0)), None);
    assert_eq!(crate::videodlg::whole_seconds(Some(1.0)), Some(1));
    assert_eq!(crate::videodlg::whole_seconds(Some(1.5)), Some(2));
    assert_eq!(
        crate::videodlg::whole_seconds(Some(4.3e9)),
        None,
        "beyond a u32"
    );
}

/// A length tells a video only among streams of one kind: a feed's videos as long, played
/// from other servers or other files, stay apart, and so do short clips; the address itself
/// is the only sure match, the rest only likely.
#[test]
fn a_length_tells_only_streams_of_one_kind() {
    const FEED: &str = "https://videos.test/feed";
    let at = |s: &str| url::Url::parse(s).unwrap();
    let mut item = Item::new(
        1,
        at("https://hls.cdn.test/q1w2-1700000000/v/ab/cd/hls.m3u8"),
        PathBuf::from("Clip.mp4"),
    );
    item.video = Some(model::VideoSpec {
        selector: SELECTOR.into(),
        subs: Default::default(),
        parts: Vec::new(),
        named: false,
        chapter_files: Vec::new(),
        duration: Some(30),
        part: None,
    });
    item.page = Some(FEED.into());
    let likely =
        |item: &Item, u: &str, d: u32| same_video(item, &at(u), Some(FEED), Some(d), SELECTOR);
    assert_eq!(
        likely(
            &item,
            "https://hls.cdn.test/z9x8-1700000999/v/ab/cd/hls.m3u8",
            30
        ),
        Some(SameVideo::Likely),
        "signed again in its path"
    );
    for (other, why) in [
        (
            "https://video.other.test/clips/77.mp4",
            "another site's file",
        ),
        (
            "https://hls.cdn.test/z9x8-1700000999/v/ab/cd/index.m3u8",
            "another file",
        ),
        (
            "https://hls.cdn.test/z9x8/v/ab/hls.m3u8",
            "a path of another length",
        ),
        (
            "https://hls.cdn.test/z9x8-1/v/ab/cd/hls.m3u8?id=2",
            "a query naming a video",
        ),
    ] {
        assert_eq!(likely(&item, other, 30), None, "{why}");
    }
    assert_eq!(
        same_video(&item, &item.url.clone(), None, None, SELECTOR),
        Some(SameVideo::Address),
        "its very address, page or not"
    );
    item.video.as_mut().unwrap().duration = Some(8);
    assert_eq!(
        likely(
            &item,
            "https://hls.cdn.test/z9x8-1700000999/v/ab/cd/hls.m3u8",
            8
        ),
        None,
        "a short clip: many as long"
    );
}

/// A duplicate on both video paths (the quality menu, the Download video window): added, the
/// browser told so, the menu's look-up kept for the new download.
#[test]
fn each_answer_on_both_video_paths() {
    use ipc::api::lookup;
    let slot = InfoSlot::new(Instant::now());
    {
        let step = duplicate_step(Some((7, false)));
        assert_eq!(
            step,
            DupStep::Add,
            "a duplicate: added under a numbered name"
        );
        let route = video_route(step, choice(&slot));
        let VideoRoute::Add(add) = &route else {
            panic!("not added");
        };
        assert!(add.preloaded.is_some());
        assert_eq!(slot.holders(), 2, "kept for the new download");
        drop(route);
        assert_eq!(slot.holders(), 1);
        assert_eq!(menu_answer(step, true), lookup::STARTED);
    }
    assert_eq!(duplicate_step(None), DupStep::Add);
    assert_eq!(duplicate_step(Some((7, true))), DupStep::Replace(7));
    // Options' "only add to the queue": a new one is queued.
    assert_eq!(menu_answer(DupStep::Add, false), lookup::QUEUED);
    assert_eq!(menu_answer(DupStep::Replace(7), false), lookup::QUEUED);
    assert_eq!(menu_answer(DupStep::Look(7), false), lookup::SENT);
}

/// The menu's look-up goes with a download started now, while fresh: not with one queued,
/// nor one added on a duplicate question answered after the look-ups are forgotten (its
/// links will have expired; it looks the page up itself, as at its start).
#[test]
fn a_late_answer_drops_the_menus_look_up() {
    let born = Instant::now();
    let slot = InfoSlot::new(born);
    let ttl = crate::videolookup::TTL;
    let pre = || choice(&slot).preloaded;
    assert!(kept_lookup(pre(), VideoGoes::Start, born).is_some());
    let just = born + ttl - Duration::from_secs(1);
    assert!(kept_lookup(pre(), VideoGoes::Start, just).is_some());
    assert!(kept_lookup(pre(), VideoGoes::Start, born + ttl).is_none());
    let hours = born + Duration::from_secs(3 * 3600);
    assert!(kept_lookup(pre(), VideoGoes::Start, hours).is_none());
    assert!(kept_lookup(pre(), VideoGoes::MainQueue, born).is_none());
    assert_eq!(slot.holders(), 1, "every one dropped");
}

/// A video row in `dir` named `name`, finished or not.
fn video_row(id: u64, dir: &std::path::Path, name: &str, status: Status) -> Item {
    let mut i = Item::new(id, page(), dir.join(name));
    i.status = status;
    i.video = Some(model::VideoSpec {
        selector: SELECTOR.into(),
        subs: Default::default(),
        parts: Vec::new(),
        named: false,
        chapter_files: Vec::new(),
        duration: None,
        part: None,
    });
    i
}

fn names(files: &[PathBuf]) -> Vec<String> {
    let mut n: Vec<String> = files
        .iter()
        .filter(|f| f.exists())
        .map(|f| f.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    n.sort();
    n
}

/// Overwrite takes the old video's own files (its file, yt-dlp's leftovers, its subtitles),
/// never those of another download in that folder whose name or stem starts them
/// (`Clip.f137.mp4`'s parts, `Clip.v2.zip`'s), running or paused; one sharing its very stem
/// (`Clip.zip`) leaves every leftover where it is.
#[test]
fn overwrite_spares_every_other_downloads_files() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    for f in [
        "Clip.mp4",
        "Clip.en.srt",
        "Clip.fr.srt",
        "Clip.mp4.part-Frag3",
        "Clip.f140.m4a",
        "Clip.f137.mp4.part",
        "Clip.f137.mp4.ytdl",
        "CLIP.F137.mp4.part-Frag2",
        "Clip.v2.zip.cdm.part",
    ] {
        std::fs::write(d.join(f), b"x").unwrap();
    }
    let old = || video_row(1, d, "Clip.mp4", Status::Complete);
    // Another video named after a stream of the first, running: its parts are its own.
    let other_again = || video_row(2, d, "Clip.f137.mp4", Status::Downloading);
    let other = other_again();
    // A plain download, paused, named alike.
    let plain_again = || {
        let mut plain = Item::new(3, page(), d.join("Clip.v2.zip"));
        plain.status = Status::Stopped;
        plain
    };
    let plain = plain_again();
    let files = replaced_files(&[old(), other, plain], 1, true).unwrap();
    assert_eq!(
        names(&files),
        [
            "Clip.en.srt",
            "Clip.f140.m4a",
            "Clip.fr.srt",
            "Clip.mp4",
            "Clip.mp4.part-Frag3"
        ]
    );
    // Deleted with its files (a merge failed, it was never resumed): what yt-dlp kept for
    // Resume goes, never its subtitles or another download's parts.
    assert_eq!(
        names(&video_leftovers(
            &[old(), other_again(), plain_again()],
            1,
            false
        )),
        ["Clip.f140.m4a", "Clip.mp4.part-Frag3"]
    );
    // Another download of the same stem: only the old one's own file.
    let zip = Item::new(4, page(), d.join("clip.zip"));
    let files = replaced_files(&[old(), zip], 1, true).unwrap();
    assert_eq!(names(&files), ["Clip.mp4"]);
    // One of that name in another folder changes nothing here.
    let elsewhere = tempfile::tempdir().unwrap();
    let far = video_row(5, elsewhere.path(), "Clip.f140.mp4", Status::Stopped);
    let files = replaced_files(&[old(), far], 1, true).unwrap();
    assert!(names(&files).contains(&"Clip.f140.m4a".to_owned()));
}

/// A failed merge's parts go with Delete by the names the run kept, also those yt-dlp
/// names as no other leftover is named (an HLS sound's `Clip.faud-English.mp4`); never one
/// in another folder or of another name.
#[test]
fn a_failed_merges_parts_go_by_name() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    for f in ["Clip.f1280.mp4", "Clip.faud-English.mp4", "Other.mp4"] {
        std::fs::write(d.join(f), b"x").unwrap();
    }
    let mut items = [video_row(1, d, "Clip.mp4", Status::Error)];
    assert_eq!(
        names(&video_leftovers(&items, 1, false)),
        ["Clip.f1280.mp4"]
    );
    items[0].video.as_mut().unwrap().parts = vec![
        d.join("Clip.f1280.mp4"),
        d.join("Clip.faud-English.mp4"),
        d.join("Other.mp4"),
    ];
    assert_eq!(
        names(&video_leftovers(&items, 1, false)),
        ["Clip.f1280.mp4", "Clip.faud-English.mp4"]
    );
}

/// A running download is left alone; #342's automatic replacement (its finished file gone)
/// takes its row, state and part file only, never what yt-dlp left beside it.
#[test]
fn a_running_one_is_left_alone_and_a_gone_ones_leftovers_stay() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    for f in ["Clip.en.srt", "Clip.mp4.part", "Clip.f140.m4a"] {
        std::fs::write(d.join(f), b"x").unwrap();
    }
    let mut running = video_row(1, d, "Clip.mp4", Status::Downloading);
    // A run of a yt-dlp that isn't there: it fails at once, on its own thread (no network).
    let job = cdm_tools::video::VideoJob::start(
        &d.join("no-yt-dlp.exe"),
        page().as_str(),
        SELECTOR,
        d,
        "Clip",
        None,
        None,
        None,
        &Default::default(),
        &Default::default(),
        None,
    )
    .unwrap();
    running.live = Some(Live::new(model::Job::Video { job, url: page() }, 0));
    assert!(replaced_files(&[running], 1, true).is_none());
    // #342: finished, its file gone.
    let gone = video_row(1, d, "Clip.mp4", Status::Complete);
    let files = replaced_files(&[gone], 1, false).unwrap();
    assert!(names(&files).is_empty(), "{:?}", names(&files));
    assert_eq!(
        files,
        [
            state_path(&d.join("Clip.mp4")),
            cdm_engine::naming::part_path(&d.join("Clip.mp4")),
            d.join("Clip.mp4"),
        ]
    );
    assert!(replaced_files(&[], 1, true).is_none());
}

/// Refresh download address for a video: only the waiting row of that very video, quality and
/// kind of window takes the next pick.
#[test]
fn a_waiting_video_takes_the_next_pick() {
    let add = choice(&InfoSlot::new(Instant::now()));
    let mut item = Item::new(7, page(), PathBuf::from("Clip.mp4"));
    item.video = Some(model::VideoSpec {
        selector: SELECTOR.into(),
        subs: Default::default(),
        parts: Vec::new(),
        named: false,
        chapter_files: Vec::new(),
        duration: None,
        part: None,
    });
    item.status = Status::Stopped;
    let found = |item: &Item| waiting_video(std::slice::from_ref(item), &add);
    assert_eq!(found(&item), None, "not asked to wait");
    item.waits_for_address = true;
    assert_eq!(found(&item), Some(7));
    item.private_window = true;
    assert_eq!(found(&item), None, "a private row stays apart");
    item.private_window = false;
    item.video.as_mut().unwrap().selector = "b[height=360]".into();
    assert_eq!(found(&item), None, "another quality");
}

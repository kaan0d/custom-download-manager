use super::*;

/// A form's first post isn't held back; each repost waits twice as long as the one before,
/// and never longer than a page's own wait may be (#1593).
#[test]
fn a_forms_reposts_wait_longer_each_time() {
    let pauses: Vec<u64> = (0..MAX_FORM_POSTS)
        .map(|posts| form_repost_pause(posts).as_millis() as u64)
        .collect();
    assert_eq!(pauses, [0, 500, 1000, 2000, 4000]);
    assert!(form_repost_pause(MAX_FORM_POSTS - 1) <= PAGE_WAIT);
}

#[test]
fn pages_lead_on_as_browsers_read_them() {
    let base = Url::parse("https://site.test/download/abc").unwrap();
    let at = |v: &str| refresh_target(v, &base).map(|(d, u)| (d.as_secs(), u.to_string()));
    assert_eq!(
        at("0; url=https://cdn.test/f.zip"),
        Some((0, "https://cdn.test/f.zip".into()))
    );
    assert_eq!(
        at("5;URL='/get/f.zip'"),
        Some((5, "https://site.test/get/f.zip".into()))
    );
    assert_eq!(
        at("3, next?a=1&amp;b=2"),
        Some((3, "https://site.test/download/next?a=1&b=2".into()))
    );
    // The wait is capped; a page that reloads itself, or leads off the web, is the answer.
    assert_eq!(at("600; url=/x").map(|a| a.0), Some(PAGE_WAIT.as_secs()));
    assert_eq!(at("30"), None);
    assert_eq!(at("0; url=abc#top"), None);
    assert_eq!(at("0; url=javascript:alert(1)"), None);
    assert_eq!(at("soon; url=/x"), None);

    let page = |html: &str| meta_refresh(html.as_bytes(), &base).map(|(_, u)| u.to_string());
    assert_eq!(
        page(r#"<html><META HTTP-EQUIV="Refresh" CONTENT="0;URL=/file.zip"></html>"#),
        Some("https://site.test/file.zip".into())
    );
    assert_eq!(
        page("<meta content='2; url=https://cdn.test/a.bin' http-equiv=refresh>"),
        Some("https://cdn.test/a.bin".into())
    );
    // Other meta tags, and attribute names inside others, don't count.
    assert_eq!(
        page(
            r#"<meta name="description" content="0; url=/x"><meta data-http-equiv="refresh" content="0; url=/y">"#
        ),
        None
    );
    assert_eq!(page("<p>window.location = '/x'</p>"), None);
}

#[test]
fn a_pages_cookies_go_on_with_it() {
    let mut h = HeaderMap::new();
    h.insert(header::COOKIE, HeaderValue::from_static("a=1; session=old"));
    let mut set = HeaderMap::new();
    set.append(
        header::SET_COOKIE,
        HeaderValue::from_static("session=new; Path=/; HttpOnly"),
    );
    set.append(
        header::SET_COOKIE,
        HeaderValue::from_static("xsrf=t; Secure"),
    );
    add_cookies(&mut h, &set_cookies(&set));
    assert_eq!(
        header_str(&h, header::COOKIE),
        Some("a=1; session=new; xsrf=t")
    );
}

/// #782: a flush is started only when it should be over well before the connections run
/// out of memory: on a disk that keeps up, as often as the file grows; on one that falls
/// behind (each flush writes all that came since the last), not while it can't keep up.
#[test]
fn a_flush_starts_only_when_it_should_be_short() {
    let s = Duration::from_secs;
    let at = |took, covered| Synced {
        at: std::time::Instant::now(),
        bytes: 0,
        took,
        covered,
    };
    let (gb, mb) = (1u64 << 30, 1u64 << 20);
    // A disk that keeps up: 0.1 s to write 2 s of 115 MB/s. Every tick once 64 MiB came.
    let fast = at(Duration::from_millis(100), 230 * mb);
    assert!(fast.due(230 * mb, 45 * gb, s(2), HOLD_MAX));
    assert!(!fast.due(32 * mb, 45 * gb, s(2), HOLD_MAX));
    // Few bytes: at the latest after SYNC_EVERY.
    assert!(fast.due(32 * mb, 45 * gb, s(30), HOLD_MAX));
    // A hard disk behind the network: 2 s to write what 2 s of 115 MB/s left in the cache.
    // The next would take as long again, more than 256 MiB at that pace (2.3 s) covers with
    // room to spare, and every second waited makes it worse.
    let behind = at(s(2), 230 * mb);
    assert!(!behind.due(230 * mb, 45 * gb, s(2), HOLD_MAX));
    assert!(!behind.due(gb, 45 * gb, s(9), HOLD_MAX));
    assert!(!behind.due(7 * gb, 45 * gb, s(60), HOLD_MAX));
    // The same disk once the download has slowed to 10 MB/s: a flush fits again.
    assert!(behind.due(70 * mb, 45 * gb, s(7), HOLD_MAX));
    // 0.5.2's spacing (nine times the last flush) let them grow: 2 s, then 18 s later 18 s.
    assert_eq!(behind.expected(9 * 230 * mb), s(18));
    // The memory full of what waits for the disk (one that sets the pace): not even on
    // the fast disk.
    assert!(!fast.due(230 * mb, 45 * gb, s(2), 0));
    // A flush that takes 1.5 s whatever it writes (#361's test disk), here after 100 ms of
    // 115 MB/s: not again.
    assert!(!at(Duration::from_millis(1500), 11 * mb).due(gb, gb, s(5), HOLD_MAX));
    // Right after a flush of 0.8 s for 48 MiB, the 80 MiB that came meanwhile (the memory
    // keeps them while it holds the writes) reach the cache at once: the next flush has them
    // to write, 1.3 s at that pace, too long for the 210 MiB of memory left. Counted by
    // the 0.16 s since, it was expected to take 0.3 s; it took 2.1 s, and on GitHub's macOS
    // runners 3 s, the transfer stopped for 1.4 s of it.
    let after_one = at(Duration::from_millis(800), 48 * mb);
    assert!(!after_one.due(80 * mb, 768 * mb, Duration::from_millis(155), 210 * mb));
    // Once the download has slowed enough for it to fit, it is due again.
    assert!(after_one.due(80 * mb, 768 * mb, s(4), 210 * mb));
}

/// #518: when the forced save at the start (no connection writing yet) takes 0.5 s on a busy
/// disk, the first save of progress still comes at the first tick.
#[test]
fn a_forced_save_does_not_push_the_next_back() {
    let at = |took| Synced {
        at: std::time::Instant::now(),
        bytes: 0,
        took,
        // 1 ms of 24 MB/s.
        covered: 24 << 10,
    };
    let (slow, tick) = (Duration::from_millis(500), Duration::from_secs(2));
    assert!(at(forced_gap(true, slow)).due(15 << 20, 24 << 20, tick, HOLD_MAX));
    // A save during the transfer does count: 0.5 s for 1 ms of data is a disk far behind.
    assert!(!at(forced_gap(false, slow)).due(15 << 20, 24 << 20, tick, HOLD_MAX));
}

/// #1633: before any progress flush has run, `Synced` guesses a hard disk's speed rather than
/// no time at all. An on-time first tick (up to 2 s of a 1 Gbit/s link) still flushes and
/// measures the real disk; a late one (the saver held up for seconds on a busy disk while
/// hundreds of megabytes piled up) does not flush the whole cache at once, nor does any tick
/// once the connections' memory is full.
#[test]
fn a_late_first_flush_does_not_hold_the_whole_cache() {
    let (gb, mb) = (1u64 << 30, 1u64 << 20);
    let s = Duration::from_secs;
    let fresh = Synced {
        at: std::time::Instant::now(),
        bytes: 0,
        took: Duration::ZERO,
        covered: 0,
    };
    // On time: 64 MiB in 0.4 s at 160 MiB/s, or 2 s of a 1 Gbit/s link (230 MiB).
    assert!(fresh.due(64 * mb, gb, Duration::from_millis(400), HOLD_MAX));
    assert!(fresh.due(230 * mb, 45 * gb, s(2), HOLD_MAX));
    // #1633: 8.6 s in (the start-up state's fsync waited on a busy disk), 660 MiB waiting.
    assert!(!fresh.due(660 * mb, 45 * gb, Duration::from_millis(8600), HOLD_MAX));
    // Also when the forced save at the start flushed a first batch (`forced_gap` leaves `took`
    // at zero while `covered` is non-zero).
    let after_forced = Synced {
        covered: 256 << 10,
        ..fresh
    };
    assert!(!after_forced.due(660 * mb, 45 * gb, Duration::from_millis(8600), HOLD_MAX));
    // Once the download slows down enough for those 660 MiB to fit in memory, it flushes.
    assert!(fresh.due(660 * mb, 45 * gb, s(66), HOLD_MAX));
    // With the connections' memory full (a disk that already sets the pace), not even the
    // first flush starts.
    assert!(!fresh.due(64 * mb, 45 * gb, s(2), 0));
    // When writing the initial state took 5 s on a busy disk, a first flush on a ~40 MiB/s
    // link still has HOLD_MAX free (185–228 MiB in 5.1 s), so counting only new bytes at
    // 150 MiB/s makes it look cheap (~1.2–1.5 s) even though the disk's ~5 s backlog runs
    // before it. With the initial sync duration included, both skip, and flush once slower.
    let busy_start = Synced {
        took: s(5),
        ..fresh
    };
    assert!(!busy_start.due(185 * mb, gb, Duration::from_millis(5100), HOLD_MAX));
    assert!(!busy_start.due(228 * mb, gb, Duration::from_millis(5100), HOLD_MAX));
    assert!(busy_start.due(185 * mb, gb, s(15), HOLD_MAX));
    // A brief start-up state save (#518: 500 ms) adds only those 500 ms flat, not scaled
    // by a tiny forced-save byte count, so a normal first tick still flushes.
    let brief_start = Synced {
        took: Duration::from_millis(500),
        ..fresh
    };
    assert!(brief_start.due(15 * mb, 24 * mb, s(2), HOLD_MAX));
}

/// #1633, the busy start on a link no faster than the disk, timed on the test disk's own
/// clock: 240 MiB already queued on a 48 MiB/s disk, then the saver as `segmented` runs it
/// (the start-up state's sync, then a check every 100 ms) while the connections write at
/// `pace`. Whatever the pace and however long the download took to start, a flush during the
/// transfer starts only when the connections' memory covers it with room to spare: what the
/// rule lets through holds the writes for at most three quarters of what `HOLD_MAX` lasts.
///
/// The end-to-end test (`a_busy_disk_at_the_start_does_not_stop_the_transfer`) once counted
/// the flushes for this, which held only at the pace and start it was written for: on
/// GitHub's macOS runner the link gave 30 MiB/s, the memory lasted 8.5 s, and a flush of
/// 2.4 s rightly ran in the middle (nothing stood still for more than 29 ms).
#[test]
fn a_busy_start_flushes_only_what_the_memory_covers() {
    use crate::slowdisk::{Clock, SlowDisk};
    let mib = 1u64 << 20;
    let ms = Duration::from_millis;
    let (size, tick) = (512 * mib, ms(100));
    // How long the memory lasts at `pace`, and the bytes that come in `d` at it.
    let lasts = |pace: u64| Duration::from_secs_f64(HOLD_MAX as f64 / pace as f64);
    let bytes_in = |pace: u64, d: Duration| (pace as f64 * d.as_secs_f64()) as u64;
    // The first flush during the transfer, if any: when (from the request), and how long it
    // held the writes.
    let first_flush = |pace: u64, start: Duration| -> Option<(Duration, Duration)> {
        let now = std::time::Instant::now();
        let clock = Clock::Manual(std::sync::Arc::new(std::sync::Mutex::new(now)));
        let disk = SlowDisk::with_clock(48 * mib, 256 * mib, Duration::ZERO, clock.clone());
        disk.write(240 * mib, || ());
        // The request and the part file, before `segmented` starts; the disk writes on.
        clock.sleep(start);
        let began = clock.now();
        disk.sync(|| ());
        let took = clock.now() - began;
        // The connections received meanwhile, queued behind what came before them.
        let mut bytes = bytes_in(pace, took).min(size);
        disk.write(bytes, || ());
        let synced = Synced {
            at: now,
            bytes: 0,
            took,
            covered: 0,
        };
        let mut elapsed = took;
        while bytes < size {
            clock.sleep(tick);
            elapsed += tick;
            let got = bytes_in(pace, tick).min(size - bytes);
            disk.write(got, || ());
            bytes += got;
            // A link no faster than the disk never fills the cache: no write waits, and the
            // connections hold nothing in memory (`room` is all of it).
            assert_eq!(disk.stats().writes_waited, 0);
            if synced.due(bytes, size, elapsed, HOLD_MAX) {
                disk.flush(true, || ());
                return Some((start + elapsed, disk.stats().holds[0]));
            }
        }
        None
    };
    for pace in [8, 16, 24, 30, 36, 40, 44, 46, 48].map(|p| p * mib) {
        for start in [0, 250, 500, 1000, 1500, 2000, 3000, 5000].map(ms) {
            if let Some((at, held)) = first_flush(pace, start) {
                assert!(
                    held <= lasts(pace).mul_f64(0.75),
                    "{} MiB/s, started after {start:?}: a flush at {at:?} held the writes \
                     {held:?}, the memory lasts {:?}",
                    pace / mib,
                    lasts(pace)
                );
            }
        }
    }
    // At the end-to-end test's pace (8 connections of 6 MiB/s, as fast as the disk) and a
    // prompt start, no flush during the transfer: the 5 s backlog ahead of it never fits.
    assert_eq!(first_flush(48 * mib, Duration::ZERO), None);
    assert_eq!(first_flush(46 * mib, ms(250)), None);
    // At the 30 MiB/s macOS's runner gave, one does, and it fits.
    let (_, held) = first_flush(30 * mib, ms(250)).expect("a flush during the transfer");
    assert!(held < lasts(30 * mib) / 2, "{held:?}");
}

/// #782: what the slow check makes of connections that wait for the disk. A connection
/// stood still 8 s for the disk, 2 MiB into its response, then read the 30 MiB the system
/// kept for it in 50 ms. Over its time on the network that is 128 MiB/s, which made every
/// connection of a 1 Gbit/s link (14 MiB/s each) four times slower than the best: all of
/// them were shed, at once. Over all its time it is what the link gave it.
#[test]
fn waiting_for_the_disk_never_makes_a_connection_slow() {
    let mb = 1u64 << 20;
    let (on_net, waited) = (Duration::from_millis(250), Duration::from_secs(8));
    let burst = yardstick(32 * mb, on_net + waited).unwrap();
    assert!(burst < 14 * mb, "{burst}");
    let link = 14 * mb;
    let left = 1 << 30;
    let three = Duration::from_secs(3);
    // Against the burst's speed over its network time alone, a connection doing what the
    // link gives would be shed (0.5.2); against the honest yardstick it isn't.
    assert!(too_slow(link, three, rate(32 * mb, on_net), left, None));
    assert!(!too_slow(link, three, burst.max(link), left, None));
    // A connection that itself waited for the disk: its speed leaves the waits out (8 s
    // waited of 10 s, 28 MiB: 14 MiB/s over the 2 s it read).
    assert_eq!(rate(28 * mb, Duration::from_secs(2)), link);
    // A connection really slow on its path (1 MiB/s) is still shed, the disk keeping up...
    assert!(too_slow(mb, three, link, left, None));
    assert!(too_slow(
        mb,
        three,
        link,
        left,
        Some(Duration::from_secs(5))
    ));
    // ...but not while the disk sets the pace: a connection stood still for it 1 s ago.
    assert!(!too_slow(
        mb,
        three,
        link,
        left,
        Some(Duration::from_secs(1))
    ));
    // Nor before it read the network for SHED_GRACE, nor with little left.
    assert!(!too_slow(mb, Duration::from_secs(1), link, left, None));
    assert!(!too_slow(mb, three, link, mb, None));
    // A response says what a connection can do only once it ran BEST_AFTER (0.1 s).
    assert_eq!(yardstick(32 * mb, Duration::from_millis(50)), None);
    assert_eq!(yardstick(100 << 10, Duration::from_secs(2)), None);
}

/// #896: a line of 8 MiB/s that the first connection had to itself before the others
/// opened. Shared by 8, each gets 1 MiB/s: against the first one's speed every one of them
/// was slow; against its share of the line none is, and one that crawls still is.
#[test]
fn connections_sharing_a_line_are_measured_against_their_share() {
    let mb = 1u64 << 20;
    let (left, three) = (1 << 30, Duration::from_secs(3));
    let (first, line) = (8 * mb, 8 * mb);
    assert!(too_slow(mb, three, first, left, None), "the old bar");
    let bar = shed_bar(first, line, 8);
    assert_eq!(bar, mb);
    assert!(!too_slow(mb, three, bar, left, None));
    assert!(too_slow(64 << 10, three, bar, left, None), "a crawling one");
    // A server that caps each connection (2 MiB/s each, 16 MiB/s for 8): the share is
    // above what one connection does, so the bar stays that, with 8 receiving or 2.
    assert_eq!(shed_bar(2 * mb, 16 * mb, 8), 2 * mb);
    assert_eq!(shed_bar(2 * mb, 16 * mb, 2), 2 * mb);
    // Nothing measured together yet: the one connection's best.
    assert_eq!(shed_bar(first, 0, 8), first);
    // Only the end measured together, three connections crawling at 1 KiB/s once the others
    // were done (the disk set the pace before): the line still carried what the first one
    // brought, and the crawling ones are still slow against it.
    let crawl = 1 << 10;
    assert_eq!(shed_bar(first, 3 * crawl, 1), first);
    assert_eq!(shed_bar(first, 3 * crawl, 3), first / 3);
    let end = shed_bar(first, 3 * crawl, 1);
    assert!(too_slow(crawl, three, end, 62 << 10, None), "a last piece");
}

/// #2449: a download holds the most memory for its disk only while a flush holds the writes,
/// and never more than its share of the memory the computer has free.
#[test]
fn memory_for_the_disk_follows_the_flush_and_the_free_memory() {
    let mib = 1u64 << 20;
    // Plenty free (or the system can't say): the full ceiling.
    assert_eq!(hold_ceiling(None), HOLD_MAX);
    assert_eq!(hold_ceiling(Some(16 << 30)), HOLD_MAX);
    // 1 GiB free: an eighth of it.
    assert_eq!(hold_ceiling(Some(1 << 30)), 128 * mib);
    // Almost nothing free: what a download needs between flushes, no less.
    assert_eq!(hold_ceiling(Some(64 * mib)), HOLD_STEADY);
    // Between flushes, `HOLD_STEADY` whatever the ceiling; during one, the ceiling.
    assert_eq!(budget(HOLD_MAX, false), HOLD_STEADY);
    assert_eq!(budget(HOLD_MAX, true), HOLD_MAX);
    assert_eq!(budget(128 * mib, true), 128 * mib);
    assert_eq!(budget(HOLD_STEADY, true), HOLD_STEADY);
}

#[test]
fn flush_step_scales_with_the_file() {
    assert_eq!(sync_bytes(24 << 20), 3 << 19);
    assert_eq!(sync_bytes(100 << 10), 1 << 20);
    assert_eq!(sync_bytes(10 << 30), 64 << 20);
}

#[test]
fn connections_stay_in_range() {
    let with = |n| Options {
        max_connections: n,
        ..Options::default()
    };
    assert_eq!(with(0).connections(), 1);
    assert_eq!(with(100).connections(), 100);
    assert_eq!(with(5000).connections(), MAX_CONNECTIONS_UNLOCKED);
}

#[tokio::test]
async fn network_errors_read_plainly() {
    // Nothing listens on port 1.
    let e = reqwest::get("http://127.0.0.1:1/f.bin?token=secret")
        .await
        .unwrap_err();
    let msg = Error::from(e).to_string();
    // The server by name and what it did; never the path or query (a signed link's token).
    assert!(
        msg.starts_with("127.0.0.1:1 refused the connection ("),
        "{msg}"
    );
    assert!(
        !msg.contains("os error") && !msg.contains("token") && !msg.contains("f.bin"),
        "{msg}"
    );
}

/// #2935: the page a download is renewed from is asked once even when it is both the
/// browser's tab and the Referer; the page (another host) never gets the file's
/// Authorization, and a new link back on the file's host keeps it.
#[test]
fn a_page_is_asked_once_and_credentials_stay_with_their_host() {
    let page = Url::parse("https://www.example.com/watch/1").unwrap();
    let opts = Options {
        page: Some(page.clone()),
        ..Default::default()
    };
    let mut headers = HeaderMap::new();
    headers.insert(header::REFERER, page.as_str().parse().unwrap());
    headers.insert(header::AUTHORIZATION, "Bearer x".parse().unwrap());
    assert_eq!(pages_of(&opts, &headers), vec![page.clone()]);
    let old = Url::parse("https://files.example.net/f/Film.mkv?token=old").unwrap();
    let link = Url::parse("https://files.example.net/f/Film.mkv?token=new").unwrap();
    assert!(!scoped_headers(&headers, &old, &page).contains_key(header::AUTHORIZATION));
    assert!(scoped_headers(&headers, &old, &link).contains_key(header::AUTHORIZATION));
}

#[test]
fn retry_after_seconds_or_date() {
    let mut h = HeaderMap::new();
    h.insert(header::RETRY_AFTER, HeaderValue::from_static("7"));
    assert_eq!(retry_after(&h), Some(Duration::from_secs(7)));
    let later = std::time::SystemTime::now() + Duration::from_secs(90);
    h.insert(
        header::RETRY_AFTER,
        HeaderValue::from_str(&httpdate::fmt_http_date(later)).unwrap(),
    );
    let d = retry_after(&h).unwrap();
    assert!(
        d > Duration::from_secs(80) && d <= Duration::from_secs(90),
        "{d:?}"
    );
    h.insert(header::RETRY_AFTER, HeaderValue::from_static("soon"));
    assert_eq!(retry_after(&h), None);
}

#[test]
fn dead_links_are_not_retried() {
    for s in [401, 403, 404, 410, 416] {
        assert!(
            Error::Status(StatusCode::from_u16(s).unwrap()).link_dead(),
            "{s}"
        );
    }
    for s in [500, 502] {
        assert!(
            !Error::Status(StatusCode::from_u16(s).unwrap()).link_dead(),
            "{s}"
        );
    }
    assert!(!Error::Throttled(StatusCode::SERVICE_UNAVAILABLE, None).link_dead());
}

/// #1682: a part file a program holds open and won't let be renamed (a video player Preview
/// opened it in) still finishes: the file is there under its own name.
#[test]
fn a_part_a_player_holds_open_still_finishes() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = tempfile::tempdir().unwrap();
    let part = dir.path().join("v.mkv.cdm.part");
    let to = dir.path().join("v.mkv");
    std::fs::write(&part, b"video").unwrap();
    // A player's open: reading, sharing reading and writing but not deleting (the C
    // runtime's, as VLC opens files).
    let player = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(1 | 2)
        .open(&part)
        .unwrap();
    assert!(
        std::fs::rename(&part, &to).is_err(),
        "the player stops a rename"
    );
    finish_part(&part, &to).unwrap();
    assert_eq!(std::fs::read(&to).unwrap(), b"video");
    drop(player);
}

#[test]
fn credentials_stay_with_their_host() {
    let mut h = HeaderMap::new();
    h.insert(header::COOKIE, HeaderValue::from_static("sid=1"));
    h.insert(header::AUTHORIZATION, HeaderValue::from_static("Basic x"));
    h.insert(header::REFERER, HeaderValue::from_static("https://site/"));
    let u = |s: &str| Url::parse(s).unwrap();
    let same = scoped_headers(&h, &u("https://site/a"), &u("https://site/b"));
    assert!(same.contains_key(header::COOKIE) && same.contains_key(header::AUTHORIZATION));
    let cdn = scoped_headers(&h, &u("https://site/a"), &u("https://cdn.example/a"));
    assert!(!cdn.contains_key(header::COOKIE) && !cdn.contains_key(header::AUTHORIZATION));
    assert!(
        cdn.contains_key(header::REFERER),
        "non-credential headers stay"
    );
    let down = scoped_headers(&h, &u("https://site/a"), &u("http://site/a"));
    assert!(
        !down.contains_key(header::COOKIE),
        "no credentials over a https -> http downgrade"
    );
    let port = scoped_headers(&h, &u("http://site/a"), &u("http://site:8080/a"));
    assert!(
        !port.contains_key(header::COOKIE),
        "another port is another origin"
    );
}

#[test]
fn a_drive_links_cookies_go_to_drives_own_hosts_only() {
    let mut h = HeaderMap::new();
    h.insert(header::COOKIE, HeaderValue::from_static("SID=1"));
    let u = |s: &str| Url::parse(s).unwrap();
    let link = u("https://drive.google.com/file/d/x/view");
    for to in [
        "https://drive.usercontent.google.com/download?id=x",
        "https://docs.google.com/document/d/x/export",
    ] {
        assert!(
            scoped_headers(&h, &link, &u(to)).contains_key(header::COOKIE),
            "{to}"
        );
    }
    for to in [
        "https://accounts.google.com/ServiceLogin",
        "https://doc-0.docs.googleusercontent.com/export/x",
        "http://drive.usercontent.google.com/download?id=x",
    ] {
        assert!(
            !scoped_headers(&h, &link, &u(to)).contains_key(header::COOKIE),
            "{to}"
        );
    }
}

#[test]
fn an_archive_org_links_cookies_go_to_archive_storage_nodes() {
    let mut h = HeaderMap::new();
    h.insert(
        header::COOKIE,
        HeaderValue::from_static("logged-in-user=user; logged-in-sig=sig"),
    );
    let u = |s: &str| Url::parse(s).unwrap();
    let link = u("https://archive.org/download/sample-item/sample.pdf");
    for to in [
        "https://ia600100.us.archive.org/24/items/sample-item/sample.pdf",
        "https://ia800102.us.archive.org/items/sample-item/sample.pdf",
        "https://dn720303.ca.archive.org/0/items/sample-item/sample.pdf",
    ] {
        assert!(
            scoped_headers(&h, &link, &u(to)).contains_key(header::COOKIE),
            "{to}"
        );
    }
    for to in [
        "https://attacker.example/sample.pdf",
        "https://notarchive.org/download",
        "http://ia600100.us.archive.org/sample.pdf",
    ] {
        assert!(
            !scoped_headers(&h, &link, &u(to)).contains_key(header::COOKIE),
            "{to}"
        );
    }
}

#[test]
fn drive_gets_a_browsers_agent_and_only_drive() {
    let u = |s: &str| Url::parse(s).unwrap();
    let browser = Some(sites::gdrive::USER_AGENT);
    // CDM's automatic agent (the default browser's, #668), by default.
    let auto = Options::default();
    assert!(auto.automatic_agent && auto.site_agent());
    for drive in [
        "https://drive.google.com/file/d/x/view",
        "https://drive.usercontent.google.com/download?id=x",
        "http://docs.google.com:8080/document/d/x/export",
    ] {
        assert_eq!(
            request_agent(auto.site_agent(), &u(drive)),
            browser,
            "{drive}"
        );
    }
    for other in [
        "https://example.com/a.zip",
        "https://accounts.google.com/ServiceLogin",
        "https://doc-0.docs.googleusercontent.com/export/x",
        "https://drive.google.com.evil.test/x",
    ] {
        assert_eq!(request_agent(auto.site_agent(), &u(other)), None, "{other}");
    }
    // The browser's own agent (handed over with the download) or the user's wins, even
    // when it is the same text as the automatic one.
    for own in [
        "Mozilla/5.0 Firefox/140.0".to_owned(),
        crate::agent::automatic(),
    ] {
        let mut opts = Options::default();
        opts.speak_as(own);
        assert!(!opts.site_agent());
        assert_eq!(
            request_agent(opts.site_agent(), &u("https://drive.google.com/x")),
            None
        );
    }
    // CDM's former agent, asked with when a browser's is refused (#372), still gets it.
    let mut fallback = Options::default();
    fallback.speak_as(crate::agent::IE11_USER_AGENT.to_owned());
    assert!(fallback.site_agent());
}

#[test]
fn content_range() {
    let mut h = HeaderMap::new();
    h.insert(
        header::CONTENT_RANGE,
        HeaderValue::from_static("bytes 0-99/1000"),
    );
    assert_eq!(parse_content_range(&h).unwrap(), (0, 99, Some(1000)));
    h.insert(
        header::CONTENT_RANGE,
        HeaderValue::from_static("bytes 5-9/*"),
    );
    assert_eq!(parse_content_range(&h).unwrap(), (5, 9, None));
    h.insert(
        header::CONTENT_RANGE,
        HeaderValue::from_static("items 0-1/2"),
    );
    assert!(parse_content_range(&h).is_err());
}
/// #1577: the whole file's digests an answer carries (the same whatever its range), and
/// not what may describe only the part sent (`Content-MD5`) or isn't a digest.
#[test]
fn digests_of_reads_the_whole_files_digests() {
    let sha = "6b86e41dfa4757b03e8496a95bf7cb2a3bdf00eda20f1a37b7a2ed3716ffb45a";
    let mut h = HeaderMap::new();
    let mut add = |name: &'static str, v: &str| {
        h.append(name, HeaderValue::from_str(v).unwrap());
    };
    add("x-oss-hash-crc64ecma", "18197294942945379439");
    add("x-cos-hash-crc64ecma", "not-a-number");
    add("x-linked-etag", &sha.to_ascii_uppercase());
    add(
        "x-goog-hash",
        "crc32c=n03x6A==, md5=Ojk9c3dhfxgoKVVHYwFbHQ==",
    );
    add(
        "repr-digest",
        "sha-256=:RK/0qy18MlBSVnWgjwz6lZEWjP/lF5HF9bvEF8FabDg=:",
    );
    add("content-md5", "Ojk9c3dhfxgoKVVHYwFbHQ==");
    add(
        "digest",
        "SHA-256=RK/0qy18MlBSVnWgjwz6lZEWjP/lF5HF9bvEF8FabDg=",
    );
    assert_eq!(
        digests_of(&h),
        [
            "x-oss-hash-crc64ecma=18197294942945379439".to_owned(),
            format!("x-linked-etag={sha}"),
            "x-goog-hash:crc32c=n03x6A==".to_owned(),
            "x-goog-hash:md5=Ojk9c3dhfxgoKVVHYwFbHQ==".to_owned(),
            "repr-digest:sha-256=RK/0qy18MlBSVnWgjwz6lZEWjP/lF5HF9bvEF8FabDg=".to_owned(),
        ]
    );
    let mut h = HeaderMap::new();
    h.insert("x-linked-etag", HeaderValue::from_static("\"abc\""));
    assert!(digests_of(&h).is_empty(), "not a SHA-256");
}

fn copy_validators(etag: &str, host: &str, modified: &str) -> Validators {
    Validators::from_response(
        Some(etag),
        Some(modified),
        Some("Wed, 21 Oct 2015 08:00:00 GMT"),
        Some(host),
    )
}

#[test]
fn other_server_copy_accepts_rapidgator_node_rotation() {
    let ours = copy_validators(
        "\"a\"",
        "s1.rapidgator.net",
        "Wed, 21 Oct 2015 07:28:00 GMT",
    );
    let theirs = copy_validators(
        "\"b\"",
        "s2.rapidgator.net",
        "Wed, 21 Oct 2015 07:28:12 GMT",
    );
    let at = Url::parse("https://s2.rapidgator.net/download/token").unwrap();
    assert_ne!(ours.last_modified, theirs.last_modified);
    assert!(is_other_server_copy(&ours, &theirs, &at, true));
    assert!(!is_other_server_copy(&ours, &theirs, &at, false));
    assert!(!is_other_server_copy(&theirs, &theirs, &at, true));
    assert!(!is_other_server_copy(
        &Validators::default(),
        &theirs,
        &at,
        true
    ));
    for etag in [None, Some("W/\"b\""), Some("malformed")] {
        let theirs = Validators::from_response(etag, None, None, at.host_str());
        assert!(!is_other_server_copy(&ours, &theirs, &at, true));
    }
}

#[test]
fn other_server_copy_rejects_generic_mirrors_and_unrelated_hosts() {
    for (old, target) in [
        ("dl1.example.com", "https://dl2.example.com/firmware.bin"),
        (
            "dl1.example.com",
            "https://s2.rapidgator.net/download/token",
        ),
        ("rg.to", "https://s2.rapidgator.net/download/token"),
        (
            "rapidgator.net.example.com",
            "https://s2.rapidgator.net/download/token",
        ),
        (
            "s1.rapidgator.net",
            "https://s2.rapidgator.net.example.com/download/token",
        ),
        (
            "s1.rapidgator.net",
            "https://s2.rapidgator.net/firmware.bin",
        ),
    ] {
        let ours = copy_validators("\"a\"", old, "Wed, 21 Oct 2015 07:28:00 GMT");
        let at = Url::parse(target).unwrap();
        let theirs = copy_validators(
            "\"b\"",
            at.host_str().unwrap(),
            "Wed, 21 Oct 2015 07:28:12 GMT",
        );
        assert!(
            !is_other_server_copy(&ours, &theirs, &at, true),
            "{old} -> {target}"
        );
    }
}

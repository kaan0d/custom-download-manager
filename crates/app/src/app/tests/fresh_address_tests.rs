//! The browser's next download of a file whose download waits for a new address (its link
//! expired) continues that download, end to end against the lab server (`freshlink`,
//! `App::take_fresh_address`).

use super::*;
use cdm_labserver::{Config, Faults, LabServer, content};

const SIZE: u64 = 2 << 20;
const SEED: u64 = 7;

pub(super) fn runtime() -> &'static tokio::runtime::Runtime {
    Box::leak(Box::new(
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap(),
    ))
}

pub(super) fn app_with(
    rt: &tokio::runtime::Runtime,
    items: Vec<Item>,
) -> std::mem::ManuallyDrop<App> {
    let loaded = store::Loaded {
        note: None,
        next_id: 100,
        items,
        columns: None,
        settings: Settings::default(),
        queues: Vec::new(),
    };
    let (_, commands) = std::sync::mpsc::channel();
    // Never dropped: an App saves its list as it goes.
    std::mem::ManuallyDrop::new(App::assemble(
        &egui::Context::default(),
        rt.handle().clone(),
        commands,
        loaded,
        crate::Start::Shown,
    ))
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

pub(super) fn get(app: &App, id: u64) -> &Item {
    app.items.iter().find(|i| i.id == id).unwrap()
}

/// The browser's download of `url`: its name, size, Referer, cookies and page, as the
/// extension hands them over.
fn browser(url: &str, size: u64, port: u16) -> ipc::Command {
    ipc::Command {
        url: Some(url.to_owned()),
        name: Some("data.bin".into()),
        size: Some(size),
        referer: Some(format!("http://127.0.0.1:{port}/")),
        cookies: Some("sid=1".into()),
        browser_handoff: true,
        page_url: Some(format!("http://127.0.0.1:{port}/page")),
        silent: true,
        later: true,
        ..Default::default()
    }
}

/// A row stopped part-way with its link expired, as its last run ended: a signed link (the
/// lab's `expires`, 403 after it) whose download got some bytes before it expired, waiting
/// for a new address. Its resume state is at `dest`.
fn expired_row(
    rt: &tokio::runtime::Runtime,
    s: &LabServer,
    dest: &std::path::Path,
) -> (Item, cdm_engine::state::ResumeState) {
    let port = s.addr().port();
    let expires = now_ms() + 5000;
    let old = url::Url::parse(&format!(
        "http://127.0.0.1:{port}/gen/{SIZE}/data.bin?seed={SEED}&expires={expires}"
    ))
    .unwrap();
    let faults = s.faults();
    s.set_faults(Faults {
        stall_at: Some(1 << 20),
        ..faults.clone()
    });
    let dl = {
        let _in = rt.enter();
        Download::start(
            Request {
                url: old.clone(),
                headers: HeaderMap::new(),
                dest: Destination::File(dest.to_owned()),
            },
            Options {
                save_interval: Duration::from_millis(100),
                ..Options::default()
            },
        )
    };
    let end = Instant::now() + Duration::from_secs(20);
    while dl.snapshot().downloaded < 256 << 10 {
        assert!(Instant::now() < end, "the download never started");
        std::thread::sleep(Duration::from_millis(20));
    }
    dl.cancel();
    assert!(rt.block_on(dl.wait()).is_err());
    s.set_faults(faults);
    rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(10), s.settled())
            .await
            .expect("the lab server settles")
    });
    while now_ms() <= expires {
        std::thread::sleep(Duration::from_millis(20));
    }
    let saved = cdm_engine::state::ResumeState::load(&state_path(dest)).unwrap();
    let mut item = Item::new(1, old, dest.to_owned());
    item.size = Some(SIZE);
    item.downloaded = saved.downloaded();
    assert!(item.downloaded > 0 && item.downloaded < SIZE);
    item.status = Status::Error;
    item.waits_for_address = true;
    item.page = Some(format!("http://127.0.0.1:{port}/page"));
    (item, saved)
}

/// Bytes of `range` (`bytes=a-b`; none: the whole file) that `saved` says were on disk.
pub(super) fn on_disk(range: Option<&str>, saved: &cdm_engine::state::ResumeState) -> u64 {
    let (from, to) = match range.and_then(|r| r.strip_prefix("bytes=")?.split_once('-')) {
        Some((a, b)) => (
            a.parse::<u64>().unwrap(),
            b.parse::<u64>().map_or(saved.size, |b| b + 1),
        ),
        None => (0, saved.size),
    };
    let to_fetch: u64 = saved
        .segments
        .iter()
        .map(|g| to.min(g.end).saturating_sub(from.max(g.cursor)))
        .sum();
    (to - from) - to_fetch
}

/// The user's case: a download stopped part-way with its link expired; the browser hands
/// over a fresh link for the same file (the same name and size). That download takes it and
/// goes on from what it has: no second row, and only what was missing is asked of the new
/// link.
#[test]
fn the_browsers_new_link_continues_the_download_whose_link_expired() {
    let rt = runtime();
    let s = rt
        .block_on(LabServer::start(Config {
            faults: Faults::parse("rate=2M").unwrap(),
            ..Config::default()
        }))
        .unwrap();
    let port = s.addr().port();
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("data.bin");
    let (item, saved) = expired_row(rt, &s, &dest);
    let mut app = app_with(rt, vec![item]);
    s.clear_log();
    let new = format!("http://127.0.0.1:{port}/gen/{SIZE}/data.bin?seed={SEED}");
    let ctx = egui::Context::default();
    app.handle_command(browser(&new, SIZE, port), &ctx);
    assert_eq!(app.items.len(), 1, "no second row");
    let row = get(&app, 1);
    assert_eq!(row.url.as_str(), new);
    assert!(!row.waits_for_address);
    assert!(row.live.is_some(), "it goes on at once");
    assert_eq!(row.context.cookies.as_deref(), Some("sid=1"));
    let end = Instant::now() + Duration::from_secs(30);
    while get(&app, 1).status != Status::Complete {
        assert!(
            Instant::now() < end,
            "it never finished: {:?} {:?}",
            get(&app, 1).status,
            get(&app, 1).error
        );
        app.poll(&ctx);
        std::thread::sleep(Duration::from_millis(20));
    }
    let data = std::fs::read(&dest).unwrap();
    let mut want = vec![0; SIZE as usize];
    content::fill(SEED, 0, &mut want);
    assert!(data == want, "content mismatch");
    // Only the new link was asked, and of what was on disk only each part's few bytes of
    // check (`verify_overlap`), request by request.
    let log = rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(10), s.settled())
            .await
            .expect("the lab server settles");
        s.log()
    });
    assert!(!log.is_empty(), "the new link asked");
    let overlap = Options::default().verify_overlap;
    for e in &log {
        assert_eq!(e.query.as_deref(), Some("seed=7"), "only the new link");
        let again = on_disk(e.range.as_deref(), &saved);
        assert!(
            again <= overlap,
            "asked again for {again} bytes: {:?}",
            e.range
        );
    }
}

/// Another file from the same site (another size), or a download nothing waits for: a new
/// row, the waiting one untouched.
#[test]
fn another_file_is_a_download_of_its_own() {
    let rt = runtime();
    let port = 9;
    let old = url::Url::parse(&format!("http://127.0.0.1:{port}/old/data.bin")).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut item = Item::new(1, old.clone(), dir.path().join("data.bin"));
    (item.size, item.downloaded, item.status) = (Some(SIZE), SIZE / 2, Status::Error);
    item.waits_for_address = true;
    let mut app = app_with(rt, vec![item]);
    let ctx = egui::Context::default();
    let other = format!("http://127.0.0.1:{port}/new/data.bin");
    app.handle_command(browser(&other, SIZE + 1, port), &ctx);
    assert_eq!(app.items.len(), 2, "a row of its own");
    let row = get(&app, 1);
    assert_eq!(row.url, old);
    assert!(row.waits_for_address);
    assert_eq!(row.status, Status::Error);
    // Not waiting: the same file is a new row too (as before).
    let mut not_waiting = Item::new(1, old.clone(), dir.path().join("data.bin"));
    (not_waiting.size, not_waiting.status) = (Some(SIZE), Status::Error);
    let mut app = app_with(rt, vec![not_waiting]);
    app.handle_command(browser(&other, SIZE, port), &ctx);
    assert_eq!(app.items.len(), 2);
    assert_eq!(get(&app, 1).url, old);
}

/// Refresh download address: the download waits for a new address (until it starts
/// again).
#[test]
fn refresh_download_address_waits_for_one() {
    let rt = runtime();
    let dir = tempfile::tempdir().unwrap();
    let old = url::Url::parse("http://127.0.0.1:9/old/data.bin").unwrap();
    let mut item = Item::new(1, old, dir.path().join("data.bin"));
    item.status = Status::Stopped;
    let mut app = app_with(rt, vec![item]);
    app.run(Cmd::RefreshAddress, Some(1), &egui::Context::default());
    assert!(get(&app, 1).waits_for_address);
}

/// Only the browser's own hand-off is taken for a waiting row's address: the same download
/// from a script (a command line add with cookies, Referer) is a row of its own, and
/// so is a private window's, or a private row's.
#[test]
fn only_the_browsers_hand_off_gives_a_new_address() {
    let rt = runtime();
    let port = 9;
    let dir = tempfile::tempdir().unwrap();
    let old = url::Url::parse(&format!("http://127.0.0.1:{port}/old/data.bin")).unwrap();
    let waiting = |private: bool| {
        let mut item = Item::new(1, old.clone(), dir.path().join("data.bin"));
        (item.size, item.downloaded, item.status) = (Some(SIZE), SIZE / 2, Status::Error);
        item.waits_for_address = true;
        item.context.private = private;
        item
    };
    let new = format!("http://127.0.0.1:{port}/new/data.bin");
    let ctx = egui::Context::default();
    // A script's add: cookies and Referer, no hand-off.
    let mut app = app_with(rt, vec![waiting(false)]);
    let mut script = browser(&new, SIZE, port);
    script.browser_handoff = false;
    app.handle_command(script, &ctx);
    assert_eq!(app.items.len(), 2, "a script's add is a row of its own");
    assert_eq!(get(&app, 1).url, old);
    assert!(get(&app, 1).waits_for_address);
    // A private row is not taken by a normal window's download.
    let mut app = app_with(rt, vec![waiting(true)]);
    app.handle_command(browser(&new, SIZE, port), &ctx);
    assert_eq!(app.items.len(), 2);
    assert_eq!(get(&app, 1).url, old);
    assert!(!get(&app, 1).live.is_some());
    // A private window's download doesn't take a normal row.
    let mut app = app_with(rt, vec![waiting(false)]);
    let mut private = browser(&new, SIZE, port);
    private.private = true;
    app.handle_command(private, &ctx);
    assert_eq!(app.items.len(), 2);
    assert_eq!(get(&app, 1).url, old);
}

/// A private row saved with Options → "Keep private-window downloads" and read back after a
/// restart (no longer private in memory, but marked) stays apart from a normal window's
/// download, and a failed run of it doesn't make it wait by itself.
#[test]
fn a_private_row_after_a_restart_stays_apart() {
    let rt = runtime();
    let port = 9;
    let dir = tempfile::tempdir().unwrap();
    let old = url::Url::parse(&format!("http://127.0.0.1:{port}/old/data.bin")).unwrap();
    let mut item = Item::new(1, old.clone(), dir.path().join("data.bin"));
    (item.size, item.downloaded, item.status) = (Some(SIZE), SIZE / 2, Status::Error);
    item.waits_for_address = true;
    item.private_window = true;
    // Through the list file: only the mark survives, not the context.
    let json = serde_json::to_string(&item).unwrap();
    assert!(!json.contains("cookies"), "{json}");
    let reloaded: Item = serde_json::from_str(&json).unwrap();
    assert!(!reloaded.context.private && reloaded.is_private_window());
    let mut app = app_with(rt, vec![reloaded]);
    let new = format!("http://127.0.0.1:{port}/new/data.bin");
    app.handle_command(browser(&new, SIZE, port), &egui::Context::default());
    assert_eq!(
        app.items.len(),
        2,
        "the normal download is a row of its own"
    );
    assert_eq!(get(&app, 1).url, old);
    assert!(get(&app, 1).private_window);
}

//! Stop and keep (#1780), end to end against the lab server: an endless stream (no length, no
//! ranges) is kept as a finished file only by the download window's button (`keep_by_hand`).
//! Stop, Stop All and a queue's stop keep nothing, as for any download a server can't resume
//! (as IDM's do).

use super::*;
use cdm_labserver::{Config, LabServer};

fn runtime() -> &'static tokio::runtime::Runtime {
    Box::leak(Box::new(
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap(),
    ))
}

fn app_with(
    rt: &tokio::runtime::Runtime,
    items: Vec<Item>,
    queues: Vec<Queue>,
) -> std::mem::ManuallyDrop<App> {
    let loaded = store::Loaded {
        note: None,
        next_id: 100,
        items,
        columns: None,
        settings: Settings::default(),
        queues,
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

fn get(app: &App, id: u64) -> &Item {
    app.items.iter().find(|i| i.id == id).unwrap()
}

/// The window's frames until `done` (at most 30 s).
fn until(app: &mut App, done: impl Fn(&Item) -> bool) {
    let ctx = egui::Context::default();
    let end = Instant::now() + Duration::from_secs(30);
    while !done(get(app, 1)) {
        let i = get(app, 1);
        assert!(
            Instant::now() < end,
            "never came: {:?} {:?} {}",
            i.status,
            i.error,
            i.downloaded
        );
        app.poll(&ctx);
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The lab's endless stream (a radio's MP3, paced) at `dir/radio.mp3`, not started yet.
fn stream(s: &LabServer, dir: &std::path::Path) -> Item {
    let port = s.addr().port();
    let url = format!("http://127.0.0.1:{port}/gen/1M/radio.mp3?endless=1&seed=41&rate=256K");
    let mut item = Item::new(1, url.parse().unwrap(), dir.join("radio.mp3"));
    item.status = Status::Stopped;
    item
}

/// `stop` on a running endless stream: it ends stopped, its file never finished.
fn stopped_keeps_nothing(how: &str, stop: impl FnOnce(&mut App)) {
    let rt = runtime();
    let s = rt.block_on(LabServer::start(Config::default())).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_with(rt, vec![stream(&s, dir.path())], Vec::new());
    // In the main queue (the app's first), as a download added to it.
    app.queues[0].items = vec![1];
    app.start(1, false);
    until(&mut app, Item::endless);
    stop(&mut app);
    until(&mut app, |i| i.live.is_none());
    let row = get(&app, 1);
    assert_eq!(row.status, Status::Stopped, "{how}");
    assert!(
        !dir.path().join("radio.mp3").exists(),
        "{how}: nothing kept"
    );
}

#[test]
fn stop_keeps_nothing_of_an_endless_stream() {
    stopped_keeps_nothing("Stop", |app| app.stop_by_hand(1));
}

#[test]
fn stop_all_keeps_nothing_of_an_endless_stream() {
    stopped_keeps_nothing("Stop All", |app| app.stop_all());
}

#[test]
fn a_queues_stop_keeps_nothing_of_an_endless_stream() {
    stopped_keeps_nothing("the queue's stop", |app| app.stop_queue(0));
}

/// The download window's Stop and keep: the stream is Complete, what arrived its file.
#[test]
fn the_button_keeps_an_endless_stream() {
    let rt = runtime();
    let s = rt.block_on(LabServer::start(Config::default())).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_with(rt, vec![stream(&s, dir.path())], Vec::new());
    app.start(1, false);
    until(&mut app, Item::endless);
    app.keep_by_hand(1);
    until(&mut app, |i| i.live.is_none());
    let row = get(&app, 1);
    assert_eq!(row.status, Status::Complete);
    let kept = std::fs::metadata(dir.path().join("radio.mp3"))
        .unwrap()
        .len();
    assert!(kept > 0);
    assert_eq!(row.size, Some(kept));
}

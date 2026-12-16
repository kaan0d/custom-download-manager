//! Redownload of a finished download (#1698), end to end against the lab server: the new copy
//! comes in under its part file while the finished file stays as it was, and takes its place,
//! under its name, only as it completes. One that fails or is stopped leaves the finished file;
//! one whose file another program holds keeps it and saves the new copy beside it, and says so.

use super::*;
use cdm_labserver::{Config, Faults, LabServer, content};

const SIZE: u64 = 1 << 20;
/// What the finished file held before its Redownload.
const OLD: &[u8] = b"the finished file the user had";

fn runtime() -> &'static tokio::runtime::Runtime {
    Box::leak(Box::new(
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap(),
    ))
}

fn app_with(rt: &tokio::runtime::Runtime, items: Vec<Item>) -> std::mem::ManuallyDrop<App> {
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

fn server(rt: &tokio::runtime::Runtime, faults: &str) -> LabServer {
    rt.block_on(LabServer::start(Config {
        faults: Faults::parse(faults).unwrap(),
        ..Config::default()
    }))
    .unwrap()
}

fn get(app: &App, id: u64) -> &Item {
    app.items.iter().find(|i| i.id == id).unwrap()
}

/// A finished download of the lab's file `seed` at `dir/data.bin`, its file there the copy
/// the user had (`OLD`).
fn finished(s: &LabServer, dir: &std::path::Path, seed: u64) -> Item {
    let port = s.addr().port();
    let url = format!("http://127.0.0.1:{port}/gen/{SIZE}/data.bin?seed={seed}");
    let dest = dir.join("data.bin");
    std::fs::write(&dest, OLD).unwrap();
    let mut item = Item::new(1, url.parse().unwrap(), dest);
    item.size = Some(SIZE);
    item.downloaded = SIZE;
    item.status = Status::Complete;
    item
}

fn served(seed: u64) -> Vec<u8> {
    let mut want = vec![0; SIZE as usize];
    content::fill(seed, 0, &mut want);
    want
}

/// The folder's file names, sorted.
fn names(dir: &std::path::Path) -> Vec<String> {
    let mut n: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    n.sort();
    n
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

/// The issue's steps: the finished file stays while the new copy comes in, then the new copy
/// takes its place under its name. No "data (1).bin", the row keeps its name, nothing said.
#[test]
fn redownload_replaces_the_finished_file_as_it_completes() {
    let rt = runtime();
    let s = server(rt, "");
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("data.bin");
    let mut app = app_with(rt, vec![finished(&s, dir.path(), 31)]);
    s.set_faults(Faults {
        stall_at: Some(512 << 10),
        ..Faults::default()
    });
    app.redownload(1);
    assert_eq!(get(&app, 1).replace_file.as_deref(), Some(dest.as_path()));
    until(&mut app, |i| i.downloaded > 0);
    // Mid-way: the finished file as it was, the new copy in its part file.
    assert_eq!(std::fs::read(&dest).unwrap(), OLD);
    assert!(cdm_engine::naming::part_path(&dest).exists());
    s.set_faults(Faults::default());
    until(&mut app, |i| i.status == Status::Complete);
    assert_eq!(names(dir.path()), ["data.bin"]);
    assert!(std::fs::read(&dest).unwrap() == served(31), "the new copy");
    let row = get(&app, 1);
    assert_eq!(
        (row.dest.as_path(), row.file_name.as_str()),
        (dest.as_path(), "data.bin")
    );
    assert!(row.replace_file.is_none() && row.not_replaced.is_none());
    assert!(app.notice.is_none());
}

/// A Redownload that fails, at its very end (the file's checksum doesn't match), leaves the
/// finished file as it was; the next one, which completes, still replaces it.
#[test]
fn a_failed_redownload_keeps_the_finished_file() {
    let rt = runtime();
    let s = server(rt, "");
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("data.bin");
    let mut row = finished(&s, dir.path(), 32);
    row.checksum = Some(cdm_engine::verify::Hash {
        algo: cdm_engine::verify::Algo::Sha256,
        value: vec![0; 32],
        origin: cdm_engine::verify::Origin::User,
    });
    let mut app = app_with(rt, vec![row]);
    app.redownload(1);
    until(&mut app, |i| i.status == Status::Error);
    assert_eq!(std::fs::read(&dest).unwrap(), OLD);
    assert!(!dir.path().join("data (1).bin").exists());
    assert_eq!(get(&app, 1).file_name, "data.bin");
    // Again, the checksum right this time: an earlier Redownload's choice still holds.
    app.item(1).unwrap().checksum = None;
    app.redownload(1);
    until(&mut app, |i| i.status == Status::Complete);
    assert_eq!(names(dir.path()), ["data.bin"]);
    assert!(std::fs::read(&dest).unwrap() == served(32), "the new copy");
}

/// Stopped part-way, the finished file stays as it was; resumed, the Redownload completes and
/// replaces it then.
#[test]
fn a_stopped_redownload_keeps_the_finished_file_until_it_completes() {
    let rt = runtime();
    let s = server(rt, "");
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("data.bin");
    let mut app = app_with(rt, vec![finished(&s, dir.path(), 33)]);
    s.set_faults(Faults {
        stall_at: Some(512 << 10),
        ..Faults::default()
    });
    app.redownload(1);
    until(&mut app, |i| i.downloaded > 0);
    app.stop_by_hand(1);
    until(&mut app, |i| i.live.is_none());
    assert_eq!(get(&app, 1).status, Status::Stopped);
    assert_eq!(std::fs::read(&dest).unwrap(), OLD);
    assert!(!dir.path().join("data (1).bin").exists());
    s.set_faults(Faults::default());
    app.start(1, false);
    until(&mut app, |i| i.status == Status::Complete);
    assert_eq!(names(dir.path()), ["data.bin"]);
    assert!(std::fs::read(&dest).unwrap() == served(33), "the new copy");
}

/// Its file moved or deleted since: a plain download to its name.
#[test]
fn a_redownload_whose_file_is_gone_downloads_to_its_name() {
    let rt = runtime();
    let s = server(rt, "");
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("data.bin");
    let mut app = app_with(rt, vec![finished(&s, dir.path(), 34)]);
    std::fs::remove_file(&dest).unwrap();
    app.redownload(1);
    until(&mut app, |i| i.status == Status::Complete);
    assert_eq!(names(dir.path()), ["data.bin"]);
    assert!(std::fs::read(&dest).unwrap() == served(34));
    assert!(app.notice.is_none());
}

/// The finished file open in another program that doesn't let it be deleted, as the new copy
/// completes: it is kept, the new copy saved beside it (the row follows that one), and the
/// window says so, both names in it. Windows only: elsewhere an open file doesn't stop the
/// rename over it (the program goes on reading the old copy).
#[test]
fn a_finished_file_held_open_is_kept_and_the_new_copy_saved_beside_it() {
    use std::os::windows::fs::OpenOptionsExt;
    let rt = runtime();
    let s = server(rt, "");
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("data.bin");
    let mut app = app_with(rt, vec![finished(&s, dir.path(), 35)]);
    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(1) // FILE_SHARE_READ: no delete, no rename over it
        .open(&dest)
        .unwrap();
    app.redownload(1);
    until(&mut app, |i| i.status == Status::Complete);
    drop(held);
    let beside = dir.path().join("data (1).bin");
    assert_eq!(names(dir.path()), ["data (1).bin", "data.bin"]);
    assert_eq!(std::fs::read(&dest).unwrap(), OLD, "the user's file kept");
    assert!(
        std::fs::read(&beside).unwrap() == served(35),
        "the new copy"
    );
    let row = get(&app, 1);
    assert_eq!(row.dest, beside);
    assert!(row.not_replaced.is_none(), "taken by the window");
    let (_, text) = app.notice.clone().expect("said");
    assert!(
        text.contains("data.bin") && text.contains("data (1).bin"),
        "{text}"
    );
    assert!(row.log.iter().any(|(_, t)| *t == text), "in its log too");
}

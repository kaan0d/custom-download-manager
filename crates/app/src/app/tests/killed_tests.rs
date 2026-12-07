//! #1705: CDM killed while a download ran (a crash, End task, a power cut), before its list was
//! saved with the name the run took. The row comes back as the list held it at add, its name
//! still to be numbered at start, with its part file and resume state under that very name.
//! Resume continues it there; it used to start over as "name (1)" and leave the part behind.

use super::fresh_address_tests::{app_with, get, on_disk, runtime};
use super::*;
use cdm_labserver::{Config, Faults, LabServer, content};

const SIZE: u64 = 4 << 20;
const SEED: u64 = 1705;

fn server(rt: &tokio::runtime::Runtime) -> (LabServer, url::Url) {
    let s = rt
        .block_on(LabServer::start(Config {
            faults: Faults::parse("rate=4M").unwrap(),
            ..Config::default()
        }))
        .unwrap();
    let url = s.url(&format!("/gen/{SIZE}/data.bin?seed={SEED}"));
    (s, url.parse().unwrap())
}

/// What a killed run of `url` leaves at `dest`: part of the file and its resume state.
fn cut_off(
    rt: &tokio::runtime::Runtime,
    s: &LabServer,
    url: &url::Url,
    dest: &std::path::Path,
) -> cdm_engine::state::ResumeState {
    let faults = s.faults();
    s.set_faults(Faults {
        stall_at: Some(1 << 20),
        ..faults.clone()
    });
    let dl = {
        let _in = rt.enter();
        Download::start(
            Request {
                url: url.clone(),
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
    settled(rt, s);
    let saved = cdm_engine::state::ResumeState::load(&state_path(dest)).unwrap();
    assert!(saved.downloaded() > 0 && saved.downloaded() < SIZE);
    saved
}

fn settled(rt: &tokio::runtime::Runtime, s: &LabServer) {
    rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(10), s.settled())
            .await
            .expect("the lab server settles")
    });
}

/// The row as the list saved at add holds it: nothing downloaded, its name to be numbered.
fn as_added(id: u64, url: &url::Url, dest: &std::path::Path) -> Item {
    let mut item = Item::new(id, url.clone(), dest.to_owned());
    item.number_at_start = true;
    item
}

fn finish(app: &mut App, id: u64) {
    let ctx = egui::Context::default();
    let end = Instant::now() + Duration::from_secs(30);
    while get(app, id).status != Status::Complete {
        let row = get(app, id);
        assert!(
            Instant::now() < end,
            "it never finished: {:?} {:?}",
            row.status,
            row.error
        );
        app.poll(&ctx);
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn resume_after_a_kill_continues_the_download_under_its_name() {
    let rt = runtime();
    let (s, url) = server(rt);
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("data.bin");
    let saved = cut_off(rt, &s, &url, &dest);
    let mut app = app_with(rt, vec![as_added(1, &url, &dest)]);
    s.clear_log();
    app.start(1, false);
    finish(&mut app, 1);
    assert_eq!(get(&app, 1).dest, dest);
    let mut names: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["data.bin"], "one file, its part and state gone");
    let data = std::fs::read(&dest).unwrap();
    let mut want = vec![0; SIZE as usize];
    content::fill(SEED, 0, &mut want);
    assert!(data == want, "content mismatch");
    // Continued: of what was on disk only each part's few bytes of check are asked again.
    settled(rt, &s);
    let log = s.log();
    assert!(!log.is_empty());
    let overlap = Options::default().verify_overlap;
    for e in &log {
        let again = on_disk(e.range.as_deref(), &saved);
        assert!(again <= overlap, "asked again for {again}: {:?}", e.range);
    }
}

/// The name is numbered as before when it is another row's: a second download of the same
/// address, added while the first one is stopped part-way at that name, never takes the
/// first one's part.
#[test]
fn a_name_that_is_another_rows_is_still_numbered() {
    let rt = runtime();
    let (s, url) = server(rt);
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("data.bin");
    let saved = cut_off(rt, &s, &url, &dest);
    let mut first = Item::new(2, url.clone(), dest.clone());
    first.downloaded = saved.downloaded();
    first.size = Some(SIZE);
    first.status = Status::Stopped;
    let mut app = app_with(rt, vec![first, as_added(1, &url, &dest)]);
    app.start(1, false);
    finish(&mut app, 1);
    assert_eq!(get(&app, 1).dest, dir.path().join("data (1).bin"));
    assert_eq!(std::fs::metadata(&get(&app, 1).dest).unwrap().len(), SIZE);
    let untouched = cdm_engine::state::ResumeState::load(&state_path(&dest)).unwrap();
    assert_eq!(untouched, saved, "the first row's state is as it was");
}

/// #2278: a copy that ended to start again after its graphics device was lost (a driver
/// reset) left its running download as the list saved it, stopped at the next start; the new
/// copy carries it on from where it was, and leaves the others as they were.
#[test]
fn downloads_running_before_a_lost_device_go_on_in_the_new_copy() {
    let rt = runtime();
    let (s, url) = server(rt);
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("data.bin");
    let saved = cut_off(rt, &s, &url, &dest);
    let mut running = Item::new(1, url.clone(), dest.clone());
    running.downloaded = saved.downloaded();
    running.size = Some(SIZE);
    running.status = Status::Stopped;
    let mut stopped = Item::new(2, url.clone(), dir.path().join("other.bin"));
    stopped.status = Status::Stopped;
    let mut app = app_with(rt, vec![running, stopped]);
    s.clear_log();
    // 1 ran in the last copy; 7 is no row of this list.
    app.resume_at_start(vec![1, 7]);
    app.resume_pending();
    assert_eq!(get(&app, 1).status, Status::Downloading);
    assert_eq!(
        get(&app, 2).status,
        Status::Stopped,
        "not running before: stays"
    );
    finish(&mut app, 1);
    assert_eq!(std::fs::metadata(&dest).unwrap().len(), SIZE);
    // Carried on: of what was on disk only each part's few bytes of check are asked again.
    settled(rt, &s);
    let overlap = Options::default().verify_overlap;
    for e in &s.log() {
        assert!(
            on_disk(e.range.as_deref(), &saved) <= overlap,
            "{:?}",
            e.range
        );
    }
    // Once: a later tick starts nothing again.
    app.resume_pending();
    assert_eq!(get(&app, 2).status, Status::Stopped);
}

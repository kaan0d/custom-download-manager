//! The window never waits for the downloads' disk as it starts (found with #1170): the resume
//! states are read beside it, a video's place too.

use super::*;
use crate::resumeread::Loader;
use cdm_engine::state::ResumeState;
use std::path::Path;
use std::sync::{Arc, Mutex};

/// Far less than a share's 21 s. The fake disk stays held throughout each call timed with
/// it, so a call that waited for it would never return; the bound only leaves room for a
/// slow machine's first use of what is loaded once (the interface's catalogs).
const AT_ONCE: Duration = Duration::from_secs(5);

pub(super) fn app_with(items: Vec<Item>) -> std::mem::ManuallyDrop<App> {
    app_with_start(items, crate::Start::Shown)
}

fn app_with_start(items: Vec<Item>, start: crate::Start) -> std::mem::ManuallyDrop<App> {
    let rt = Box::leak(Box::new(
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap(),
    ));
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
        start,
    ))
}

fn address(name: &str) -> url::Url {
    url::Url::parse(&format!("http://127.0.0.1:9/{name}")).unwrap()
}

fn row(id: u64, dest: PathBuf, status: Status) -> Item {
    let name = dest.file_name().unwrap().to_string_lossy().into_owned();
    let mut i = Item::new(id, address(&name), dest);
    i.status = status;
    i
}

fn state_of(url: url::Url, dest: &Path, done: u64) -> ResumeState {
    let mut s = ResumeState::new(url.clone(), url, dest.to_owned(), 100, Default::default());
    s.segments = vec![cdm_engine::planner::SavedSegment {
        start: 0,
        cursor: done,
        end: 100,
    }];
    s
}

fn get(app: &App, id: u64) -> &Item {
    app.items.iter().find(|i| i.id == id).unwrap()
}

/// Calls `step` until `done` says so (10 s at most).
fn until(app: &mut App, step: fn(&mut App), done: impl Fn(&App) -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        step(app);
        if done(app) {
            return;
        }
        assert!(Instant::now() < end, "it never came");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A row on a place that doesn't answer (a network share; here a loader held back).
fn dead_place() -> PathBuf {
    PathBuf::from(r"\\192.0.2.1\share\x.bin")
}

/// A loader that answers at once, but for `dead_place`, which waits for `gate`. States: 40 of
/// 100 bytes for a.bin, 60 for x.bin, and b.bin's is another address's.
fn loader(gate: Arc<Mutex<()>>, asked: Arc<Mutex<Vec<PathBuf>>>) -> Loader {
    Arc::new(move |dest: &Path| {
        asked.lock().unwrap().push(dest.to_owned());
        let name = dest.file_name()?.to_string_lossy().into_owned();
        match name.as_str() {
            "x.bin" => {
                drop(gate.lock().unwrap());
                Some(state_of(address("x.bin"), dest, 60))
            }
            "a.bin" => Some(state_of(address("a.bin"), dest, 40)),
            "b.bin" => Some(state_of(address("elsewhere/b.bin"), dest, 90)),
            _ => None,
        }
    })
}

/// At start the window opens with the list as saved: reading the states returns at once,
/// each row takes its own when it comes (a place that hangs holds only its own row), a
/// state under a row's name for another address isn't its (#442), and only the engine's
/// unfinished downloads are read.
#[test]
fn resume_states_are_read_beside_the_window() {
    let dir = tempfile::tempdir().unwrap();
    let mut dead = row(2, dead_place(), Status::Stopped);
    (dead.downloaded, dead.size) = (7, Some(10));
    let mut b = row(3, dir.path().join("b.bin"), Status::Stopped);
    b.size = Some(5);
    let mut video = row(5, dir.path().join("v.mp4"), Status::Stopped);
    video.video = Some(model::VideoSpec {
        selector: "b".into(),
        subs: Default::default(),
        parts: Vec::new(),
        named: false,
        chapter_files: Vec::new(),
        duration: None,
        part: None,
    });
    let mut app = app_with(vec![
        row(1, dir.path().join("a.bin"), Status::Queued),
        dead,
        b,
        row(4, dir.path().join("c.bin"), Status::Complete),
        video,
    ]);
    let gate = Arc::new(Mutex::new(()));
    let held = gate.lock().unwrap();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let at = Instant::now();
    app.read_resume_states(loader(gate.clone(), asked.clone()), || {});
    assert!(at.elapsed() < AT_ONCE, "the window doesn't wait");
    // Until its read comes, a row is as the list saved it, and owns its state (asked of no
    // disk: its place is kept, and no other row takes it).
    assert_eq!((get(&app, 2).downloaded, get(&app, 2).size), (7, Some(10)));
    assert!(get(&app, 2).owns_resume_state() && get(&app, 2).holds_place());
    until(&mut app, App::apply_state_reads, |app| {
        !app.state_reads.pending(1) && !app.state_reads.pending(3)
    });
    assert_eq!(
        (get(&app, 1).downloaded, get(&app, 1).size),
        (40, Some(100))
    );
    assert!(get(&app, 1).owns_resume_state());
    assert_eq!((get(&app, 3).downloaded, get(&app, 3).size), (0, Some(5)));
    assert!(!get(&app, 3).owns_resume_state(), "another address's state");
    // The place that hangs holds its own row only.
    assert!(app.state_reads.pending(2));
    assert_eq!(get(&app, 2).downloaded, 7);
    drop(held);
    until(&mut app, App::apply_state_reads, |app| {
        get(app, 2).downloaded == 60
    });
    let mut read = asked.lock().unwrap().clone();
    read.sort();
    let mut want = vec![
        dir.path().join("a.bin"),
        dir.path().join("b.bin"),
        dead_place(),
    ];
    want.sort();
    assert_eq!(read, want, "the finished one and the video aren't read");
}

/// A row started before its state has come starts at once: the engine reads the state on
/// its own task. The read that comes later is dropped (it would undo the run's progress), and
/// the run shows what the row showed until the engine knows.
#[test]
fn a_row_started_before_its_state_comes_doesnt_wait_for_it() {
    let mut dead = row(2, dead_place(), Status::Stopped);
    (dead.downloaded, dead.size) = (7, Some(10));
    let mut app = app_with(vec![dead]);
    let gate = Arc::new(Mutex::new(()));
    let held = gate.lock().unwrap();
    let asked = Arc::new(Mutex::new(Vec::new()));
    app.read_resume_states(loader(gate.clone(), asked), || {});
    let at = Instant::now();
    app.start(2, false);
    assert!(
        at.elapsed() < AT_ONCE,
        "the start doesn't wait for the disk"
    );
    let item = get(&app, 2);
    assert!(item.live.is_some() && item.status == Status::Downloading);
    assert_eq!(item.live.as_ref().unwrap().dl.snapshot().downloaded, 7);
    assert!(item.state_here.is_none() && !app.state_reads.pending(2));
    drop(held);
    std::thread::sleep(Duration::from_millis(200));
    app.apply_state_reads();
    assert_eq!(get(&app, 2).downloaded, 7, "the late read is dropped");
}

fn add(dir: &Path, name: &str) -> crate::videodlg::VideoAdd {
    crate::videodlg::VideoAdd {
        page: address("watch"),
        selector: "b".into(),
        dest: dir.join(name),
        size: None,
        start_now: false,
        context: Default::default(),
        subs: Default::default(),
        remember: None,
        preloaded: None,
        named: false,
        duration: None,
        part: None,
    }
}

/// Download video names its file without reading the folder on the window's thread: the row
/// shows the name as given, a start before the answer waits (counted running by its queue,
/// nothing launched; Stop drops it), and it takes the numbered name and starts once the
/// folder has answered.
#[test]
fn a_videos_name_is_looked_at_beside_the_window() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("talk.webm"), b"someone's").unwrap();
    let mut app = app_with(Vec::new());
    let gate = Arc::new(Mutex::new(()));
    let held = gate.lock().unwrap();
    app.video_places = crate::videoplace::VideoPlaces::new({
        let gate = gate.clone();
        Arc::new(move |item: &Item, items: &[Item]| {
            drop(gate.lock().unwrap());
            video_place(item, items)
        })
    });
    let at = Instant::now();
    app.add_video(add(dir.path(), "Talk.mp4"));
    assert!(
        at.elapsed() < AT_ONCE,
        "added without waiting for the folder"
    );
    let id = app.items.last().unwrap().id;
    assert_eq!(get(&app, id).dest, dir.path().join("Talk.mp4"));
    assert!(get(&app, id).number_at_start);
    // Started meanwhile: it waits, its queue counts it running, nothing runs yet.
    app.start(id, false);
    assert!(app.video_places.waiting(id) && get(&app, id).live.is_none());
    assert_eq!(
        app.member_of(get(&app, id), Instant::now()),
        Member::Running
    );
    // Stopped while it waited: it doesn't start when the answer comes.
    app.stop(id);
    assert!(!app.video_places.waiting(id));
    // Started again; the answer then starts it.
    app.start(id, false);
    drop(held);
    until(&mut app, App::apply_video_places, |app| {
        !app.video_places.waiting(id)
    });
    let item = get(&app, id);
    assert_eq!(item.dest, dir.path().join("Talk (1).mp4"));
    assert_eq!(item.file_name, "Talk (1).mp4");
    assert!(!item.number_at_start);
    app.stop(id);
}

/// Two videos of one name added together are looked at together: both may find the stem
/// free, and the second answer taken finds the first row under it and asks again.
#[test]
fn two_videos_of_one_name_get_two_names() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_with(Vec::new());
    app.add_video(add(dir.path(), "Talk.mp4"));
    app.add_video(add(dir.path(), "Talk.mp4"));
    until(&mut app, App::apply_video_places, |app| {
        app.items.iter().all(|i| !i.number_at_start)
    });
    let mut names: Vec<&str> = app.items.iter().map(|i| i.file_name.as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, ["Talk (1).mp4", "Talk.mp4"]);
}

/// [`app_with`] on a runtime that runs: the downloads started run their tasks.
fn app_running(items: Vec<Item>) -> std::mem::ManuallyDrop<App> {
    let rt = Box::leak(Box::new(
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap(),
    ));
    let loaded = store::Loaded {
        note: None,
        next_id: 100,
        items,
        columns: None,
        settings: Settings::default(),
        queues: Vec::new(),
    };
    let (_, commands) = std::sync::mpsc::channel();
    std::mem::ManuallyDrop::new(App::assemble(
        &egui::Context::default(),
        rt.handle().clone(),
        commands,
        loaded,
        crate::Start::Shown,
    ))
}

/// The app's deletes on a disk that answers once the returned guard is dropped (every file
/// in `dir`); the files deleted, in order.
fn slow_deletes(
    app: &mut App,
    dir: &Path,
) -> (std::sync::MutexGuard<'static, ()>, Arc<Mutex<Vec<PathBuf>>>) {
    let gate: &'static Mutex<()> = Box::leak(Box::new(Mutex::new(())));
    let held = gate.lock().unwrap();
    let seen: Arc<Mutex<Vec<PathBuf>>> = Arc::default();
    let (dir, record) = (dir.to_owned(), seen.clone());
    app.deleter = crate::deleter::Deleter::with(
        move |p| {
            if p.starts_with(&dir) {
                drop(gate.lock().unwrap());
            }
            record.lock().unwrap().push(p.to_owned());
            std::fs::remove_file(p)
        },
        |_| {},
    );
    (held, seen)
}

/// Redownload deletes the old state and part file beside the window, and its start waits
/// for that on its own task: the call returns at once, nothing is started at the place nor
/// resumed from the old state while the disk holds the delete (a state that doesn't read
/// would fail it at once), and it goes on once it is done.
#[test]
fn a_redownload_waits_for_its_old_files_beside_the_window() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.bin");
    std::fs::write(state_path(&a), b"not a state").unwrap();
    std::fs::write(cdm_engine::naming::part_path(&a), b"old part").unwrap();
    std::fs::write(&a, b"the finished file").unwrap();
    let mut app = app_running(vec![row(1, a.clone(), Status::Complete)]);
    let (held, seen) = slow_deletes(&mut app, dir.path());
    let at = Instant::now();
    app.redownload(1);
    assert!(at.elapsed() < AT_ONCE, "the window doesn't wait");
    assert!(get(&app, 1).live.is_some());
    std::thread::sleep(Duration::from_millis(500));
    let run = get(&app, 1).live.as_ref().unwrap().dl.snapshot();
    assert!(run.failure.is_none(), "waits: {:?}", run.failure);
    assert!(state_path(&a).exists());
    assert!(
        a.exists(),
        "Redownload keeps the finished file until the new one is whole"
    );
    drop(held);
    // Every batch handed over done: the state file gone is not enough, its part file goes
    // after it on the delete thread (b's was still to come now and then on a busy runner).
    assert!(
        app.deleter.finish(Duration::from_secs(10)),
        "the deletes never came"
    );
    // A copy, so that a failed comparison doesn't poison the lock the delete thread records in.
    let seen = seen.lock().unwrap().clone();
    assert_eq!(
        seen,
        [state_path(&a), cdm_engine::naming::part_path(&a),],
        "in order, the finished file of a Redownload kept"
    );
    // Started from scratch (failing on an address nothing answers), never from the old state.
    std::thread::sleep(Duration::from_millis(500));
    let run = get(&app, 1).live.as_ref().unwrap().dl.snapshot();
    assert!(
        !matches!(run.failure, Some(cdm_engine::Error::BadState(_))),
        "{:?}",
        run.failure
    );
    app.stop(1);
}

/// Adding an address already in the list as a finished download doesn't look at its file on
/// the window's thread (#342's check, 21 s for a share that is off): the add waits for the
/// look beside the window, then goes on with its answer: its file is there, so both adds
/// come beside it under numbered names.
#[test]
fn a_duplicates_finished_file_is_looked_at_beside_the_window() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.bin");
    std::fs::write(&a, b"the old copy").unwrap();
    let mut app = app_with(vec![row(1, a.clone(), Status::Complete)]);
    let gate = Arc::new(Mutex::new(()));
    let held = gate.lock().unwrap();
    app.gone_check = {
        let gate = gate.clone();
        Arc::new(move |dest: &Path| {
            drop(gate.lock().unwrap());
            model::finished_file_gone(Status::Complete, dest)
        })
    };
    let add = || ipc::Command {
        url: Some(address("a.bin").to_string()),
        silent: true,
        later: true,
        ..Default::default()
    };
    let ctx = egui::Context::default();
    let at = Instant::now();
    app.handle_command(add(), &ctx);
    app.handle_command(add(), &ctx);
    assert!(at.elapsed() < AT_ONCE, "the window doesn't wait");
    assert_eq!(app.items.len(), 1, "the adds wait for the look");
    assert_eq!(app.gone_looks.len(), 1, "one look for both");
    app.apply_gone_looks(&ctx);
    assert_eq!(app.items.len(), 1);
    drop(held);
    until(
        &mut app,
        |app| app.apply_gone_looks(&egui::Context::default()),
        |app| app.gone_looks.is_empty(),
    );
    assert_eq!(app.items.len(), 3, "its file there: both added beside it");
    assert!(a.exists());
}

/// A download whose name another row has (#442) doesn't look at the disk on the window's
/// thread as it starts: whether that row holds the place (its finished file here) and which
/// name is free are looked at beside the window; the start waits meanwhile (its queue counts
/// it running), then goes on under the free name. One with no other row of its name, or
/// with data of its own, starts at once.
#[test]
fn a_shared_name_is_looked_at_beside_the_window() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.bin");
    std::fs::write(&a, b"row 1's finished file").unwrap();
    let mut app = app_with(vec![
        row(1, a.clone(), Status::Complete),
        row(2, a.clone(), Status::Queued),
        row(3, dir.path().join("b.bin"), Status::Queued),
    ]);
    let gate = Arc::new(Mutex::new(()));
    let held = gate.lock().unwrap();
    app.video_places = crate::videoplace::VideoPlaces::new({
        let gate = gate.clone();
        Arc::new(move |item: &Item, items: &[Item]| {
            drop(gate.lock().unwrap());
            video_place(item, items)
        })
    });
    let at = Instant::now();
    app.start(2, false);
    app.start(3, false);
    assert!(at.elapsed() < AT_ONCE, "the window doesn't wait");
    assert!(app.video_places.waiting(2) && get(&app, 2).live.is_none());
    assert_eq!(app.member_of(get(&app, 2), Instant::now()), Member::Running);
    assert!(
        get(&app, 3).live.is_some(),
        "no other row of its name: started"
    );
    // The answer starts it.
    drop(held);
    until(&mut app, App::apply_video_places, |app| {
        !app.video_places.waiting(2)
    });
    assert_eq!(get(&app, 2).dest, dir.path().join("a (1).bin"));
    app.stop(2);
    app.stop(3);
}

/// A playlist's videos are named without reading their folder on the window's thread: apart
/// from one another and from the other downloads there at once, and numbered on past the
/// folder's files as each starts (beside the window).
#[test]
fn a_playlists_names_leave_the_folder_to_their_starts() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("Talk.mp4"), b"someone's").unwrap();
    let mut app = app_with(Vec::new());
    app.add_playlist(crate::playlistdlg::PlaylistAdd {
        entries: vec![
            (address("watch?v=1"), "Talk".into()),
            (address("watch?v=2"), "Talk".into()),
        ],
        selector: "b".into(),
        ext: "mp4",
        folder: dir.path().to_owned(),
        start_now: false,
        context: Default::default(),
    });
    let names: Vec<&str> = app.items.iter().map(|i| i.file_name.as_str()).collect();
    assert_eq!(names, ["Talk.mp4", "Talk (1).mp4"]);
    assert!(app.items.iter().all(|i| i.number_at_start));
    let copies: Vec<Item> = app.items.iter().map(Item::place_copy).collect();
    assert_eq!(
        video_place(&copies[0], &copies),
        Some(dir.path().join("Talk (1).mp4")),
        "numbered past the folder's file as it starts"
    );
}

/// A new address rewrites the resume state beside the window, after the
/// deletes before it: the call returns at once, and the row's start waits for it.
#[test]
fn a_new_address_is_written_beside_the_window() {
    let dir = tempfile::tempdir().unwrap();
    let (a, gone) = (dir.path().join("a.bin"), dir.path().join("gone.bin"));
    state_of(address("a.bin"), &a, 40)
        .write(&state_path(&a))
        .unwrap();
    std::fs::write(&gone, b"x").unwrap();
    let mut app = app_with(vec![
        row(1, a.clone(), Status::Stopped),
        row(2, gone.clone(), Status::Complete),
    ]);
    let (held, _) = slow_deletes(&mut app, dir.path());
    app.remove_downloads(&[2], true);
    let new = address("moved/a.bin");
    let at = Instant::now();
    take_address(app.item(1).unwrap(), new.clone());
    app.rewrite_state(1, Some(new.clone()));
    assert!(at.elapsed() < AT_ONCE, "the window doesn't wait");
    assert_eq!(get(&app, 1).url, new);
    assert!(
        cdm_engine::naming::being_cleared(dir.path()),
        "its start would wait"
    );
    let saved = || ResumeState::load(&state_path(&a)).unwrap();
    assert_eq!(
        saved().url,
        address("a.bin"),
        "not yet: after the delete before it"
    );
    drop(held);
    assert!(app.deleter.finish(Duration::from_secs(10)));
    assert_eq!((saved().url, saved().final_url), (new.clone(), new));
    assert!(!gone.exists());
}

/// Overwriting a duplicate deletes its files beside the window: the call returns at once.
#[test]
fn an_overwritten_duplicate_is_deleted_beside_the_window() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.bin");
    std::fs::write(&a, b"the old copy").unwrap();
    let mut app = app_with(vec![row(1, a.clone(), Status::Complete)]);
    let (held, seen) = slow_deletes(&mut app, dir.path());
    let at = Instant::now();
    app.replace(1, true);
    assert!(at.elapsed() < AT_ONCE, "the window doesn't wait");
    assert!(app.items.is_empty() && a.exists());
    drop(held);
    assert!(app.deleter.finish(Duration::from_secs(10)));
    assert!(!a.exists());
    assert_eq!(
        seen.lock().unwrap().last(),
        Some(&a),
        "the finished file last"
    );
}

#[test]
fn show_for_dialog_leaves_main_window_hidden() {
    let mut app = app_with(vec![]);
    app.hidden = true;
    let ctx = egui::Context::default();
    app.show_for_dialog(&ctx);
    assert!(app.hidden, "main window must stay hidden when dialog opens");
}

/// A browser download asks in a corner card: the same address again adds no second card,
/// and quitting queues every card still open as Download Later.
#[test]
fn browser_downloads_wait_in_corner_cards_and_quitting_queues_them() {
    let mut app = app_with(vec![]);
    for name in ["a.zip", "b.zip", "a.zip"] {
        let cmd = ipc::Command {
            name: Some(name.to_owned()),
            ..Default::default()
        };
        app.corner.offer(address(name), cmd, 1, 10);
    }
    app.keep_unseen();
    let queued: Vec<String> = app.queues[0]
        .items
        .iter()
        .filter_map(|id| app.items.iter().find(|i| i.id == *id))
        .map(|i| i.url.path().trim_start_matches('/').to_owned())
        .collect();
    assert_eq!(queued, ["a.zip", "b.zip"]);
    assert!(app.corner.take_all().is_empty());
}

#[test]
fn start_hidden_waits_for_tray() {
    let app = app_with_start(vec![], crate::Start::Hidden);
    assert!(app.hidden, "Start::Hidden must start hidden");
    assert!(
        app.tray_wait.is_some(),
        "Start::Hidden must set tray_wait like session startup"
    );
    assert!(
        app.tray_wait_browser,
        "Start::Hidden must record browser origin for log messages"
    );

    let app_session = app_with_start(vec![], crate::Start::Session);
    assert!(app_session.hidden, "Start::Session must start hidden");
    assert!(
        app_session.tray_wait.is_some(),
        "Start::Session must set tray_wait for session startup"
    );
    assert!(
        !app_session.tray_wait_browser,
        "Start::Session was not started from browser"
    );
}

#[test]
fn session_start_waits_for_an_open_window_before_asking_about_setup() {
    let mut app = app_with_start(vec![], crate::Start::Session);
    let ctx = egui::Context::default();
    assert!(!app.settings.helpers_asked);

    let mut frame = ctx.run_ui(egui::RawInput::default(), |ui| {
        app.first_start_setup(ui.ctx());
    });
    frame.textures_delta.clear();
    assert!(
        !app.setup_weighed,
        "a hidden start must leave setup pending"
    );
    assert!(app.setup.is_none());

    app.hidden = false;
    let mut minimized = egui::RawInput::default();
    minimized
        .viewports
        .entry(egui::ViewportId::ROOT)
        .or_default()
        .minimized = Some(true);
    let mut frame = ctx.run_ui(minimized, |ui| {
        app.first_start_setup(ui.ctx());
    });
    frame.textures_delta.clear();
    assert!(
        !app.setup_weighed,
        "a minimized start must leave setup pending"
    );

    let mut frame = ctx.run_ui(egui::RawInput::default(), |ui| {
        app.first_start_setup(ui.ctx());
    });
    frame.textures_delta.clear();
    assert!(app.setup_weighed);
    // With the helpers and the extension already on this machine there is nothing to ask,
    // and the setup counts as done instead.
    assert!(
        app.setup.is_some() || app.settings.helpers_asked,
        "opening the window must weigh the setup"
    );
}

#[test]
fn command_with_hidden_flag_alone_does_not_show_window() {
    let mut app = app_with(vec![]);
    app.hidden = true;
    let ctx = egui::Context::default();
    let cmd = cdm_ipc::Command {
        hidden: true,
        ..Default::default()
    };
    app.handle_command(cmd, &ctx);
    assert!(
        app.hidden,
        "handing /fromhost to an already running app must not call show_window"
    );
}

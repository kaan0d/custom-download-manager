//! #1563: finished files never inherit an earlier delete choice, and nothing leaves the disk
//! without the question: a list from 0.5.2 that remembered the box ticked, with the question
//! turned off, deleted finished files with every Delete All Completed.

use super::*;
use std::path::Path;

/// An App over `items` with the settings a 0.5.2 list saved: the box remembered ticked, the
/// question on or off.
pub(super) fn app_from_052(items: Vec<Item>, confirm: bool) -> std::mem::ManuallyDrop<App> {
    let rt = Box::leak(Box::new(
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap(),
    ));
    let settings: Settings = serde_json::from_value(serde_json::json!({
        "confirm_delete": confirm,
        "delete_files_too": true,
    }))
    .unwrap();
    let loaded = store::Loaded {
        note: None,
        next_id: 100,
        items,
        columns: None,
        settings,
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

/// Two finished downloads and a stopped one, each with its file on the disk.
pub(super) fn three(dir: &Path) -> (Vec<Item>, [PathBuf; 3]) {
    let paths = ["a.bin", "b.bin", "c.bin"].map(|n| dir.join(n));
    let items = paths
        .iter()
        .zip([Status::Complete, Status::Complete, Status::Stopped])
        .enumerate()
        .map(|(n, (dest, status))| {
            std::fs::write(dest, b"finished").unwrap();
            let name = dest.file_name().unwrap().to_string_lossy().into_owned();
            let url = url::Url::parse(&format!("http://127.0.0.1:9/{name}")).unwrap();
            let mut i = Item::new(n as u64 + 1, url, dest.clone());
            i.status = status;
            i
        })
        .collect();
    (items, paths)
}

fn ids(app: &App) -> Vec<u64> {
    app.items.iter().map(|i| i.id).collect()
}

#[test]
fn finished_downloads_leave_the_list_by_age_and_keep_their_files() {
    let dir = tempfile::tempdir().unwrap();
    let (items, paths) = three(dir.path());
    let mut app = app_from_052(items, true);
    app.settings.clear_finished = 2;
    app.clear_finished_tick(1_000);
    app.clear_finished_tick(1_000 + 3_599);
    assert_eq!(ids(&app), [1, 2, 3], "not an hour yet");
    app.clear_finished_tick(1_000 + 3_600);
    assert_eq!(ids(&app), [3], "the unfinished one stays");
    assert!(paths.iter().all(|p| p.is_file()));
}

#[test]
fn without_the_question_deleting_only_takes_rows_off_the_list() {
    let dir = tempfile::tempdir().unwrap();
    let (items, files) = three(dir.path());
    let mut app = app_from_052(items, false);
    let ctx = egui::Context::default();
    app.run(Cmd::Remove, Some(2), &ctx);
    assert!(app.armed_delete.is_none(), "not asked");
    assert_eq!(ids(&app), [1, 3]);
    assert!(app.deleter.finish(Duration::from_secs(10)));
    assert!(files.iter().all(|f| f.exists()));
    assert_eq!(app.can_undo_clear().map(|u| u.0), Some(1));
    app.undo_clear();
    assert_eq!(ids(&app), [1, 2, 3], "taken back to its place");
}

#[test]
fn delete_asks_in_place_only_when_a_part_would_be_lost() {
    let dir = tempfile::tempdir().unwrap();
    let (items, files) = three(dir.path());
    let mut app = app_from_052(items, true);
    let ctx = egui::Context::default();
    // The unfinished download's part goes with it: asked.
    app.run(Cmd::Remove, Some(3), &ctx);
    assert_eq!(app.armed(&ctx).map(|a| (a.0, a.1)), Some((false, 1)));
    assert_eq!(ids(&app), [1, 2, 3], "nothing gone before the answer");
    app.selection.set(2);
    assert!(app.armed(&ctx).is_none(), "the question goes");
    app.delete_armed(true);
    assert_eq!(ids(&app), [1, 2, 3]);
    // A finished one only leaves the list: not asked.
    app.run(Cmd::Remove, Some(2), &ctx);
    assert!(app.armed_delete.is_none());
    assert_eq!(ids(&app), [1, 3]);
    assert!(app.deleter.finish(Duration::from_secs(10)));
    assert!(files.iter().all(|f| f.exists()));
}

/// #1563: nothing leaves the disk unasked, whatever Options says.
#[test]
fn remove_with_files_asks_even_without_the_question() {
    let dir = tempfile::tempdir().unwrap();
    let (items, files) = three(dir.path());
    let mut app = app_from_052(items, false);
    let ctx = egui::Context::default();
    app.selection.set_many(&[1, 2, 3]);
    app.settings.delete_files = true;
    app.run(Cmd::Remove, None, &ctx);
    app.settings.delete_files = false;
    assert_eq!(app.armed(&ctx).map(|a| (a.0, a.1)), Some((true, 3)));
    assert_eq!(ids(&app), [1, 2, 3]);
    assert!(files.iter().all(|f| f.exists()));
}

#[test]
fn delete_with_files_leaves_unrelated_files_beside_split_video() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let main_video = d.join("Song.mp4");
    let chapter_1 = d.join("Song - 01 - Intro.mp4");
    let user_file = d.join("Song - Live.mp4");
    std::fs::write(&main_video, b"main").unwrap();
    std::fs::write(&chapter_1, b"ch1").unwrap();
    std::fs::write(&user_file, b"user").unwrap();

    let url = url::Url::parse("https://example.com/watch?v=song").unwrap();
    let mut item = Item::new(1, url, main_video.clone());
    item.status = Status::Complete;
    item.video = Some(crate::model::VideoSpec {
        selector: "best".into(),
        subs: Default::default(),
        parts: Vec::new(),
        named: false,
        chapter_files: vec![chapter_1.clone()],
        duration: None,
        part: None,
    });

    let mut app = app_from_052(vec![item], false);
    let ctx = egui::Context::default();
    app.settings.delete_files = true;
    app.run(Cmd::Remove, Some(1), &ctx);
    app.settings.delete_files = false;
    app.delete_armed(true);
    assert!(app.deleter.finish(Duration::from_secs(10)));

    assert!(!main_video.exists(), "main video deleted");
    assert!(!chapter_1.exists(), "chapter file deleted");
    assert!(user_file.exists(), "Song - Live.mp4 must survive deletion");
}

#[test]
fn deleting_an_unfinished_download_takes_its_part_file_and_clearing_can_be_undone() {
    let dir = tempfile::tempdir().unwrap();
    let (items, files) = three(dir.path());
    let part = cdm_engine::naming::part_path(&files[2]);
    std::fs::write(&part, b"so far").unwrap();
    let mut app = app_from_052(items, false);
    let ctx = egui::Context::default();

    app.run(Cmd::ClearFinished, None, &ctx);
    assert_eq!(ids(&app), [3]);
    app.undo_clear();
    assert_eq!(ids(&app), [1, 2, 3], "back in their places");

    app.run(Cmd::Remove, Some(3), &ctx);
    assert_eq!(ids(&app), [1, 2, 3], "asked: its part goes with it");
    app.delete_armed(false);
    assert_eq!(ids(&app), [1, 2]);
    let start = std::time::Instant::now();
    while part.exists() && start.elapsed() < std::time::Duration::from_secs(10) {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(!part.exists());
    assert!(files.iter().all(|f| f.is_file()), "no whole file goes");
}

/// The row's three dots and its right-click menu delete a running download as the Delete key
/// does: it is cancelled and goes, unasked. The dots have Stop and Resume too.
#[test]
fn the_menus_delete_a_running_download_as_the_key_does() {
    let dir = tempfile::tempdir().unwrap();
    let (mut items, _) = three(dir.path());
    let page = url::Url::parse("https://videos.test/watch?v=1").unwrap();
    // A run of a yt-dlp that isn't there: it fails at once, on its own thread (no network).
    let job = cdm_tools::video::VideoJob::start(
        &dir.path().join("no-yt-dlp.exe"),
        page.as_str(),
        "b",
        dir.path(),
        "c",
        None,
        None,
        None,
        &Default::default(),
        &Default::default(),
        None,
    )
    .unwrap();
    items[2].status = Status::Downloading;
    items[2].live = Some(Live::new(model::Job::Video { job, url: page }, 0));
    let mut app = app_from_052(items, true);
    let on = |entries: Vec<MenuEntry<Cmd>>, cmd: Cmd| {
        entries
            .iter()
            .find_map(|e| match e {
                MenuEntry::Item(_, c, enabled, _) if *c == cmd => Some(*enabled),
                _ => None,
            })
            .expect("in the menu")
    };
    let cmd = Cmd::Remove;
    assert!(on(app.file_entries(3), cmd), "{cmd:?} in the dots");
    assert!(on(app.item_entries(Some(3)), cmd), "{cmd:?} on right-click");
    assert!(on(app.file_entries(3), Cmd::Stop));
    assert!(!on(app.file_entries(3), Cmd::Resume));
    assert!(!on(app.file_entries(1), Cmd::Stop), "a finished one");
    let ctx = egui::Context::default();
    app.run(Cmd::Remove, Some(3), &ctx);
    assert!(app.armed_delete.is_none(), "not asked");
    assert!(
        app.cancelled.contains(&(3, false)),
        "cancelled, to go once stopped"
    );
}

/// Delete with files on a running download asks first, as its files go, and keeps the files
/// flag through the cancel: a running torrent's data must not stay.
#[test]
fn delete_with_files_on_a_running_download_asks_and_keeps_files() {
    let dir = tempfile::tempdir().unwrap();
    let (mut items, _) = three(dir.path());
    let page = url::Url::parse("https://videos.test/watch?v=1").unwrap();
    let job = cdm_tools::video::VideoJob::start(
        &dir.path().join("no-yt-dlp.exe"),
        page.as_str(),
        "b",
        dir.path(),
        "c",
        None,
        None,
        None,
        &Default::default(),
        &Default::default(),
        None,
    )
    .unwrap();
    items[2].status = Status::Downloading;
    items[2].live = Some(Live::new(model::Job::Video { job, url: page }, 0));
    let mut app = app_from_052(items, false);
    let ctx = egui::Context::default();
    app.settings.delete_files = true;
    app.run(Cmd::Remove, Some(3), &ctx);
    app.settings.delete_files = false;
    assert!(app.cancelled.is_empty(), "not cancelled before the answer");
    assert!(
        app.armed_delete
            .as_ref()
            .is_some_and(|a| a.files && a.ids == [3])
    );
    app.delete_armed(true);
    assert_eq!(app.cancelled, [(3, true)], "cancelled, its files to go too");
}

/// A video's page dropped (or given to `/d`) opens
/// Download video on it; it never becomes a "watch" row that would save the web page. Silent
/// adds too. A plain file's link is still a download.
#[test]
fn a_video_page_link_opens_download_video() {
    let mut app = app_from_052(Vec::new(), true);
    let ctx = egui::Context::default();
    let watch = "https://www.youtube.com/watch?v=Tg6byXUo8RU";
    app.dropped(vec![watch.to_owned()], &ctx);
    assert!(app.items.is_empty(), "no row for the page");
    assert_eq!(app.corner.offered(), 0, "no card for the page");
    assert!(app.video_dlg.take().is_some(), "Download video opened");
    let silent = ipc::Command {
        url: Some(watch.to_owned()),
        silent: true,
        later: true,
        ..Default::default()
    };
    app.handle_command(silent, &ctx);
    assert!(app.items.is_empty() && app.video_dlg.take().is_some());
    app.dropped(vec!["http://127.0.0.1:9/a.zip".to_owned()], &ctx);
    assert_eq!(app.corner.offered(), 1);
    assert!(app.video_dlg.is_none());
}

/// The links in a text are found, and no more than once each.
#[test]
fn the_links_in_a_text_are_found() {
    assert_eq!(
        super::links_in(
            "see https://a.test/x.zip and https://a.test/x.zip\r\n  C:\\My files\\b.torrent \nwords"
        ),
        ["https://a.test/x.zip", r"C:\My files\b.torrent"]
    );
    assert!(super::links_in("no links here").is_empty());
}

/// The menu bar's menus: what can do nothing now is greyed; the submenus' choices are ticked as
/// set and set what they say.
#[test]
fn the_menu_bar_greys_what_cannot_act_and_ticks_choices() {
    let mut app = app_from_052(Vec::new(), true);
    let ctx = egui::Context::default();
    let state = |entries: &[MenuEntry<Cmd>], cmd: Cmd| {
        fn find(entries: &[MenuEntry<Cmd>], cmd: Cmd) -> Option<(bool, bool)> {
            entries.iter().find_map(|e| match e {
                MenuEntry::Item(_, c, on, ticked) if *c == cmd => Some((*on, *ticked)),
                MenuEntry::Sub(_, _, sub) => find(sub, cmd),
                _ => None,
            })
        }
        find(entries, cmd).expect("in the menu")
    };
    let (file, tasks, tools) = (app.bar_entries(0), app.bar_entries(1), app.bar_entries(2));
    // Nothing in the list: what acts on it is greyed.
    for cmd in [
        Cmd::ResumeAll,
        Cmd::StopAll,
        Cmd::ClearFinished,
        Cmd::SelectAll,
    ] {
        assert!(!state(&tasks, cmd).0, "{cmd:?}");
    }
    assert!(!state(&tasks, Cmd::StopQueue(0)).0);
    // One window adds anything; a magnet link and a video's page are typed into it.
    for cmd in [Cmd::AddLink, Cmd::OpenTorrentFile] {
        assert!(state(&file, cmd).0, "{cmd:?}");
    }
    assert!(state(&tools, Cmd::Options).0);
    assert!(state(&file, Cmd::Exit).0);
    assert_eq!(state(&tasks, Cmd::QueueEnd(0)), (true, true));
    // The speed limit for all: off, and a click turns it on.
    assert_eq!(state(&tools, Cmd::LimiterOn), (true, false));
    app.run(Cmd::QueueEnd(2), None, &ctx);
    app.run(Cmd::Theme(1), None, &ctx);
    let (tasks, tools) = (app.bar_entries(1), app.bar_entries(2));
    assert_eq!(state(&tasks, Cmd::QueueEnd(2)), (true, true));
    assert_eq!(state(&tasks, Cmd::QueueEnd(0)), (true, false));
    assert_eq!(state(&tools, Cmd::Theme(1)), (true, true));
    assert!(!app.settings.always_dark && !app.settings.dark_mode_support);
}

/// The queue's button: Start at first, Pause while it runs, Resume after a pause, Start again
/// once the queue ended by itself.
#[test]
fn the_queue_button_follows_the_queue() {
    let mut app = app_from_052(Vec::new(), true);
    assert_eq!(app.queue_verb().0, "Start queue");
    app.queues[0].running = true;
    assert_eq!(app.queue_verb(), ("Pause queue", Cmd::StopQueue(0)));
    app.stop_queue(0);
    assert_eq!(app.queue_verb(), ("Resume queue", Cmd::StartQueue(0)));
    app.queue_paused = false;
    assert_eq!(app.queue_verb().0, "Start queue");
}

/// A queued download whose name was only its address's guess takes the name and size its server
/// gave; one that started meanwhile, or was named by hand, keeps its own.
#[test]
fn a_queued_download_takes_the_name_its_server_gave() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_from_052(Vec::new(), true);
    let url = url::Url::parse("http://127.0.0.1:9/get?id=7").unwrap();
    let ids: Vec<u64> = (0..2)
        .map(|_| {
            let dest = dir.path().join("get");
            let id = app.push_item(
                url.clone(),
                dest,
                String::new(),
                None,
                None,
                Default::default(),
                "test",
            );
            app.item(id).unwrap().status = Status::Queued;
            id
        })
        .collect();
    app.item(ids[0]).unwrap().name_from_url = true;
    let info = |name: &str| cdm_engine::ProbeInfo {
        final_url: url.clone(),
        size: Some(1234),
        file_name: name.to_owned(),
        server: None,
        web_page: false,
    };
    for id in &ids {
        app.name_asks.0.send((*id, info("report.pdf"))).unwrap();
    }
    app.poll_lookups();
    let b = app.item(ids[1]).unwrap().file_name.clone();
    let a = app.item(ids[0]).unwrap();
    assert_eq!((a.file_name.as_str(), a.size), ("report.pdf", Some(1234)));
    assert_eq!(a.dest, dir.path().join("report.pdf"));
    assert_eq!(b, "get", "named by hand: kept");
}

/// The queue's card counts what is left in the queue: its files, the ones not started, and the
/// ids its tick box selects; a finished one is only counted as done.
#[test]
fn the_queue_card_counts_what_is_left() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_from_052(Vec::new(), true);
    let url = url::Url::parse("http://127.0.0.1:9/f").unwrap();
    let ids: Vec<u64> = (0..3)
        .map(|n| {
            let dest = dir.path().join(format!("f{n}.bin"));
            let id = app.push_item(
                url.clone(),
                dest,
                String::new(),
                Some(100),
                None,
                Default::default(),
                "test",
            );
            app.item(id).unwrap().status = Status::Queued;
            id
        })
        .collect();
    app.item(ids[0]).unwrap().status = Status::Complete;
    app.queues[0].items = ids.clone();
    let card = app.queue_card().expect("two are left");
    assert_eq!((card.files, card.done, card.left), (3, 1, 200));
    assert_eq!(card.ids, ids[1..]);
    assert_eq!(card.size, Some(200));
    app.item(ids[1]).unwrap().status = Status::Complete;
    app.item(ids[2]).unwrap().status = Status::Complete;
    assert!(app.queue_card().is_none(), "nothing left: no card");
}

/// The queue card's Time left comes from the bytes still needed; one file of unknown size makes
/// it unsure. Its settings live in the Tasks menu.
#[test]
fn the_queue_card_counts_bytes_and_the_tasks_menu_holds_its_settings() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_from_052(Vec::new(), true);
    let url = url::Url::parse("http://127.0.0.1:9/f").unwrap();
    let ids: Vec<u64> = (0..2)
        .map(|n| {
            let dest = dir.path().join(format!("g{n}.bin"));
            let id = app.push_item(
                url.clone(),
                dest,
                String::new(),
                Some(100),
                None,
                Default::default(),
                "test",
            );
            app.item(id).unwrap().status = Status::Queued;
            id
        })
        .collect();
    app.queues[0].items = ids.clone();
    let card = app.queue_card().unwrap();
    assert_eq!((card.left, card.unsure), (200, false));
    app.item(ids[1]).unwrap().size = None;
    let card = app.queue_card().unwrap();
    assert_eq!((card.left, card.unsure), (100, true));
    let names: Vec<&str> = app
        .bar_entries(1)
        .iter()
        .filter_map(|e| match e {
            MenuEntry::Sub(l, ..) => Some(*l),
            _ => None,
        })
        .collect();
    assert!(names.contains(&"Downloads at once") && names.contains(&"Start queue in"));
}

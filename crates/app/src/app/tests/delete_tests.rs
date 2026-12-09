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

/// The commands under the search box are buttons: the box losing the focus to the press
/// must not take the list away before the click.
#[test]
fn a_command_under_the_search_box_takes_a_click() {
    let dir = tempfile::tempdir().unwrap();
    let (items, _) = three(dir.path());
    let mut app = app_from_052(items, true);
    let ctx = egui::Context::default();
    crate::theme::apply(&ctx);
    let frame = |app: &mut App, events: Vec<egui::Event>| {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                Pos2::ZERO,
                egui::vec2(1100.0, 700.0),
            )),
            events,
            ..Default::default()
        };
        // Nothing is drawn here, so the textures it made are given up.
        ctx.run_ui(input, |ui| app.paint_ink(ui))
            .textures_delta
            .clear();
    };
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    let click = |app: &mut App, pos| {
        frame(app, vec![egui::Event::PointerMoved(pos)]);
        frame(app, vec![button(pos, true)]);
        frame(app, vec![button(pos, false)]);
        frame(app, vec![]);
    };
    click(&mut app, egui::pos2(840.0, 20.0));
    let list = ctx
        .memory(|m| m.area_rect(egui::Id::unique("main-commands")))
        .expect("the commands are shown");
    // The last one is Clear finished: the two finished downloads leave the list.
    click(&mut app, egui::pos2(list.center().x, list.bottom() - 16.0));
    assert_eq!(app.items.len(), 1, "the finished ones are cleared");
}

#[test]
fn a_link_pasted_into_the_search_box_is_offered_for_download() {
    let mut app = app_from_052(Vec::new(), true);
    let ctx = egui::Context::default();
    crate::theme::apply(&ctx);
    let frame = |app: &mut App, event: egui::Event| {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                Pos2::ZERO,
                egui::vec2(1100.0, 700.0),
            )),
            events: vec![event],
            ..Default::default()
        };
        ctx.run_ui(input, |ui| app.paint_ink(ui))
            .textures_delta
            .clear();
    };
    // Ctrl+K reaches the box.
    let key = egui::Event::Key {
        key: egui::Key::K,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND,
    };
    frame(&mut app, key.clone());
    frame(&mut app, egui::Event::PointerGone);
    frame(&mut app, egui::Event::Paste("words".into()));
    assert_eq!((app.search.as_str(), app.corner.offered()), ("words", 0));
    app.search.clear();
    // A pasted link only fills the box; Enter downloads it.
    frame(
        &mut app,
        egui::Event::Paste("http://127.0.0.1:9/a.zip".into()),
    );
    assert_eq!(
        (app.search.as_str(), app.corner.offered()),
        ("http://127.0.0.1:9/a.zip", 0)
    );
    let enter = egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    frame(&mut app, enter);
    assert_eq!((app.search.as_str(), app.corner.offered()), ("", 1));
    assert!(app.paste.is_none(), "nothing read from the clipboard");
    // Escape in the box clears the words, and the filter with them.
    frame(&mut app, key);
    frame(&mut app, egui::Event::Paste("words".into()));
    assert_eq!(app.search, "words");
    let esc = egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    frame(&mut app, esc);
    assert_eq!(app.search, "");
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

    // A search shows only b.bin: only it is cleared.
    app.search = "b.bin".into();
    app.run(Cmd::ClearFinished, None, &ctx);
    assert_eq!(ids(&app), [1, 3]);
    app.undo_clear();
    app.search.clear();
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

/// Words that name a command ("clear" is in Clear finished) must only search on Enter.
#[test]
fn enter_in_the_search_box_runs_only_a_command_picked_with_the_arrows() {
    let dir = tempfile::tempdir().unwrap();
    let (items, _) = three(dir.path());
    let mut app = app_from_052(items, true);
    let ctx = egui::Context::default();
    crate::theme::apply(&ctx);
    let frame = |app: &mut App, event: egui::Event| {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                Pos2::ZERO,
                egui::vec2(1100.0, 700.0),
            )),
            events: vec![event],
            ..Default::default()
        };
        ctx.run_ui(input, |ui| app.paint_ink(ui))
            .textures_delta
            .clear();
    };
    let key = |key, modifiers| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    };
    let plain = egui::Modifiers::NONE;
    let search = |app: &mut App| {
        frame(app, key(egui::Key::K, egui::Modifiers::COMMAND));
        frame(app, egui::Event::PointerGone);
        app.search.clear();
        frame(app, egui::Event::Text("clear".into()));
        frame(app, egui::Event::PointerGone);
    };
    search(&mut app);
    frame(&mut app, key(egui::Key::Enter, plain));
    assert_eq!(app.items.len(), 3, "nothing was cleared");
    assert_eq!(app.search, "clear");
    search(&mut app);
    frame(&mut app, key(egui::Key::ArrowDown, plain));
    frame(&mut app, key(egui::Key::Enter, plain));
    assert_eq!(app.items.len(), 1, "the picked command ran");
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

/// A video's page pasted into the search box (or dropped, Ctrl+V'd, given to `/d`) opens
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

/// Ctrl+V on the list does nothing. Add link asks the clipboard (off the window's thread) and
/// adds its links; with none, it puts the focus in the box.
#[test]
fn ctrl_v_on_the_list_adds_the_clipboards_links() {
    assert_eq!(
        super::links_in(
            "see https://a.test/x.zip and https://a.test/x.zip\r\n  C:\\My files\\b.torrent \nwords"
        ),
        ["https://a.test/x.zip", r"C:\My files\b.torrent"]
    );
    assert!(super::links_in("no links here").is_empty());
    let mut app = app_from_052(Vec::new(), true);
    let ctx = egui::Context::default();
    crate::theme::apply(&ctx);
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            Pos2::ZERO,
            egui::vec2(1100.0, 700.0),
        )),
        events: vec![egui::Event::Paste(
            "ignored: read again off the thread".into(),
        )],
        ..Default::default()
    };
    ctx.run_ui(input, |ui| app.paint_ink(ui))
        .textures_delta
        .clear();
    assert!(app.paste.is_none(), "a paste on the list asks nothing");
    app.paste_text("nothing", false, &ctx);
    assert!(!app.focus_search && app.corner.offered() == 0);
    app.paste_text("nothing", true, &ctx);
    assert!(app.focus_search, "Add link: the box to paste into");
    app.paste_text(
        "http://127.0.0.1:9/a.zip\nhttp://127.0.0.1:9/b.zip",
        false,
        &ctx,
    );
    assert_eq!(app.corner.offered(), 2);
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
    assert!(state(&file, Cmd::Options).0);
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

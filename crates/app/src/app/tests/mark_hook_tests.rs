use super::*;
use crate::webmark::{INTERNET, assert_marked};

const MAGNET: &str = "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=setup.exe";

/// #510, #1103: what a video's job shows its saved files to marks them as
/// downloaded from the internet, whatever the address: a web one, an FTP one, a magnet link,
/// each named without its login, a magnet link as the internet.
#[test]
fn every_saved_file_is_marked_and_no_login_written() {
    let dir = tempfile::tempdir().unwrap();
    for (k, (url, referrer, named, page)) in [
        (
            "https://videos.test/v",
            Some("https://pages.test/p"),
            "https://videos.test/v",
            Some("https://pages.test/p"),
        ),
        (
            "https://user:pw@videos.test/v",
            None,
            "https://videos.test/v",
            None,
        ),
        (
            "ftp://user:pw@files.test/listing.txt",
            None,
            "ftp://files.test/listing.txt",
            None,
        ),
        (MAGNET, None, INTERNET, None),
    ]
    .into_iter()
    .enumerate()
    {
        let path = dir.path().join(format!("saved{k}.bin"));
        std::fs::write(&path, b"x").unwrap();
        (mark_hook(&url.parse().unwrap(), referrer).0)(&path);
        assert_marked(&path, named, page);
    }
}

fn app() -> std::mem::ManuallyDrop<App> {
    let rt = Box::leak(Box::new(
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap(),
    ));
    let loaded = store::Loaded {
        note: None,
        next_id: 1,
        items: Vec::new(),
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

/// The engine's files are marked through the options every download's requests go with
/// (`request_parts`): an FTP file (one of a folder Link grabber lists, #1774) with its
/// address's login left out, and a magnet link as the internet.
#[test]
fn the_engines_files_are_marked_whatever_the_address() {
    let app = app();
    let dir = tempfile::tempdir().unwrap();
    for (k, (url, named)) in [
        (
            "ftp://user:pw@files.test/pub/tools/setup.exe",
            "ftp://files.test/pub/tools/setup.exe",
        ),
        (MAGNET, INTERNET),
        (
            "https://files.test/setup.exe",
            "https://files.test/setup.exe",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let url: url::Url = url.parse().unwrap();
        let opts = app.request_parts(&url, None, &Default::default()).opts;
        let path = dir.path().join(format!("engine{k}.bin"));
        std::fs::write(&path, b"x").unwrap();
        (opts.on_file_created.expect("marked").0)(&path);
        assert_marked(&path, named, None);
    }
}

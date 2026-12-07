use super::*;

fn app() -> std::mem::ManuallyDrop<App> {
    let rt = Box::leak(Box::new(
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap(),
    ));
    let loaded = store::Loaded {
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

fn add(checksum: &str) -> ipc::Command {
    ipc::Command {
        url: Some("http://127.0.0.1:9/a.bin".into()),
        checksum: Some(checksum.into()),
        silent: true,
        later: true,
        ..Default::default()
    }
}

/// An add carries the checksum the command line's `--checksum` gives it, and adds don't need
/// the automation API's switch: the command line's `/d` adds with it off. Readable or not,
/// the checksum is read in the add's own path, before that switch's answer.
#[test]
fn a_checksum_add_works_with_the_api_off() {
    // Readable: added, with the checksum kept, the API off all the same.
    let sha256 = "sha256:9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08";
    let mut first = app();
    assert!(
        !first.settings.automation_api,
        "the switch is off to begin with"
    );
    let answer = first.answer(&add(sha256), &egui::Context::default());
    assert!(
        !answer.contains("the automation API is off"),
        "the add went through: {answer}"
    );
    assert_eq!(first.items.len(), 1);
    assert_eq!(
        first.items[0].checksum,
        cdm_engine::verify::Hash::parse(sha256)
    );
    // Unreadable: refused as `bad-request`, not as the API being off.
    let mut again = app();
    let answer = again.answer(&add("not a checksum"), &egui::Context::default());
    let error: ipc::api::ErrorAnswer = serde_json::from_str(&answer).unwrap();
    assert_eq!(error.code.as_deref(), Some("bad-request"));
    assert!(again.items.is_empty());
}

/// Unreadable, the add fails in the API's error shape (`bad-request`) and nothing is listed.
#[test]
fn an_add_with_a_bad_checksum_is_refused() {
    let mut app = app();
    app.settings.automation_api = true;
    let answer = app.answer(&add("not a checksum"), &egui::Context::default());
    let error: ipc::api::ErrorAnswer = serde_json::from_str(&answer).unwrap();
    assert_eq!(error.code.as_deref(), Some("bad-request"));
    assert!(error.error.contains("not a readable checksum"), "{answer}");
    assert!(app.items.is_empty(), "the bad add made no download");
}

/// Readable (the SHA-256 of "test"), the add goes through and the download keeps it for
/// its end.
#[test]
fn a_good_checksum_is_kept_with_the_download() {
    let mut app = app();
    app.settings.automation_api = true;
    let sha256 = "sha256:9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08";
    let answer = app.answer(&add(sha256), &egui::Context::default());
    let added: ipc::api::AddAnswer = serde_json::from_str(&answer).unwrap();
    assert!(!added.pending);
    assert_eq!(app.items.len(), 1);
    assert_eq!(
        app.items[0].checksum,
        cdm_engine::verify::Hash::parse(sha256)
    );
}

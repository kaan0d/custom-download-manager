use super::*;
use crate::chrome::{MenuEntry, access_key};

/// One level of a menu: where it is, and the labels.
struct Level {
    name: String,
    labels: Vec<&'static str>,
}

/// `entries` and each of their submenus, as levels.
fn levels<C>(name: String, entries: &[MenuEntry<C>], out: &mut Vec<Level>) {
    let mut labels = Vec::new();
    for e in entries {
        match e {
            MenuEntry::Item(l, ..) => labels.push(*l),
            MenuEntry::Sub(l, _, children) => {
                labels.push(*l);
                levels(format!("{name} > {l}"), children, out);
            }
            MenuEntry::Sep => {}
        }
    }
    out.push(Level { name, labels });
}

/// The window's state with three downloads to build the menus of: one unfinished (in the
/// main queue), one finished, one torrent.
fn app() -> std::mem::ManuallyDrop<App> {
    let rt = Box::leak(Box::new(
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap(),
    ));
    let url = |n: &str| url::Url::parse(&format!("https://example.com/{n}")).unwrap();
    let item = |id, name: &str, status| {
        let mut i = Item::new(id, url(name), PathBuf::from(name));
        i.status = status;
        i
    };
    let mut torrent = item(3, "c", Status::Stopped);
    torrent.torrent = Some(
        serde_json::from_value(serde_json::json!({
            "hash": "0123456789abcdef0123456789abcdef01234567",
            "folder": "c",
        }))
        .unwrap(),
    );
    let mut main = Queue::new("Main download queue");
    main.items.push(1);
    let loaded = store::Loaded {
        note: None,
        next_id: 4,
        items: vec![
            item(1, "a.zip", Status::Stopped),
            item(2, "b.zip", Status::Complete),
            torrent,
        ],
        columns: None,
        settings: Settings::default(),
        queues: vec![main],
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

/// Every menu CDM builds, in the states that change them: the right-click menus, a text
/// box's, and their submenus.
fn every_menu() -> Vec<Level> {
    let app = app();
    let mut out = Vec::new();
    let mut popups = vec![Popup::Item(None)];
    popups.extend([1, 2, 3].map(|id| Popup::Item(Some(id))));
    popups.extend([1, 2, 3].map(Popup::More));
    for p in &popups {
        levels(format!("{p:?}"), &app.popup_entries(*p).0, &mut out);
    }
    out
}

/// An access key, and the labels that have it.
type Clash = (String, Vec<&'static str>);

/// The access keys of `level` that more than one of its labels have, each with those labels.
fn clashes(level: &Level) -> Vec<Clash> {
    let mut by_key: Vec<Clash> = Vec::new();
    for l in &level.labels {
        let Some(key) = access_key(l) else {
            continue;
        };
        match by_key.iter_mut().find(|(k, _)| *k == key) {
            Some((_, labels)) => labels.push(l),
            None => by_key.push((key, vec![l])),
        }
    }
    by_key.retain(|(_, labels)| labels.len() > 1);
    by_key
}

/// #926: two items of one menu with the same access key, and the key ran only the first.
#[test]
fn no_two_items_of_a_menu_share_an_access_key() {
    let menus = every_menu();
    let mut found = Vec::new();
    for level in &menus {
        for (key, labels) in clashes(level) {
            found.push(format!("{}: {key} in {labels:?}", level.name));
        }
    }
    found.sort();
    found.dedup();
    assert!(found.is_empty(), "{}", found.join(", "));
}

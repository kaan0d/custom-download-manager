use super::*;
use crate::ink;

/// #1964: certificate detail lines sanitize bidi override characters, C0/C1 controls,
/// and cap long fields before showing them in the Security Alert dialog.
#[test]
fn cert_detail_lines_sanitizes_bidi_and_caps_long_values() {
    let mut ca_params = rcgen::CertificateParams::new(Vec::new()).unwrap();
    ca_params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
    ca_params
        .distinguished_name
        .push(rcgen::DnType::CommonName, "Evil\u{202A}CA\0");
    let ca_key = rcgen::KeyPair::generate().unwrap();
    let issuer = rcgen::Issuer::new(ca_params, &ca_key);

    let long_san = format!("{}.example.com", "a".repeat(120));
    let mut leaf_params = rcgen::CertificateParams::new(vec![long_san.clone()]).unwrap();
    leaf_params
        .distinguished_name
        .push(rcgen::DnType::CommonName, "bad\u{202E}domain.com");
    leaf_params.not_before = rcgen::date_time_ymd(2025, 1, 1);
    leaf_params.not_after = rcgen::date_time_ymd(2026, 1, 1);
    let leaf_key = rcgen::KeyPair::generate().unwrap();
    let leaf = leaf_params.signed_by(&leaf_key, &issuer).unwrap();

    let details = cdm_engine::tls::inspect_cert(leaf.der().as_ref());
    let info = cdm_engine::CertInfo {
        host: "bad.example.com".into(),
        port: 443,
        sha256: "00".repeat(32),
        problem: cdm_engine::CertProblem::WrongName,
        expired_since: None,
        self_signed: details.self_signed,
        issuer: details.issuer,
        subject_cn: details.subject_cn,
        san: details.san,
        not_before: details.not_before,
        not_after: details.not_after,
    };

    let lines = cert_detail_lines(&info);
    // Issuer: "EvilCA" without bidi chars or NULs, wrapped in ltr
    assert!(lines.iter().any(|(l, c)| l.contains("EvilCA")
        && !l.contains('\u{202A}')
        && !l.contains('\0')
        && *c == ink::ink()));
    // CN: "baddomain.com" without \u{202E}, highlighted red for WrongName
    assert!(
        lines.iter().any(|(l, c)| l.contains("baddomain.com")
            && !l.contains('\u{202E}')
            && *c == ink::err())
    );
    // SAN: capped at 100 characters with ellipsis, highlighted red for WrongName
    assert!(
        lines
            .iter()
            .any(|(l, c)| l.contains('…') && !l.contains(&long_san) && *c == ink::err())
    );
    // Validity: present with normal text color
    assert!(
        lines
            .iter()
            .any(|(l, c)| l.contains("2025-01-01 – 2026-01-01") && *c == ink::ink())
    );

    // Also test Untrusted problem highlights Issuer
    let mut untrusted_info = info.clone();
    untrusted_info.problem = cdm_engine::CertProblem::Untrusted;
    let untrusted_lines = cert_detail_lines(&untrusted_info);
    assert!(
        untrusted_lines
            .iter()
            .any(|(l, c)| l.contains("EvilCA") && *c == ink::err())
    );

    // Also test Expired problem highlights Validity
    let mut expired_info = info;
    expired_info.problem = cdm_engine::CertProblem::Expired;
    let expired_lines = cert_detail_lines(&expired_info);
    assert!(
        expired_lines
            .iter()
            .any(|(l, c)| l.contains("Validity:") && *c == ink::err())
    );
}

/// #1741: the first Download File Info is the window it always was; the others are
/// numbered (their ids and titles, which Windows finds them by), each a cascade step
/// further, and a closed one's number goes to the next.
#[test]
fn several_windows_of_a_kind_are_numbered() {
    assert_eq!(Nth::FIRST.id("duplicate"), "duplicate");
    assert_eq!(Nth(3).id("duplicate"), "duplicate-3");
    // (Not a literal in the call: the catalog's extractor would take it for a text.)
    let title = ["Du", "plicate"].concat();
    assert_eq!(Nth::FIRST.title(&title), "Duplicate");
    assert_eq!(Nth(2).title(&title), "Duplicate (2)");
    let ctx = egui::Context::default();
    let key = egui::Id::unique("cascade-test");
    assert_eq!(cascade_offset(&ctx, key), egui::Vec2::ZERO, "the first");
    ctx.data_mut(|d| d.insert_temp(key.with("cascade"), Nth(3).cascade()));
    let step = cascade_offset(&ctx, key);
    assert_eq!(step.y, 2.0 * CASCADE_STEP);
    assert_eq!(step.x.abs(), 2.0 * CASCADE_STEP);
}

/// Every window comes to the front through `focus` (#1645): egui's `Focus` command, which
/// winit carries out on Windows with a made-up Alt key press heard by the whole system, is
/// sent from nowhere else in the app's sources.
#[test]
fn windows_come_forward_only_through_focus() {
    // Split, so this test's own line isn't one.
    let command = ["ViewportCommand", "::Focus"].concat();
    let mut found = Vec::new();
    let mut dirs = vec![std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src")];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
                continue;
            }
            let Ok(src) = std::fs::read_to_string(&path) else {
                continue;
            };
            for (n, line) in src.lines().enumerate() {
                let code = line.split("//").next().unwrap_or_default();
                if code.contains(&command) {
                    found.push(format!("{}:{}", path.display(), n + 1));
                }
            }
        }
    }
    assert!(
        found.is_empty(),
        "Focus sent outside dialogs::focus: {found:?}"
    );
}

/// Asked to bring a window forward (Windows), `focus` keeps it once, however often it is
/// asked before the window shows, and lets it go once its time is up.
#[test]
fn focus_keeps_each_window_once_until_its_time_is_up() {
    let ctx = egui::Context::default();
    let vid = ViewportId::from_hash_of("focus-test");
    let asked = |ctx: &egui::Context| {
        ctx.data(|d| {
            d.get_temp::<Vec<(ViewportId, std::time::Instant)>>(egui::Id::unique(FOCUS_ASKED))
        })
        .unwrap_or_default()
    };
    focus(&ctx, vid);
    focus(&ctx, vid);
    assert_eq!(asked(&ctx).len(), 1);
    // No such window: still asked while there is time.
    focus_pending(&ctx);
    assert_eq!(asked(&ctx).len(), 1);
    ctx.data_mut(|d| {
        d.insert_temp(
            egui::Id::unique(FOCUS_ASKED),
            vec![(vid, std::time::Instant::now())],
        )
    });
    focus_pending(&ctx);
    assert!(asked(&ctx).is_empty());
}

/// A dialog that opened over the browser stays on its own for as long as it is open, even
/// once it is the window in front (its frame applied again at a new size); the next opening
/// asks again.
#[test]
fn a_dialog_is_owned_or_not_once_per_opening() {
    let ctx = egui::Context::default();
    let key = egui::Id::unique("owned-test");
    assert!(
        !owned_by_main(&ctx, key, || false),
        "over the browser: on its own"
    );
    assert!(
        !owned_by_main(&ctx, key, || true),
        "in front now, still on its own"
    );
    forget_window(&ctx, ViewportId::from_hash_of("owned-test"), key);
    assert!(owned_by_main(&ctx, key, || true), "opened from CDM: owned");
    assert!(owned_by_main(&ctx, key, || panic!("asked again")));
}

/// #440: Download File Info behind the Create folder question ended without a closing pass,
/// and the next one opened as a new, hidden window that was never told to show: later
/// downloads waited behind it for good.
#[test]
fn a_dialog_gone_without_a_closing_pass_shows_when_it_opens_again() {
    egui::Context::set_immediate_viewport_renderer(move |ctx, viewport| {
        let input = egui::RawInput {
            viewport_id: viewport.ids.this,
            viewports: std::iter::once((viewport.ids.this, egui::ViewportInfo::default()))
                .collect(),
            screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, vec2(300.0, 200.0))),
            ..Default::default()
        };
        let mut ui_cb = viewport.viewport_ui_cb;
        let mut out = ctx.run_ui(input, |ui| ui_cb(ui));
        out.textures_delta.clear();
    });
    // A test-only title, kept out of the catalog (extract.py reads literal titles).
    let title = String::from("test window 440");
    let title = title.as_str();
    let id = "test-440";
    let ctx = egui::Context::default();
    ctx.set_embed_viewports(false);
    // A pass of the main window with the dialog (or not); whether it was told to show.
    let pass = |open: bool| {
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            if open {
                let _ = window(
                    ui.ctx(),
                    id,
                    title,
                    [300.0, 200.0],
                    false,
                    egui::Color32::LIGHT_GRAY,
                    |_, _| Outcome::<()>::Open,
                );
            }
        });
        out.textures_delta.clear();
        out.viewport_output
            .get(&ViewportId::from_hash_of(id))
            .is_some_and(|o| {
                o.commands
                    .iter()
                    .any(|c| matches!(c, egui::ViewportCommand::Visible(true)))
            })
    };
    assert!(
        !pass(true),
        "the first frame only gives the window its theme"
    );
    assert!(pass(true), "the second frame shows it");
    assert!(!pass(true));
    // The dialog ended while its window was open (no pass with the Outcome that closes it),
    // and a pass without it: egui destroys that window.
    assert!(!pass(false));
    // Opened again: a new window.
    assert!(!pass(true), "again, first its theme");
    assert!(pass(true), "and then it is shown");
    assert!(!pass(true));
}

/// #207: a dialog closed by the window manager (its title bar's ×) is painted in the pass
/// that closes it. The dialog's window is rendered as eframe renders it: its own pass, after
/// the window was cleared to transparent black. A pass that painted nothing left the window
/// black on screen until it was destroyed (seconds, on Linux).
#[test]
fn a_dialog_closed_by_the_window_manager_is_painted_in_its_last_pass() {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    let close = Rc::new(Cell::new(false));
    // How many shapes each pass of the dialog's window painted.
    let painted = Rc::new(RefCell::new(Vec::new()));
    {
        let (close, painted) = (close.clone(), painted.clone());
        egui::Context::set_immediate_viewport_renderer(move |ctx, viewport| {
            let mut info = egui::ViewportInfo::default();
            if close.get() {
                info.events.push(egui::ViewportEvent::Close);
            }
            let input = egui::RawInput {
                viewport_id: viewport.ids.this,
                viewports: std::iter::once((viewport.ids.this, info)).collect(),
                screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, vec2(300.0, 200.0))),
                ..Default::default()
            };
            let mut ui_cb = viewport.viewport_ui_cb;
            let mut out = ctx.run_ui(input, |ui| ui_cb(ui));
            out.textures_delta.clear();
            painted.borrow_mut().push(out.shapes.len());
        });
    }
    // A test-only title, kept out of the catalog (extract.py reads literal titles).
    let title = String::from("test window");
    let title = title.as_str();
    let ctx = egui::Context::default();
    ctx.set_embed_viewports(false);
    let pass = |closing: bool| {
        close.set(closing);
        let mut outcome = None;
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            outcome = Some(window(
                ui.ctx(),
                "test-207",
                title,
                [300.0, 200.0],
                false,
                egui::Color32::LIGHT_GRAY,
                |ui, origin| {
                    ui.painter().text(
                        origin + vec2(10.0, 10.0),
                        egui::Align2::LEFT_TOP,
                        "Custom Download Manager",
                        egui::FontId::proportional(12.0),
                        egui::Color32::BLACK,
                    );
                    Outcome::<()>::Open
                },
            ));
        });
        out.textures_delta.clear();
        outcome.unwrap()
    };
    assert!(matches!(pass(false), Outcome::Open));
    assert!(matches!(pass(true), Outcome::Closed));
    let painted = painted.borrow();
    assert_eq!(
        painted.len(),
        2,
        "the dialog's window rendered once per pass"
    );
    assert!(painted[0] > 0, "the open dialog painted nothing");
    assert_eq!(
        painted[1], painted[0],
        "the pass that closes the dialog paints it as the one before"
    );
}

/// #743: Start in a dialog whose folder is on a disk slow to answer holds up no frame: the
/// dialog stays as it is until the answer comes, then goes on with what Start said.
#[test]
fn start_waits_for_the_folder_without_holding_up_a_frame() {
    let ctx = egui::Context::default();
    let (release, stuck) = std::sync::mpsc::channel::<()>();
    let mut gate = FolderGate::<u32>::default();
    let folder = std::env::temp_dir().join("cdm-743-gate");
    let started = std::time::Instant::now();
    let is_dir = move |_: &Path| {
        let _ = stuck.recv();
        true
    };
    let first = ensure_folder_with(
        &ctx,
        &mut gate,
        Outcome::Done(7),
        &folder,
        Nth::FIRST,
        is_dir,
    );
    assert!(matches!(first, Outcome::Open));
    for _ in 0..1000 {
        // A second Start meanwhile changes nothing; nor does a frame without one.
        let again = ensure_folder_with(
            &ctx,
            &mut gate,
            Outcome::Done(8),
            &folder,
            Nth::FIRST,
            |_| unreachable!("looked at once"),
        );
        assert!(matches!(again, Outcome::Open));
    }
    assert!(
        started.elapsed() < std::time::Duration::from_millis(500),
        "{:?}",
        started.elapsed()
    );
    drop(release);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let done = loop {
        match ensure_folder_with(&ctx, &mut gate, Outcome::Open, &folder, Nth::FIRST, |_| {
            unreachable!("looked at once")
        }) {
            Outcome::Done(v) => break Some(v),
            _ if std::time::Instant::now() > until => break None,
            _ => std::thread::sleep(std::time::Duration::from_millis(2)),
        }
    };
    assert_eq!(done, Some(7), "the first Start's");
    // Let go: the next Start is looked at afresh.
    let next = ensure_folder_with(
        &ctx,
        &mut gate,
        Outcome::Done(9),
        &folder,
        Nth::FIRST,
        |_| true,
    );
    let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let mut next = next;
    while !matches!(next, Outcome::Done(_)) && std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(2));
        next = ensure_folder_with(&ctx, &mut gate, Outcome::Open, &folder, Nth::FIRST, |_| {
            true
        });
    }
    assert!(matches!(next, Outcome::Done(9)));
}

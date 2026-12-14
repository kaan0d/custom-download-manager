use super::*;
use std::time::Duration;

/// Every OpenGL start has the hooks (the paints that fail are watched, #1448).
#[test]
fn every_opengl_start_has_the_hooks() {
    let mut opts = eframe::NativeOptions::default();
    configure(&mut opts, Attempt::OpenGl);
    assert!(opts.viewport_hooks.is_some());
}

/// A paint that fails now and then is passing; one that keeps failing is OpenGL lost, the
/// main window's sooner than a dialog's (#1448: Intel's wglMakeCurrent as a dialog closed).
#[test]
fn opengl_is_lost_when_its_paints_keep_failing() {
    let s = Duration::from_secs;
    // Once, or a few times quickly (a dialog closing): passing.
    assert!(!gl_lost(true, 1, Duration::ZERO));
    assert!(!gl_lost(false, 3, Duration::from_millis(300)));
    // Many times, but not for long: passing still.
    assert!(!gl_lost(true, 20, Duration::from_millis(1900)));
    // For long, but only a few paints (the window is painted rarely): not yet.
    assert!(!gl_lost(true, 4, s(60)));
    // The main window: 5 paints over 2 s; another: 10 over 5 s.
    assert!(gl_lost(true, 5, s(2)));
    assert!(!gl_lost(false, 5, s(2)));
    assert!(!gl_lost(false, 10, s(4)));
    assert!(gl_lost(false, 10, s(5)));
}

/// A device lost twice within 10 minutes (Direct3D's, or OpenGL's context): its way fails.
#[test]
fn a_second_loss_within_ten_minutes_counts() {
    let now = 1_800_000_000;
    assert!(!lost_again(None, now));
    assert!(lost_again(Some(now - 60), now));
    assert!(lost_again(Some(now - 599), now));
    assert!(!lost_again(Some(now - 600), now));
    assert!(!lost_again(Some(now - 86_400), now));
    // A clock set back since: as just now.
    assert!(lost_again(Some(now + 30), now));
}

/// #2128: wgpu's own panic on a lost Direct3D 12 device is a lost card; a panic elsewhere,
/// or another of wgpu's, isn't.
#[test]
fn wgpus_panic_on_a_lost_device_is_a_lost_card() {
    let unwrapped = "called `Result::unwrap()` on an `Err` value: Lost";
    // As #2128's report has it, and as a Unix-style path would.
    let windows = r"cargo\registry\src\index.crates.io-1949cf8c6b5b557f\wgpu-core-30.0.1\src\device\queue.rs:503:22";
    let unix =
        "/home/me/.cargo/registry/src/index.crates.io-x/wgpu-hal-30.0.1/src/vulkan/device.rs:10:5";
    assert!(wgpu_lost_panic(unwrapped, windows, false));
    assert!(wgpu_lost_panic(unwrapped, unix, false));
    assert!(wgpu_lost_panic("Parent device is lost", windows, false));
    assert!(wgpu_lost_panic("Validation: Device is lost", unix, false));
    // Another of wgpu's panics: a crash as any other.
    let oom = "called `Result::unwrap()` on an `Err` value: OutOfMemory";
    assert!(!wgpu_lost_panic(oom, windows, false));
    // The same words from CDM's or egui's code: not wgpu's loss (unless testing).
    let own = r"crates\app\src\crash.rs:900:21";
    assert!(!wgpu_lost_panic(unwrapped, own, false));
    assert!(!wgpu_lost_panic(
        unwrapped,
        "crates/egui-wgpu/src/winit.rs:914:9",
        false
    ));
    assert!(wgpu_lost_panic(unwrapped, own, true));
    assert!(!wgpu_lost_panic(
        "crash test: a panic on purpose",
        own,
        true
    ));
    // A crate merely named like wgpu's isn't it.
    assert!(!wgpu_lost_panic(
        unwrapped,
        "src/my-wgpu-core/lib.rs:1:1",
        false
    ));
}

#[test]
fn the_setting_or_an_override_then_the_other_way() {
    let gpu = Attempt::Gpu(Adapters::Hardware);
    let any = Attempt::Gpu(Adapters::Any);
    let soft = Attempt::Gpu(Adapters::Software);
    let api = GPU;
    // The system's API chosen: it, watched; OpenGL behind it, then a software renderer.
    let p = plan(Some(api), None, NONE);
    assert_eq!(p.attempts, [gpu, Attempt::OpenGl, soft]);
    assert!(p.watched());
    // ... unless it failed here before: OpenGL, watched (#847: its failure sends
    // the next start to the software renderer).
    let p = plan(Some(api), None, k(true, false, false));
    assert_eq!(p.attempts, [Attempt::OpenGl, any]);
    assert!(p.watched());
    // Nothing chosen: Direct3D (#89), OpenGL on 32-bit Windows.
    let p = plan(None, None, NONE);
    if DEFAULT == Api::Direct3D {
        assert_eq!(p.attempts, [gpu, Attempt::OpenGl, soft]);
        assert!(p.watched());
        assert_eq!(
            plan(None, None, k(true, false, false)).attempts,
            [Attempt::OpenGl, any]
        );
    } else {
        assert_eq!(p.attempts, [Attempt::OpenGl, any]);
        // Watched (32-bit), as OpenGL chosen is.
        assert!(p.watched());
    }
    // The card's start is watched, and OpenGL's where its failure would send the next start
    // to the software renderer.
    let p = plan(Some(api), None, NONE);
    assert_eq!(p.watch, [gpu, Attempt::OpenGl]);
    // OpenGL chosen: kept, the system's API only if OpenGL can't start.
    let p = plan(Some(Api::OpenGl), None, NONE);
    assert_eq!(p.attempts, [Attempt::OpenGl, any]);
    assert!(p.watched());
    // Overrides win, failure or not, and aren't watched: by the API's own name or `gpu`.
    for name in [api.key(), "gpu", "GPU"] {
        let p = plan(Some(Api::OpenGl), Some(name), k(true, false, false));
        assert_eq!(p.attempts, [gpu, Attempt::OpenGl]);
        assert!(!p.watched());
    }
    let p = plan(Some(api), Some("gl"), NONE);
    assert_eq!(p.attempts, [Attempt::OpenGl, any]);
    let p = plan(None, Some("software"), NONE);
    assert_eq!(p.attempts, [soft, Attempt::OpenGl]);
    // An unknown name is ignored.
    let default = plan(None, None, NONE).attempts[0];
    assert_eq!(plan(None, Some("glide"), NONE).attempts[0], default);
    // The API's other names.
    for (name, want) in [("d3d", gpu), ("dx12", gpu), ("warp", soft)] {
        assert_eq!(plan(None, Some(name), NONE).attempts[0], want, "{name}");
    }
}

/// Nothing remembered.
const NONE: Known = Known {
    card_failed: false,
    software_failed: false,
    gl_failed: false,
};

/// What the data folder remembers: the card failed, its software renderer failed, OpenGL
/// can't draw CDM.
fn k(card_failed: bool, software_failed: bool, gl_failed: bool) -> Known {
    Known {
        card_failed,
        software_failed,
        gl_failed,
    }
}

/// Windows, a card without Direct3D 12 (#847): OpenGL, watched; once it failed there (no
/// start, too old, no first frame, a freeze inside its driver), Direct3D 12 on WARP, watched;
/// WARP failing too, OpenGL again, no longer watched.
#[test]
fn windows_draws_with_warp_once_opengl_failed() {
    let (d3d, warp, gl, any) = (
        Attempt::Gpu(Adapters::Hardware),
        Attempt::Gpu(Adapters::Software),
        Attempt::OpenGl,
        Attempt::Gpu(Adapters::Any),
    );
    // Nothing chosen means Direct3D where it is the default (not on 32-bit Windows).
    for setting in [Some(Api::Direct3D)]
        .into_iter()
        .chain((DEFAULT == Api::Direct3D).then_some(None))
    {
        // A card with Direct3D 12: as before; OpenGL's start after it is watched too.
        let p = plan(setting, None, NONE);
        assert_eq!(p.attempts, [d3d, gl, warp]);
        assert_eq!(p.watch, [d3d, gl]);
        // No Direct3D 12 on the card (also an older CDM's direct3d-failed.txt): OpenGL.
        let p = plan(setting, None, k(true, false, false));
        assert_eq!(p.attempts, [gl, any]);
        assert_eq!(p.watch, [gl]);
        assert_eq!(p.because, Because::FailedBefore);
        // ... and OpenGL failed there: WARP, watched, OpenGL only if it can't start.
        let p = plan(setting, None, k(true, false, true));
        assert_eq!(p.attempts, [warp, gl]);
        assert_eq!(p.watch, [warp]);
        assert_eq!(p.because, Because::OpenGlUnfit);
        // ... and WARP too: OpenGL, nothing else drew, watched no more.
        let p = plan(setting, None, k(true, true, true));
        assert_eq!(p.attempts, [gl, any]);
        assert!(!p.watched());
        // WARP failed, OpenGL not (yet): OpenGL, watched; its failure then changes nothing.
        let p = plan(setting, None, k(true, true, false));
        assert_eq!(p.attempts, [gl, any]);
        assert_eq!(p.watch, [gl]);
    }
    // OpenGL chosen: kept and watched; once it failed here, the card, else WARP.
    let p = plan(Some(Api::OpenGl), None, NONE);
    assert_eq!((p.attempts, p.watch), (vec![gl, any], vec![gl]));
    assert_eq!(p.because, Because::Chosen);
    let p = plan(Some(Api::OpenGl), None, k(false, false, true));
    assert_eq!(p.attempts, [any, gl]);
    assert_eq!(p.because, Because::OpenGlUnfit);
    let p = plan(Some(Api::OpenGl), None, k(true, false, true));
    assert_eq!((p.attempts, p.watch), (vec![warp, gl], vec![warp]));
    // Overrides: as asked, never watched.
    for (name, first) in [("gl", gl), ("d3d", d3d), ("warp", warp)] {
        let p = plan(None, Some(name), k(true, true, true));
        assert_eq!(p.attempts[0], first);
        assert!(!p.watched());
    }
    // The files' names (an older CDM's direct3d-failed.txt and #835's opengl-unfit.txt count).
    if let Some((starting, failed)) = Way::Card.files() {
        assert!(starting.ends_with("direct3d-starting"));
        assert!(failed.ends_with("direct3d-failed.txt"));
    }
    if let Some((_, failed)) = Way::Software.files() {
        assert!(failed.ends_with("direct3d-software-failed.txt"));
    }
    if let Some((starting, failed)) = Way::OpenGl.files() {
        assert!(starting.ends_with("opengl-starting"));
        assert!(failed.ends_with("opengl-unfit.txt"));
    }
    assert_eq!(warp.name(), "Direct3D 12 (WARP)");
}

/// The same attempts for every setting, failure and override (#206).
#[test]
fn windows_plans_unchanged() {
    let d3d = Attempt::Gpu(Adapters::Hardware);
    let any = Attempt::Gpu(Adapters::Any);
    let warp = Attempt::Gpu(Adapters::Software);
    let gl = Attempt::OpenGl;
    // Nothing chosen means Direct3D where it is the default (not on 32-bit Windows).
    for setting in [Some(Api::Direct3D)]
        .into_iter()
        .chain((DEFAULT == Api::Direct3D).then_some(None))
    {
        assert_eq!(plan(setting, None, NONE).attempts, [d3d, gl, warp]);
        assert_eq!(
            plan(setting, None, k(true, false, false)).attempts,
            [gl, any]
        );
    }
    assert_eq!(plan(Some(Api::OpenGl), None, NONE).attempts, [gl, any]);
    assert_eq!(
        plan(Some(Api::OpenGl), Some("D3D"), k(true, false, false)).attempts,
        [d3d, gl]
    );
    assert_eq!(plan(None, Some("warp"), NONE).attempts, [warp, gl]);
    // An unknown API asked for: the default (OpenGL on 32-bit Windows).
    let default = if DEFAULT == Api::Direct3D { d3d } else { gl };
    assert_eq!(plan(None, Some("vulkan"), NONE).attempts[0], default);
    // Its files keep their names.
    if let Some(f) = file(FAILED) {
        assert!(f.ends_with("direct3d-failed.txt"));
    }
    assert_eq!(
        Attempt::Gpu(Adapters::Software).name(),
        "Direct3D 12 (WARP)"
    );
}

/// An OpenGL that can't draw CDM (#835) is the last way, after the system's API on the card
/// and on a software renderer; the order for any other card is unchanged (above).
#[test]
fn an_opengl_that_cant_draw_mdm_comes_last() {
    let gl = Attempt::OpenGl;
    let api = GPU;
    let card = Attempt::Gpu(Adapters::Hardware);
    let any = Attempt::Gpu(Adapters::Any);
    let soft = Attempt::Gpu(Adapters::Software);
    // The system's API chosen, never failed: the card, watched, then its software renderer
    // before OpenGL.
    let p = plan(Some(api), None, k(false, false, true));
    assert_eq!(p.attempts, [card, soft, gl]);
    assert!(p.watched() && p.gl_checked);
    assert_eq!(p.because, Because::Chosen);
    // ... failed on the card here (#835: no Direct3D 12 driver): the software renderer
    // (WARP) first, watched, OpenGL only if that can't start.
    let p = plan(Some(api), None, k(true, false, true));
    assert_eq!(p.attempts, [soft, gl]);
    assert_eq!(p.watch, [soft]);
    assert_eq!(p.because, Because::OpenGlUnfit);
    // ... and on the software renderer too: OpenGL first, nothing else drew; not watched
    // again (its failure is known: no start again and again).
    let p = plan(Some(api), None, k(true, true, true));
    assert_eq!(p.attempts, [gl, any]);
    assert!(!p.watched());
    // OpenGL chosen: the system's API instead, on the card if there is one.
    let p = plan(Some(Api::OpenGl), None, k(false, false, true));
    assert_eq!(p.attempts, [any, gl]);
    assert_eq!(p.because, Because::OpenGlUnfit);
    assert_eq!(
        plan(Some(Api::OpenGl), None, k(true, false, true)).attempts,
        [soft, gl]
    );
    // Nothing chosen: as the default's own choice.
    assert_eq!(plan(None, None, k(true, false, true)).attempts, [soft, gl]);
    let fresh = if DEFAULT == api {
        vec![card, soft, gl]
    } else {
        vec![any, gl]
    };
    assert_eq!(plan(None, None, k(false, false, true)).attempts, fresh);
    // An override still has it, and isn't checked.
    let p = plan(None, Some("gl"), k(true, false, true));
    assert_eq!(p.attempts, [gl, any]);
    assert!(!p.gl_checked);
    assert!(plan(None, None, NONE).gl_checked);
    // Not known: the plans above, unchanged for every other card.
    assert_eq!(
        plan(Some(api), None, k(true, false, false)).attempts,
        [gl, any]
    );
}

/// The rule: OpenGL older than 3.0 can't draw CDM (#835: 2.1 drew garbage).
#[test]
fn opengl_older_than_3_cant_draw_mdm() {
    let v = |major, minor| GlVersion {
        major,
        minor,
        embedded: false,
    };
    assert_eq!(
        gl_unfit(v(2, 1)).as_deref(),
        Some("OpenGL 2.1 is older than 3.0")
    );
    assert!(gl_unfit(v(1, 1)).is_some(), "Windows' own OpenGL 1.1");
    for ok in [v(3, 0), v(3, 3), v(4, 6)] {
        assert_eq!(gl_unfit(ok), None);
    }
}

#[test]
fn override_from_the_command_line() {
    let a = |s: &str| s.split(' ').map(String::from).collect::<Vec<_>>();
    assert_eq!(overridden(&a("/renderer d3d")).as_deref(), Some("d3d"));
    assert_eq!(
        overridden(&a("--renderer warp /n")).as_deref(),
        Some("warp")
    );
}

#[test]
fn settings_names() {
    for (api, name) in [(Api::OpenGl, "opengl"), (Api::Direct3D, "direct3d")] {
        let json = format!("\"{name}\"");
        assert_eq!(serde_json::to_string(&api).unwrap(), json);
        assert_eq!(serde_json::from_str::<Api>(&json).unwrap(), api);
    }
}

#[test]
fn failure_reasons_in_their_file() {
    for why in Why::ALL {
        let text = format!("{}\nsome details", why.key());
        assert_eq!(Why::read(&text, Why::Other), (why, "some details"));
    }
    // The files of test builds before 0.5.0 on Windows: one line of details.
    let old = "Direct3D drew no first frame within 10 s";
    assert_eq!(Why::read(old, Why::Other), (Why::Other, old));
    assert_eq!(Why::read("  \n", Why::Other), (Why::Other, ""));
    // #835's opengl-unfit.txt: one line, the only reason it knew.
    let unfit = "OpenGL 2.1 is older than 3.0 (Intel HD Graphics)";
    assert_eq!(Why::read(unfit, Why::TooOld), (Why::TooOld, unfit));
}

/// A failure file, as this version writes it and as older ones did (#1205).
#[test]
fn failure_files_old_and_new() {
    // 0.5.2's, the reporter's (#1205): a reason, one line of details; its time is the file's.
    let old = "no-first-frame\nDirect3D 12 drew no first frame within 10 s (11 s after start)";
    let f = Failure::read(old, Why::Other, 1_000);
    assert_eq!(f.why, Why::NoFirstFrame);
    assert_eq!(
        f.details,
        "Direct3D 12 drew no first frame within 10 s (11 s after start)"
    );
    assert_eq!(
        (f.when, f.tries, f.at_login, f.busy),
        (1_000, 1, false, false)
    );
    assert_eq!((f.adapter, f.drivers, f.drew), (None, None, None));
    // Test builds before 0.5.0 and #835's: one line, the older reason.
    let unfit = Failure::read("OpenGL 2.1 is older than 3.0 (Intel)", Why::TooOld, 5);
    assert_eq!(unfit.why, Why::TooOld);
    assert_eq!(unfit.details, "OpenGL 2.1 is older than 3.0 (Intel)");
    // This version's: every field, read back as written.
    let f = Failure {
        why: Why::NoFirstFrame,
        details: "Direct3D 12 drew no first frame\nwithin 10 s".into(),
        when: 1_763_000_000,
        tries: 3,
        at_login: true,
        busy: true,
        adapter: Some("NVIDIA GeForce RTX 4060 Laptop GPU".into()),
        driver: Some("32.0.15.6224".into()),
        drivers: Some("NVIDIA GeForce RTX 4060 Laptop GPU 32.0.15.6224".into()),
        drew: Some(1_763_000_100),
    };
    let text = f.text();
    // An older CDM reads its first two lines as before.
    assert_eq!(Why::read(&text, Why::Other).0, Why::NoFirstFrame, "{text}");
    assert!(text.lines().nth(1).unwrap().starts_with("Direct3D 12 drew"));
    let back = Failure::read(&text, Why::Other, 0);
    assert_eq!(
        back,
        Failure {
            details: "Direct3D 12 drew no first frame within 10 s".into(),
            ..f
        }
    );
    // Fields it doesn't know, or can't read, are details or left as they were.
    let odd = Failure::read("ended-early\nsome=thing\ntries=x\nwhen=", Why::Other, 7);
    assert_eq!(
        (odd.details.as_str(), odd.tries, odd.when),
        ("some=thing", 1, 7)
    );
}

/// A failure's file, made for the rules' tests.
fn failed(why: Why, when: u64, tries: u32) -> Failure {
    Failure {
        why,
        details: String::new(),
        when,
        tries,
        at_login: false,
        busy: false,
        adapter: None,
        driver: None,
        drivers: Some("Card 1.0".into()),
        drew: None,
    }
}

/// When a way that failed here is tried again (#1205): after a driver update, after a while
/// that depends on the reason (twice as long at each try again that failed), at the next
/// start for a busy login's late first frame; never by time for an OpenGL too old.
#[test]
fn a_failure_is_tried_again_after_a_driver_update_or_a_while() {
    let t0 = 1_763_000_000;
    let pass = |v: Verdict| matches!(v, Verdict::Pass(_));
    // A driver update (or another card) tries it again at once, whatever the reason.
    for why in Why::ALL {
        let f = failed(why, t0, 1);
        assert!(pass(verdict(&f, t0 + 60, Some("Card 1.0"))), "{why:?}");
        assert_eq!(
            verdict(&f, t0 + 60, Some("Card 1.1")),
            Verdict::Retry(Retry::Drivers),
            "{why:?}"
        );
        // Drivers unknown, now or then: no change seen.
        assert!(pass(verdict(&f, t0 + 60, None)));
        let older = Failure {
            drivers: None,
            ..f.clone()
        };
        assert!(pass(verdict(&older, t0 + 60, Some("Card 1.1"))));
    }
    // By time: a week for what can pass, a month for what rarely does, never for too old.
    let week = 7 * DAY;
    for (why, first) in [
        (Why::NoFirstFrame, Some(week)),
        (Why::EndedEarly, Some(week)),
        (Why::LostTwice, Some(week)),
        (Why::NoAdapter, Some(30 * DAY)),
        (Why::Other, Some(30 * DAY)),
        (Why::FrozeInDriver, Some(30 * DAY)),
        (Why::CrashedInDriver, Some(30 * DAY)),
        (Why::TooOld, None),
    ] {
        assert_eq!(wait(why, 1), first, "{why:?}");
        let f = failed(why, t0, 1);
        match first {
            Some(w) => {
                assert_eq!(
                    verdict(&f, t0 + w - 1, None),
                    Verdict::Pass(Again {
                        since: t0,
                        at: Some(t0 + w),
                        on_update: true,
                        next_start: false
                    })
                );
                assert_eq!(verdict(&f, t0 + w, None), Verdict::Retry(Retry::Time));
            }
            None => assert!(pass(verdict(&f, t0 + 3650 * DAY, None))),
        }
    }
    // A try again that failed again waits twice as long, up to a limit: a way that fails
    // every time (#847) costs a bad start once a week, then two, four... three months.
    let waits: Vec<u64> = (1..=8)
        .map(|n| wait(Why::EndedEarly, n).unwrap() / DAY)
        .collect();
    assert_eq!(waits, [7, 14, 28, 56, 90, 90, 90, 90]);
    assert_eq!(wait(Why::FrozeInDriver, 3), Some(120 * DAY));
    assert_eq!(wait(Why::FrozeInDriver, 9), Some(180 * DAY));
    assert_eq!(wait(Why::CrashedInDriver, 3), Some(120 * DAY));
    assert_eq!(wait(Why::CrashedInDriver, 9), Some(180 * DAY));
    assert_eq!(wait(Why::NoFirstFrame, u32::MAX), Some(90 * DAY));
    let twice = failed(Why::NoFirstFrame, t0, 2);
    assert!(pass(verdict(&twice, t0 + 13 * DAY, None)));
    assert_eq!(
        verdict(&twice, t0 + 14 * DAY, None),
        Verdict::Retry(Retry::Time)
    );
    // The clock: set back, still passed over; a failure remembered more than a day ahead of
    // it (the clock was wrong then) has waited.
    let f = failed(Why::NoFirstFrame, t0, 1);
    assert!(pass(verdict(&f, t0 - 3600, None)));
    assert_eq!(verdict(&f, t0 - 2 * DAY, None), Verdict::Retry(Retry::Time));
    // ... but an OpenGL too old waits for a driver update still.
    assert!(pass(verdict(
        &failed(Why::TooOld, t0, 1),
        t0 - 2 * DAY,
        None
    )));
    // Tried again, it drew (its failure comes later): tried again until it fails again.
    let drew = Failure {
        drew: Some(t0 + DAY),
        ..failed(Why::FrozeInDriver, t0, 1)
    };
    assert_eq!(
        verdict(&drew, t0 + DAY, None),
        Verdict::Retry(Retry::Drawing)
    );
}

/// #1974: the graphics card lost (a driver reset), CDM started again at once, and Direct3D 12
/// found only WARP (OpenGL only Windows' own 1.1): that start's failures aren't remembered,
/// nor an older CDM's from then counted. A failure on a normal start keeps its month, and
/// every reason other than a start that can't start keeps its rules (#1659's crash inside
/// the driver among them), right after a loss as well.
#[test]
fn a_failure_just_after_a_lost_card_is_not_remembered() {
    let lost = 1_795_000_000;
    // The card's loss (direct3d-lost), or OpenGL's (opengl-lost).
    let card = [Some(lost), None];
    let gl = [None, Some(lost)];
    // #1974: no hardware adapter in the same second, and OpenGL's 1.1 failing too.
    assert!(after_loss(Why::NoAdapter, lost, &card));
    assert!(after_loss(Why::Other, lost, &card));
    assert!(after_loss(Why::NoAdapter, lost + 1, &gl));
    // Up to 10 minutes on (a driver update can take that long).
    let within = LOST_AGAIN_WITHIN.as_secs();
    assert!(after_loss(Why::NoAdapter, lost + within - 1, &card));
    assert!(!after_loss(Why::NoAdapter, lost + within, &card));
    // A normal start: no loss, one long before, or one after the failure (a later loss
    // doesn't make an older failure the reset's).
    assert!(!after_loss(Why::NoAdapter, lost, &[None, None]));
    assert!(!after_loss(Why::NoAdapter, lost + DAY, &card));
    assert!(!after_loss(Why::NoAdapter, lost - 1, &card));
    assert!(!after_loss(Why::Other, lost - 1, &gl));
    // ... remembered, and passed over for its month, as before.
    let f = failed(Why::NoAdapter, lost + DAY, 1);
    assert_eq!(
        verdict(&f, lost + 2 * DAY, None),
        Verdict::Pass(Again {
            since: lost + DAY,
            at: Some(lost + 31 * DAY),
            on_update: true,
            next_start: false
        })
    );
    // Every other reason keeps its rules just after a loss: these start CDM again (a reset
    // that went on would start it again and again) or come after the first frame.
    for why in [
        Why::CrashedInDriver,
        Why::FrozeInDriver,
        Why::LostTwice,
        Why::NoFirstFrame,
        Why::EndedEarly,
        Why::TooOld,
    ] {
        assert!(!after_loss(why, lost, &[Some(lost), Some(lost)]), "{why:?}");
        assert!(!after_loss(why, lost + 1, &card), "{why:?}");
    }
    // #1659's crash inside OpenGL's driver: still a month, then two.
    assert_eq!(wait(Why::CrashedInDriver, 1), Some(30 * DAY));
    assert_eq!(wait(Why::CrashedInDriver, 2), Some(60 * DAY));
}

/// #1205: Direct3D 12's first frame late in the first minutes of a start with the session.
/// CDM starts again at once with OpenGL (which still passes it over), and tries Direct3D 12
/// again at the next start a few minutes on; late there again, it counts as any failure.
#[test]
fn a_busy_login_is_tried_again_at_the_next_start() {
    let t0 = 1_763_000_000;
    let grace = LOGIN_GRACE.as_secs();
    let login = Failure {
        at_login: true,
        ..failed(Why::NoFirstFrame, t0, 1)
    };
    assert_eq!(
        verdict(&login, t0 + 5, None),
        Verdict::Pass(Again {
            since: t0,
            at: Some(t0 + grace),
            on_update: true,
            next_start: true
        })
    );
    assert_eq!(
        verdict(&login, t0 + grace, None),
        Verdict::Retry(Retry::Login)
    );
    // Twice in a row: a week, as any late first frame.
    let again = Failure {
        tries: 2,
        ..login.clone()
    };
    assert!(matches!(
        verdict(&again, t0 + grace, None),
        Verdict::Pass(_)
    ));
    assert_eq!(
        verdict(&again, t0 + 14 * DAY, None),
        Verdict::Retry(Retry::Time)
    );
    // Only a late first frame: a start that ended before it, at login too, waits a week.
    let ended = Failure {
        at_login: true,
        ..failed(Why::EndedEarly, t0, 1)
    };
    assert!(matches!(
        verdict(&ended, t0 + grace, None),
        Verdict::Pass(_)
    ));
    // The plans: the start again passes Direct3D 12 over; the next one tries it first.
    let api = GPU;
    let known = |now| {
        k(
            matches!(verdict(&login, now, None), Verdict::Pass(_)),
            false,
            false,
        )
    };
    assert_eq!(
        plan(Some(api), None, known(t0 + 5)).attempts,
        [Attempt::OpenGl, Attempt::Gpu(Adapters::Any)]
    );
    assert_eq!(
        plan(Some(api), None, known(t0 + grace)).attempts,
        [
            Attempt::Gpu(Adapters::Hardware),
            Attempt::OpenGl,
            Attempt::Gpu(Adapters::Software)
        ]
    );
}

/// A first frame late while the processors were saturated (another program's work): CDM
/// starts again at once with the next way, and tries the system's API again at the next
/// start a few minutes on, as after a busy login; late there again, it counts as any failure.
#[test]
fn a_busy_computers_late_first_frame_is_tried_again_at_the_next_start() {
    let t0 = 1_763_000_000;
    let grace = LOGIN_GRACE.as_secs();
    let busy = Failure {
        busy: true,
        ..failed(Why::NoFirstFrame, t0, 1)
    };
    assert_eq!(
        verdict(&busy, t0 + 5, None),
        Verdict::Pass(Again {
            since: t0,
            at: Some(t0 + grace),
            on_update: true,
            next_start: true
        })
    );
    assert_eq!(
        verdict(&busy, t0 + grace, None),
        Verdict::Retry(Retry::Busy)
    );
    // Twice in a row: counted as any late first frame.
    let again = Failure {
        tries: 2,
        ..busy.clone()
    };
    assert!(matches!(
        verdict(&again, t0 + grace, None),
        Verdict::Pass(_)
    ));
    // Late on a computer with time to spare: a week, as before.
    let idle = failed(Why::NoFirstFrame, t0, 1);
    assert!(matches!(verdict(&idle, t0 + grace, None), Verdict::Pass(_)));
    // Only a late first frame: a start that ended before it waits, busy or not.
    let ended = Failure {
        busy: true,
        ..failed(Why::EndedEarly, t0, 1)
    };
    assert!(matches!(
        verdict(&ended, t0 + grace, None),
        Verdict::Pass(_)
    ));
    assert!(busy.said(t0 + 5).contains("while the processors were busy"));
    let back = Failure::read(&busy.text(), Why::Other, 0);
    assert!(back.busy);
    assert!(!Failure::read("no-first-frame\nlate", Why::Other, 0).busy);
}

/// How busy the processors were between two readings of their counters.
#[test]
fn processors_busy_between_two_readings() {
    assert_eq!(busy_between((100, 1000), (350, 2000)), Some(0.75));
    assert_eq!(busy_between((0, 0), (0, 1000)), Some(1.0));
    assert_eq!(busy_between((0, 0), (1000, 1000)), Some(0.0));
    // Nothing passed, or counters that went back: unknown.
    assert_eq!(busy_between((5, 10), (5, 10)), None);
    assert_eq!(busy_between((5, 10), (4, 20)), None);
    assert_eq!(busy_between((5, 10), (6, 9)), None);
    assert_eq!(busy_between((0, 0), (12, 10)), Some(0.0));
    let a = processor_times().expect("the processors' times");
    assert!(a.1 >= a.0, "{a:?}");
}

/// The first frame's watch: the API's time counts in full while the processors have time to
/// spare, a sixth while they are saturated, so a busy computer's slow start isn't taken for
/// the API failing, and a driver stuck in its first present is still caught.
#[test]
fn the_first_frame_watch_weighs_a_saturated_computers_time() {
    let s = |n: u64| Duration::from_secs(n);
    let mut idle = FirstFrameWatch::default();
    for t in 1..=9 {
        idle.look(s(t), Some(0.2));
    }
    assert!(!idle.late());
    idle.look(s(10), Some(0.2));
    assert!(idle.late() && !idle.busy());
    let mut unknown = FirstFrameWatch::default();
    unknown.look(s(10), None);
    assert!(unknown.late() && !unknown.busy());
    let mut busy = FirstFrameWatch::default();
    for t in 1..=59 {
        busy.look(s(t), Some(0.99));
    }
    assert!(!busy.late());
    busy.look(s(60), Some(1.0));
    assert!(busy.late() && busy.busy());
    let mut mixed = FirstFrameWatch::default();
    mixed.look(s(5), Some(0.1));
    mixed.look(s(34), Some(0.95));
    assert!(!mixed.late());
    mixed.look(s(35), Some(0.95));
    assert_eq!(mixed.weighed(), s(10));
    assert!(mixed.late() && mixed.busy());
    let mut paused = FirstFrameWatch::default();
    paused.look(s(3), Some(1.0));
    paused.look(s(3), Some(1.0));
    assert_eq!(paused.weighed(), s(3) / 6);
    let mut moment = FirstFrameWatch::default();
    moment.look(s(2), Some(1.0));
    moment.look(s(12), Some(0.1));
    assert!(moment.late() && !moment.busy());
}

/// The crash report's words for a failure: when, on what, and when it is tried again.
#[test]
fn a_failure_says_when_and_when_again() {
    // 2025-11-14 00:00 UTC.
    let t0 = 1_763_078_400;
    let f = Failure {
        details: "Direct3D 12 drew no first frame within 10 s (11 s after start)".into(),
        adapter: Some("NVIDIA GeForce RTX 4060 Laptop GPU".into()),
        driver: Some("32.0.15.6224".into()),
        ..failed(Why::NoFirstFrame, t0, 1)
    };
    assert_eq!(
        f.said(t0 + 60),
        "Direct3D 12 drew no first frame within 10 s (11 s after start) (on 2025-11-14, \
         NVIDIA GeForce RTX 4060 Laptop GPU, driver 32.0.15.6224; tried again from \
         2025-11-21, or after a driver update)"
    );
    let login = Failure {
        at_login: true,
        drivers: None,
        adapter: None,
        ..f.clone()
    };
    assert!(login.said(t0 + 60).ends_with(
        "(on 2025-11-14, just after the session started; tried again at the next start)"
    ));
    let old = Failure {
        why: Why::TooOld,
        drivers: None,
        adapter: None,
        tries: 2,
        ..f
    };
    assert!(old.said(t0).ends_with(
        "(on 2025-11-14, 2 starts in a row; tried again when chosen in the saved settings)"
    ));
}

#[test]
fn adapters_in_the_systems_order() {
    use eframe::wgpu::DeviceType::*;
    // The main screen's card first; one that can't draw to the window is passed over.
    let l = [(IntegratedGpu, false), (DiscreteGpu, true), (Cpu, true)];
    assert_eq!(choose(&l, Adapters::Hardware), Some(1));
    assert_eq!(choose(&l, Adapters::Software), Some(2));
    assert_eq!(choose(&l, Adapters::Any), Some(1));
    // No card: a software renderer only when allowed.
    let warp = [(Cpu, true)];
    assert_eq!(choose(&warp, Adapters::Hardware), None);
    assert_eq!(choose(&warp, Adapters::Any), Some(0));
    assert_eq!(choose(&l, Adapters::Nothing), None);
}

/// The first frame's clock counts the API's time only: CDM's own work (making the app, its
/// passes) is left out, so a slow start of CDM's isn't taken for Direct3D failing (#280: 10.7
/// s from OpenGL's context to the first frame on the reporter's computer, at the 10 s limit).
#[test]
fn the_first_frame_clock_leaves_out_mdms_own_work() {
    use std::time::{Duration, Instant};
    let s = |n: u64| Duration::from_secs(n);
    let t0 = Instant::now();
    let mut c = FirstFrameClock::started(t0);
    // The window and the device: 2 s, the API's.
    assert_eq!(c.counted(t0 + s(2)), s(2));
    // The app made in 12 s: not counted, however long.
    c.pause(t0 + s(2));
    assert_eq!(c.counted(t0 + s(14)), s(2));
    c.resume(t0 + s(14));
    // Its first pass, 3 s of CDM's, then 1 s of painting and presenting.
    c.pause(t0 + s(14));
    c.resume(t0 + s(17));
    assert_eq!(c.counted(t0 + s(18)), s(3));
    assert!(c.counted(t0 + s(18)) < FIRST_FRAME_WITHIN);
    // A driver stuck in its first present is still caught: only its time runs.
    assert!(c.counted(t0 + s(25)) >= FIRST_FRAME_WITHIN);
    // Pausing twice, or resuming a running clock, changes nothing.
    let mut d = FirstFrameClock::started(t0);
    d.pause(t0 + s(1));
    d.pause(t0 + s(5));
    d.resume(t0 + s(6));
    d.resume(t0 + s(8));
    assert_eq!(d.counted(t0 + s(9)), s(4));
}

/// Why the first way is tried, for the log and the crash reports (#280).
#[test]
fn a_plan_says_why() {
    let api = GPU;
    assert_eq!(plan(None, None, NONE).because, Because::Default);
    assert_eq!(plan(Some(api), None, NONE).because, Because::Chosen);
    assert_eq!(plan(Some(Api::OpenGl), None, NONE).because, Because::Chosen);
    assert_eq!(
        plan(Some(Api::OpenGl), None, k(true, false, false)).because,
        Because::Chosen
    );
    assert_eq!(
        plan(Some(api), None, k(true, false, false)).because,
        Because::FailedBefore
    );
    assert_eq!(
        plan(Some(api), Some("opengl"), k(true, false, false)).because,
        Because::Override
    );
    // The default fails like a choice where the default is the system's API.
    let failed_default = plan(None, None, k(true, false, false)).because;
    if DEFAULT == api {
        assert_eq!(failed_default, Because::FailedBefore);
    } else {
        assert_eq!(failed_default, Because::Default);
    }
    assert_eq!(
        Because::Chosen.words("Direct3D 12"),
        "chosen in the saved settings"
    );
    assert!(
        Because::FailedBefore
            .words("Direct3D 12")
            .starts_with("Direct3D 12 failed here before: ")
    );
}

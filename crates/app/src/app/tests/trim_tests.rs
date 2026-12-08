use super::{Trim, next_trim};
use std::time::{Duration, Instant};

/// Out of sight, memory goes back 5 s after the windows went, 2 minutes after, then every
/// 10 minutes (#72, #2446).
#[test]
fn hidden_memory_is_given_back_at_5_s_2_min_then_every_10_min() {
    let mut at = Duration::ZERO;
    let times: Vec<u64> = (0..4)
        .map(|done| {
            at += next_trim(done);
            at.as_secs()
        })
        .collect();
    assert_eq!(times, [5, 120, 720, 1320]);
}

/// The seconds, ticking every second for `secs` from `t0`, at which [`Trim`] gives the
/// memory back; `away`, `commanded` and `running` say each second's state.
fn trims(
    trim: &mut Trim,
    t0: Instant,
    secs: std::ops::Range<u64>,
    away: impl Fn(u64) -> bool,
    commanded: impl Fn(u64) -> bool,
    running: impl Fn(u64) -> bool,
) -> Vec<u64> {
    secs.filter(|&s| {
        trim.step(
            t0 + Duration::from_secs(s),
            away(s),
            commanded(s),
            running(s),
        )
    })
    .collect()
}

/// #2446: never while a window shows, downloading or not; out of sight, 5 s after the
/// windows went and never within 5 s of a command; again 20 s after the downloads end.
#[test]
fn memory_goes_back_out_of_sight_only_and_not_after_input() {
    let t0 = Instant::now();
    // A window in sight, a download running or not: never.
    let mut trim = Trim::default();
    assert!(trims(&mut trim, t0, 0..900, |_| false, |_| false, |s| s < 300).is_empty());
    // Minimized or in the tray at 10 s: at 15 s, then 2 minutes after it went.
    let mut trim = Trim::default();
    let got = trims(&mut trim, t0, 0..200, |s| s >= 10, |_| false, |_| false);
    assert_eq!(got, [15, 130]);
    // A command from outside at 13 s: not before 18 s.
    let mut trim = Trim::default();
    let got = trims(&mut trim, t0, 0..20, |s| s >= 10, |s| s == 13, |_| false);
    assert_eq!(got, [18]);
    // Out of sight from 0 s, downloading until 60 s: at 5 s, then 20 s after the end.
    let mut trim = Trim::default();
    let got = trims(&mut trim, t0, 0..100, |_| true, |_| false, |s| s < 60);
    assert_eq!(got, [5, 80]);
    // Back in sight at 30 s, out again at 40 s: the schedule starts again.
    let mut trim = Trim::default();
    let got = trims(
        &mut trim,
        t0,
        0..60,
        |s| !(30..40).contains(&s),
        |_| false,
        |_| false,
    );
    assert_eq!(got, [5, 45]);
}

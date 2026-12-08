//! The download queue: it downloads N files at a time in list order; a file that fails moves to
//! the end and is retried 30 s later; finished files leave the queue; a queue with nothing left
//! to start or running stops, and then does what its card says (nothing, exit, turn off).
//! It may also start and stop by itself at a time of day, while CDM runs ([`due`]).

use std::time::{Duration, Instant};

use chrono::{NaiveDate, NaiveDateTime, NaiveTime};
use serde::{Deserialize, Serialize};

/// IDM: "If the file that IDM cannot download is left alone in the queue, IDM will retry …
/// with 30 seconds interval".
pub const RETRY_DELAY: Duration = Duration::from_secs(30);

/// What the queue does once it is done (the main window's Queue card).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Schedule {
    pub exit_when_done: bool,
    pub turn_off: Option<TurnOff>,
    /// Start every day at this minute of the day (0..1440), while CDM runs.
    pub start_at: Option<u16>,
    /// Stop every day at this minute of the day.
    pub stop_at: Option<u16>,
}

/// How late a daily time may still fire: a tick skipped, not a computer asleep or CDM closed.
pub const LATE: chrono::TimeDelta = chrono::TimeDelta::minutes(2);

/// When a daily time last fired, and since when it may fire (a time that passed before CDM
/// started, or before it was set, doesn't fire).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Daily {
    pub since: NaiveDateTime,
    pub fired: Option<NaiveDate>,
}

impl Daily {
    pub fn new(now: NaiveDateTime) -> Self {
        Daily {
            since: now,
            fired: None,
        }
    }
}

/// Whether the daily time `at` (minute of the day) fires at local time `now`; marks it fired.
/// It fires once per day, when the clock passes it (also across midnight), at most [`LATE`]
/// after; a clock set back doesn't fire it twice the same day.
pub fn due(at: u16, d: &mut Daily, now: NaiveDateTime) -> bool {
    // A clock set back: what lies after `now` again may fire (once per day still holds).
    d.since = d.since.min(now);
    let Some(time) = NaiveTime::from_hms_opt(u32::from(at / 60), u32::from(at % 60), 0) else {
        return false;
    };
    for date in [now.date(), now.date() - chrono::Days::new(1)] {
        let t = date.and_time(time);
        if d.since < t && t <= now && now - t <= LATE && d.fired != Some(date) {
            d.fired = Some(date);
            return true;
        }
    }
    false
}

/// "09:05" or "9:05" as a minute of the day.
pub fn parse_hhmm(s: &str) -> Option<u16> {
    let (hs, ms) = s.trim().split_once(':')?;
    let (h, m): (u16, u16) = (hs.parse().ok()?, ms.parse().ok()?);
    (h < 24 && m < 60 && hs.len() <= 2 && ms.len() == 2).then_some(h * 60 + m)
}

/// A minute of the day as "09:05".
pub fn hhmm(at: u16) -> String {
    format!("{:02}:{:02}", at / 60, at % 60)
}

/// "Turn off computer when done" modes, in IDM's combo order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TurnOff {
    ShutDown,
    Sleep,
    Hibernate,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Queue {
    pub name: String,
    /// "Download N files at the same time".
    pub files_at_once: u32,
    /// Download ids in queue order.
    pub items: Vec<u64>,
    #[serde(default)]
    pub schedule: Schedule,
    #[serde(skip)]
    pub running: bool,
}

impl Queue {
    pub fn new(name: &str) -> Self {
        Queue {
            name: name.into(),
            // "Download 4 files at the same time", as the user's IDM shows (D-012).
            files_at_once: 4,
            items: Vec::new(),
            schedule: Schedule::default(),
            running: false,
        }
    }
}

/// What a queue needs to know about one of its downloads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Member {
    /// Not started, or stopped: can start now.
    Waiting,
    /// Stopped by hand while the queue runs: left alone until started again (#341).
    Held,
    Running,
    Complete,
    /// Failed, last at `at`.
    Failed {
        at: Instant,
    },
}

/// The ids to start now: in queue order, up to `files_at_once` running at once. Failed files
/// wait `RETRY_DELAY`.
pub fn to_start(q: &Queue, member: impl Fn(u64) -> Member, now: Instant) -> Vec<u64> {
    let running = q
        .items
        .iter()
        .filter(|id| member(**id) == Member::Running)
        .count() as u32;
    let mut free = q.files_at_once.max(1).saturating_sub(running);
    let mut out = Vec::new();
    for id in &q.items {
        if free == 0 {
            break;
        }
        let ready = match member(*id) {
            Member::Waiting => true,
            Member::Failed { at, .. } => now.duration_since(at) >= RETRY_DELAY,
            Member::Running | Member::Complete | Member::Held => false,
        };
        if ready {
            out.push(*id);
            free -= 1;
        }
    }
    out
}

/// True when the queue has nothing running and nothing it may still start (now or after a
/// retry delay): processing is finished.
pub fn finished(q: &Queue, member: impl Fn(u64) -> Member) -> bool {
    q.items.iter().all(|id| match member(*id) {
        Member::Complete => true,
        Member::Waiting | Member::Failed { .. } | Member::Held | Member::Running => false,
    })
}

/// A failed file goes to the end of the queue.
pub fn requeue_failed(q: &mut Queue, id: u64) {
    if let Some(i) = q.items.iter().position(|x| *x == id) {
        let v = q.items.remove(i);
        q.items.push(v);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(n: u32, items: &[u64]) -> Queue {
        Queue {
            files_at_once: n,
            items: items.to_vec(),
            ..Queue::new("Main download queue")
        }
    }

    #[test]
    fn starts_in_order_up_to_the_limit() {
        let now = Instant::now();
        let st = |id| {
            if id == 1 {
                Member::Running
            } else {
                Member::Waiting
            }
        };
        assert_eq!(to_start(&q(2, &[1, 2, 3]), st, now), vec![2]);
        assert_eq!(to_start(&q(3, &[1, 2, 3]), st, now), vec![2, 3]);
        assert!(to_start(&q(1, &[1, 2, 3]), st, now).is_empty());
    }

    /// #341: Stop in a running queue is left alone, and the queue isn't over because of it.
    #[test]
    fn a_download_stopped_by_hand_is_not_started_again() {
        let st = |id| {
            if id == 1 {
                Member::Held
            } else {
                Member::Waiting
            }
        };
        let now = Instant::now();
        assert_eq!(to_start(&q(2, &[1, 2]), st, now), vec![2]);
        assert!(to_start(&q(2, &[1]), st, now).is_empty());
        assert!(!finished(&q(1, &[1]), st));
    }

    #[test]
    fn failed_files_wait_and_are_retried() {
        let t0 = Instant::now();
        let failed = |_tries: u32| move |_| Member::Failed { at: t0 };
        assert!(
            to_start(&q(1, &[7]), failed(1), t0).is_empty(),
            "30 s delay"
        );
        assert_eq!(to_start(&q(1, &[7]), failed(1), t0 + RETRY_DELAY), vec![7]);
        assert!(
            !finished(&q(1, &[7]), failed(9)),
            "no limit: keeps retrying"
        );
    }

    #[test]
    fn failed_file_moves_to_the_end() {
        let mut qq = q(1, &[1, 2, 3]);
        requeue_failed(&mut qq, 1);
        assert_eq!(qq.items, vec![2, 3, 1]);
    }

    fn at(d: u32, h: u32, m: u32, s: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, d)
            .unwrap()
            .and_hms_opt(h, m, s)
            .unwrap()
    }

    #[test]
    fn a_daily_time_fires_once_when_passed() {
        let mut d = Daily::new(at(8, 8, 0, 0));
        assert!(!due(9 * 60, &mut d, at(8, 8, 59, 58)));
        assert!(due(9 * 60, &mut d, at(8, 9, 0, 1)));
        assert!(!due(9 * 60, &mut d, at(8, 9, 0, 3)), "once");
        // The clock set back: not again today.
        assert!(!due(9 * 60, &mut d, at(8, 8, 59, 0)));
        assert!(!due(9 * 60, &mut d, at(8, 9, 0, 2)));
        // The next day, again.
        assert!(due(9 * 60, &mut d, at(9, 9, 0, 0)));
    }

    #[test]
    fn a_time_passed_before_start_or_long_ago_does_not_fire() {
        // CDM started at 09:01: 09:00 is gone for today.
        let mut d = Daily::new(at(8, 9, 1, 0));
        assert!(!due(9 * 60, &mut d, at(8, 9, 1, 2)));
        // Asleep from 08:50 to 09:30: too late.
        let mut d = Daily::new(at(8, 8, 0, 0));
        assert!(!due(9 * 60, &mut d, at(8, 8, 50, 0)));
        assert!(!due(9 * 60, &mut d, at(8, 9, 30, 0)));
        // A tick a minute late still fires.
        let mut d = Daily::new(at(8, 8, 0, 0));
        assert!(due(9 * 60, &mut d, at(8, 9, 1, 30)));
    }

    #[test]
    fn midnight_and_late_evening() {
        let mut d = Daily::new(at(8, 23, 0, 0));
        assert!(due(0, &mut d, at(9, 0, 0, 1)), "00:00");
        let mut d = Daily::new(at(8, 23, 0, 0));
        assert!(!due(23 * 60 + 59, &mut d, at(8, 23, 58, 59)));
        // The tick after 23:59 falls after midnight.
        assert!(due(23 * 60 + 59, &mut d, at(9, 0, 0, 1)));
        assert!(!due(23 * 60 + 59, &mut d, at(9, 0, 0, 3)));
    }

    #[test]
    fn times_are_read_and_written() {
        assert_eq!(parse_hhmm("09:05"), Some(545));
        assert_eq!(parse_hhmm(" 9:05 "), Some(545));
        assert_eq!(parse_hhmm("23:59"), Some(1439));
        for bad in ["24:00", "12:60", "12", "", "a:b", "12:5x", "12:005"] {
            assert_eq!(parse_hhmm(bad), None, "{bad}");
        }
        assert_eq!(hhmm(545), "09:05");
    }
}

//! The download queue: it downloads N files at a time in list order; a file that fails moves to
//! the end and is retried 30 s later; finished files leave the queue; a queue with nothing left
//! to start or running stops, and then does what its card says (nothing, exit, turn off).
//! The queue, or one download, may also start after a delay ([`DELAYS`], [`due`]).

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// IDM: "If the file that IDM cannot download is left alone in the queue, IDM will retry …
/// with 30 seconds interval".
pub const RETRY_DELAY: Duration = Duration::from_secs(30);

/// "Start in…" choices: what the menu says, and the delay in seconds.
pub const DELAYS: [(&str, i64); 4] = [
    ("30 minutes", 30 * 60),
    ("1 hour", 60 * 60),
    ("2 hours", 2 * 60 * 60),
    ("4 hours", 4 * 60 * 60),
];

/// Whether a start delayed until `at` is due at `now` (unix seconds of the wall clock, not a
/// monotonic clock: a computer that slept through `at` starts it as it wakes).
pub fn due(at: i64, now: i64) -> bool {
    now >= at
}

/// What is left until `at`, rounded up to the minute: "1 h 59 min", "5 min", "2 h".
pub fn left(at: i64, now: i64) -> String {
    let mins = ((at - now).max(0) + 59) / 60;
    match (mins / 60, mins % 60) {
        (0, m) => format!("{} min", m.max(1)),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

/// What the queue does once it is done (the main window's Queue card).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Schedule {
    pub exit_when_done: bool,
    pub turn_off: Option<TurnOff>,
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

    #[test]
    fn a_delayed_start_is_due_once_its_time_passed() {
        let at = 1_000_000;
        assert!(!due(at, at - 1));
        assert!(due(at, at));
        // Asleep past it: due at once on waking.
        assert!(due(at, at + 5 * 3600));
    }

    #[test]
    fn time_left_reads_in_hours_and_minutes() {
        let now = 1_000_000;
        assert_eq!(left(now + 2 * 3600 - 60, now), "1 h 59 min");
        assert_eq!(left(now + 2 * 3600, now), "2 h");
        assert_eq!(left(now + 30 * 60, now), "30 min");
        assert_eq!(left(now + 61, now), "2 min");
        assert_eq!(left(now + 10, now), "1 min");
        assert_eq!(left(now - 10, now), "1 min");
    }
}

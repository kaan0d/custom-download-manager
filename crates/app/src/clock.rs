//! Local time for the window thread (#536).
//!
//! On Windows, chrono asks the system for the time zone's rules at every local time it works
//! out (`GetTimeZoneInformationForYear`, with no cache), and the system once took more than 8 s
//! to answer: a frozen window. Here the offset is asked on a thread of its own and kept: the
//! window reads it without ever waiting, and the thread asks again at each new minute (and when
//! a reader finds it a minute old, after the computer slept), so a change of summer time or of
//! the time zone shows within a minute.
//!
//! - [`now`]: the local time now, with the offset kept.
//! - [`local`]: a UTC time (a stored one, for display) with the offset of *now*. A time on the
//!   other side of a summer time change shows an hour off (a log line from before the change),
//!   as a clock read now would show it; nothing that is worked out depends on it.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, Ordering};
use std::sync::{Arc, OnceLock, mpsc};
use std::time::Duration;

use chrono::{DateTime, FixedOffset, TimeZone, Utc};

/// No answer yet (the minute of the last answer otherwise).
const NONE: i64 = i64::MIN;

type OffsetAt = Box<dyn Fn(DateTime<Utc>) -> FixedOffset + Send>;

/// The offset is a minute old: ask again.
struct Ask;

#[derive(Default)]
struct Kept {
    /// Seconds east of UTC.
    offset: AtomicI32,
    /// The UTC minute the offset was asked at, `NONE` before the first answer.
    minute: AtomicI64,
    /// A new offset has been asked and not answered yet.
    asking: AtomicBool,
}

pub struct Clock {
    kept: Arc<Kept>,
    ask: mpsc::Sender<Ask>,
}

impl Clock {
    /// A clock whose thread asks `offset_at` (the system's, or a test's).
    fn spawn(offset_at: OffsetAt) -> Clock {
        let kept = Arc::new(Kept {
            minute: AtomicI64::new(NONE),
            asking: AtomicBool::new(true),
            ..Kept::default()
        });
        let (ask, asked) = mpsc::channel();
        let k = kept.clone();
        let spawned = std::thread::Builder::new()
            .name("mdm-clock".into())
            .spawn(move || run(&k, &asked, &offset_at));
        if let Err(e) = spawned {
            tracing::warn!("clock: no thread for the local time ({e}); UTC shown");
        }
        Clock { kept, ask }
    }

    /// Whether the offset has been answered (UTC is shown until then).
    #[cfg(test)]
    fn known(&self) -> bool {
        self.kept.minute.load(Ordering::Acquire) != NONE
    }

    /// The offset kept, asked again when it is a minute old. Never waits.
    pub fn offset(&self) -> FixedOffset {
        let minute = minute_of(Utc::now());
        if self.kept.minute.load(Ordering::Acquire) < minute
            && !self.kept.asking.swap(true, Ordering::AcqRel)
        {
            let _ = self.ask.send(Ask);
        }
        FixedOffset::east_opt(self.kept.offset.load(Ordering::Acquire))
            .unwrap_or_else(|| FixedOffset::east_opt(0).expect("UTC"))
    }

    pub fn now(&self) -> DateTime<FixedOffset> {
        self.local(Utc::now())
    }

    pub fn local(&self, utc: DateTime<Utc>) -> DateTime<FixedOffset> {
        utc.with_timezone(&self.offset())
    }
}

fn minute_of(t: DateTime<Utc>) -> i64 {
    t.timestamp().div_euclid(60)
}

/// How long the clock's thread waits before asking again: until just after the next minute.
fn wait_from(now: DateTime<Utc>) -> Duration {
    let into =
        now.timestamp().rem_euclid(60) as u64 * 1000 + u64::from(now.timestamp_subsec_millis());
    Duration::from_millis(60_000 - into.min(60_000) + 20)
}

/// The clock's thread: the offset at each new minute.
fn run(kept: &Kept, asked: &mpsc::Receiver<Ask>, offset_at: &OffsetAt) {
    let mut minute = NONE;
    loop {
        let now = Utc::now();
        if minute_of(now) != minute {
            let offset = offset_at(now).local_minus_utc();
            kept.offset.store(offset, Ordering::Release);
            minute = minute_of(now);
            kept.minute.store(minute, Ordering::Release);
            kept.asking.store(false, Ordering::Release);
        }
        match asked.recv_timeout(wait_from(Utc::now())) {
            Ok(Ask) | Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// The system's offset at `utc` (asks the system: the clock's thread only).
fn system_offset(utc: DateTime<Utc>) -> FixedOffset {
    chrono::Local.offset_from_utc_datetime(&utc.naive_utc())
}

fn clock() -> &'static Clock {
    static CLOCK: OnceLock<Clock> = OnceLock::new();
    CLOCK.get_or_init(|| Clock::spawn(Box::new(system_offset)))
}

/// Starts the clock's thread, so its first answer is there by the first frame.
pub fn start() {
    clock();
}

/// The local time now (UTC until the clock's first answer, a moment after the start).
pub fn now() -> DateTime<FixedOffset> {
    clock().now()
}

/// A UTC time with the offset of now (for display; see the module's notes).
pub fn local(utc: DateTime<Utc>) -> DateTime<FixedOffset> {
    clock().local(utc)
}

/// Seconds since 1970 as a local time with the offset of now (for display).
pub fn local_at(secs: i64) -> Option<DateTime<FixedOffset>> {
    DateTime::from_timestamp(secs, 0).map(local)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::time::Instant;

    fn until<T>(limit: Duration, mut f: impl FnMut() -> Option<T>) -> Option<T> {
        let t = Instant::now();
        while t.elapsed() < limit {
            if let Some(v) = f() {
                return Some(v);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        None
    }

    #[test]
    fn a_held_lookup_never_holds_the_caller() {
        // The system holds the answer until the test lets it go.
        let hold = Arc::new(Mutex::new(()));
        let held = hold.lock().unwrap();
        let h1 = hold.clone();
        let two_hours = FixedOffset::east_opt(7200).unwrap();
        let c = Clock::spawn(Box::new(move |_| {
            let _wait = h1.lock().unwrap();
            two_hours
        }));
        let t = Instant::now();
        for _ in 0..100 {
            let _ = c.now();
        }
        let took = t.elapsed();
        assert!(took < Duration::from_millis(500), "{took:?}");
        assert!(!c.known());
        assert_eq!(c.now().offset().local_minus_utc(), 0);
        // Let go: the answers come.
        drop(held);
        assert!(until(Duration::from_secs(5), || c.known().then_some(())).is_some());
        assert_eq!(c.now().offset(), &two_hours);
    }

    #[test]
    fn its_time_is_chronos() {
        let c = Clock::spawn(Box::new(system_offset));
        assert!(until(Duration::from_secs(10), || c.known().then_some(())).is_some());
        let (ours, theirs) = (c.now(), chrono::Local::now());
        assert_eq!(ours.offset(), theirs.offset());
        let apart = (ours.naive_local() - theirs.naive_local())
            .num_milliseconds()
            .abs();
        assert!(apart < 2000, "{apart} ms apart");
    }

    #[test]
    fn it_asks_again_at_the_next_minute() {
        // 1_800_000_000 is a whole minute (30_000_000 × 60).
        for (secs, millis, want) in [(0, 0, 60_020), (59, 990, 30), (30, 500, 29_520)] {
            let t = DateTime::from_timestamp(1_800_000_000 + secs, millis * 1_000_000).unwrap();
            assert_eq!(wait_from(t), Duration::from_millis(want), "{t}");
        }
    }
}

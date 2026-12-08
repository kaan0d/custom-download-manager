//! While any download runs (#939), or a delayed start waits, the computer is kept from sleeping
//! by itself (Windows' power request), so a computer left downloading doesn't fall asleep before
//! the downloads are done. The request only stops idle sleep: the user can still sleep, restart
//! or shut down.
//! The screen still turns off and locks as the system's settings say. Afterwards the system's
//! own sleep settings apply again, and "When all downloads finish" can put it to sleep or turn it off.

use std::sync::mpsc::{Receiver, Sender};

/// Why the computer is kept awake: the words the system lists it with (Windows' `powercfg
/// /requests`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Awake {
    /// Downloads are running (#939): a computer left downloading doesn't fall asleep before
    /// they are done, as a browser's downloads keep it awake.
    Downloads,
    /// A delayed start (the queue's or one download's) is waiting: idle sleep would miss it.
    Scheduled,
}

impl Awake {
    fn reason(self) -> String {
        match self {
            Awake::Downloads => "Custom Download Manager is downloading".to_owned(),
            Awake::Scheduled => "Custom Download Manager has a download scheduled".to_owned(),
        }
    }
}

/// Why the computer is kept awake now: running downloads, else a delayed start, else nothing.
pub fn why_awake(downloading: bool, scheduled: bool) -> Option<Awake> {
    if downloading {
        Some(Awake::Downloads)
    } else {
        scheduled.then_some(Awake::Scheduled)
    }
}

/// What the app keeps: the wake asked of the system, and whether it keeps the computer awake.
#[derive(Default)]
pub struct Waker {
    awake: bool,
    /// The reason last asked with (held, on its way or refused).
    reason: Option<String>,
    /// When keeping the computer awake was last refused, and how often in a row (asked again
    /// 5 s later, after a minute of refusals once a minute).
    refused: Option<(std::time::Instant, u32)>,
    /// The system's keep-awake, asked on a thread of its own.
    holder: Holder,
}

impl Waker {
    /// Keep the computer awake for `why` (a download is running, or a queue that woke it), None
    /// lets it sleep again. Returns at once: the system is asked on the holder's thread, and its
    /// answer read on a later call. A new reason (the queue is done, its downloads go on) is
    /// asked again with its own words, for the system's list of what keeps it awake.
    pub fn keep_awake(&mut self, why: Option<Awake>) {
        let Some(why) = why else {
            self.refused = None;
            self.reason = None;
            if std::mem::take(&mut self.awake) {
                tracing::info!("wake: no longer keeping the computer awake");
            }
            // A hold still on its way is let go once it is taken (the thread asks in turn).
            if self.holder.may_hold() {
                self.holder.release();
            }
            return;
        };
        if let Some(held) = self.holder.answer() {
            if held {
                tracing::info!(
                    "wake: keeping the computer awake: {}",
                    self.reason.as_deref().unwrap_or_default()
                );
                self.awake = true;
                self.refused = None;
            } else {
                self.awake = false;
                self.refusal();
            }
        }
        let reason = why.reason();
        let same = self.reason.as_deref() == Some(reason.as_str());
        // A refusal is asked again a little later: logind refuses while the sleep the computer
        // just woke from is still ending, which is when a woken queue starts.
        let wait = |n: u32| std::time::Duration::from_secs(if n < 12 { 5 } else { 60 });
        if (self.awake && same)
            || self.holder.asking()
            || (same && self.refused.is_some_and(|(t, n)| t.elapsed() < wait(n)))
        {
            return;
        }
        if !same {
            self.refused = None;
        }
        self.reason = Some(reason.clone());
        if !self.holder.hold(reason) {
            self.refusal();
        }
    }

    fn refusal(&mut self) {
        let n = self.refused.map_or(0, |(_, n)| n);
        self.refused = Some((std::time::Instant::now(), n + 1));
    }

    /// Cancel the wake (CDM is quitting). The computer may sleep again: waited for at most [`QUIT_WAIT`] (the system lets go of it when CDM ends anyway).
    pub fn clear(&mut self) {
        self.clear_within(QUIT_WAIT);
    }

    /// [`Waker::clear`], waiting at most `limit` for the system to let the computer sleep.
    fn clear_within(&mut self, limit: std::time::Duration) {
        self.awake = false;
        self.reason = None;
        if self.holder.may_hold() {
            self.holder.release_within(limit);
        }
    }
}

/// How long quitting waits for the system to let the computer sleep again.
const QUIT_WAIT: std::time::Duration = std::time::Duration::from_secs(1);

/// An order for the holder's thread, with its number.
enum Order {
    /// Keep the computer awake for this reason; answered with whether the system agreed.
    Hold(u64, String),
    /// Let it sleep again; answered once done.
    Release(u64),
}

/// The system's call: keep the computer awake for a reason, or let it sleep (None); false when
/// the system refused.
type Call = Box<dyn FnMut(Option<&str>) -> bool + Send>;

/// The holder's thread: the orders to it, and its answers (the order's number, the system's).
struct HolderThread {
    orders: Sender<Order>,
    answers: Receiver<(u64, bool)>,
}

/// The system's keep-awake (Windows' power request, logind's inhibitor, `caffeinate`), asked on a
/// thread of its own: logind can be slow to answer right after a resume, which is exactly when a
/// woken queue starts (and it is asked again every 5 s while it refuses), so the window never
/// waits for it. The thread takes the orders in turn: a release sent while a hold is still on
/// its way lets go of that hold.
struct Holder {
    /// Taken by the thread when it starts.
    call: Option<Call>,
    thread: Option<HolderThread>,
    /// The hold waiting for its answer.
    asked: Option<u64>,
    /// The system agreed to the last hold, and it wasn't released since.
    held: bool,
    next: u64,
}

impl Default for Holder {
    fn default() -> Self {
        Holder::new(Box::new(hold_awake))
    }
}

impl Holder {
    fn new(call: Call) -> Holder {
        Holder {
            call: Some(call),
            thread: None,
            asked: None,
            held: false,
            next: 0,
        }
    }

    /// Hand the order made with the next number to the thread, starting it the first time: that
    /// number, or None when there is no thread to take it.
    fn send(&mut self, order: impl FnOnce(u64) -> Order) -> Option<u64> {
        if self.thread.is_none() {
            let mut call = self.call.take()?;
            let (tx, orders) = std::sync::mpsc::channel::<Order>();
            let (answers, rx) = std::sync::mpsc::channel();
            let started = std::thread::Builder::new()
                .name("keep-awake".into())
                .spawn(move || {
                    for order in orders {
                        let answer = match order {
                            Order::Hold(n, reason) => (n, call(Some(&reason))),
                            Order::Release(n) => (n, call(None)),
                        };
                        if answers.send(answer).is_err() {
                            break;
                        }
                    }
                });
            if let Err(e) = started {
                tracing::warn!("wake: no thread to keep the computer awake on: {e}");
                return None;
            }
            self.thread = Some(HolderThread {
                orders: tx,
                answers: rx,
            });
        }
        self.next += 1;
        let n = self.next;
        let thread = self.thread.as_ref()?;
        thread.orders.send(order(n)).ok().map(|()| n)
    }

    /// Ask for the computer to be kept awake; false when it can't be asked at all.
    fn hold(&mut self, reason: String) -> bool {
        self.asked = self.send(|n| Order::Hold(n, reason));
        self.asked.is_some()
    }

    /// A hold is on its way, not answered yet.
    fn asking(&self) -> bool {
        self.asked.is_some()
    }

    /// The computer may be kept awake now, or soon: a hold held, or still on its way.
    fn may_hold(&self) -> bool {
        self.held || self.asked.is_some()
    }

    /// The hold's answer, once it has come (true: held).
    fn answer(&mut self) -> Option<bool> {
        let asked = self.asked?;
        let thread = self.thread.as_ref()?;
        while let Ok((n, held)) = thread.answers.try_recv() {
            if n == asked {
                self.asked = None;
                self.held = held;
                return Some(held);
            }
        }
        None
    }

    /// Let the computer sleep again (after any hold still on its way): the order's number.
    fn release(&mut self) -> Option<u64> {
        self.asked = None;
        self.held = false;
        self.send(Order::Release)
    }

    /// [`Holder::release`], waiting at most `limit` for it to be done: whether it was.
    fn release_within(&mut self, limit: std::time::Duration) -> bool {
        let Some(n) = self.release() else {
            return false;
        };
        let Some(thread) = self.thread.as_ref() else {
            return false;
        };
        let start = std::time::Instant::now();
        loop {
            match thread
                .answers
                .recv_timeout(limit.saturating_sub(start.elapsed()))
            {
                Ok((m, _)) if m == n => return true,
                Ok(_) => {}
                Err(_) => {
                    tracing::warn!(
                        "wake: the system hasn't answered within {limit:?}; CDM's hold ends with it"
                    );
                    return false;
                }
            }
        }
    }
}

/// Keep the computer awake (`reason`) or let it sleep (None); false when the system refused.
fn hold_awake(reason: Option<&str>) -> bool {
    crate::win32::keep_awake(reason)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::sync::mpsc::{RecvTimeoutError, channel};
    use std::time::Instant;

    /// Long enough for anything a test waits for to come on the slowest runner, and the most a
    /// fake system waits for its answer: a deadlock breaker, never a time any check is about.
    const STUCK: std::time::Duration = std::time::Duration::from_secs(30);

    /// A fake system that answers each call when the test says so ([`System::answer`]): slow or
    /// hanging for exactly as long as the test wants, without a clock. Its calls are counted as
    /// they return, so a test sees whether keep_awake waited for an answer (it can't have had
    /// one before the test gave it) instead of timing it.
    struct System {
        /// Each call as it is made: a reason (hold) or None (let go).
        calls: std::sync::mpsc::Receiver<Option<String>>,
        answers: std::sync::mpsc::Sender<bool>,
        /// Calls that have returned with the test's answer.
        returned: Arc<AtomicU32>,
        /// A call waited [`STUCK`] for its answer: the test was held up, by the code it tests.
        stuck: Arc<AtomicBool>,
    }

    impl System {
        /// The next call the holder's thread makes: its reason, None to let go.
        #[track_caller]
        fn next(&self) -> Option<String> {
            self.calls.recv_timeout(STUCK).expect("the system is asked")
        }

        /// Answer the call under way, or the next one: whether the system agrees.
        fn answer(&self, agrees: bool) {
            self.answers.send(agrees).unwrap();
        }

        fn returned(&self) -> u32 {
            self.returned.load(Ordering::SeqCst)
        }

        fn stuck(&self) -> bool {
            self.stuck.load(Ordering::SeqCst)
        }
    }

    /// A Waker on a [`System`] of the test's.
    fn waker() -> (Waker, System) {
        let (calls, calls_rx) = channel();
        let (answers_tx, answers) = channel();
        let returned = Arc::new(AtomicU32::new(0));
        let stuck = Arc::new(AtomicBool::new(false));
        let (done, held_up) = (returned.clone(), stuck.clone());
        let call: Call = Box::new(move |reason| {
            let _ = calls.send(reason.map(str::to_owned));
            let agrees = match answers.recv_timeout(STUCK) {
                Ok(agrees) => agrees,
                Err(RecvTimeoutError::Timeout) => {
                    held_up.store(true, Ordering::SeqCst);
                    false
                }
                // The test is over.
                Err(RecvTimeoutError::Disconnected) => false,
            };
            done.fetch_add(1, Ordering::SeqCst);
            agrees
        });
        let w = Waker {
            holder: Holder::new(call),
            ..Waker::default()
        };
        // The texts are read once, on the first one (the app has read them long before).
        let _ = "Custom Download Manager is running the queue \"{queue}\"";
        let system = System {
            calls: calls_rx,
            answers: answers_tx,
            returned,
            stuck,
        };
        (w, system)
    }

    /// Call `keep_awake(why)` as the window does, tick after tick, until `done`: the holder's
    /// answer comes from its thread, read on a later tick.
    fn tick_until(w: &mut Waker, why: Option<Awake>, done: impl Fn(&Waker) -> bool) {
        let start = Instant::now();
        while !done(w) {
            assert!(start.elapsed() < STUCK, "never came");
            w.keep_awake(why);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    /// Orders sent to the holder's thread (holds and releases), whether or not it took them yet.
    fn orders(w: &Waker) -> u64 {
        w.holder.next
    }

    #[test]
    fn keeping_awake_never_waits_for_a_slow_system() {
        let (mut w, sys) = waker();
        w.keep_awake(Some(Awake::Downloads));
        // The system is asked, and answers only once the test says: keep_awake came back
        // without its answer (one that waited would have, the fake's own after STUCK).
        assert!(sys.next().is_some());
        assert_eq!(sys.returned(), 0, "keep_awake waited for the system");
        assert!(!w.awake, "not held before the system said so");
        // Every tick while the system takes its time comes back too, and asks nothing more.
        for _ in 0..50 {
            w.keep_awake(Some(Awake::Downloads));
        }
        assert!(!w.awake);
        assert_eq!((sys.returned(), orders(&w)), (0, 1), "asked once");
        sys.answer(true);
        tick_until(&mut w, Some(Awake::Downloads), |w| w.awake);
        assert_eq!(orders(&w), 1);
        // The queue stops: let go, without waiting for the system either.
        w.keep_awake(None);
        assert!(!w.awake);
        assert_eq!(sys.next(), None, "let go");
        assert_eq!(sys.returned(), 1, "keep_awake waited for the let go");
        sys.answer(true);
        assert!(!sys.stuck(), "keep_awake waited for the system");
    }

    #[test]
    fn a_refusal_is_asked_again_later_not_every_tick() {
        let secs = std::time::Duration::from_secs;
        let (mut w, sys) = waker();
        w.keep_awake(Some(Awake::Downloads));
        assert!(sys.next().is_some());
        sys.answer(false);
        tick_until(&mut w, Some(Awake::Downloads), |w| w.refused.is_some());
        assert_eq!(w.refused.map(|(_, n)| n), Some(1));
        // The next ticks within the 5 s don't ask again.
        for _ in 0..50 {
            w.keep_awake(Some(Awake::Downloads));
        }
        assert_eq!(orders(&w), 1);
        // 5 s later it is asked again, on the next tick.
        let earlier = Instant::now().checked_sub(secs(6)).unwrap();
        w.refused = Some((earlier, 1));
        w.keep_awake(Some(Awake::Downloads));
        assert_eq!(orders(&w), 2);
        assert!(sys.next().is_some());
        sys.answer(false);
        tick_until(&mut w, Some(Awake::Downloads), |w| {
            w.refused.is_some_and(|(_, n)| n == 2)
        });
        assert_eq!(orders(&w), 2);
        assert!(!w.awake);
        // Nothing held: nothing to let go.
        w.keep_awake(None);
        assert_eq!(w.refused, None);
        assert_eq!(orders(&w), 2);
        assert!(!sys.stuck());
    }

    #[test]
    fn stopping_while_the_hold_is_on_its_way_lets_it_go() {
        let (mut w, sys) = waker();
        w.keep_awake(Some(Awake::Downloads));
        w.keep_awake(None);
        // The hold, answered "yes" late, after the stop; then the let go.
        assert!(sys.next().is_some(), "the hold");
        sys.answer(true);
        assert_eq!(sys.next(), None, "let go");
        sys.answer(true);
        // The late "yes" is never taken for the stopped queue's: nothing to let go again.
        w.keep_awake(None);
        assert!(!w.awake && !w.holder.may_hold());
        assert_eq!(orders(&w), 2);
        // Nor for the next hold's: by the time the system is asked it, both answers are back.
        w.keep_awake(Some(Awake::Downloads));
        assert!(sys.next().is_some(), "the next hold");
        for _ in 0..50 {
            w.keep_awake(Some(Awake::Downloads));
        }
        assert!(!w.awake, "an old answer taken for the new hold's");
        assert!(!sys.stuck());
    }

    #[test]
    fn quitting_waits_for_a_hanging_system_at_most_a_second() {
        let (mut w, sys) = waker();
        w.keep_awake(Some(Awake::Downloads));
        // The system takes the hold and never answers while CDM quits.
        assert!(sys.next().is_some());
        let t = Instant::now();
        w.clear();
        let took = t.elapsed();
        // It waited for the let go as long as it may (the let go waits behind the hold), and
        // came back while the system still hangs.
        assert!(took >= QUIT_WAIT, "{took:?}");
        assert_eq!(sys.returned(), 0, "the system answered");
        assert!(!sys.stuck(), "clear waited for the system");
        assert!(!w.awake);
        assert_eq!(orders(&w), 2, "let go");
        // A system that answers: quitting lets go, and waits for it.
        let (mut w, sys) = waker();
        w.keep_awake(Some(Awake::Downloads));
        assert!(sys.next().is_some());
        sys.answer(true);
        tick_until(&mut w, Some(Awake::Downloads), |w| w.awake);
        let returned = sys.returned.clone();
        let system = std::thread::spawn(move || {
            assert_eq!(sys.next(), None, "let go");
            sys.answer(true);
            sys
        });
        w.clear_within(STUCK);
        // Back once the system let go, not before.
        assert_eq!(returned.load(Ordering::SeqCst), 2);
        let sys = system.join().unwrap();
        assert!(!w.awake && !sys.stuck());
    }

    /// Downloads keep the computer awake (#939); nothing running lets it sleep.
    #[test]
    fn downloads_keep_the_computer_awake() {
        assert_eq!(why_awake(false, false), None);
        assert_eq!(why_awake(true, false), Some(Awake::Downloads));
        // Downloading names the downloads even while a delayed start waits too.
        assert_eq!(why_awake(true, true), Some(Awake::Downloads));
        assert_eq!(why_awake(false, true), Some(Awake::Scheduled));
        assert_eq!(
            Awake::Scheduled.reason(),
            "Custom Download Manager has a download scheduled"
        );
        let _ = "Custom Download Manager is downloading";
        assert_eq!(
            Awake::Downloads.reason(),
            "Custom Download Manager is downloading"
        );
    }
}

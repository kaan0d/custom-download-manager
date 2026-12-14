//! Waiting out a busy server (429, 503).

use super::*;

/// The longest wait a server's Retry-After gets.
pub(super) const RETRY_AFTER_MAX: Duration = Duration::from_secs(60);

/// How long a busy server with none of our connections open to it is tried before the download
/// stops. It is busy then with another program or other visitors, which usually ends within
/// minutes; what came stays on disk and the download resumes from there.
pub(super) const BUSY_GIVE_UP: Duration = Duration::from_secs(5 * 60);

/// After one of our connections to a busy server ends, how long a waiting one gives the server
/// to see it closed before asking (a fraction of `retry_delay`).
const OWN_END_GRACE: u32 = 4;

/// A busy server's answers to one connection. While any of our connections to that server is
/// open (it may be busy with those: a few connections for each visitor), the connection waits and
/// asks again, at once when one of ours ends, and never gives up. With none of ours open, the
/// download stops once the server has stayed busy `busy_give_up`.
#[derive(Debug, Default)]
pub(super) struct Busy {
    tries: u32,
    /// Since when the server has been busy with none of ours open to it.
    alone_since: Option<std::time::Instant>,
}

/// How long to wait before the next try, and whether one of our connections to the server
/// ending cuts it short.
#[derive(Debug)]
pub(super) struct BusyWait {
    pub(super) most: Duration,
    wakes: bool,
}

impl Busy {
    /// The server answered: whatever comes next is a new busy spell.
    pub(super) fn reset(&mut self) {
        *self = Busy::default();
    }

    /// After a busy answer from `server` (a Retry-After of `after`): the wait before the next
    /// try, or None to give up.
    pub(super) fn next(
        &mut self,
        opts: &Options,
        server: &str,
        after: Option<Duration>,
    ) -> Option<BusyWait> {
        let ours = crate::hosts::own_open(server);
        if ours > 0 {
            self.alone_since = None;
        } else if self
            .alone_since
            .get_or_insert_with(std::time::Instant::now)
            .elapsed()
            >= opts.busy_give_up
        {
            return None;
        }
        self.tries += 1;
        Some(match after {
            // At least one `retry_delay`: a "Retry-After: 0" must not make a tight loop.
            Some(after) => BusyWait {
                most: after.min(RETRY_AFTER_MAX).max(opts.retry_delay),
                wakes: false,
            },
            None => BusyWait {
                most: busy_step(opts.retry_delay, self.tries),
                wakes: ours > 0,
            },
        })
    }
}

/// The wait before busy try `tries + 1`: 1, 2, 4, 8, 15 times `base`, then 15 to 30 times it,
/// spread so connections waiting together don't all ask at once.
fn busy_step(base: Duration, tries: u32) -> Duration {
    match tries {
        0 | 1 => base,
        2 => base * 2,
        3 => base * 4,
        4 => base * 8,
        5 => base * 15,
        _ => {
            let spread = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.subsec_nanos() % 1000);
            base * 15 + base * 15 * spread / 1000
        }
    }
}

/// Wait out `w` for a connection to `server`, cut short when one of ours to it ends.
pub(super) async fn busy_wait(
    opts: &Options,
    cancel: &CancellationToken,
    server: &str,
    w: BusyWait,
) -> Result<(), Error> {
    cancellable(cancel, async {
        if !w.wakes {
            tokio::time::sleep(w.most).await;
        } else if crate::hosts::own_connection_ends(server, w.most).await {
            tokio::time::sleep(opts.retry_delay / OWN_END_GRACE).await;
        }
        Ok(())
    })
    .await
}

/// The event log's line for a busy wait.
pub(super) fn busy_event(conn: WorkerId, e: &Error, w: &BusyWait) -> String {
    let secs = w.most.as_secs_f64();
    let when = if secs >= 1.0 {
        format!("{secs:.0} s")
    } else {
        format!("{:.0} ms", secs * 1000.0)
    };
    let sooner = if w.wakes {
        ", or as soon as another of our connections to it ends"
    } else {
        ""
    };
    format!(
        "Connection {}: {e}; trying again in {when}{sooner}",
        conn + 1
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Never given up on while one of our connections to the server is open; given up on after
    /// `busy_give_up` with none. A Retry-After is waited out, at most a minute.
    #[test]
    fn a_busy_server_is_waited_for_while_ours_are_open() {
        let s = Duration::from_secs;
        let opts = Options {
            busy_give_up: Duration::from_millis(200),
            ..Options::default()
        };
        let steps: Vec<_> = (1..=5).map(|t| busy_step(s(1), t)).collect();
        assert_eq!(steps, [s(1), s(2), s(4), s(8), s(15)]);
        let server = "busy-unit-test.invalid:1";
        let ours = crate::hosts::OwnConnection::open(server);
        let mut busy = Busy::default();
        for _ in 0..8 {
            assert!(busy.next(&opts, server, None).is_some_and(|w| w.wakes));
            std::thread::sleep(Duration::from_millis(40));
        }
        assert_eq!(busy.next(&opts, server, Some(s(600))).unwrap().most, s(60));
        assert_eq!(busy.next(&opts, server, Some(s(0))).unwrap().most, s(1));
        drop(ours);
        assert!(busy.next(&opts, server, None).is_some_and(|w| !w.wakes));
        std::thread::sleep(Duration::from_millis(250));
        assert!(busy.next(&opts, server, None).is_none(), "given up");
        busy.reset();
        assert_eq!(busy.next(&opts, server, None).unwrap().most, s(1));
    }
}

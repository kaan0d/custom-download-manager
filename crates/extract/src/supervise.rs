//! Running 7-Zip as its own program to test an archive, watched while it runs: a cancel set
//! before it starts means it never starts, and one set while it runs ends it (killed, then
//! waited for) within a fraction of a second. Its errors are kept (the start of them) for the
//! caller to read; its output is handed over as it comes. Both are read on threads of their own,
//! so a full pipe never stalls it.

use std::io::Read;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::Error;

/// How often a running program is checked for a cancel and for its end.
const POLL: Duration = Duration::from_millis(50);
/// The most of its error output kept: every line of a long list of damaged entries, and a bound.
const ERRORS_KEPT: usize = 4 << 20;

/// Told what a watched program writes on its output, as it comes (on a thread of its own).
pub(crate) type OnOutput<'a> = &'a mut (dyn FnMut(&[u8]) + Send);

/// How a watched program ended by itself.
pub(crate) struct Ended {
    pub status: ExitStatus,
    /// What it wrote on its error output (the start of it), as text.
    pub errors: String,
}

/// Start `cmd` and watch it until it ends. `on_output`: told what it writes on its output as it
/// comes; None: its output is discarded. `cancel` ends it; it has then ended (killed and waited
/// for) when this returns.
pub(crate) fn run(
    mut cmd: Command,
    on_output: Option<OnOutput<'_>>,
    cancel: Option<&AtomicBool>,
) -> Result<Ended, Error> {
    let stopped = || cancel.is_some_and(|c| c.load(Ordering::Relaxed));
    if stopped() {
        return Err(Error::Cancelled);
    }
    cmd.stdin(Stdio::null())
        .stdout(if on_output.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stderr(Stdio::piped());
    // No console window flashing up for it.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd.spawn()?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    std::thread::scope(|scope| {
        let errors = scope.spawn(move || {
            let mut kept = Vec::new();
            if let Some(mut pipe) = stderr {
                let mut buf = [0u8; 4096];
                while let Ok(n) = pipe.read(&mut buf) {
                    if n == 0 {
                        break;
                    }
                    let room = ERRORS_KEPT.saturating_sub(kept.len());
                    kept.extend_from_slice(&buf[..n.min(room)]);
                }
            }
            String::from_utf8_lossy(&kept).into_owned()
        });
        let output = scope.spawn(move || {
            if let (Some(mut pipe), Some(tell)) = (stdout, on_output) {
                let mut buf = [0u8; 4096];
                while let Ok(n) = pipe.read(&mut buf) {
                    if n == 0 {
                        break;
                    }
                    tell(&buf[..n]);
                }
            }
        });
        let ended = watch(&mut child, &stopped);
        let _ = output.join();
        let errors = errors.join().unwrap_or_default();
        ended.map(|status| Ended { status, errors })
    })
}

/// Wait for `child`, ending it on a cancel.
fn watch(child: &mut Child, stopped: &dyn Fn() -> bool) -> Result<ExitStatus, Error> {
    let end = |child: &mut Child| {
        let _ = child.kill();
        let _ = child.wait();
    };
    loop {
        if stopped() {
            end(child);
            return Err(Error::Cancelled);
        }
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => {}
            Err(e) => {
                end(child);
                return Err(e.into());
            }
        }
        std::thread::sleep(POLL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    /// Not a test of its own: the program the tests below watch, this test binary run again with
    /// `MDM_TEST_SLEEPER` set, which then waits a minute. Run as a test, it returns at once.
    #[test]
    fn sleeper() {
        if std::env::var_os("MDM_TEST_SLEEPER").is_some() {
            std::thread::sleep(Duration::from_secs(60));
        }
    }

    fn sleeper_cmd() -> Command {
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        cmd.args([
            "--exact",
            "supervise::tests::sleeper",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("MDM_TEST_SLEEPER", "1");
        cmd
    }

    /// A program that would run a minute is ended by a cancel within seconds.
    #[test]
    fn a_cancel_while_it_runs_ends_it() {
        let stop = AtomicBool::new(false);
        let began = Instant::now();
        let r = std::thread::scope(|s| {
            s.spawn(|| {
                std::thread::sleep(Duration::from_millis(300));
                stop.store(true, Ordering::Relaxed);
            });
            run(sleeper_cmd(), None, Some(&stop))
        });
        assert!(matches!(r, Err(Error::Cancelled)), "{:?}", r.err());
        // A minute's program, ended: well under that even on a slow machine.
        assert!(
            began.elapsed() < Duration::from_secs(30),
            "{:?}",
            began.elapsed()
        );
    }

    /// A cancel set before: nothing is started (a program that isn't there would fail to start).
    #[test]
    fn a_cancel_before_starts_nothing() {
        let stop = AtomicBool::new(true);
        let cmd = Command::new("no-such-program-anywhere-here");
        let r = run(cmd, None, Some(&stop));
        assert!(matches!(r, Err(Error::Cancelled)), "{:?}", r.err());
    }
}

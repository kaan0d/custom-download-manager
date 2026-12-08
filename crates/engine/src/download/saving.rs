//! Saving the resume state and flushing written data.

#[allow(unused_imports)]
use super::*;

/// While downloading, the part file is flushed (and the state rewritten) only after 1/16 of
/// the file (1-64 MiB) has arrived or this long, at most once per save tick, and always when
/// the connections stop. IDM saves "several times per minute" [IDM-doc].
///
/// A flush holds every write to the file for as long as it runs (NTFS, measured, #361); the
/// connections keep receiving into memory meanwhile (up to `hold_ceiling`), so a flush the memory
/// covers costs the download nothing. What a flush has to write is what still waits in the system's
/// cache: Windows writes it out lazily, so that is about all that came since the last flush, and on
/// a disk slower than the network, all that piled up. Spacing the flushes out by how long the last
/// one took (0.5.1 to 0.5.2) therefore made each one longer than the last: past the first gigabytes
/// a flush took over 10 s and the download froze (#782). So a flush is only started when it should
/// end well before the memory runs out (`Synced::fits`): flushes come as often as the file grows
/// while they stay short, and on a disk that can't keep up they stop, and the system holds the
/// writes to the disk's pace instead, evenly. They start again if the download slows down enough
/// for them to fit.
///
/// What it gives up: after a power cut or a crash the bytes since the last flush are downloaded
/// again: about 2 s of them on a disk that keeps up, everything since it fell behind on one
/// that doesn't. Pausing, stopping and finishing still flush everything, and the saved
/// positions never claim bytes that weren't flushed.
pub(super) const SYNC_BYTES_MAX: u64 = 64 << 20;
pub(super) const SYNC_BYTES_MIN: u64 = 1 << 20;
pub(super) const SYNC_EVERY: Duration = Duration::from_secs(30);
/// What the first progress flush is guessed to write per second before one has been measured: a
/// hard disk's speed, fast enough that an on-time first tick (up to 2 s of a 1 Gbit/s link into
/// `HOLD_MAX`) still runs and measures the real disk, and slow enough that — added to whatever
/// time the start-up state's `fsync` already spent waiting for the disk — a late first flush on a
/// busy disk (#1633, whether 660 MiB filled the cache or ~200 MiB on a slower link still left
/// `HOLD_MAX` free) isn't taken to cost less than the ~5 s backlog still ahead of it.
pub(super) const FIRST_SYNC_RATE: u64 = 150 << 20;

pub(super) fn sync_bytes(size: u64) -> u64 {
    (size / 16).clamp(SYNC_BYTES_MIN, SYNC_BYTES_MAX)
}

/// When the part file was last flushed, how many bytes were on disk then, how long it took,
/// and the bytes it caught up with (those written since the flush before it).
pub(super) struct Synced {
    pub(super) at: std::time::Instant,
    pub(super) bytes: u64,
    pub(super) took: Duration,
    pub(super) covered: u64,
}

impl Synced {
    /// Is a flush due with `bytes` on disk now, `elapsed` since the last one ended, `room`
    /// left in memory for what arrives meanwhile?
    pub(super) fn due(&self, bytes: u64, size: u64, elapsed: Duration, room: u64) -> bool {
        let new = bytes.saturating_sub(self.bytes);
        (new >= sync_bytes(size) || elapsed >= SYNC_EVERY) && self.fits(new, elapsed, room)
    }

    /// Whether a flush now, `new` bytes and `elapsed` after the last one, should take at most
    /// three quarters of the time `room` lasts at the pace those bytes came: the connections
    /// then keep receiving through it. With no room (a disk that sets the pace, `flush_room`),
    /// none does: it would stop them for as long as it takes.
    pub(super) fn fits(&self, new: u64, elapsed: Duration, room: u64) -> bool {
        let lasts = room as f64 * elapsed.as_secs_f64() / new.max(1) as f64;
        room > 0 && self.expected(new).as_secs_f64() <= lasts * 0.75
    }

    /// How long a flush of `new` bytes (written since the last one began) should take: as long
    /// as that one took for each byte it caught up with, or — before any progress flush has
    /// measured the disk (`covered == 0` or `took` zero, #1633) — `new` at `FIRST_SYNC_RATE` plus
    /// whatever time `took` recorded for the start-up state's `fsync` waiting on any work already
    /// in the disk's queue. What waits in the cache is what came since (above), by bytes, not by
    /// time: what the connections kept in memory while the last flush held their writes reaches the
    /// cache all at once when it ends. Counted by the seconds since, a flush right after a long one
    /// was expected to take a seventh of what it did, and stopped the transfer for the rest (on
    /// GitHub's macOS runners: 3 s, 1.4 s of it with the memory full).
    pub(super) fn expected(&self, new: u64) -> Duration {
        if self.took.is_zero() || self.covered == 0 {
            return self.took + Duration::from_secs_f64(new as f64 / FIRST_SYNC_RATE as f64);
        }
        self.took.mul_f64(new as f64 / self.covered as f64)
    }
}

/// Save the resume state if it is due (`force`: always). `saved` is the state last written; it
/// never claims bytes that weren't flushed (snapshot -> flush -> write).
pub(super) async fn save_state(
    ctx: &Ctx,
    saved: &mut ResumeState,
    path: &Path,
    synced: &mut Synced,
    force: bool,
) -> Result<(), Error> {
    let segments = ctx.shared.with_planner(|p| p.save());
    let validators = ctx.validators.lock().unwrap().clone();
    let target = ctx.target();
    let (final_url, final_get) = (target.url, ctx.opts.post.is_some() && target.post.is_none());
    let meta_changed = validators != saved.validators
        || final_url != saved.final_url
        || final_get != saved.final_get;
    let bytes: u64 = segments.iter().map(|s| s.cursor - s.start).sum();
    // Room left in memory for what arrives while the flush holds the writes.
    let ceiling = hold_ceiling(crate::ram::available());
    ctx.shared.ceiling.store(ceiling, Ordering::Relaxed);
    let room = flush_room(ctx, ceiling);
    let due = force || synced.due(bytes, ctx.size, synced.at.elapsed(), room);
    let file = ctx.file.clone();
    let path = path.to_owned();
    let slow = ctx.opts.slow_disk.clone();
    if !due {
        // Between flushes only a new validator or address is written (with segments on disk).
        if meta_changed {
            saved.validators = validators;
            saved.final_url = final_url;
            saved.final_get = final_get;
            let s = saved.clone();
            tokio::task::spawn_blocking(move || match slow {
                Some(disk) => disk.sync(|| s.write(&path)),
                None => s.write(&path),
            })
            .await
            .expect("state writer panicked")?;
        }
        return Ok(());
    }
    if segments == saved.segments && !meta_changed && path.exists() {
        // Nothing new since the last write.
        *synced = Synced {
            at: std::time::Instant::now(),
            bytes,
            took: Duration::ZERO,
            covered: 0,
        };
        return Ok(());
    }
    let mut s = saved.clone();
    s.validators = validators;
    s.final_url = final_url;
    s.final_get = final_get;
    // A save that claims no byte the last one didn't has nothing to flush: the first state of a
    // new download, a resume's new address (a signed link asked again) or validators. A flush
    // waits for all the disk still has to write, and a resume waited for it (#1328).
    if bytes <= saved.downloaded() {
        let began = std::time::Instant::now();
        s.segments = segments;
        *saved = tokio::task::spawn_blocking(move || match slow {
            Some(disk) => disk.sync(|| s.write(&path).map(|()| s)),
            None => s.write(&path).map(|()| s),
        })
        .await
        .expect("state writer panicked")?;
        if synced.covered == 0 {
            synced.took = synced.took.max(began.elapsed());
        }
        return Ok(());
    }
    // Tests' slow disk (its extra flush time not for the forced saves at the start and the end).
    let began = std::time::Instant::now();
    // The connections may fill up to the ceiling while the flush holds their writes.
    let _flushing = Flushing::start(&ctx.shared.flushing);
    let done = tokio::task::spawn_blocking(move || match slow {
        Some(disk) => disk.flush(!force, || s.save(&path, segments, &file).map(|()| s)),
        None => s.save(&path, segments, &file).map(|()| s),
    })
    .await
    .expect("state writer panicked");
    *saved = done?;
    *synced = Synced {
        at: std::time::Instant::now(),
        bytes,
        took: forced_gap(force, began.elapsed()),
        covered: bytes.saturating_sub(synced.bytes),
    };
    Ok(())
}

/// The room in memory a flush now would have for what arrives while it holds the writes:
/// what the ceiling leaves of what the connections hold, or none while the disk sets the pace
/// (a connection stood still for it since the last tick, or within `LINK_WINDOW`). The writes
/// then wait for the disk with little in memory, and a flush would stop the transfer for as long
/// as it takes: with `HOLD_MAX` held all the time (before #2449), a full memory said so.
pub(super) fn flush_room(ctx: &Ctx, ceiling: u64) -> u64 {
    let lately = ctx.opts.save_interval.max(LINK_WINDOW);
    let paced = ctx
        .shared
        .disk_held
        .lock()
        .unwrap()
        .is_some_and(|t| t.elapsed() < lately);
    if paced {
        return 0;
    }
    ceiling.saturating_sub(ctx.shared.held.load(Ordering::Relaxed))
}

/// `Shared::flushing` for as long as this lives.
pub(super) struct Flushing<'a>(&'a std::sync::atomic::AtomicBool);

impl<'a> Flushing<'a> {
    pub(super) fn start(flag: &'a std::sync::atomic::AtomicBool) -> Self {
        flag.store(true, Ordering::Relaxed);
        Flushing(flag)
    }
}

impl Drop for Flushing<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Relaxed);
    }
}

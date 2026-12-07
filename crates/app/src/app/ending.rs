//! The end: saving, the session's end and downloads going on at the next start.

use super::*;

impl App {
    /// The session is ending (Windows: shut down, restart, sign out, or an installer closing
    /// CDM through the Restart Manager; `win32::on_session_end`. Linux: logout or shutdown,
    /// whose SIGTERM or lost display `unix::on_session_end` and `unix::on_display_lost` hear):
    /// what an Exit does at its end, now, within [`SESSION_END`], on the window's thread between
    /// two frames. Nobody is there to answer a question: nothing is asked. The process ends
    /// right after (lib.rs). Android: the activity is destroyed (`android::activity_ending`).
    pub fn end_session(&mut self) {
        self.end_within(SESSION_END);
    }

    /// [`App::end_session`] within `within` (Android's activity ends on its main thread, which
    /// must answer within 5 s: `android::activity_ending`).
    pub fn end_within(&mut self, within: Duration) {
        tracing::info!("the session is ending: stopping the downloads and saving the list");
        self.exiting = true;
        self.finish(Some(Instant::now() + within));
    }

    /// The tray icon goes, as at an Exit: when only CDM is closed (the Restart Manager) and the
    /// session goes on, it would stay in the notification area until the pointer passed over it.
    /// Last, once all is saved: the shell may be slow to answer (#747).
    pub fn take_down_tray(&mut self) {
        self.tray = None;
    }

    /// Every end's last work, once (`Drop`, or [`App::end_session`] before the process ends):
    /// the downloads that run stop and save where they are, so they resume there at the next
    /// start; a rename on completion under way finishes; the feeds, the list and the settings
    /// are written. `deadline`: the session's end, which can't wait for a disk that holds its
    /// writes; an Exit waits for the list however long it takes.
    pub(super) fn finish(&mut self, deadline: Option<Instant>) {
        let began = Instant::now();
        // The longest first: the downloads save while the rest is done.
        let stopping = self.stop_for_the_end();
        // yt-dlp and all they started end, and none starts any more (#1301: on
        // Linux and macOS nothing else ends them with CDM).
        cdm_tools::proc::end_all();
        let left = |cap: Duration| {
            deadline.map_or(cap, |d| {
                d.saturating_duration_since(Instant::now()).min(cap)
            })
        };
        // No wake for a queue CDM won't be there to start (Linux's alarm would outlive it).
        self.wake.clear();
        self.keep_unseen();
        let until = saves_by(began, deadline);
        let unsaved = self.wait_stopped(&stopping, until);
        // Those paused a moment before, still writing to a slow disk (#1328): their rows say
        // they are stopped already.
        let settling = cdm_engine::naming::wait_all_settled(until);
        if settling > 0 {
            tracing::warn!(
                "{settling} paused download(s) still saving after {} ms: those resume from their \
                 last save",
                began.elapsed().as_millis()
            );
        }
        match (stopping.len(), unsaved) {
            (0, _) => {}
            (n, 0) => tracing::info!(
                "{n} download(s) stopped, each saved where it was ({} ms)",
                began.elapsed().as_millis()
            ),
            (n, u) => tracing::warn!(
                "{n} download(s) stopped, {u} still saving after {} ms: those resume from \
                 their last save",
                began.elapsed().as_millis()
            ),
        }
        // The files of downloads deleted just before (#1170), a little while: a disk that holds
        // them doesn't hold the end (they stay then).
        if !self.deleter.finish(left(Duration::from_secs(3))) {
            tracing::warn!("delete: some deleted downloads' files were still being deleted");
        }
        // The last state, after what the saver has in hand.
        if let Err(e) = self.saver.save(
            self.next_id,
            &self.items,
            &self.list.layout(),
            &self.settings,
            &self.queues,
        ) {
            tracing::warn!("the list wasn't saved: {e}");
        } else if !self.saver.flush_until(deadline) {
            tracing::warn!("the list wasn't written in time (the disk held it)");
        } else if deadline.is_some() {
            tracing::info!("the list is saved ({} ms)", began.elapsed().as_millis());
        }
    }

    /// The downloads the last copy ran as it started this one again (lib.rs, after a lost
    /// graphics device: `crate::interrupted`), to resume at the first tick.
    pub fn resume_at_start(&mut self, ids: Vec<u64>) {
        self.interrupted = ids;
    }

    /// [`App::resume_at_start`]'s downloads start again, once.
    pub(super) fn resume_pending(&mut self) {
        if !self.interrupted.is_empty() {
            let ids = std::mem::take(&mut self.interrupted);
            self.resume_interrupted(&ids);
        }
    }

    /// The downloads that were running when CDM last ended without stopping them
    /// (`crate::interrupted`: Android's ends, a lost graphics device's start again) start again
    /// (a start reads its own resume state, as Resume's does).
    pub(crate) fn resume_interrupted(&mut self, ids: &[u64]) {
        for &id in ids {
            if self.items.iter().any(|i| i.id == id && i.can_start()) {
                tracing::info!("download {id}: running when the app last ended, resumed");
                // As it ran: its progress window isn't opened again (a start nobody asked for).
                self.start(id, false);
            }
        }
    }

    /// The end ([`App::finish`]): the file downloads that run are stopped as Stop stops them,
    /// which flushes what they received and saves their resume state; their ids. Torrents keep
    /// their own resume data as they go, and a video's helpers end with CDM
    /// (`cdm_tools::proc::end_all`).
    pub(super) fn stop_for_the_end(&self) -> Vec<u64> {
        self.items
            .iter()
            .filter_map(|i| match i.live.as_ref().map(|l| &*l.dl) {
                Some(model::Job::File(d)) => {
                    d.cancel();
                    Some(i.id)
                }
                _ => None,
            })
            .collect()
    }

    /// Wait until the downloads `ids` have ended (their last state saved) or `until`; how many
    /// still run then.
    pub(super) fn wait_stopped(&self, ids: &[u64], until: Instant) -> usize {
        loop {
            let running = self
                .items
                .iter()
                .filter(|i| ids.contains(&i.id))
                .filter_map(|i| i.live.as_ref())
                .filter(|l| !ended(&l.dl.snapshot().state))
                .count();
            if running == 0 || Instant::now() >= until {
                return running;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

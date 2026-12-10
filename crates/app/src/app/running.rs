//! Starting and stopping downloads, their speed limits and the queue.

use super::*;

impl App {
    /// Before a download starts: into a free place of its own if its own is another row's
    /// (`place_to_take`, #442). Only when another row has its name: then whether that one holds
    /// it (its finished file, its state) and which name is free are looked at beside the window
    /// (`start_place`, as a video's are), and the start goes on when the answer comes
    /// (`apply_video_places`); false meanwhile. A row with data of its own never moves.
    pub(super) fn claim_place(&mut self, id: u64, show: bool) -> bool {
        // Its place just came, for this start.
        if self.video_places.take_placed(id) {
            return true;
        }
        let Some(item) = self.items.iter().find(|i| i.id == id) else {
            return true;
        };
        let lower = |p: &std::path::Path| p.to_string_lossy().to_lowercase();
        let own =
            item.downloaded > 0 || matches!(&item.state_here, Some((at, true)) if *at == item.dest);
        let shared = !own
            && self
                .items
                .iter()
                .any(|o| o.id != id && lower(&o.dest) == lower(&item.dest));
        if !shared {
            return true;
        }
        if !self.video_places.waiting(id) {
            self.ask_video_place(id);
        }
        self.video_places.wait(id, show);
        false
    }

    /// At start: the unfinished downloads' resume states read with `load` beside the window, one
    /// row at a time and a thread per place (resumeread.rs); `wake` as each comes. Until its read
    /// comes a row shows what the list saved, and is taken as owning its state (it keeps its
    /// place, and no other row takes it). A video's are yt-dlp's
    /// (no state of the engine's at their place: a playlist's thousands cost a second at start,
    /// #69), a torrent's the torrent session's.
    pub(super) fn read_resume_states(
        &mut self,
        load: crate::resumeread::Loader,
        wake: impl Fn() + Send + Sync + 'static,
    ) {
        let rows: Vec<(u64, PathBuf)> = self
            .items
            .iter_mut()
            .filter(|i| {
                i.status != Status::Complete
                    && i.live.is_none()
                    && i.video.is_none()
                    && i.torrent.is_none()
            })
            .map(|i| {
                i.state_here = Some((i.dest.clone(), true));
                (i.id, i.dest.clone())
            })
            .collect();
        self.state_reads = crate::resumeread::StateReads::start(rows, load, wake);
    }

    /// Each frame: the resume states read since (`read_resume_states`), each into its row while
    /// it is where it was read and not running: its size and bytes so far as on the disk. A state
    /// under its name for another address is another row's (#442).
    pub(super) fn apply_state_reads(&mut self) {
        for read in self.state_reads.take() {
            let Some(item) = self.items.iter_mut().find(|i| i.id == read.id) else {
                continue;
            };
            // Still as it was when the read began: not running, not finished, not moved, its
            // state not rewritten or removed since (each of those forgets what was read).
            let waiting = Some((read.dest.clone(), true));
            if item.state_here != waiting || item.live.is_some() || item.status == Status::Complete
            {
                continue;
            }
            let own = read.state.filter(|s| s.url == item.url);
            item.state_here = Some((read.dest, own.is_some()));
            if let Some(s) = own {
                let (downloaded, size) = (s.downloaded(), Some(s.size));
                if (item.downloaded, item.size) != (downloaded, size) {
                    item.downloaded = downloaded;
                    item.size = size;
                    self.dirty = true;
                }
            }
        }
    }

    /// Ask where video `id` goes, beside the window (videoplace.rs), with copies of it and of
    /// the other rows in its folder.
    pub(super) fn ask_video_place(&mut self, id: u64) {
        let Some(item) = self.items.iter().find(|i| i.id == id) else {
            return;
        };
        let dir = item.dest.parent();
        let others = self
            .items
            .iter()
            .filter(|o| o.id != id && o.dest.parent() == dir)
            .map(Item::place_copy)
            .collect();
        let copy = item.place_copy();
        let repaint = self.ui_ctx.clone();
        self.video_places
            .ask(copy, others, move || repaint.request_repaint());
    }

    /// Each frame: videos' places that came (`ask_video_place`), each taken by its row while it
    /// is where it was asked about and not running; a start that waited for it goes on. Two
    /// asked at the same moment may both have found a stem free: the second to come finds the
    /// first's row under it now and asks again.
    pub(super) fn apply_video_places(&mut self) {
        for a in self.video_places.take() {
            let Some(item) = self.items.iter().find(|i| i.id == a.id) else {
                continue;
            };
            if item.live.is_some() {
                continue;
            }
            let target = a.place.unwrap_or_else(|| item.dest.clone());
            let named_now = item.number_at_start;
            let taken = if item.video.is_some() {
                self.stem_taken(a.id, &target, named_now)
            } else {
                self.place_taken(a.id, &target)
            };
            if item.dest != a.asked || taken {
                self.ask_video_place(a.id);
                if let Some(show) = a.start {
                    self.video_places.wait(a.id, show);
                }
                continue;
            }
            let Some(item) = self.item(a.id) else {
                continue;
            };
            if target != item.dest {
                take_place(item, target);
            }
            if item.video.is_some() {
                item.number_at_start = false;
            }
            self.dirty = true;
            if let Some(show) = a.start {
                // For this start only: one held back meanwhile (the download limit) looks again.
                self.video_places.placed(a.id);
                self.start(a.id, show);
                self.video_places.take_placed(a.id);
            }
        }
    }

    /// Whether another row that runs is at `target` now, in the list (no disk): a file's place
    /// looked at beside the window, taken meanwhile.
    pub(super) fn place_taken(&self, id: u64, target: &std::path::Path) -> bool {
        let lower = |p: &std::path::Path| p.to_string_lossy().to_lowercase();
        self.items
            .iter()
            .any(|o| o.id != id && o.live.is_some() && lower(&o.dest) == lower(target))
    }

    /// Whether another row in `target`'s folder has its stem now, in the list (no disk): one
    /// running, or (`settled`: for a name to be numbered past every other download's) any whose
    /// name is settled.
    pub(super) fn stem_taken(&self, id: u64, target: &std::path::Path, settled: bool) -> bool {
        let lower = |p: &std::path::Path| p.file_stem().map(|s| s.to_string_lossy().to_lowercase());
        let stem = lower(target);
        self.items.iter().any(|o| {
            o.id != id
                && o.dest.parent() == target.parent()
                && lower(&o.dest) == stem
                && (o.live.is_some() || (settled && !o.number_at_start))
        })
    }

    /// A download that starts gets a card in the corner panel, as Options → Notifications says.
    pub(super) fn started_card(&mut self, id: u64) {
        self.corner
            .started(id, self.settings.notify_mode, self.settings.notify_secs);
    }

    pub(super) fn start(&mut self, id: u64, show: bool) {
        self.delays.remove(&id);
        self.stopped_by_hand.remove(&id);
        // Queues never start one whose saving failed (`member_of`): this is the user's start.
        self.saved_by_hand.remove(&id);
        let rt = self.rt.clone();
        let Some(item) = self.item(id) else { return };
        if item.live.is_some() || item.status == Status::Complete {
            return;
        }
        // A video from a page: yt-dlp, not the engine.
        if self.item(id).is_some_and(|i| i.video.is_some()) {
            self.start_video(id, show);
            self.share_with_new_helper(id);
            return;
        }
        if self.item(id).is_some_and(|i| i.torrent.is_some()) {
            self.start_torrent(id, show);
            return;
        }
        // A new download from the browser has nothing of its own on the disk yet: nothing
        // to resume, and no place to claim from another row (the engine takes the next free
        // name as it starts). Its start never waits for the disk on the window's thread (#743).
        let fresh = self.item(id).is_some_and(|i| i.number_at_start);
        if !fresh && !self.claim_place(id, show) {
            return;
        }
        let Some((url, login, context, checksum)) = self.item(id).map(|i| {
            (
                i.url.clone(),
                i.login.clone(),
                i.context.clone(),
                i.checksum.clone(),
            )
        }) else {
            return;
        };
        let RequestParts {
            mut headers,
            mut opts,
        } = self.request_parts(&url, login.as_ref(), &context);
        // Its own settings, from its Properties (#1778): above Options'.
        if let Some(own) = self
            .items
            .iter()
            .find(|i| i.id == id)
            .map(|i| i.own.clone())
        {
            crate::requestedit::apply_own(&own, &mut headers, &mut opts);
        }
        opts.checksum = checksum;
        opts.speed_limit = self.item(id).and_then(|i| i.speed_limit);
        if let Some(once) = self.once_certs.get(&id) {
            opts.allowed_certs.extend(once.iter().cloned());
        }
        if show {
            self.interactive_starts.insert(id);
        } else {
            self.interactive_starts.remove(&id);
        }
        let Some(item) = self.item(id) else { return };
        // The file at its place, chosen to be replaced (#1088): replaced as it completes, on a
        // first start and on a resume alike. A place moved since doesn't replace anything.
        opts.replace_existing = item.replaces();
        // The page it was started from, kept with the list (the browser's request is memory
        // only): after a restart too, an expired link is renewed there (`Options::page`).
        if opts.page.is_none() {
            opts.page = item.page.as_deref().and_then(|p| url::Url::parse(p).ok());
        }
        // Its run makes or removes its state: what was read at start no longer holds, and the
        // read still to come isn't wanted (the engine reads the state itself, just below). A row
        // stopped part-way whose read hasn't come yet is taken as resuming (its log says so).
        let resumes = item.status != Status::Queued
            && matches!(&item.state_here, Some((at, true)) if *at == item.dest);
        item.state_here = None;
        self.state_reads.forget(id);
        // A name still to be numbered may be this row's own already (#1705), when no other row
        // is at it: one running there, or whose name is settled (its file, its resume state).
        let own_state = self
            .items
            .iter()
            .find(|i| i.id == id)
            .filter(|i| fresh && !i.name_from_url)
            .filter(|i| {
                let lower = |p: &std::path::Path| p.to_string_lossy().to_lowercase();
                !self.items.iter().any(|o| {
                    o.id != id
                        && lower(&o.dest) == lower(&i.dest)
                        && (o.live.is_some() || !o.number_at_start)
                })
            })
            .map(|i| state_path(&i.dest));
        let Some(item) = self.item(id) else { return };
        let _guard = rt.enter();
        // A name nobody gave (the address's guess) is the server's to give: into the folder,
        // under its Content-Disposition name (#28); the row follows the file made. A name given
        // before its folder was looked at is numbered on there if it is taken (#743).
        let dest = match item.dest.parent() {
            Some(dir) if item.name_from_url => Destination::Dir(dir.to_owned()),
            _ if fresh => Destination::Free(item.dest.clone()),
            _ => Destination::File(item.dest.clone()),
        };
        let request = Request {
            url: item.url.clone(),
            headers,
            dest,
        };
        // Going again: no longer waiting for a new address (a dead one fails it again).
        item.waits_for_address = false;
        let dl = if fresh {
            item.downloaded = 0;
            match own_state {
                // #1705: killed before the list was saved with the name its run took, it may
                // be at this name already: the engine resumes its own state there, and numbers
                // the name only past someone else's file.
                Some(state) => Download::start_or_resume_own(state, request, opts, None),
                None => Download::start_with(request, opts, None),
            }
        } else {
            // Resume whenever there is something to resume, as the engine finds on its own task:
            // the window never waits for the disk (a folder on a network share that doesn't
            // answer held it for 21 s). If the resume fails, it says why and keeps the data:
            // starting over would overwrite it, and that is only ever the user's choice. Nothing
            // to resume: from the start (a missing folder is made by the engine; a removed drive
            // is reported without touching the progress shown for the data on it).
            let state = state_path(&item.dest);
            Download::resume_or_start(state, request, opts, None, item.downloaded)
        };
        item.note(if item.downloaded > 0 || (resumes && !fresh) {
            "Resumed"
        } else {
            "Started"
        });
        item.live = Some(Live::new(model::Job::File(dl), item.downloaded));
        item.status = Status::Downloading;
        item.error = None;
        item.last_try = Some(model::now_stamp());
        self.dirty = true;
        if show {
            self.started_card(id);
        }
    }

    /// The speed limits video `id` (#708) is under, as set: its own, and the one for all
    /// downloads (on, and its rate). A change of them starts it again
    /// (`reapply_helper_limits`).
    pub(super) fn helper_limits(&self, id: u64) -> (Option<u64>, Option<u64>) {
        let s = &self.settings;
        (
            self.items
                .iter()
                .find(|i| i.id == id)
                .and_then(|i| i.speed_limit),
            s.global_limit_on.then(|| s.global_limit_kb.max(1) * 1024),
        )
    }

    /// The speed limit a video (#708) starts with, bytes/s: the lower of its own and an even
    /// share, with the other videos and galleries running, of the limit as file downloads have
    /// it now (`apply_global_limit`: what torrents leave of it).
    pub(super) fn helper_rate(&self, id: u64) -> Option<u64> {
        let others = self
            .items
            .iter()
            .filter(|i| i.id != id && i.live.as_ref().is_some_and(|l| l.dl.is_helper()))
            .count() as u64;
        helper_rate(self.helper_limits(id).0, self.global.get(), others)
    }

    /// Give downloads `ids` their own speed limit (None: none), kept with the list. A running
    /// one takes it at once; yt-dlp downloading a video by itself is started again with it
    /// (its partial file continued).
    pub(super) fn set_own_limit(&mut self, ids: &[u64], rate: Option<u64>) {
        for i in self.items.iter_mut().filter(|i| ids.contains(&i.id)) {
            if i.speed_limit == rate {
                continue;
            }
            i.speed_limit = rate;
            if let Some(l) = &mut i.live {
                l.dl.set_speed_limit(rate);
                if let Some(rate) = rate {
                    l.speed.limit(rate as f64);
                }
            }
            self.dirty = true;
        }
        self.reapply_helper_limits();
    }

    /// The speed limits changed (the one for all turned on or off, its settings, a download's
    /// own): every running video whose limits are now others is stopped and
    /// started again with them (#708). yt-dlp continues its partial file, as after a network
    /// change.
    pub(super) fn reapply_helper_limits(&mut self) {
        let changed: Vec<u64> = self
            .items
            .iter()
            .filter(|i| i.live.as_ref().is_some_and(|l| l.dl.is_helper()))
            .filter(|i| self.helper_rates.get(&i.id).copied() != Some(self.helper_limits(i.id)))
            .map(|i| i.id)
            .collect();
        self.restart_helpers(changed);
    }

    /// A video `id` has started under the limit for all downloads (#708): the
    /// others running that were started with more than their even share now are started again
    /// with it, so together they keep to the limit. Starting several at once (a queue, a
    /// playlist) restarts only the ones started a moment before, still looking their page up;
    /// one that ends leaves the others as they are (under the limit).
    pub(super) fn share_with_new_helper(&mut self, id: u64) {
        if self.global.get().is_none() || !self.item(id).is_some_and(|i| i.live.is_some()) {
            return;
        }
        let over: Vec<u64> = self
            .items
            .iter()
            .filter(|i| i.id != id && i.live.as_ref().is_some_and(|l| l.dl.is_helper()))
            .filter(|i| {
                let now = self.helper_rate(i.id);
                match (self.helper_started.get(&i.id).copied().flatten(), now) {
                    (Some(had), Some(now)) => had > now,
                    (None, Some(_)) => true,
                    _ => false,
                }
            })
            .map(|i| i.id)
            .collect();
        self.restart_helpers(over);
    }

    /// Stop the videos and galleries `ids` to start them again with their speed limit now
    /// (`limit_restart_tick`).
    pub(super) fn restart_helpers(&mut self, ids: Vec<u64>) {
        for id in ids {
            if let Some(i) = self.items.iter_mut().find(|i| i.id == id)
                && let Some(l) = &i.live
            {
                if auto_stop_spares(AutoStop::SpeedLimit, l.dl.live_state()) {
                    continue;
                }
                l.dl.cancel();
                i.note("Stopped: the speed limit changed; starting again with it".to_owned());
            }
            if !self.limit_restarts.contains(&id) {
                self.limit_restarts.push(id);
            }
        }
    }

    /// Videos stopped for a new speed limit, started again once their jobs have
    /// ended (#708).
    pub(super) fn limit_restart_tick(&mut self) {
        if self.limit_restarts.is_empty() {
            return;
        }
        let ready: Vec<u64> = self
            .limit_restarts
            .iter()
            .copied()
            .filter(|id| self.items.iter().any(|i| i.id == *id && i.live.is_none()))
            .collect();
        for &id in &ready {
            self.start(id, false);
        }
        self.limit_restarts
            .retain(|id| self.items.iter().any(|i| i.id == *id) && !ready.contains(id));
    }

    pub(super) fn stop(&mut self, id: u64) {
        // A video waiting for its place doesn't start.
        self.video_places.unwait(id);
        self.stop_healing(id);
        if let Some(l) = self.item(id).and_then(|i| i.live.as_ref()) {
            l.dl.cancel();
        }
    }

    /// The user's Stop (or Pause): it stays stopped, even in a queue that is running (#341).
    pub(crate) fn stop_by_hand(&mut self, id: u64) {
        self.halt(id, false);
        self.stopped_by_hand.insert(id);
    }

    /// The download window's Stop and keep (#1780): an endless stream (no length, no resume: an
    /// internet radio, a camera feed) ends where it is and what arrived is its finished file
    /// (`Job::keep`). The only stop that keeps one: Stop, Stop All, a queue's stop, the tray
    /// panel's and the automation API's pause stop it as `stop_by_hand` does, keeping nothing, as
    /// for any download its server can't resume. A download that isn't endless (any more) is
    /// stopped as Pause stops it.
    pub(super) fn keep_by_hand(&mut self, id: u64) {
        self.halt(id, true);
        self.stopped_by_hand.insert(id);
    }

    /// Stop, and not start again by itself for a speed limit or the
    /// download limit (#1164): the user's Stop, Stop All and a queue's stop. A live stream being
    /// recorded is stopped and saved (`Job::save`): what it recorded is kept as a video, the
    /// download then done, as one that ended by itself. Cancel (`stop`) and CDM's own stops
    /// kill it as before (a later start sets its recording aside, never over it). With `keep`
    /// (`keep_by_hand`), an endless stream is kept instead (`Job::keep`).
    pub(super) fn halt(&mut self, id: u64, keep: bool) {
        // A video waiting for its place doesn't start.
        self.video_places.unwait(id);
        self.stop_healing(id);
        // Every other download stops here as `stop` stops it.
        if let Some(l) = self.item(id).and_then(|i| i.live.as_ref()) {
            let before = l.dl.live_state();
            // A kept stream whose file then can't be named is held as a recording is: a retry
            // would start it over in place of what arrived.
            let kept = if keep {
                l.dl.keep()
            } else {
                l.dl.save();
                false
            };
            if kept || halt_saved(before, l.dl.live_state()) {
                self.saved_by_hand.insert(id);
            }
        }
        self.limit_restarts.retain(|x| *x != id);
    }

    /// Downloads waiting to start again by themselves: for a new speed limit (#708); and videos
    /// waiting for their place to start (videoplace.rs).
    pub(super) fn restarts_pending(&self) -> Vec<u64> {
        let mut ids = self.limit_restarts.clone();
        ids.extend(self.video_places.waiting_ids());
        ids
    }

    /// Stop All (and Pause All) has something to stop: a download, a queue, or a download that
    /// would start again by itself.
    pub(super) fn can_stop_all(&self) -> bool {
        self.items.iter().any(|i| i.live.is_some())
            || self.queues.iter().any(|q| q.running)
            || !self.restarts_pending().is_empty()
            || self.queue_delay.is_some()
            || !self.delays.is_empty()
    }

    /// Stop All: everything stops, the queues too (#1164), and nothing starts again by itself.
    /// A running queue's downloads stop with it (not by hand), so starting it again, or its
    /// schedule, goes on with them.
    pub(crate) fn stop_all(&mut self) {
        let live = self.items.iter().filter(|i| i.live.is_some()).map(|i| i.id);
        let (queues, ids) = stop_all_plan(&self.queues, live, self.restarts_pending());
        // Nor does what a delayed start would start.
        self.queue_delay = None;
        self.delays.clear();
        for q in queues {
            self.stop_queue(q);
        }
        for id in ids {
            self.stop_by_hand(id);
        }
    }

    /// The main queue's one button: Pause while it runs, Resume after a pause, else Start.
    pub(super) fn queue_verb(&self) -> (&'static str, Cmd) {
        if self.queues[0].running {
            ("Pause queue", Cmd::StopQueue(0))
        } else if self.queue_paused {
            ("Resume queue", Cmd::StartQueue(0))
        } else {
            ("Start queue", Cmd::StartQueue(0))
        }
    }

    pub(super) fn start_queue(&mut self, q: usize) {
        self.queue_delay = None;
        self.queue_paused = false;
        self.queues[q].running = true;
        for id in &self.queues[q].items {
            self.stopped_by_hand.remove(id);
        }
        self.tick_queues();
    }

    /// Delayed starts that are due start (queue.rs `due`); one whose download or queue has nothing
    /// left to start (deleted, finished, started by hand) is dropped.
    pub(super) fn delay_tick(&mut self) {
        self.all_finish_tick();
        let now = crate::clock::now().timestamp();
        if let Some(at) = self.queue_delay {
            if self.queues[0].running || self.queues[0].items.is_empty() {
                self.queue_delay = None;
            } else if crate::queue::due(at, now) {
                tracing::info!("delayed start: the queue");
                self.start_queue(0);
            }
        }
        if self.delays.is_empty() {
            return;
        }
        let due: Vec<u64> = (self.delays.iter())
            .filter(|(_, at)| crate::queue::due(**at, now))
            .map(|(id, _)| *id)
            .collect();
        let items = &self.items;
        self.delays
            .retain(|id, _| items.iter().any(|i| i.id == *id && i.can_start()));
        for id in due {
            if self.delays.remove(&id).is_some() {
                tracing::info!("delayed start: download {id}");
                self.start(id, false);
            }
        }
    }

    /// The queue or the downloads `ids` start after `queue::DELAYS[n]`.
    pub(super) fn delay(&mut self, queue: bool, ids: &[u64], n: usize) {
        let Some((_, secs)) = crate::queue::DELAYS.get(n) else {
            return;
        };
        self.delay_secs(queue, ids, *secs);
    }

    /// The queue, or the downloads `ids`, start `secs` seconds from now.
    pub(super) fn delay_secs(&mut self, queue: bool, ids: &[u64], secs: i64) {
        let at = crate::clock::now().timestamp() + secs;
        if queue {
            self.queue_delay = Some(at);
        }
        for id in ids {
            if !queue && self.item(*id).is_some_and(|i| i.can_start()) {
                self.delays.insert(*id, at);
            }
        }
    }

    pub(super) fn stop_queue(&mut self, q: usize) {
        self.queue_paused = true;
        self.queues[q].running = false;
        for id in self.queues[q].items.clone() {
            self.halt(id, false);
        }
    }

    /// How a queue sees one of its downloads.
    /// Every download's standing for the queues, by id.
    pub(super) fn members(&self, now: Instant) -> std::collections::HashMap<u64, Member> {
        self.items
            .iter()
            .map(|i| {
                let m = self.member_of(i, now);
                // A resting site's downloads (`crate::sitewait`) wait without counting as done.
                let resting = matches!(m, Member::Waiting | Member::Failed { .. })
                    && crate::sitewait::site_of(&i.url)
                        .is_some_and(|s| self.site_waits.resting(&s, now));
                (i.id, if resting { Member::Held } else { m })
            })
            .collect()
    }

    pub(super) fn member_of(&self, i: &Item, now: Instant) -> Member {
        let id = i.id;
        // A video waiting for its place to start (videoplace.rs) runs, for its queue, and so does
        // one waiting for a newer helper (#1544).
        if self.video_places.waiting(id) || self.healing.contains_key(&id) {
            return Member::Running;
        }
        match i.status {
            Status::Stopped if self.stopped_by_hand.contains(&id) => Member::Held,
            // A live stream a stop began to save, whose saving failed (its recording left as it
            // was): stopped by the user, not failed; a retry would record over it.
            Status::Error if self.saved_by_hand.contains(&id) => Member::Held,
            Status::Queued | Status::Stopped => Member::Waiting,
            Status::Downloading => Member::Running,
            Status::Complete => Member::Complete,
            Status::Error => {
                let long_ago = now.checked_sub(queue::RETRY_DELAY).unwrap_or(now);
                let at = self.failures.get(&id).copied().unwrap_or(long_ago);
                Member::Failed { at }
            }
        }
    }

    /// Start what running queues allow (notes/ENGINE.md §5).
    pub(super) fn tick_queues(&mut self) {
        let now = Instant::now();
        for q in 0..self.queues.len() {
            if !self.queues[q].running {
                continue;
            }
            // Each download's standing, looked up once (a linear search per queued id before).
            let members = self.members(now);
            let starts = queue::to_start(&self.queues[q], |id| member_in(&members, id), now);
            for id in starts {
                self.start(id, false);
            }
            let members = self.members(now);
            if queue::finished(&self.queues[q], |id| member_in(&members, id)) {
                self.queues[q].running = false;
            }
        }
        // The computer is kept awake while anything downloads (#939): its own idle sleep would
        // stop them halfway; and while a delayed start waits, which idle sleep would miss.
        let downloading = self.items.iter().any(|i| i.status == Status::Downloading);
        let scheduled = self.queue_delay.is_some() || !self.delays.is_empty();
        let why = crate::wake::why_awake(downloading, scheduled);
        self.wake.keep_awake(why);
    }

    /// Something will start by itself: a delayed start, a restart (a new speed limit, a video
    /// waiting for its place, one waiting for a newer helper), or a running queue's member that
    /// waits, also one held only while its site rests.
    pub(super) fn something_to_start(&self) -> bool {
        let now = Instant::now();
        let members = self.members(now);
        let queue = &self.queues[0];
        let waits = |id: u64| match member_in(&members, id) {
            Member::Waiting => true,
            // Held by a resting site, not by hand.
            Member::Held => (self.items.iter().find(|i| i.id == id))
                .is_some_and(|i| self.member_of(i, now) != Member::Held),
            _ => false,
        };
        self.queue_delay.is_some()
            || !self.delays.is_empty()
            || !self.restarts_pending().is_empty()
            || !self.healing.is_empty()
            || queue.running && queue.items.iter().any(|&id| waits(id))
    }

    /// When all downloads finish (queue.rs `AllFinish`): what the main menu says, once; the
    /// choice goes back to Do nothing as it is done.
    pub(super) fn all_finish_tick(&mut self) {
        let running: std::collections::HashSet<u64> = (self.items.iter())
            .filter(|i| i.status == Status::Downloading)
            .map(|i| i.id)
            .collect();
        let waiting = self.something_to_start();
        let ended = |id: u64| match self.items.iter().find(|i| i.id == id) {
            Some(i) if i.status == Status::Complete => queue::Ended::Finished,
            Some(i) if i.status == Status::Error && !self.saved_by_hand.contains(&id) => {
                queue::Ended::Failed
            }
            _ => queue::Ended::ByHand,
        };
        let mut watch = std::mem::take(&mut self.all_finish);
        let over = watch.tick(running, ended, waiting);
        self.all_finish = watch;
        let what = self.queue_end();
        if !over || what == 0 {
            return;
        }
        tracing::info!("all downloads finished: {}", main_window::QUEUE_ENDS[what]);
        let sch = self.queues[0].schedule.clone();
        self.set_queue_end(0);
        if let Some(mode) = sch.turn_off {
            self.turn_off = Some(dialogs::TurnOffCountdown::new(mode));
        } else if sch.exit_when_done {
            let ctx = self.ui_ctx.clone();
            self.quit(&ctx);
        }
    }
}

//! What every frame takes in from the downloads and their helpers.

use super::*;

impl App {
    /// Pull engine progress into the rows; open "Download complete" when one finishes.
    pub(super) fn poll(&mut self, ctx: &egui::Context) {
        self.poll_moves();
        self.poll_dragged_out();
        self.poll_previews();
        if !self.moving.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
        let mut finished = Vec::new();
        let mut failed = Vec::new();
        let mut any_live = false;
        for i in &mut self.items {
            let unnamed = i.number_at_start || i.name_from_url;
            let ended = i.poll();
            // #1705: the name its run took is saved with the list at once, not at the next
            // half-minute's save: killed until then, the row would come back as never started.
            if unnamed && !(i.number_at_start || i.name_from_url) {
                self.dirty = true;
            }
            if ended {
                self.dirty = true;
                match i.status {
                    Status::Complete => {
                        // Downloaded again: its file is where CDM saved it.
                        i.moved_away = false;
                        finished.push(i.id);
                    }
                    Status::Error => failed.push(i.id),
                    _ => {}
                }
            }
            any_live |= i.live.is_some();
        }
        // A video whose helper seems out of date: a newer one first (#1544).
        failed.retain(|id| !self.heal_if_outdated(*id, ctx));
        failed.extend(self.healed(ctx));
        for id in &finished {
            self.heal_retry.remove(id);
            self.interactive_starts.remove(id);
        }
        for id in &failed {
            if self.interactive_starts.remove(id)
                && let Some(item) = self.items.iter().find(|i| i.id == *id)
                && let Some(cdm_engine::Error::Certificate(refusal)) =
                    item.snap.as_ref().and_then(|s| s.failure.as_ref())
                && refusal.problem.can_allow()
                && let Some(info) = &refusal.info
            {
                self.cert_asks.push_back((
                    *id,
                    (**info).clone(),
                    crate::errors::certificate(refusal),
                ));
            }
        }
        let now = Instant::now();
        for id in failed {
            self.failures.insert(id, now);
            // The site's bot check refused it: the whole site rests (`crate::sitewait`), so a
            // queue doesn't go on through that site's other files as fast as they are refused.
            if let Some(site) = self
                .items
                .iter()
                .find(|i| i.id == id && i.refused_by_site)
                .and_then(|i| crate::sitewait::site_of(&i.url))
            {
                let rest = self.site_waits.refused(&site, now);
                tracing::info!(
                    "{site}: its bot check refused a download; its downloads wait {} s",
                    rest.as_secs()
                );
            }
            for q in &mut self.queues {
                queue::requeue_failed(q, id);
            }
        }
        for id in &finished {
            self.failures.remove(id);
            if let Some(site) = self
                .items
                .iter()
                .find(|i| i.id == *id)
                .and_then(|i| crate::sitewait::site_of(&i.url))
            {
                self.site_waits.worked(&site);
            }
            // Finished files leave the queue.
            for q in self.queues.iter_mut() {
                q.items.retain(|x| x != id);
            }
        }
        self.tell_not_replaced(&finished);
        self.tick_queues();
        // A resting site's downloads start again when its rest is over, window shown or not.
        if let Some(end) = self.site_waits.next_end(now) {
            ctx.request_repaint_after(end - now + Duration::from_millis(250));
        }
        let close = finished_windows(
            finished,
            |id| self.progress.iter().any(|p| p.id == id && !p.hidden),
            |id| {
                self.items
                    .iter()
                    .any(|i| i.id == id && i.status == Status::Complete)
            },
            &mut self.finishing,
            now,
        );
        for id in close {
            self.close_finished(id);
        }
        // The next one's moment ends without a frame of its own otherwise (nothing runs).
        if let Some(&(_, at)) = self.finishing.iter().min_by_key(|(_, at)| *at) {
            ctx.request_repaint_after(progress::SHOWN_WHOLE.saturating_sub(now.duration_since(at)));
        }
        if any_live {
            // The list redraws as its progress clock ticks (every 250 ms), not a fixed
            // 250 ms after this frame: a figure read on one tick is never left waiting
            // for the next tick after the one it missed (#1441).
            ctx.request_repaint_after(model::until_progress_tick(now));
            // The speeds shown change on their own clock (#1176): a frame as it ticks.
            ctx.request_repaint_after(model::until_shown(now));
            // The list's progress figures, every 30 s while something runs: after a crash the
            // rows show about where each download was (torrents keep their own resume data,
            // files their state file; this is only what the list shows).
            if self.last_save.elapsed() > Duration::from_secs(30) {
                self.dirty = true;
            }
        }
        if self.dirty && self.last_save.elapsed() > Duration::from_secs(1) {
            let _ = self.save_now();
        }
        if let Some(outcome) = self.saver.outcome() {
            self.report_save(outcome);
        }
    }

    /// A video that just failed with words that usually mean its helper (CDM's own
    /// yt-dlp) is out of date (#1544, `cdm_tools::autoupdate::outdated`): a newer one
    /// is looked for at once, in the background, the download waiting as running meanwhile, its
    /// log saying so ([`App::healed`] goes on). Once per start: the start that follows fails as
    /// any other. Returns whether it waits.
    pub(super) fn heal_if_outdated(&mut self, id: u64, ctx: &egui::Context) -> bool {
        use cdm_tools::autoupdate::{self as au, Tool};
        if self.heal_retry.remove(&id) || self.healing.contains_key(&id) {
            return false;
        }
        let Some(dir) = cdm_tools::tools_dir() else {
            return false;
        };
        let Some(item) = self.items.iter().find(|i| i.id == id) else {
            return false;
        };
        let tool = if item.video.is_some() {
            Tool::YtDlp
        } else {
            return false;
        };
        // The helper's own words (English), not the row's.
        let said = item
            .snap
            .as_ref()
            .and_then(|s| s.error.clone())
            .or_else(|| item.error.clone())
            .unwrap_or_default();
        if !au::outdated(tool, &said) || !au::read(&dir).auto {
            return false;
        }
        let Some(own) = au::own(&dir, tool) else {
            return false; // the person's own program, or the system's: theirs to update
        };
        let used = self.started_with.get(&id).cloned().unwrap_or(own.version);
        let slot: HealSlot = Arc::default();
        let (out, wake) = (slot.clone(), ctx.clone());
        let net = crate::settings::own_net();
        let used_now = used.clone();
        self.rt.spawn(async move {
            let res = au::heal(&dir, tool, &used_now, &net, au::unix_now()).await;
            *out.lock().unwrap() = Some(res.map_err(|e| crate::errors::tools(&e)));
            wake.request_repaint();
        });
        let Some(item) = self.item(id) else {
            return false;
        };
        tracing::info!(
            "download {id}: {} {used} may be out of date for it: looking for a newer one",
            tool.name()
        );
        item.note(format!(
            "{name} {version} may be out of date for this site: looking for a newer version",
            name = tool.name(),
            version = used
        ));
        let error = item.error.take();
        item.status = Status::Downloading;
        self.healing.insert(id, Healing { tool, slot, error });
        self.dirty = true;
        true
    }

    /// The downloads whose newer helper was looked for (#1544): started again with it when one
    /// was found, else failed as they did (returned, for the failures' bookkeeping). A download
    /// stopped or removed meanwhile is left as it is.
    pub(super) fn healed(&mut self, ctx: &egui::Context) -> Vec<u64> {
        let done: Vec<(u64, Result<Option<cdm_tools::Installed>, String>)> = self
            .healing
            .iter()
            .filter_map(|(id, h)| h.slot.lock().unwrap().take().map(|r| (*id, r)))
            .collect();
        if !self.healing.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        let mut failed = Vec::new();
        for (id, res) in done {
            let Some(h) = self.healing.remove(&id) else {
                continue;
            };
            let name = h.tool.name();
            let Some(item) = self.item(id) else {
                continue;
            };
            if item.live.is_some() || item.status != Status::Downloading {
                continue;
            }
            match res {
                Ok(Some(newer)) => {
                    item.note(format!(
                        "{name} {version} is in: trying again with it",
                        version = newer.version
                    ));
                    tracing::info!("download {id}: trying again with {name} {}", newer.version);
                    self.heal_retry.insert(id);
                    self.start(id, false);
                }
                other => {
                    item.note(match other {
                        Err(why) => {
                            format!("Couldn't look for a newer {name}: {error}", error = why)
                        }
                        _ => format!("No newer {name} than this one"),
                    });
                    item.status = Status::Error;
                    item.error = h.error;
                    failed.push(id);
                }
            }
            self.dirty = true;
        }
        failed
    }

    /// Stopped while a newer helper was being looked for (#1544): it stays stopped.
    pub(super) fn stop_healing(&mut self, id: u64) {
        if self.healing.remove(&id).is_some()
            && let Some(item) = self.item(id)
            && item.live.is_none()
        {
            item.status = Status::Stopped;
            self.dirty = true;
        }
    }

    /// A finished download's progress window closes, and its corner card comes.
    pub(super) fn close_finished(&mut self, id: u64) {
        self.progress.retain(|p| p.id != id);
        self.complete_window(id);
    }

    /// The corner panel's card for finished download `id`.
    pub(super) fn complete_window(&mut self, id: u64) {
        self.corner
            .finished(id, self.settings.notify_mode, self.settings.notify_secs);
    }

    /// A list that can't be saved says so, once for each reason (not every second); it was
    /// silent and a restart lost the changes.
    pub(super) fn report_save(&mut self, outcome: Result<(), String>) {
        {
            match outcome {
                Ok(()) => self.save_failed = None,
                Err(e) => {
                    if self.save_failed.as_ref() != Some(&e) {
                        self.notice = Some((
                            "Custom Download Manager",
                            format!(
                                "The download list could not be saved: {error}. Changes are kept while CDM runs.",
                                error = e
                            ),
                        ));
                    }
                    self.save_failed = Some(e);
                }
            }
        }
    }

    // ---- menus -----------------------------------------------------------------------------
}

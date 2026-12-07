//! Deleting downloads and clearing finished ones.

use super::*;

impl App {
    /// Take a download off the list; its files stay.
    pub(super) fn delete(&mut self, id: u64) {
        self.remove_downloads(&[id], false);
    }

    /// Take downloads off the list (not while they run; see [`Self::take_off_list`]). When
    /// the selection goes with them, the row that comes after them is selected, as in Explorer,
    /// so Delete can be pressed again. With `files`, their files go too, together, beside the
    /// window (#1170).
    pub(super) fn remove_downloads(&mut self, ids: &[u64], files: bool) {
        let before = self.shown_ids();
        let doomed = ids
            .iter()
            .filter_map(|id| self.take_off_list(*id, files))
            .collect();
        self.deleter.delete(doomed);
        let after = self.shown_ids();
        // A phone (phone.rs) picks nothing after a removal: the row after isn't what the person
        // picked, and selection mode ends with nothing picked. The desktop picks it, as Explorer.
        self.selection.after_removal(&before, &after);
    }

    pub(super) fn claimed_paths(&self, except: Option<u64>) -> Vec<PathBuf> {
        torrent_claims(&self.items, &self.torrent_host, except)
    }

    /// Take a download off the list (not while it runs); with `files`, what of it goes from the
    /// disk: a finished file, or the data so far (a torrent's files when its session runs, which
    /// the session deletes). No disk here: the files are handed back, for [`crate::deleter`],
    /// their place held from now on.
    pub(super) fn take_off_list(&mut self, id: u64, files: bool) -> Option<crate::deleter::Doomed> {
        // Not while it runs.
        if !self.item(id).is_some_and(|i| i.live.is_none()) {
            return None;
        }
        // A torrent an action is busy with stays on the list until it is done.
        if self
            .items
            .iter()
            .find(|i| i.id == id)
            .and_then(|i| i.torrent.as_ref())
            .is_some_and(|t| self.torrent_host.busy(&t.hash))
        {
            return None;
        }
        let protected = self.claimed_paths(Some(id));
        let mut doomed = None;
        if let Some(spec) = self.item(id).and_then(|i| i.torrent.clone()) {
            let item = self.items.iter().find(|i| i.id == id).unwrap();
            self.torrent_host.forget(
                &self.rt,
                &spec,
                &item.dest,
                files,
                protected,
                item.file_name.clone(),
            );
        } else if files && let Some(i) = self.items.iter().find(|i| i.id == id) {
            // Its state and part file; a video's streams and their parts, kept for Resume (an
            // unfinished run, a failed merge), looked for in its turn; its finished file, which
            // is said if it can't go (open in a player); the row leaves the list all the same.
            let later = LeftoverSearch::of(&self.items, id, false)
                .map(|s| Box::new(move || s.find()) as crate::deleter::Later);
            doomed = Some(crate::deleter::Doomed::new(
                i.file_name.clone(),
                i.dest.clone(),
                i.status == Status::Complete,
                later,
            ));
        }
        // What Preview made for it still goes (#1682), the row gone.
        if let Some(i) = self.items.iter_mut().find(|i| i.id == id)
            && !i.preview_made.is_empty()
        {
            self.preview_leftovers.append(&mut i.preview_made);
            save_preview_leftovers(&self.preview_leftovers);
        }
        self.items.retain(|i| i.id != id);
        for q in &mut self.queues {
            q.items.retain(|i| *i != id);
        }
        self.progress.retain(|p| p.id != id);
        self.selection.forget(id);
        self.dirty = true;
        doomed
    }

    /// Delete: with Options' "Ask before deleting", or when files would go from disk (#1563), the
    /// inspector's button turns into the question ([`Self::armed`]); else the rows leave the
    /// list. Running downloads are left alone.
    pub(super) fn ask_delete(&mut self, ids: Vec<u64>, files: bool) {
        let ids: Vec<u64> = ids
            .into_iter()
            .filter(|&id| self.item(id).is_some_and(|i| i.live.is_none()))
            .collect();
        if ids.is_empty() {
            return;
        }
        if self.settings.confirm_delete || files {
            // The inspector shows what is asked about.
            self.selection.set_many(&ids);
            self.armed_delete = Some(ArmedDelete {
                ids,
                files,
                at: Instant::now(),
            });
        } else {
            self.remove_downloads(&ids, false);
        }
    }

    /// The question still standing: whether it is about files, how many downloads, and when it
    /// was asked. It goes with another selection, or by itself after a while.
    pub(super) fn armed(&mut self, ctx: &egui::Context) -> Option<(bool, usize, Instant)> {
        let a = self.armed_delete.as_ref()?;
        let left = ARMED_FOR.saturating_sub(a.at.elapsed());
        let selected = self.selection.ids();
        if left.is_zero()
            || selected.len() != a.ids.len()
            || !a.ids.iter().all(|id| selected.contains(id))
        {
            self.armed_delete = None;
            return None;
        }
        ctx.request_repaint_after(left);
        Some((a.files, a.ids.len(), a.at))
    }

    /// The question answered Yes; `files`: from disk too.
    pub(super) fn delete_armed(&mut self, files: bool) {
        if let Some(a) = self.armed_delete.take() {
            self.remove_downloads(&a.ids, files);
            self.dirty = true;
        }
    }

    /// Take the finished downloads that `old` picks off the list, their files kept. Not a
    /// torrent still to be shared, nor one whose checksum warning has yet to be seen.
    pub(super) fn clear_finished(&mut self, old: impl Fn(&Item) -> bool) {
        let sharing = self.settings.torrent_keep_sharing;
        let ids: Vec<u64> = self
            .items
            .iter()
            .filter(|i| {
                i.status == Status::Complete
                    && i.live.is_none()
                    && i.checksum_warning.is_none()
                    && !(sharing && i.torrent.is_some())
                    && old(i)
            })
            .map(|i| i.id)
            .collect();
        if !ids.is_empty() {
            self.remove_downloads(&ids, false);
        }
    }

    /// Notes when each download finished, and clears the ones past Options' age.
    pub(super) fn clear_finished_tick(&mut self, now: i64) {
        for i in &mut self.items {
            let done = i.status == Status::Complete;
            if done != i.finished_at.is_some() {
                i.finished_at = done.then_some(now);
                self.dirty = true;
            }
        }
        let age = match self.settings.clear_finished {
            2 => 60 * 60,
            3 => 24 * 60 * 60,
            _ => return,
        };
        self.clear_finished(|i| i.finished_at.is_some_and(|at| now - at >= age));
    }
}

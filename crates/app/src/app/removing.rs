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
        // The row after the removed ones is picked, as Explorer does.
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
        self.selection.forget(id);
        self.dirty = true;
        doomed
    }

    /// Delete: when files would go from disk (#1563) or an unfinished download's part would,
    /// the question window asks ([`Self::armed`]); else the rows leave the list, and can be
    /// taken back. Running downloads are cancelled and go without a question, unless their files go
    /// too: then they are asked about with the rest, and cancelled on Yes.
    pub(super) fn ask_delete(&mut self, ids: Vec<u64>, files: bool) {
        // Running ones are cancelled and go with what they had so far, unasked
        // ([`Self::remove_cancelled`] once they have stopped).
        let (running, ids): (Vec<u64>, Vec<u64>) = ids
            .into_iter()
            .filter(|&id| self.listed(id).is_some())
            .partition(|&id| !files && self.listed(id).is_some_and(|i| i.live.is_some()));
        self.cancel_to_remove(running, false);
        if ids.is_empty() {
            return;
        }
        // Asked only when something would be lost: files from the disk, or the part of a
        // download that cannot go on once it is off the list. Rows that only leave the list
        // go at once and can be taken back (the footer's Undo).
        let loses = |id| {
            self.listed(id)
                .is_some_and(|i| i.status != Status::Complete && i.torrent.is_none())
        };
        if files || ids.iter().any(|&id| loses(id)) {
            // The question names what is asked about.
            self.selection.set_many(&ids);
            self.armed_delete = Some(ArmedDelete {
                ids,
                files,
                at: Instant::now(),
            });
        } else {
            self.remove_by_user(&ids, false);
        }
    }

    /// Stop running downloads, to be removed (with `files`, from disk too) once they have
    /// stopped.
    fn cancel_to_remove(&mut self, ids: Vec<u64>, files: bool) {
        for id in ids {
            self.stop(id);
            self.stopped_by_hand.insert(id);
            self.cancelled.retain(|c| c.0 != id);
            self.cancelled.push((id, files));
        }
    }

    /// [`Self::item`] to read only.
    fn listed(&self, id: u64) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }

    /// The downloads Delete cancelled, once their runs have ended.
    pub(super) fn remove_cancelled(&mut self) {
        let stopped: Vec<(u64, bool)> = self
            .cancelled
            .iter()
            .copied()
            .filter(|&(id, _)| self.listed(id).is_none_or(|i| i.live.is_none()))
            .collect();
        if stopped.is_empty() {
            return;
        }
        for files in [false, true] {
            let ids: Vec<u64> = stopped
                .iter()
                .filter(|s| s.1 == files)
                .map(|s| s.0)
                .collect();
            if !ids.is_empty() {
                self.remove_by_user(&ids, files);
            }
        }
        // One a torrent action still holds stays listed, and is tried again.
        let items = &self.items;
        self.cancelled.retain(|c| items.iter().any(|i| i.id == c.0));
    }

    /// [`Self::remove_downloads`] as the user's Delete means it: an unfinished download takes
    /// its part file and state with it, as nothing can resume it once it is off the list. Not a
    /// torrent's data (finished files may be among it), nor files another download's place
    /// shares.
    fn remove_by_user(&mut self, ids: &[u64], files: bool) {
        let (partial, rest): (Vec<u64>, Vec<u64>) = ids.iter().partition(|&&id| {
            !files
                && self.listed(id).is_some_and(|i| {
                    i.status != Status::Complete
                        && i.torrent.is_none()
                        && !self.items.iter().any(|o| o.id != id && o.dest == i.dest)
                })
        });
        if !rest.is_empty() {
            let before = (!files).then(|| self.snapshot(|i| rest.contains(&i.id)));
            self.remove_downloads(&rest, files);
            if let Some(before) = before {
                self.keep_for_undo(before);
            }
        }
        if !partial.is_empty() {
            self.remove_downloads(&partial, true);
        }
    }

    /// Clear finished by hand: [`Self::clear_finished`] on the downloads shown (a type filter or
    /// a search keeps the rest), kept a moment to be taken back.
    pub(super) fn clear_finished_by_hand(&mut self) {
        let shown: std::collections::HashSet<u64> = self.shown_ids().into_iter().collect();
        let before = self.snapshot(|i| i.status == Status::Complete && shown.contains(&i.id));
        self.clear_finished(|i| shown.contains(&i.id));
        self.keep_for_undo(before);
    }

    /// The rows `pick` chooses, as they are now: place, id and saved form.
    fn snapshot(&self, pick: impl Fn(&Item) -> bool) -> Vec<(usize, u64, serde_json::Value)> {
        self.items
            .iter()
            .enumerate()
            .filter(|(_, i)| pick(i))
            .filter_map(|(n, i)| Some((n, i.id, serde_json::to_value(i).ok()?)))
            .collect()
    }

    /// What of `before` has left the list is kept a moment to be taken back.
    fn keep_for_undo(&mut self, before: Vec<(usize, u64, serde_json::Value)>) {
        let gone: Vec<(usize, serde_json::Value)> = before
            .into_iter()
            .filter(|(_, id, _)| self.listed(*id).is_none())
            .map(|(n, _, item)| (n, item))
            .collect();
        if !gone.is_empty() {
            self.cleared = Some((Instant::now(), gone));
        }
    }

    /// How many the last removal or Clear finished took, and for how much longer it can be taken back.
    pub(super) fn can_undo_clear(&mut self) -> Option<(usize, Duration)> {
        let (at, gone) = self.cleared.as_ref()?;
        let left = UNDO_FOR.saturating_sub(at.elapsed());
        if left.is_zero() {
            self.cleared = None;
            return None;
        }
        Some((gone.len(), left))
    }

    pub(super) fn undo_clear(&mut self) {
        for (n, item) in self.cleared.take().map(|c| c.1).unwrap_or_default() {
            if let Ok(item) = serde_json::from_value::<Item>(item) {
                self.items.insert(n.min(self.items.len()), item);
                self.dirty = true;
            }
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

    /// The delete question's window, while one stands ([`Self::armed`]).
    pub(super) fn delete_question_window(&mut self, ctx: &egui::Context) {
        let Some((files, n, _)) = self.armed(ctx) else {
            self.delete_question = None;
            return;
        };
        if self.delete_question.is_none() {
            let first = self
                .armed_delete
                .as_ref()
                .and_then(|a| a.ids.first())
                .and_then(|id| self.items.iter().find(|i| i.id == *id));
            let name = first.map(|i| i.file_name.clone()).unwrap_or_default();
            let unfinished = first.is_some_and(|i| i.status != Status::Complete);
            let (title, yes, text) = match (files, n) {
                // A finished file goes to the Recycle Bin (deleter.rs); a partial one is erased.
                (true, 1) if unfinished => (
                    "Delete",
                    "Delete file",
                    format!("Delete \"{name}\" and its partial file? This can't be undone."),
                ),
                (true, 1) => (
                    "Delete",
                    "Delete file",
                    format!("Delete \"{name}\" and move its file to the Recycle Bin?"),
                ),
                (true, n) => (
                    "Delete",
                    "Delete files",
                    format!(
                        "Delete {n} downloads and their files? Finished files go to the Recycle Bin."
                    ),
                ),
                (false, 1) if unfinished => (
                    "Remove",
                    "Remove",
                    format!("Remove \"{name}\" from the list? The partial file is deleted."),
                ),
                (false, 1) => (
                    "Remove",
                    "Remove",
                    format!("Remove \"{name}\" from the list? The file stays on disk."),
                ),
                (false, n) => (
                    "Remove",
                    "Remove",
                    format!("Remove {n} downloads from the list? Finished files stay on disk."),
                ),
            };
            self.delete_question = Some(dialogs::Confirm::danger(title, text, yes));
        }
        let Some(question) = &mut self.delete_question else {
            return;
        };
        match question.show(ctx) {
            Outcome::Open => {}
            Outcome::Closed => {
                self.armed_delete = None;
                self.delete_question = None;
            }
            Outcome::Done(()) => {
                self.delete_question = None;
                self.delete_armed(files);
            }
        }
    }

    /// The question answered Yes; `files`: from disk too.
    pub(super) fn delete_armed(&mut self, files: bool) {
        if let Some(a) = self.armed_delete.take() {
            // Running ones (asked about as their files go) are cancelled first.
            let (running, rest): (Vec<u64>, Vec<u64>) = a
                .ids
                .iter()
                .partition(|&&id| self.listed(id).is_some_and(|i| i.live.is_some()));
            self.cancel_to_remove(running, files);
            self.remove_by_user(&rest, files);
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

//! A download's file or address changing: fresh links, moving, renaming, fetching again.

use super::*;

impl App {
    /// Torrent settings' choice taken: sharing, and (`assoc_too`: the desktop's window) the
    /// file associations.
    pub(super) fn apply_torrent_choice(&mut self, share: bool, assoc: bool, assoc_too: bool) {
        if share != self.settings.torrent_keep_sharing {
            self.settings.torrent_keep_sharing = share;
            self.torrent_host.set_sharing(
                &self.rt,
                self.session_hashes(),
                self.complete_torrents(),
                share,
            );
        }
        if assoc_too && Some(assoc) != self.settings.torrent_associations {
            self.settings.torrent_associations = Some(assoc);
            // Not from an instance off the screens (a test's), as at start.
            if !crate::offscreen() {
                crate::win32::set_torrent_handlers(assoc);
            }
            // Windows: a choice recorded in Default apps for another program stays
            // first, and only the user can change it (#1091): CDM says so and opens
            // its page there. Linux and macOS: the switch made CDM the default.
            if assoc {
                self.tell_torrent_defaults();
            }
        }
        self.dirty = true;
    }

    /// Download `id`'s resume state follows a new address, beside the window
    /// ([`crate::deleter::Deleter::rewrite`]): from `readdressed` (Refresh download address). The
    /// size and validators still have to match as it resumes. Its next start waits for it on its
    /// own task.
    pub(super) fn rewrite_state(&mut self, id: u64, readdressed: Option<url::Url>) {
        let Some(place) = self
            .items
            .iter()
            .find(|i| i.id == id)
            .map(|i| i.dest.clone())
        else {
            return;
        };
        let state = cdm_engine::state::state_path(&place);
        self.deleter.rewrite(&place, move || {
            if let Ok(mut saved) = cdm_engine::state::ResumeState::load(&state) {
                if let Some(url) = readdressed {
                    saved.final_url = url.clone();
                    saved.url = url;
                }
                let _ = saved.write(&state);
            }
        });
    }

    /// The browser's download of `url` (`cmd`) is a fresh address for a download waiting for one
    /// (`Item::waits_for_address`: its signed link expired, or Refresh download address was
    /// chosen), of the same file from the same site (`freshlink`): that download takes it, with
    /// the browser's request (its cookies, User-Agent, Referer, page), and goes on from what it
    /// has, as IDM's does while it waits for a new address, instead of a new row starting over.
    /// The engine checks the address gives the same file as it resumes. True when it was taken.
    /// Only the browser's own hand-off (`Command::browser_handoff`); not a private window's
    /// download (nor a private row's: its cookies stay its own), nor a form's.
    pub(super) fn take_fresh_address(&mut self, url: &url::Url, cmd: &ipc::Command) -> bool {
        // The browser's own hand-off (the native host's command), not what a command carries: a
        // script's add (`mdm add --cookie`) is a download of its own.
        let from_browser = cmd.browser_handoff && !cmd.private && cmd.post.is_none();
        if !from_browser {
            return false;
        }
        let name = cmd
            .name
            .clone()
            .unwrap_or_else(|| crate::model::browser_guess(url, cmd));
        let name = cdm_engine::naming::sanitize(&name);
        let page = cmd.page_url.as_deref().filter(|p| !p.is_empty());
        let offer = crate::freshlink::Offer {
            url,
            name: &name,
            size: cmd.size,
            page,
            private: cmd.private,
        };
        let Some(id) = crate::freshlink::waiting_for(&self.items, &offer) else {
            return false;
        };
        let Some(item) = self.item(id) else {
            return false;
        };
        item.note(format!(
            "New address from the browser ({host}): going on from it",
            host = (url.host_str().unwrap_or("?"))
        ));
        // The browser's request for the new address goes with it from now on, as a new
        // download's does (`push_item`).
        if let Some(name) = captured_name(cmd) {
            item.browser_file_name = Some(name.to_owned());
        }
        item.context = cmd.clone();
        item.set_referer(cmd.referer.clone());
        if let Some(page) = page {
            item.page = Some(page.to_owned());
        }
        take_address(item, url.clone());
        self.rewrite_state(id, Some(url.clone()));
        self.dirty = true;
        self.start(id, true);
        true
    }

    /// Move a download to `target` (its name too): a finished file moves on a thread of its
    /// own (a copy to another drive takes a while), one not started just takes the new place.
    /// A failure says why.
    pub(super) fn start_move(&mut self, id: u64, target: PathBuf) {
        // Asked again while it moves: the first move stands.
        if self.moving.iter().any(|(moving, ..)| *moving == id) {
            return;
        }
        let Some(item) = self.item(id) else { return };
        if torrent_shares_folder(item) {
            self.notice = Some((
                "Move/Rename",
                "This torrent shares its destination folder".to_owned(),
            ));
            return;
        }
        if target == item.dest {
            return;
        }
        // A torrent's engine only opens files CDM has checked, at the place it checked: one
        // that is moved here has its old permission withdrawn, and its next start checks the
        // new place.
        let torrent = item.torrent.clone();
        if let Some(spec) = &torrent {
            crate::torrents::revoke_grant(&spec.hash);
        }
        if item.status != Status::Complete {
            if item.downloaded == 0 {
                // Not started, or started and stopped before a byte came: the empty files CDM
                // made for it at the old place are removed (only those it made), the new place
                // takes the torrent.
                if let Some(spec) = torrent.filter(|t| t.ownership.is_some()) {
                    let (old_dest, old_folder) = (item.dest.clone(), spec.folder.clone());
                    let protected = self.claimed_paths(Some(id));
                    std::thread::spawn(move || {
                        if let (Some(data), Some(owner)) =
                            (crate::torrents::state_dir(), spec.ownership.as_ref())
                        {
                            let _ = owner.delete(
                                &data,
                                &old_folder,
                                &old_dest,
                                !spec.create_subfolder,
                                &protected,
                            );
                        }
                    });
                }
                let Some(item) = self.item(id) else { return };
                take_place(item, target);
                self.dirty = true;
            }
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let from = item.dest.clone();
        let to = target.clone();
        item.note("Moving the file...");
        std::thread::spawn(move || {
            // The files that are still CDM's own, found before they move: a copy to another
            // drive gives each another volume and index, and only those are recorded again.
            let record = torrent.as_ref().and_then(|spec| {
                let owner = spec.ownership.as_ref()?;
                let data = crate::torrents::state_dir()?;
                let ours = owner.verified(&data, &spec.folder, &from).ok()?;
                Some((owner, data, ours, spec.folder == from))
            });
            let moved = crate::relocate::move_file(&from, &to, &crate::relocate::Disk::REAL);
            if moved.is_ok()
                && let Some((owner, data, ours, whole)) = record
            {
                let folder = if whole {
                    to.clone()
                } else {
                    to.parent().unwrap_or(&to).to_owned()
                };
                let _ = owner.rebind(&data, &ours, &folder, &to);
            }
            let _ = tx.send(moved);
        });
        self.moving.push((id, target, rx));
    }

    /// The list handed to its saver now, not at the next second's save: written on the saver's
    /// thread (store::Saver), refused at once when the list couldn't be read at start (said, and
    /// the error returned).
    pub(super) fn save_now(&mut self) -> Result<(), String> {
        let saved = self.saver.save(
            self.next_id,
            &self.items,
            &self.list.layout(),
            &self.settings,
            &self.queues,
        );
        self.dirty = false;
        self.last_save = Instant::now();
        match saved {
            Ok(()) => Ok(()),
            Err(e) => {
                self.report_save(Err(e.to_string()));
                Err(e.to_string())
            }
        }
    }

    /// Moves that finished: the download takes its new place, or the user is told why not.
    pub(super) fn poll_moves(&mut self) {
        let mut placed = Vec::new();
        self.placing.retain(|rx| match rx.try_recv() {
            Ok(p) => {
                placed.extend(p);
                false
            }
            Err(e) => e == std::sync::mpsc::TryRecvError::Empty,
        });
        for (id, target) in placed {
            // It may have started or been removed while the folder was looked at.
            if self.items.iter().any(|i| i.id == id && can_move(i)) {
                self.start_move(id, target);
            }
        }
        let mut done = Vec::new();
        self.moving.retain(|(id, target, rx)| match rx.try_recv() {
            Ok(r) => {
                done.push((*id, target.clone(), r));
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(_) => false,
        });
        for (id, target, r) in done {
            match r {
                Ok(()) => {
                    if let Some(item) = self.item(id) {
                        take_place(item, target.clone());
                    }
                    self.dirty = true;
                }
                Err(e) => {
                    if let Some(item) = self.item(id) {
                        item.note("The file could not be moved");
                    }
                    self.notice = Some((
                        "Move/Rename",
                        format!("The file could not be moved: {error}", error = e),
                    ));
                }
            }
        }
    }

    /// Retry queued deferred torrent renames once `torrent_host` is free, and apply finished ones.
    /// What the old Preview left (#1682): its links go, by their exact names, once nothing holds
    /// them open.
    pub(super) fn poll_previews(&mut self) {
        if self.preview_leftovers.is_empty() && self.items.iter().all(|i| i.preview_made.is_empty())
        {
            return;
        }
        // What Preview made for a download whose preview is over (after a start: what a crash
        // left) goes, by its exact name; what a player still holds open (Windows) goes once it
        // lets go.
        if Instant::now() >= self.preview_sweep_at {
            self.preview_sweep_at = Instant::now() + Duration::from_secs(5);
            for i in &mut self.items {
                if i.preview_made.is_empty() {
                    continue;
                }
                let before = i.preview_made.len();
                i.preview_made
                    .retain(|f| dialogs::clear_preview_leftover(f));
                self.dirty |= i.preview_made.len() != before;
            }
            let before = self.preview_leftovers.len();
            self.preview_leftovers
                .retain(|f| dialogs::clear_preview_leftover(f));
            if self.preview_leftovers.len() != before {
                save_preview_leftovers(&self.preview_leftovers);
            }
        }
    }

    /// Can this download be fetched again from the start? A file download that isn't running
    /// ([`Item::can_redownload`]: torrents re-check their data instead; a video's file is
    /// yt-dlp's to replace).
    pub(super) fn can_redownload(&self, id: u64) -> bool {
        self.items
            .iter()
            .find(|i| i.id == id)
            .is_some_and(Item::can_redownload)
    }

    /// Download again from the start: the partial state goes; a finished file is replaced when
    /// the new download completes.
    pub(super) fn redownload(&mut self, id: u64) {
        if !self.can_redownload(id) {
            return;
        }
        let Some(item) = self.item(id) else { return };
        // Its finished file stays as it is while the new copy downloads under its part file, and
        // the new copy takes its place, under its name, only as it completes (#1698,
        // `Item::replace_file`): a Redownload that fails or is stopped leaves it, and the row
        // keeps its name (no "name (1)"). A file moved or deleted since: a plain download to its
        // name. One another program holds then is kept, the new copy saved beside it (said).
        // A Redownload of one stopped part-way keeps what an earlier one was to replace.
        if item.status == Status::Complete {
            item.replace_file = Some(item.dest.clone());
        }
        // Its state and part file go beside the window (#1170); its start, just below, waits on
        // its own task until they are gone: it never resumes from them.
        let doomed = crate::deleter::Doomed::clearing(
            item.file_name.clone(),
            item.dest.clone(),
            false,
            None,
        );
        item.state_here = Some((item.dest.clone(), false));
        item.downloaded = 0;
        item.status = Status::Stopped;
        item.error = None;
        // So is what its server's checksum said of it (#2064).
        item.checksum_warning = None;
        item.note("Downloading again from the start");
        self.dirty = true;
        self.deleter.delete(vec![doomed]);
        self.start(id, true);
    }

    /// The downloads just finished that were to replace the file at their place and couldn't
    /// (`Item::not_replaced`: another program had it open): said in one message, both files
    /// named, and in each one's log.
    pub(super) fn tell_not_replaced(&mut self, finished: &[u64]) {
        let mut texts = Vec::new();
        for id in finished {
            let Some(item) = self.item(*id) else { continue };
            let Some(old) = item.not_replaced.take() else {
                continue;
            };
            let text = not_replaced_text(&old, &item.dest);
            item.note(text.clone());
            tracing::warn!(
                "download {id}: the file at its place couldn't be replaced; saved beside it"
            );
            texts.push(text);
        }
        if !texts.is_empty() {
            self.notice = Some(("Custom Download Manager", texts.join("\n\n")));
        }
    }

    /// Move/Rename: a Save As box at the file's place; a finished file is moved there, one
    /// that hasn't started gets the new name and folder, one stopped part-way takes its part
    /// file and resume state along (#1739).
    pub(super) fn move_rename(&mut self, id: u64) {
        let Some(item) = self.items.iter().find(|i| i.id == id) else {
            return;
        };
        if let Some(why) = item.move_refused() {
            // Said, not silently ignored (F2, Ctrl+M on a download that can't move).
            self.notice = Some(cant_move_notice(why));
            return;
        }
        let title = "Move/Rename".to_owned();
        let from = item
            .dest
            .parent()
            .unwrap_or(std::path::Path::new("."))
            .to_path_buf();
        let name = item.file_name.clone();
        self.move_rename_for = Some(id);
        winui::start_pick(&self.ui_ctx, "app-move-rename", move || {
            // Off-screen test runs have no Save As box to answer: that folder, the same name.
            if let Some(dir) = std::env::var_os("CDM_TEST_MOVE_TO") {
                return Some(PathBuf::from(dir).join(&name));
            }
            crate::winui::file_dialog(&title)
                .set_directory(from)
                .set_file_name(name)
                .save_file()
        });
    }

    /// A corner card's Save as: the file name and folder are asked for; [`Self::poll_picks`] hands
    /// the answer to the card.
    pub(super) fn offer_save_as(&mut self, serial: u64) {
        let Some((dir, name)) = self.corner.save_start(serial) else {
            return;
        };
        let dir = dir.unwrap_or_else(|| self.settings.save_dir(&self.downloads));
        let title = "Save As".to_owned();
        self.offer_save_for = Some(serial);
        winui::start_pick(&self.ui_ctx, "app-offer-save-as", move || {
            // Off-screen test runs have no Save As box to answer: that folder, the same name.
            if let Some(dir) = std::env::var_os("CDM_TEST_MOVE_TO") {
                return Some(PathBuf::from(dir).join(&name));
            }
            crate::winui::file_dialog(&title)
                .set_directory(dir)
                .set_file_name(name)
                .save_file()
        });
    }

    /// Move/Rename with several downloads selected (#333): their folder is asked for, not a name
    /// each.
    pub(super) fn move_many(&mut self, ids: Vec<u64>) {
        let chosen: Vec<&Item> = ids
            .iter()
            .filter_map(|id| self.items.iter().find(|i| i.id == *id))
            .collect();
        let Some(first) = chosen.iter().find(|i| can_move(i)) else {
            if let Some(why) = chosen.iter().find_map(|i| i.move_refused()) {
                self.notice = Some(cant_move_notice(why));
            }
            return;
        };
        let title = "Move/Rename".to_owned();
        let from = first
            .dest
            .parent()
            .unwrap_or(std::path::Path::new("."))
            .to_path_buf();
        self.move_many_for = ids;
        winui::start_pick(&self.ui_ctx, "app-move-many", move || {
            // Off-screen test runs have no folder dialog to answer.
            if let Some(dir) = std::env::var_os("CDM_TEST_MOVE_TO") {
                return Some(PathBuf::from(dir));
            }
            crate::winui::file_dialog(&title)
                .set_directory(from)
                .pick_folder()
        });
    }

    /// The several downloads' new folder: each that can go goes there, under its own name. The
    /// names are picked on a thread of their own (a sleeping drive or a network folder takes
    /// seconds to answer); [`Self::poll_moves`] moves each.
    pub(super) fn move_many_to(&mut self, ids: Vec<u64>, dir: PathBuf) {
        let mut names = Vec::new();
        let mut stay = None;
        for id in ids {
            let Some(item) = self.items.iter().find(|i| i.id == id) else {
                continue;
            };
            if let Some(why) = item.move_refused() {
                stay = stay.or(Some(why));
                continue;
            }
            if item.dest.parent() != Some(dir.as_path()) {
                names.push((id, item.file_name.clone()));
            }
        }
        if let Some(why) = stay {
            self.notice = Some(cant_move_notice(why));
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let wake = self.ui_ctx.clone();
        std::thread::spawn(move || {
            let mut taken = std::collections::HashSet::new();
            let placed = names
                .into_iter()
                .map(|(id, name)| (id, place_in(&dir, &name, &mut taken)))
                .collect();
            let _ = tx.send(placed);
            wake.request_repaint();
        });
        self.placing.push(rx);
    }
}

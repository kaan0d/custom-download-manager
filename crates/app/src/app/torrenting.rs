//! Torrents: their downloads' state, Add torrent and what is asked of them.

use super::*;

impl App {
    /// What each torrent sent and how long it shared, added to its `TorrentSpec` (librqbit
    /// counts only the current run); and the own upload limit of those sharing without a `Run`
    /// (a `Run` sets its own). Saved with the list at most every 10 s.
    pub(super) fn torrent_accounts(&mut self) {
        let now = Instant::now();
        let dt = now.duration_since(self.account_at).as_secs();
        // Whole seconds only: the rest carries to the next tick.
        if dt > 0 {
            self.account_at += Duration::from_secs(dt);
        }
        let Some(t) = self.torrent_host.get() else {
            // No session: no check is running, whatever the last numbers said.
            self.torrent_resync.clear();
            for i in self.items.iter_mut() {
                i.torrent_check = None;
            }
            crate::torrents::clear_live(self.items.iter_mut().filter_map(|i| i.torrent.as_mut()));
            return;
        };
        let limits = crate::torrents::SharingLimits::default();
        let mut changed = false;
        let mut hashes = std::collections::HashSet::new();
        for i in self.items.iter_mut() {
            let Some(spec) = i.torrent.as_mut() else {
                continue;
            };
            hashes.insert(spec.hash.clone());
            // As last read: the window's thread never waits on librqbit (#693).
            let Some(st) = t.seen(&spec.hash) else {
                // Out of the session (released when it finished): no check is running.
                i.torrent_check = None;
                spec.peers = 0;
                spec.up_speed = 0.0;
                continue;
            };
            // Keep the session's in-memory checking progress visible for stopped/complete
            // torrents too; normal download progress is restored when initialization ends.
            i.torrent_check = (st.phase == cdm_torrent::Phase::Checking)
                .then_some((st.checked.unwrap_or(st.done), st.total));
            let sent = self.accountant.sent(&spec.hash, st.uploaded);
            if sent > 0 {
                spec.uploaded += sent;
                changed = true;
            }
            // The peers it has now, for the list's "Peers" column (#357). Not a reason to save:
            // it changes as peers come and go, and the next tick brings the list up to date.
            spec.peers = st.peers_live;
            spec.up_speed = st.up_speed;
            if st.phase == cdm_torrent::Phase::Finished && dt > 0 {
                spec.seeded_secs += dt;
                changed = true;
            }
            // Torrent settings' seeding limits: a finished torrent over one stops being shared
            // (paused; it stays so after a restart, `complete_torrents`), with or without a Run.
            let mut stopped = None;
            if st.phase == cdm_torrent::Phase::Finished
                && let Some(why) = crate::torrents::sharing_limit_reached(spec, st.done, limits)
            {
                let (t2, hash) = (t.clone(), spec.hash.clone());
                self.rt.spawn(async move {
                    let _ = t2.release(&hash).await;
                });
                stopped = Some(why);
                changed = true;
            }
            let (hash, up) = (spec.hash.clone(), spec.upload_limit);
            let stop_after_recheck = !self.settings.torrent_keep_sharing
                || crate::torrents::sharing_limit_reached(spec, st.done, limits).is_some();
            if i.live.is_none() {
                let _ = t.set_torrent_limits(&hash, None, up);
            }
            if let Some(why) = stopped {
                i.note(sharing_stopped_note(why));
            }
            // After a Recheck or a change of files (`torrent_outcomes`), once the session has
            // checked it: the list's numbers are the session's. One not running in the list
            // takes its standing from them; one no longer complete is held paused (shared, it
            // would fetch what is missing out of sight).
            if st.phase != cdm_torrent::Phase::Checking
                && !self.torrent_host.busy(&hash)
                && let Some(report) = self.torrent_resync.remove(&hash)
            {
                if report {
                    i.note(format!(
                        "Checked: {have} of {total} there",
                        have = model::size(st.done),
                        total = model::size(st.total)
                    ));
                }
                if i.live.is_none() {
                    i.downloaded = st.done;
                    i.size = Some(st.total);
                    let whole = st.total > 0 && st.done >= st.total;
                    if whole {
                        i.status = Status::Complete;
                        if report && i.live.is_none() && stop_after_recheck {
                            let t2 = t.clone();
                            self.rt.spawn(async move {
                                let _ = t2.release(&hash).await;
                            });
                        }
                    } else if i.status == Status::Complete {
                        i.status = Status::Stopped;
                        let t2 = t.clone();
                        self.rt.spawn(async move {
                            let _ = t2.pause(&hash).await;
                        });
                    }
                }
                self.dirty = true;
            }
        }
        self.accountant.keep(&hashes);
        if changed && self.account_saved.elapsed() >= Duration::from_secs(10) {
            self.account_saved = now;
            self.dirty = true;
        }
    }

    pub(super) fn torrent_tick(&mut self) {
        let cfg = crate::torrents::state_dir().map(|d| self.settings.torrent_config(d));
        self.torrent_host.set_config(cfg);
        self.torrent_outcomes();
        self.torrent_accounts();
        let sharing = self.settings.torrent_keep_sharing
            && self
                .items
                .iter()
                .any(|i| i.torrent.is_some() && i.status == Status::Complete);
        // A torrent being checked (a Recheck of one that isn't running, its action still going,
        // or its result not read yet) needs the session too: stopped as idle after a minute,
        // the check died where it was and the list said "Checking 17%" for good.
        let checking = !self.torrent_resync.is_empty()
            || self.items.iter().any(|i| {
                i.torrent_check.is_some()
                    || i.torrent
                        .as_ref()
                        .is_some_and(|t| self.torrent_host.busy(&t.hash))
            });
        let busy = sharing
            || checking
            || self.torrent_dlg.is_some()
            || self
                .items
                .iter()
                .any(|i| i.torrent.is_some() && i.live.is_some());
        if busy {
            self.torrent_idle_since = None;
            return;
        }
        let since = *self.torrent_idle_since.get_or_insert_with(Instant::now);
        if since.elapsed() >= Duration::from_secs(60) {
            self.torrent_host.stop_if_idle(&self.rt, true, true);
        }
    }

    /// Torrent settings' switch just turned on (#1091): when Windows still opens magnet links or
    /// .torrent files with another program (a choice in Default apps, which no program may
    /// change), say which and open Settings at CDM's Default apps page, where the user picks it.
    /// An instance off the screens (a test's) never asks this computer: it takes the names in
    /// CDM_TEST_TORRENT_DEFAULTS (`;` between them), and its log says what would have opened.
    pub(super) fn tell_torrent_defaults(&mut self) {
        let others = if crate::offscreen() {
            std::env::var("CDM_TEST_TORRENT_DEFAULTS")
                .unwrap_or_default()
                .split(';')
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .map(str::to_owned)
                .collect()
        } else {
            crate::win32::torrent_defaults_elsewhere()
        };
        if others.is_empty() {
            return;
        }
        tracing::info!(
            "torrents: Windows opens magnet links or .torrent files with {}",
            others.join(", ")
        );
        self.notice = Some((
            "Torrent settings",
            format!(
                "Windows still opens magnet links or .torrent files with {apps}, chosen in Windows' Default apps, where only you can change it. Settings opens there now: pick Custom Download Manager for MAGNET and .torrent.",
                apps = others.join(", ")
            ),
        ));
        crate::launch::open_page(&crate::win32::default_apps_page());
    }

    /// The hashes librqbit should keep or restore in its session.
    pub(super) fn session_hashes(&self) -> std::collections::HashSet<String> {
        let limits = crate::torrents::SharingLimits::default();
        self.items
            .iter()
            .filter(|i| {
                i.status != Status::Complete
                    || (self.settings.torrent_keep_sharing
                        && i.torrent.as_ref().is_some_and(|spec| {
                            crate::torrents::sharing_limit_reached(spec, i.downloaded, limits)
                                .is_none()
                        }))
            })
            .filter_map(|i| i.torrent.as_ref().map(|t| t.hash.clone()))
            .collect()
    }

    /// The list's finished torrents (what "keep sharing" shares).
    /// The finished torrents to share (Torrent settings' "Keep sharing"): those that haven't
    /// reached a seeding limit.
    pub(super) fn complete_torrents(&self) -> Vec<crate::torrents::ShareJob> {
        let limits = crate::torrents::SharingLimits::default();
        let claims = std::sync::Arc::new(
            self.items
                .iter()
                .map(|i| {
                    let mut paths = Vec::new();
                    item_claims(i, &mut paths);
                    (i.id, paths)
                })
                .collect::<Vec<_>>(),
        );
        self.items
            .iter()
            .filter(|i| i.status == Status::Complete)
            .filter_map(|i| i.torrent.as_ref().map(|t| (i, t)))
            .filter(|(i, t)| {
                crate::torrents::sharing_limit_reached(t, i.downloaded, limits).is_none()
            })
            .map(|(i, t)| crate::torrents::ShareJob {
                id: i.id,
                spec: t.clone(),
                dest: i.dest.clone(),
                claims: claims.clone(),
            })
            .collect()
    }

    pub(super) fn open_torrent_dialog(&mut self, source: Option<String>, ctx: &egui::Context) {
        self.open_torrent_dialog_with(source, None, ctx);
    }

    /// Add torrent for a .torrent on the web (#39): fetched with `remote`'s request.
    pub(super) fn open_torrent_dialog_with(
        &mut self,
        source: Option<String>,
        remote: Option<crate::torrents::Remote>,
        ctx: &egui::Context,
    ) {
        if let Some(open) = &self.torrent_dlg {
            // One Add torrent at a time: a torrent handed over meanwhile waits its turn (#507).
            // Add torrent… from the menu with it open (no source) has nothing to wait for.
            if let Some(source) = source
                && open.source() != source
                && !self.torrent_waiting.iter().any(|(s, _)| *s == source)
            {
                tracing::info!(
                    "Add torrent is open: a torrent waits ({} waiting)",
                    self.torrent_waiting.len() + 1
                );
                self.torrent_waiting.push_back((source, remote));
            }
            return;
        }
        self.torrent_dlg = Some(crate::torrentdlg::TorrentDialog::new(
            source,
            remote,
            self.torrent_host.clone(),
            self.session_hashes(),
            self.settings.save_dir(&self.downloads),
            &self.rt,
            ctx,
        ));
    }

    /// Add torrent → Download now / Later. The download added, if one was.
    pub(super) fn add_torrent(&mut self, add: crate::torrentdlg::TorrentAdd) -> Option<u64> {
        let meta = &add.meta;
        let folder = meta.folder_in_with_subfolder(&add.dir, add.create_subfolder);
        let dest =
            crate::torrents::dest_for(meta, &add.dir, add.files.as_deref(), add.create_subfolder);
        let ownership = crate::torrent_ownership::Ownership::new(meta);
        if self.torrent_host.busy(&meta.info_hash) {
            self.notice = Some((
                "Add torrent",
                "This torrent is busy. Wait for its current operation to finish before adding it again."
                .to_owned(),
            ));
            return None;
        }
        {
            let claims = self.claimed_paths(None);
            if let Some(path) = crate::torrent_ownership::conflicts(
                &ownership.paths(&folder, &dest),
                &claims,
                false,
            )
            .first()
            {
                self.notice = Some((
                    "Add torrent",
                    format!(
                        "Another download already claims {file}. Choose a different destination.",
                        file = path.display()
                    ),
                ));
                return None;
            }
        }
        // CDM's own files for it (the record of its new name, the .torrent kept): written after
        // the changes under way beside the window (a Delete's, perhaps of this very torrent:
        // `torrents::KeptFiles`), else now as before.
        let after = crate::torrents::kept_files().changing();
        if after {
            let m = meta.clone();
            crate::torrents::kept_files().change(&meta.info_hash, move || {
                crate::torrent_rename::on_add_torrent(&m)
            });
        } else {
            crate::torrent_rename::on_add_torrent(meta);
        }
        let kept = meta.torrent.clone();
        if after {
            let (hash, bytes, wake) = (meta.info_hash.clone(), kept, self.ui_ctx.clone());
            crate::torrents::kept_files().change(&meta.info_hash, move || {
                if let Err(e) = crate::torrents::save_torrent(&hash, &bytes) {
                    crate::dialogs::tell(
                        "Add torrent",
                        format!("The torrent could not be saved: {error}", error = e),
                    );
                    wake.request_repaint();
                }
            });
        } else if let Err(e) = crate::torrents::save_torrent(&meta.info_hash, &kept) {
            self.notice = Some((
                "Add torrent",
                format!("The torrent could not be saved: {error}", error = e),
            ));
            return None;
        }
        let preexisting = if dest == folder && crate::folder_files::folder_has_any_entries(&folder)
        {
            let allowed: Vec<PathBuf> = meta
                .files
                .iter()
                .enumerate()
                .filter(|(i, f)| {
                    f.padding || add.files.as_ref().is_none_or(|chosen| chosen.contains(i))
                })
                .map(|(_, f)| folder.join(&f.path))
                .collect();
            crate::folder_files::folder_has_untracked_files(&folder, &allowed)
        } else {
            false
        };
        let size = meta
            .files
            .iter()
            .enumerate()
            .filter(|(i, f)| !f.padding && add.files.as_ref().is_none_or(|c| c.contains(i)))
            .map(|(_, f)| f.size)
            .sum();
        let direct = !add.create_subfolder && meta.files.iter().filter(|f| !f.padding).count() > 1;
        let id = self.push_item(
            if direct {
                crate::torrents::direct_magnet_url(&meta.info_hash, &meta.name)
            } else {
                crate::torrents::magnet_url(&meta.info_hash, &meta.name)
            },
            dest,
            String::new(),
            Some(size),
            None,
            Default::default(),
            if add.from_magnet {
                "from a magnet link"
            } else {
                "from a torrent file"
            },
        );
        if let Some(item) = self.item(id) {
            item.preexisting_folder = preexisting;
            // The shared folder is where files go, not the torrent's display name.
            if !add.create_subfolder && meta.files.iter().filter(|f| !f.padding).count() > 1 {
                item.file_name = meta.name.clone();
            }
            item.torrent = Some(crate::torrents::TorrentSpec {
                ownership: Some(ownership),
                hash: meta.info_hash.clone(),
                files: add.files.clone(),
                folder,
                create_subfolder: add.create_subfolder,
                uploaded: 0,
                seeded_secs: 0,
                peers: 0,
                up_speed: 0.0,
                upload_limit: None,
                in_order: add.in_order,
                ends_first: true,
            });
        }
        if let Some(item) = self.items.iter().find(|i| i.id == id)
            && let Some(spec) = &item.torrent
        {
            self.torrent_host
                .initialize_ownership(&self.rt, spec, &item.dest, add.existing);
        }
        self.selection.set(id);
        if add.start_now {
            self.start(id, true);
        } else {
            self.queue_later(vec![id]);
        }
        self.dirty = true;
        Some(id)
    }

    /// Right-click → Torrent → Download in order (`in_order`), or its first and last pieces
    /// first (#39): kept with the torrent, and applied now if it runs (the next piece each peer
    /// is asked for follows it).
    pub(super) fn toggle_torrent_order(&mut self, id: u64, in_order: bool) {
        let Some(item) = self.item(id) else { return };
        let Some(spec) = item.torrent.as_mut() else {
            return;
        };
        if in_order {
            spec.in_order = !spec.in_order;
        } else {
            spec.ends_first = !spec.ends_first;
        }
        let order = spec.order();
        if let Some(model::Job::Torrent(run)) = item.live.as_ref().map(|l| &*l.dl) {
            run.set_order(order);
        }
        self.dirty = true;
    }

    /// Start a torrent: the session adds or resumes it.
    pub(super) fn start_torrent(&mut self, id: u64, show: bool) {
        let auto_share = self.settings.torrent_keep_sharing;
        let known = self.session_hashes();
        let limit = self.item(id).and_then(|i| i.speed_limit);
        let (host, rt) = (self.torrent_host.clone(), self.rt.clone());
        let protected = self.claimed_paths(Some(id));
        let Some(item) = self.item(id) else { return };
        // An explicit Start on a completed download means seed it, even when automatic
        // keep sharing is off. It remains in the session until Stop or a sharing limit.
        let already_complete = item.status == Status::Complete
            || item
                .size
                .is_some_and(|size| size > 0 && item.downloaded >= size);
        let share = auto_share || already_complete;
        if item.torrent.is_none() {
            return;
        }
        let run = crate::torrents::Run::start(&host, &rt, item, known, limit, share, protected);
        item.note(if item.downloaded > 0 {
            "Resumed"
        } else {
            "Started"
        });
        item.live = Some(if already_complete {
            Live::seeding(model::Job::Torrent(run), item.downloaded)
        } else {
            Live::new(model::Job::Torrent(run), item.downloaded)
        });
        item.status = Status::Downloading;
        item.error = None;
        item.last_try = Some(model::now_stamp());
        self.dirty = true;
        if show {
            self.started_card(id);
        }
    }

    pub(super) fn torrent_act(&mut self, id: u64, act: crate::torrents::Act) {
        let known = self.session_hashes();
        let Some(spec) = self
            .items
            .iter()
            .find(|i| i.id == id)
            .and_then(|i| i.torrent.clone())
        else {
            return;
        };
        if self.torrent_host.busy(&spec.hash) {
            return;
        }
        let dest = self
            .items
            .iter()
            .find(|i| i.id == id)
            .map(|i| i.dest.clone())
            .unwrap_or_default();
        let protected = self.claimed_paths(Some(id));
        self.torrent_host
            .act(&self.rt, known, &spec, dest, protected, act);
    }

    /// Files ticked or unticked in the download window or the Files window (#39): the torrent downloads `files`
    /// from now on (`all`: every one), `size` together. Kept with it (`TorrentSpec::files`); the
    /// session changes now. One that isn't running in the list and gains files is held paused
    /// (Resume fetches them): nothing downloads out of sight.
    pub(super) fn choose_files(&mut self, id: u64, files: Vec<usize>, all: bool, size: u64) {
        let Some(item) = self.item(id) else { return };
        let live = item.live.is_some();
        let Some(spec) = item.torrent.as_mut() else {
            return;
        };
        let before: Option<Vec<usize>> = spec.files.clone();
        let gains = match &before {
            None => false,
            Some(had) => files.iter().any(|f| !had.contains(f)),
        };
        spec.files = if all { None } else { Some(files.clone()) };
        if spec.files == before {
            return;
        }
        item.size = Some(size);
        let n = files.len() as u64;
        let note = {
            if n == 1 {
                format!("{n} file chosen to download")
            } else {
                format!("{n} files chosen to download")
            }
        };
        item.note(note);
        self.dirty = true;
        self.torrent_act(
            id,
            crate::torrents::Act::Choose {
                files,
                pause: !live && gains,
            },
        );
    }

    /// The torrent actions done since the last tick, in their downloads' event logs; after a
    /// Recheck or a change of files, the list's numbers follow the session (`torrent_resync`).
    pub(super) fn torrent_outcomes(&mut self) {
        use crate::torrents::{Act, Done};
        for o in self.torrent_host.take_outcomes() {
            let Some(item) = self
                .items
                .iter_mut()
                .find(|i| i.torrent.as_ref().is_some_and(|t| t.hash == o.hash))
            else {
                continue;
            };
            let note = match (&o.act, o.res) {
                (_, Ok(Done::Rechecking)) => {
                    self.torrent_resync.insert(o.hash.clone(), true);
                    "Checking every piece again".to_owned()
                }
                (_, Ok(Done::Reannounced)) => "Asked the trackers for peers again".to_owned(),
                (_, Ok(Done::TrackersAdded(0))) => {
                    "No tracker added: it has them already".to_owned()
                }
                (_, Ok(Done::TrackersAdded(n))) => {
                    let n = n as u64;
                    if n == 1 {
                        format!("{n} tracker added")
                    } else {
                        format!("{n} trackers added")
                    }
                }
                (_, Ok(Done::Chosen)) => {
                    self.torrent_resync.insert(o.hash.clone(), false);
                    continue;
                }
                (act, Err(e)) => match act {
                    Act::Recheck => format!("Recheck failed: {e}"),
                    Act::Reannounce => format!("Reannounce failed: {e}"),
                    Act::AddTrackers(_) => {
                        format!("The trackers could not be added: {e}")
                    }
                    Act::Choose { .. } => format!("The files could not be chosen: {e}"),
                },
            };
            item.note(note);
            self.dirty = true;
        }
    }
}

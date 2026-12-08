//! Video and playlist downloads.

use super::*;

impl App {
    /// Download video from a page, opened for a page (looked up at once) or from the menu: Save
    /// to is the download folder.
    pub(super) fn video_dialog(
        &self,
        page: Option<(&str, cdm_ipc::Command)>,
    ) -> crate::videodlg::VideoDialog {
        let dir = self.settings.save_dir(&self.downloads);
        let merge = cdm_tools::tools_dir()
            .as_deref()
            .and_then(cdm_tools::ffmpeg::installed)
            .is_some();
        let (dialog, shared) = match page {
            Some((page, cmd)) => (
                crate::videodlg::VideoDialog::for_page(dir, page, cmd.clone()),
                self.lookups
                    .for_dialog(page, &cmd, merge, std::time::Instant::now()),
            ),
            None => (crate::videodlg::VideoDialog::new(dir), None),
        };
        dialog
            .with_subs(self.settings.video_subs.clone())
            .with_shared_lookup(shared)
    }

    /// Download video from a page → Download Now / Later; or the browser's quality menu's
    /// choice. Through the duplicate check first ([`Self::add_video_checked`]).
    pub(super) fn add_video(&mut self, add: crate::videodlg::VideoAdd) {
        let folder = add
            .dest
            .parent()
            .map(PathBuf::from)
            .unwrap_or_else(|| self.downloads.clone());
        let name = add
            .dest
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "video".into());
        // yt-dlp takes any `<stem>.*` there as its own: a stem no file and no other download
        // in the folder has, whatever the extension (#32). The page's title is shortened to
        // fit the path limits with the files the video has beside it; a name the user typed is
        // kept as typed (#1102). The folder is read beside the window (`video_place`): the row
        // shows the name as given until then, and a start waits for it.
        let dest = cdm_engine::naming::stem_guess(&folder, &name, add.named);
        let id = self.push_item(
            add.page,
            dest,
            String::new(),
            add.size,
            None,
            add.context,
            "from a page (yt-dlp)",
        );
        let goes = if add.start_now {
            VideoGoes::Start
        } else {
            VideoGoes::MainQueue
        };
        if let Some(item) = self.item(id) {
            item.video = Some(model::VideoSpec {
                selector: add.selector,
                subs: add.subs,
                parts: Vec::new(),
                named: add.named,
                chapter_files: Vec::new(),
                duration: add.duration,
                part: add.part,
            });
            // The quality menu's look-up goes with this new download only, started now and while
            // fresh: one queued for later, or added on a duplicate question answered late,
            // starts with a look-up of its own (the links will have expired).
            item.preloaded = kept_lookup(add.preloaded, goes, Instant::now());
            // Named before its folder was looked at: numbered on there (`video_place`).
            item.number_at_start = true;
        }
        self.ask_video_place(id);
        self.selection.set(id);
        match goes {
            VideoGoes::Start => self.start(id, true),
            VideoGoes::MainQueue => self.queue_later(vec![id]),
        }
        self.dirty = true;
    }

    /// The newest download of `address` (a video's page as it was looked up, or its file),
    /// selected and scrolled to, in All Downloads when the view shown hides it (the button's
    /// "Show", #703).
    pub(super) fn select_download_of(&mut self, address: &str) {
        let looked = cdm_tools::pages::video_address(address.trim());
        let found = self
            .items
            .iter()
            .rev()
            .find(|i| i.url.as_str() == address.trim() || i.url.as_str() == looked)
            .map(|i| i.id);
        let Some(id) = found else {
            return;
        };
        if !self.shown_ids().contains(&id) {
            self.view = View::All;
        }
        self.selection.set(id);
    }

    /// The browser's quality menu over a video (crates/nmhost, videolookup.rs): a look-up
    /// started (answered at once, yt-dlp on a thread of its own), a question about one, or the
    /// choice made there, added as Download video's Download Now adds it: CDM's window stays
    /// where it is, the download's progress window opens (Options' "only add to the queue":
    /// into the main queue instead, with no queue panel either).
    pub(super) fn quality_menu(&mut self, cmd: &ipc::Command) -> ipc::api::VideoLookupAnswer {
        use ipc::api::{VideoLookupAnswer, lookup};
        if menu_needs_window(cmd) {
            return VideoLookupAnswer::of(lookup::USE_WINDOW);
        }
        let now = Instant::now();
        if let Some(ask) = &cmd.video_lookup {
            let Some(tool) = cdm_tools::tools_dir()
                .as_deref()
                .and_then(cdm_tools::installed)
            else {
                return VideoLookupAnswer::failed(lookup::NO_YTDLP, None);
            };
            return self.lookups.start(ask, cmd, tool.exe, self.rt.clone(), now);
        }
        if let Some(token) = &cmd.video_poll {
            return self.lookups.poll(token, now);
        }
        let Some(pick) = &cmd.video_pick else {
            return VideoLookupAnswer::of(lookup::USE_WINDOW);
        };
        let folder = self.settings.save_dir(&self.downloads);
        let start_now = true;
        let add = self.lookups.pick(pick, cmd.private, now).and_then(|p| {
            crate::videolookup::video_add(p, &folder, start_now, &self.settings.video_subs)
        });
        let Some(add) = add else {
            return VideoLookupAnswer::of(lookup::USE_WINDOW);
        };
        // Its category's folder, made when it isn't there yet (the window asks first; the
        // choice was made in the browser): beside the window, as its start makes it too.
        if let Some(dir) = add.dest.parent().map(std::path::Path::to_path_buf) {
            crate::launch::spawn("video folder", move || {
                let _ = std::fs::create_dir_all(dir);
            });
        }
        // Already in the list in this quality: Options' "If a duplicate download link is added".
        let step = self.add_video_checked(add);
        VideoLookupAnswer::of(menu_answer(step, start_now))
    }

    /// A playlist's videos (#69), one download each, into its folder: names picked apart from
    /// one another and from the other downloads there (naming::Stems), added at once and saved
    /// once, then queued (Download Now starts the main queue, so its "N at the same time"
    /// applies). The folder isn't read here, on the window's thread (a sleeping drive or a
    /// network folder held it): each video is numbered on past its files as it starts, beside
    /// the window (`video_place`), as Download video's are.
    pub(super) fn add_playlist(&mut self, add: crate::playlistdlg::PlaylistAdd) {
        let started = Instant::now();
        let folder = add.folder;
        let in_use = self
            .items
            .iter()
            .filter(|i| i.dest.parent() == Some(folder.as_path()))
            .filter_map(|i| i.dest.file_stem())
            .map(|s| s.to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        let mut stems = cdm_engine::naming::Stems::listed(&folder, in_use);
        self.items.reserve(add.entries.len());
        let mut ids = Vec::with_capacity(add.entries.len());
        for (page, title) in add.entries {
            let stem = cdm_engine::naming::sanitize(&title);
            let dest = stems.pick(&format!("{stem}.{}", add.ext));
            let id = self.push_item(
                page,
                dest,
                String::new(),
                None,
                None,
                add.context.clone(),
                "from a playlist (yt-dlp)",
            );
            // push_item adds at the end: no search through the list for each one.
            if let Some(item) = self.items.last_mut() {
                item.video = Some(model::VideoSpec {
                    selector: add.selector.clone(),
                    subs: Default::default(),
                    parts: Vec::new(),
                    named: false,
                    chapter_files: Vec::new(),
                    duration: None,
                    part: None,
                });
                item.number_at_start = true;
            }
            ids.push(id);
        }
        let Some(&first) = ids.first() else { return };
        self.selection.set(first);
        if add.start_now {
            self.queues[0].items.extend(ids.iter().copied());
            self.start_queue(0);
        } else {
            self.queue_later(ids.clone());
        }
        self.dirty = true;
        eprintln!(
            "playlist: {} downloads added in {} ms",
            ids.len(),
            started.elapsed().as_millis()
        ); // a log line
    }

    /// The speed limit a video starts with now (`helper_rate`); the limits it is under
    /// are kept to tell a change (`reapply_helper_limits`). A limit set in its progress window lasts until it is stopped:
    /// a start other than for a new limit forgets it.
    pub(super) fn helper_starts(&mut self, id: u64) -> Option<u64> {
        // Started again for a new limit (by `limit_restart_tick`, or its queue first): done.
        if let Some(at) = self.limit_restarts.iter().position(|x| *x == id) {
            self.limit_restarts.remove(at);
        }
        self.helper_rates.insert(id, self.helper_limits());
        let rate = self.helper_rate(id);
        self.helper_started.insert(id, rate);
        rate
    }

    /// Start a video item: yt-dlp (installed and verified) finds it, CDM's engine downloads its
    /// streams (#769).
    pub(super) fn start_video(&mut self, id: u64, show: bool) {
        // Its place first, looked at beside the window (`video_place`: its folder is read): the
        // start goes on when it comes (`apply_video_places`).
        if !self.video_places.take_placed(id) {
            if !self.video_places.waiting(id) {
                self.ask_video_place(id);
            }
            self.video_places.wait(id, show);
            return;
        }
        let tools = cdm_tools::tools_dir();
        // Tried again for a newer yt-dlp (#1544): that one, even while other downloads keep the
        // switch to it waiting.
        let retry = self.heal_retry.contains(&id);
        let tool = tools.as_deref().and_then(|d| {
            retry
                .then(|| cdm_tools::autoupdate::ready(d, cdm_tools::autoupdate::Tool::YtDlp))
                .flatten()
                .or_else(|| cdm_tools::installed(d))
        });
        let ffmpeg = tools.as_deref().and_then(cdm_tools::ffmpeg::installed);
        let rate = self.helper_starts(id);
        // The engine downloads the streams with what a file from the page gets (#769): Options'
        // connections, proxy and DNS, the limit for all downloads (shared with
        // every download, not a helper's share), the hosts' learned limits; the video's own
        // speed limit, else the Speed Limiter's for one file. `rate` is yt-dlp's when it
        // downloads the video itself.
        let one_file = self.helper_limits().0;
        let engine = self.items.iter().find(|i| i.id == id).map(|i| {
            let mut opts = self.request_parts(&i.url, None, &i.context).opts;
            opts.speed_limit = one_file;
            cdm_tools::streams::Engine {
                handle: self.rt.clone(),
                opts,
            }
        });
        let Some(item) = self.item(id) else { return };
        let Some(spec) = item.video.clone() else {
            return;
        };
        let Some(tool) = tool else {
            item.status = Status::Error;
            item.error = Some(
                "yt-dlp is not installed (Ctrl K, then Download video from a page, installs it)"
                    .into(),
            );
            self.dirty = true;
            return;
        };
        let folder = item.dest.parent().map(PathBuf::from).unwrap_or_default();
        let stem = item
            .dest
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "video".into());
        // Its folder was made as its place was looked at (`video_place`).
        // The quality menu's look-up, for this first run only, while it is fresh (a run started
        // again, or later than the menu keeps its look-ups, reads the page afresh).
        let preloaded = item
            .preloaded
            .take()
            .filter(|p| p.slot.born().elapsed() < crate::videolookup::TTL);
        let started = cdm_tools::video::VideoJob::start_with(
            &tool.exe,
            item.url.as_str(),
            &spec.selector,
            &folder,
            &stem,
            rate,
            ffmpeg.as_ref().map(|f| f.exe.as_path()),
            item.size,
            &crate::videodlg::from_item(item),
            &spec.subs,
            preloaded,
            engine,
            Some(mark_hook(&item.url, item.context.referer.as_deref())),
            spec.part,
        );
        match started {
            Ok(job) => {
                item.note(format!(
                    "Started with yt-dlp {version} ({format})",
                    version = tool.version,
                    format = spec.selector
                ));
                let url = item.url.clone();
                item.live = Some(Live::new(model::Job::Video { job, url }, item.downloaded));
                // This run's stream addresses are new ones (signed, they expire): the windows
                // show the page until the engine has the first (#795).
                item.file_url = None;
                item.status = Status::Downloading;
                item.error = None;
                item.last_try = Some(model::now_stamp());
            }
            Err(e) => {
                item.status = Status::Error;
                item.error = Some(match e {
                    // Its files would pass the path limits (#1102): said in the interface's
                    // language, with the video's path.
                    cdm_tools::proc::ProcError::PathTooLong(_) => {
                        crate::errors::describe(&cdm_engine::Error::PathTooLong(item.dest.clone()))
                    }
                    e => e.to_string(),
                });
            }
        }
        // The version it runs with, for a failure that means it is out of date (#1544).
        if self.items.iter().any(|i| i.id == id && i.live.is_some()) {
            self.started_with.insert(id, tool.version.clone());
        }
        self.dirty = true;
        if show {
            self.progress_window(id);
        }
    }
}

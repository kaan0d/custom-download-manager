//! What other programs ask: the command line, the browser's host, the automation API.

use super::*;

impl App {
    /// `/show <window>` (cdm_ipc::Command::show): open one of the windows by name, as its menu
    /// command does. Unknown names do nothing.
    pub(super) fn show_named(&mut self, name: &str, ctx: &egui::Context) {
        self.show_window(ctx);
        let first = self.items.first().map(|i| i.id);
        let (window, tab) = name.split_once(':').unwrap_or((name, ""));
        match window {
            // The running download of that file name stopped, as its own Pause does
            // (`pause:<file name>`; screenshots of a paused download beside running ones).
            "pause" => {
                if let Some(id) = self
                    .items
                    .iter()
                    .find(|i| i.live.is_some() && i.file_name.eq_ignore_ascii_case(tab))
                    .map(|i| i.id)
                {
                    self.stop_by_hand(id);
                }
            }
            // Off-screen test copies: a download's own speed limit, as its menu sets it
            // (`own-limit:<file name>=<KB/s>`, 0 for none); every running download's speed in the
            // log (`speeds`), to measure the limits; Resume all (`resume-all`).
            "own-limit" if crate::offscreen() => {
                let (name, kb) = tab.split_once('=').unwrap_or((tab, "0"));
                let rate = kb.parse::<u64>().ok().filter(|k| *k > 0).map(|k| k << 10);
                let ids: Vec<u64> = (self.items.iter())
                    .filter(|i| i.file_name.eq_ignore_ascii_case(name))
                    .map(|i| i.id)
                    .collect();
                tracing::info!("own limit: {name} {rate:?} ({} rows)", ids.len());
                self.set_own_limit(&ids, rate);
            }
            "resume-all" if crate::offscreen() => self.run(Cmd::ResumeAll, None, ctx),
            // Off-screen test copies: six downloads waiting in the queue (`queued-demo`), for a look
            // at the queue's frame.
            "queue-open" if crate::offscreen() => self.queue_open = true,
            // Off-screen test copies: one download that is not in the queue (`plain-demo`), and the
            // theme (`theme:<n>`, Options' order).
            "plain-demo" if crate::offscreen() => {
                let url = format!("http://127.0.0.1:9/files/plain-{}.zip", self.items.len());
                self.handle_command(
                    ipc::Command {
                        url: Some(url),
                        silent: true,
                        ..Default::default()
                    },
                    ctx,
                );
            }
            "theme" if crate::offscreen() => {
                if let Ok(n) = tab.parse() {
                    self.run(Cmd::Theme(n), None, ctx);
                }
            }
            "queued-demo" if crate::offscreen() => {
                for n in 1..=6 {
                    let url = format!("http://127.0.0.1:9/files/demo-{n}.zip");
                    self.handle_command(
                        ipc::Command {
                            url: Some(url),
                            later: true,
                            silent: true,
                            ..Default::default()
                        },
                        ctx,
                    );
                }
            }
            "speeds" if crate::offscreen() => {
                for i in &self.items {
                    let Some(l) = &i.live else { continue };
                    let snap = l.dl.snapshot();
                    tracing::info!(
                        "speed: {} {:.0} B/s, {} bytes, {} connections, limit {:?}",
                        i.file_name,
                        i.rate(),
                        snap.downloaded,
                        snap.connections.len(),
                        match &*l.dl {
                            model::Job::File(d) => d.speed_limit(),
                            _ => None,
                        }
                    );
                }
            }
            // The main window into the tray, as closing it does (tests and #72's measurements).
            "tray" => self.hide_to_tray(ctx),
            // Off-screen test copies: a click on the tray icon (its cards in the corner);
            // `tray-panel:idle` with every download stopped first (nothing running).
            "tray-panel" if crate::offscreen() => {
                if tab == "idle" {
                    let running: Vec<u64> = self
                        .items
                        .iter()
                        .filter(|i| i.live.is_some())
                        .map(|i| i.id)
                        .collect();
                    running.iter().for_each(|id| self.stop_by_hand(*id));
                }
                self.toggle_tray_cards(ctx);
            }
            // The main window minimized, not to the tray (tests of #162).
            "minimized" => ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true)),
            // The system's graphics API's device lost on purpose (Direct3D); CDM
            // starts again (renderer.rs).
            "renderer-lost" if crate::offscreen() => crate::renderer::test_device_lost(),
            "setup" | "helpers" => {
                let step = if window == "helpers" { "helpers" } else { tab };
                self.setup = crate::setup::Setup::new(crate::setup::Need::ALL).map(|s| {
                    match crate::setup::Step::named(step) {
                        Some(step) => s.at(step),
                        None => s,
                    }
                });
                self.setup_weighed = true;
            }
            // Add link, as its button: the Add download window.
            // `add-link:magnet` and `add-link:video` with that kind of address typed (screenshots).
            "add-link" => {
                self.run(Cmd::AddLink, None, ctx);
                let typed = match tab {
                    "magnet" => "magnet:?xt=urn:btih:c12fe1c06bba254a9dc9f519b335aa7c1367a88a",
                    "video" => "https://www.youtube.com/watch?v=aqz-KE-bpKQ",
                    "file" => "https://example.com/files/sample.zip",
                    _ => "",
                };
                if let Some(add) = &mut self.add
                    && !typed.is_empty()
                {
                    add.type_url(typed);
                }
            }
            // The Bulk add window with two links typed.
            "bulk-add" => self.open_bulk(
                "https://example.com/files/a.zip
https://example.com/files/b.zip
"
                .into(),
            ),
            // Add torrent with its magnet box empty, as the toolbar's Add magnet link opens it.
            "add-magnet" => self.run(Cmd::AddMagnet, None, ctx),
            // Off-screen test copies: Downloads complete's summary of the list's finished and
            // failed downloads, as a batch's group shows it (#2008's shots of its failed lines).
            // The corner panel's card of the list's first finished download (shots and checks).
            "complete" => {
                if let Some(i) = self.items.iter().find(|i| i.status == Status::Complete) {
                    self.corner.finished(i.id, 0, self.settings.notify_secs);
                }
            }
            // The first download's: Add trackers (a torrent), its right-click menu.
            "add-trackers" if first.is_some() => self.run(Cmd::TorrentAddTrackers, first, ctx),
            // Off-screen test copies: the windows that need a failing server or a queue's end.
            "cert" if crate::offscreen() => {
                let info = cdm_engine::CertInfo {
                    host: "files.example.org".into(),
                    port: 443,
                    sha256: "ab12".repeat(16),
                    problem: cdm_engine::CertProblem::Untrusted,
                    expired_since: None,
                    self_signed: true,
                    issuer: Some("files.example.org".into()),
                    subject_cn: Some("files.example.org".into()),
                    san: vec!["files.example.org".into()],
                    not_before: Some("2026-01-01".into()),
                    not_after: Some("2027-01-01".into()),
                };
                let id = self.items.first().map_or(0, |i| i.id);
                self.cert_asks
                    .push_back((id, info, "The certificate is signed by itself".into()));
            }
            "turn-off" if crate::offscreen() => {
                self.turn_off = Some(dialogs::TurnOffCountdown::new(
                    crate::queue::TurnOff::ShutDown,
                ));
            }
            "queue-custom" => self.run(Cmd::QueueInCustom, None, ctx),
            "own-limit-custom" if first.is_some() => self.run(Cmd::OwnLimitCustom, first, ctx),
            // The first download's own window.
            "details" if first.is_some() => self.run(Cmd::Details, first, ctx),
            // The first download's Torrent → Files... (a torrent).
            "torrent-files" if first.is_some() => self.run(Cmd::TorrentFiles, first, ctx),
            // The menu bar's menus: `menu:file`, `menu:tasks`, `menu:options`, `menu:help`;
            // `menu:tasks-end` and `menu:options-theme` with their submenu open.
            "menu"
                if matches!(
                    tab,
                    "file" | "tasks" | "tasks-end" | "options" | "options-theme" | "help"
                ) =>
            {
                let (bar, sub) = match tab {
                    "file" => (0, None),
                    "tasks" => (1, None),
                    "tasks-end" => (1, Some("When all downloads finish")),
                    "options" => (2, None),
                    "options-theme" => (2, Some("Theme")),
                    _ => (3, None),
                };
                self.open_popup(Popup::Bar(bar), Pos2::new(40.0 + 56.0 * bar as f32, 38.0));
                if let Some(i) = sub.and_then(|want| {
                    self.bar_entries(bar)
                        .iter()
                        .position(|e| matches!(e, MenuEntry::Sub(name, ..) if *name == want))
                }) {
                    chrome::open_sub_at(ctx, &format!("popup-{}", self.popup_serial), i);
                }
            }
            // `menu:row` the first download's menu; `menu:torrent`, `menu:speed` with that
            // submenu open. A
            // number (menu:3) is the menu bar's, below, with downloads in the list or not.
            "menu" if first.is_some() && !tab.starts_with(|c: char| c.is_ascii_digit()) => {
                if let Some(id) = first {
                    self.selection.set(id);
                }
                self.open_popup(Popup::Item(first), Pos2::new(240.0, 150.0));
                let wanted = if tab == "speed" {
                    "Speed limit"
                } else {
                    "Torrent"
                };
                let sub = self
                    .item_entries(first)
                    .iter()
                    .position(|e| matches!(e, MenuEntry::Sub(name, ..) if *name == wanted));
                if let (Some(i), "torrent" | "sendto" | "speed") = (sub, tab) {
                    let id = format!("popup-{}", self.popup_serial);
                    chrome::open_sub_at(ctx, &id, i);
                }
            }
            // The list's selection (checks of what depends on it, screenshots): `select:3` the
            // third download shown, `select:all`, `select:none`.
            "select" => {
                let shown = self.shown_ids();
                match tab {
                    "all" => self.run(Cmd::SelectAll, None, ctx),
                    "none" => self.selection.retain(&Vec::new()),
                    n => {
                        if let Some(id) = n
                            .parse::<usize>()
                            .ok()
                            .and_then(|n| shown.get(n.checked_sub(1)?).copied())
                        {
                            self.selection.set(id);
                        }
                    }
                }
            }
            // The list's type filter: `type:video` (a name of `fileicons::FILE_TYPES`), else
            // every type.
            "type" => {
                self.file_type = crate::fileicons::FILE_TYPES
                    .iter()
                    .position(|t| t.eq_ignore_ascii_case(tab))
                    .unwrap_or(0);
            }
            "video-page" => self.run(Cmd::VideoPage, None, ctx),
            // Download video from a page → Helpers... (#51).
            "video-helpers" => {
                self.run(Cmd::VideoPage, None, ctx);
                if let Some(v) = &mut self.video_dlg {
                    v.open_helpers();
                }
            }
            // Download video from a page with a sample video's subtitles (#68).
            // `video-subs:flac`: with that choice picked (screenshots of the lower choices).
            "video-subs" => {
                self.run(Cmd::VideoPage, None, ctx);
                if let Some(v) = &mut self.video_dlg {
                    v.show_sample();
                    if !tab.is_empty() {
                        v.pick(tab);
                    }
                }
            }
            // Download video's Part (#1662), on the sample video: `video-part` a quick cut from
            // 1:30 to 4:10, `video-part:exact` an exact one, `video-part:audio` of the sound alone,
            // `video-part:backwards` times that can't be (To before From).
            "video-part" => {
                self.run(Cmd::VideoPage, None, ctx);
                if let Some(v) = &mut self.video_dlg {
                    v.show_sample();
                    if tab == "audio" {
                        v.pick("audio only, original m4a");
                    }
                    match tab {
                        "backwards" => v.show_part("4:10", "1:30", false),
                        "exact" => v.show_part("1:30", "4:10", true),
                        _ => v.show_part("1:30", "4:10", false),
                    }
                }
            }
            // A sample video whose sound comes in four languages (#1961): `video-dubbed:de` with
            // that language chosen, `video-dubbed:de:audio only, original m4a` and a choice.
            "video-dubbed" => {
                self.run(Cmd::VideoPage, None, ctx);
                if let Some(v) = &mut self.video_dlg {
                    v.show_sample_dubbed();
                    let (lang, choice) = tab.split_once(':').unwrap_or((tab, ""));
                    if !lang.is_empty() {
                        v.pick_sound(lang);
                    }
                    if !choice.is_empty() {
                        v.pick(choice);
                    }
                }
            }
            // A page whose videos need ffmpeg (#351): without it the list has only the sound.
            // `video-adaptive:runtime`: yt-dlp said it had no JavaScript runtime (#852).
            "video-adaptive" => {
                self.run(Cmd::VideoPage, None, ctx);
                if let Some(v) = &mut self.video_dlg {
                    v.show_sample_adaptive(tab == "runtime");
                }
            }
            // The quality sheet over Download video's page: the sample video's
            // qualities, `video-qualities:loading` while the look-up waits (its skeleton).
            "video-qualities" => {
                self.run(Cmd::VideoPage, None, ctx);
                if let Some(v) = &mut self.video_dlg {
                    v.show_qualities(tab == "loading");
                }
            }
            // A sample playlist (#69), its quality by its place in the list: `video-playlist:8`.
            "video-playlist" => {
                self.run(Cmd::VideoPage, None, ctx);
                if let Some(v) = &mut self.video_dlg {
                    v.show_sample_list(tab);
                }
            }
            "existing-files" => {
                // In General's folder (a test's own, set in its data folder), not the system's
                // Downloads, whose path names the user.
                let dir = self
                    .settings
                    .save_dir(&self.downloads)
                    .join("Big Buck Bunny");
                self.shown_existing = Some(crate::dialogs::ExistingFiles::new(&[
                    dir.join("big_buck_bunny_1080p.mkv"),
                    dir.join("subtitles.srt"),
                    dir.join("poster.jpg"),
                ]));
            }
            // As the right-click menu's item: its menu closes (a dialog starts once every menu
            // is closed, #615; `/show context:all` left it open, and Move/Rename waited for it).
            "move-rename" => {
                self.popup = None;
                // No download named: the selection's.
                let target = None;
                self.run(Cmd::MoveRename, target, ctx);
            }
            // The Help menu's windows, for screenshots (#192). updates
            // asks GitHub, as Help → Check for updates does.
            "delete" if first.is_some() => self.run(Cmd::Remove, first, ctx),
            // Remove with files on every download (screenshots: the finished files it counts).
            "delete-files" => {
                let all = self.items.iter().map(|i| i.id).collect();
                self.ask_delete(all, true);
            }
            // Off-screen test copies: the .torrent file at `torrent-add:<path>` added, stopped, in
            // the Save to folder (a torrent for checks of its window, no network).
            "torrent-add" if crate::offscreen() => {
                let meta = std::fs::read(tab).ok().and_then(|bytes| {
                    let src = cdm_torrent::Source::File(bytes);
                    let wait = Duration::from_secs(5);
                    let (host, known) = (self.torrent_host.clone(), self.session_hashes());
                    self.rt.block_on(async move {
                        host.session(known)
                            .await
                            .ok()?
                            .metadata(&src, wait, None)
                            .await
                            .ok()
                    })
                });
                tracing::info!("torrent-add: metadata {}", meta.is_some());
                if let Some(meta) = meta {
                    self.add_torrent(crate::torrentdlg::TorrentAdd {
                        existing: Vec::new(),
                        meta,
                        dir: self.settings.save_dir(&self.downloads),
                        create_subfolder: true,
                        files: None,
                        start_now: false,
                        from_magnet: false,
                        in_order: false,
                    });
                }
            }
            // The same, asked first: a card in the corner.
            "redownload-ask" if first.is_some() => self.run(Cmd::Redownload, first, ctx),
            "note-ask" => {
                self.corner.note(
                    "Download again",
                    "Download \"Sample file.zip\" again from the start? A finished file is replaced when the new download completes.".to_owned(),
                    vec!["Download again", "Cancel"],
                    crate::corner::NoteTag::Redownload(0),
                    30,
                );
            }
            // Off-screen test copies: each kind of corner card (screenshots).
            "card" if crate::offscreen() => match tab {
                "setup" => self.setup_card(),
                "extension" => self.extension_card(),
                "update" => self.update_card("9.9.9", true),
                "update-page" => self.update_card("9.9.9", false),
                "idle" | "running" => self.toggle_tray_cards(ctx),
                _ => {}
            },
            // What the app tells, in a card in the corner (screenshots).
            "note" => {
                self.notice = Some((
                    "Custom Download Manager",
                    "Cannot move \"Sample file.zip\": another program is using it. It stays where it is.".to_owned(),
                ));
            }
            // Redownload of the first download, its question answered Yes (checks of a slow disk:
            // the window never waits for its old files to go).
            "redownload" => {
                if let Some(id) = first {
                    self.redownload(id);
                }
            }
            // Every download selected and the right-click menu open on them (Move/Rename, #333).
            // The list's right-click menu on blank space (#926), for screenshots.
            "context" if tab == "blank" => {
                self.open_popup(Popup::Item(None), egui::pos2(360.0, 220.0));
            }
            "context" if tab == "all" => {
                self.run(Cmd::SelectAll, None, ctx);
                if let Some(id) = self.shown_ids().first().copied() {
                    self.open_popup(Popup::Item(Some(id)), egui::pos2(360.0, 220.0));
                }
            }
            // `options`, `options:<tab>`, and `options:test` (Test browser integration over it).
            "options" => {
                self.run(Cmd::Options, None, ctx);
                if let Some(o) = &mut self.options {
                    o.on_tab(tab);
                }
                if tab == "test" {
                    self.options = self.options.take().map(|o| o.with_tester());
                }
                self.raise_options = true;
            }
            _ => {}
        }
    }

    /// A command from the command line, a second launch, or the browser (ipc.rs).
    pub(crate) fn handle_command(&mut self, cmd: ipc::Command, ctx: &egui::Context) {
        if cmd.exit {
            self.run(Cmd::Exit, None, ctx);
            return;
        }
        // A switch or the size box of the extension's popup: saved, no window.
        if cmd.browser_below.is_some() || cmd.take_downloads.is_some() || cmd.video_panel.is_some()
        {
            let s = &mut self.settings;
            s.browser_below = cmd.browser_below.unwrap_or(s.browser_below);
            s.advanced_integration = cmd.take_downloads.unwrap_or(s.advanced_integration);
            s.video_panel = cmd.video_panel.unwrap_or(s.video_panel);
            self.dirty = true;
            return;
        }
        // The startup entry's (#226) or browser host's (#1333): this start began in the tray
        // (lib.rs), or CDM already ran; either way the window stays where it is.
        if cmd.startup || cmd.hidden {
            return;
        }
        if let Some(name) = cmd.show.as_deref() {
            self.show_window(ctx);
            self.show_named(name, ctx);
            return;
        }
        // The download button over a Google Drive file's player: the file itself, as it was
        // uploaded (segmented and resumable), not the player's re-encoded streams (#34).
        let mut cmd = cmd;
        link_to_video_page(&mut cmd);
        if let Some(file) = drive_file_behind_player(&cmd) {
            cmd.video_page = None;
            cmd.url = Some(file);
            // Drive names its file itself; its page's title ("… - Google Drive") doesn't.
            cmd.video_title = None;
        }
        // The button over a video that plays a plain file (#703): downloaded as any file, at
        // once and without a window (its page the referrer), as a browser download's Download would.
        if cmd.video_direct
            && let Some(file) = cmd.video_page.take()
        {
            cmd.url = Some(file);
            cmd.silent = true;
        }
        // The browser's download button over a video: the Download video window, looking the
        // page up at once. The main window stays where it is (hidden, minimized): only the
        // dialog opens, as its window is its own.
        if let Some(page) = cmd.video_page.as_deref() {
            self.show_for_dialog(ctx);
            // Its menu's "Download a part from here..." (#1662): Part ticked, From there.
            if let Some(from) = cmd.video_part_from {
                tracing::info!("browser integration: Download video, a part from {from} s");
            }
            let page = page.to_owned();
            self.video_dlg = Some(self.video_dialog(Some((&page, cmd))));
            return;
        }
        // Its menu: never on this site.
        if let Some(host) = cmd.panel_hide_site.as_deref() {
            self.settings.video_panel_sites =
                cdm_ipc::capture::add_site(&self.settings.video_panel_sites, host);
            self.dirty = true;
            return;
        }
        // Its "Turn on": on this site again.
        if let Some(host) = cmd.panel_show_site.as_deref() {
            self.settings.video_panel_sites =
                cdm_ipc::capture::remove_site(&self.settings.video_panel_sites, host);
            self.dirty = true;
            return;
        }
        // Its "Show" after a download was added: the main window, that download selected.
        if let Some(address) = cmd.show_download.as_deref() {
            self.show_window(ctx);
            self.select_download_of(address);
            return;
        }
        if cmd.start_queue {
            self.start_queue(0);
        }
        // A magnet link or a .torrent file (browser, command line, file association): Add
        // torrent shows what it holds.
        if let Some(m) = cmd
            .url
            .as_deref()
            .filter(|u| cdm_torrent::Source::magnet(u).is_some() || torrent_file_path(u))
        {
            let m = m.trim().to_owned();
            self.show_for_dialog(ctx);
            self.open_torrent_dialog(Some(m), ctx);
            return;
        }
        let url = cmd
            .url
            .as_deref()
            .and_then(|u| url::Url::parse(u.trim()).ok())
            .filter(cdm_engine::supported);
        let Some(url) = url else {
            if !cmd.start_queue {
                // A plain second launch brings the window to the front, as IDM does.
                self.show_window(ctx);
            }
            return;
        };
        // A .torrent on the web (#39; the browser's download of one): Add torrent fetches it with
        // the browser's request (its cookies) and shows what it holds. Silent (`/n`, a script's
        // command line) asks nothing: the .torrent itself is downloaded, as any file.
        let final_url = cmd
            .final_url
            .as_deref()
            .and_then(|u| url::Url::parse(u).ok());
        let torrent = |u: &url::Url| {
            crate::torrents::is_torrent_url(u, cmd.name.as_deref(), cmd.mime.as_deref())
        };
        if !cmd.silent && (torrent(&url) || final_url.as_ref().is_some_and(torrent)) {
            let parts = self.request_parts(&url, None, &cmd);
            self.show_for_dialog(ctx);
            self.open_torrent_dialog_with(
                Some(url.to_string()),
                Some(crate::torrents::Remote { url, parts }),
                ctx,
            );
            return;
        }
        // A fresh address for a download waiting for one (its link expired): that download goes
        // on from it, rather than a second row starting over.
        if self.take_fresh_address(&url, &cmd) {
            return;
        }
        if !self.duplicate_gate(&url, captured_name(&cmd), || {
            Pending::Command(Box::new(cmd.clone()))
        }) {
            return;
        }
        // Options → Downloads → "Start downloads immediately" on: start (or only queue) at
        // once. Off: a corner card asks first.
        if cmd.later || cmd.silent || !self.settings.show_start_dialog {
            let later = cmd.later;
            self.add_from_command(url, cmd, later);
        } else {
            self.corner.offer(
                url,
                cmd,
                self.settings.notify_mode,
                self.settings.notify_secs,
            );
        }
    }

    /// A download of `url` from a command (the browser's, the automation API's): in its
    /// folder under its name as given (numbered on as it starts if it is taken then, #743: no
    /// disk here), started now or, with `later`, queued.
    pub(super) fn add_from_command(&mut self, url: url::Url, cmd: ipc::Command, later: bool) {
        let guessed = cmd.name.is_none();
        let name = cmd
            .name
            .clone()
            .unwrap_or_else(|| crate::model::browser_guess(&url, &cmd));
        let name = cdm_engine::naming::sanitize(&name);
        // The automation API's `queue` (by name), when given.
        let queue = cmd
            .queue
            .as_deref()
            .and_then(|n| self.queues.iter().position(|q| q.name == n))
            .unwrap_or(0);
        let dir = cmd
            .dir
            .clone()
            .map(PathBuf::from)
            .unwrap_or_else(|| self.settings.save_dir(&self.downloads));
        let dest = cdm_engine::naming::guess(&dir, &name);
        let source = if cmd.referer.is_some() || cmd.cookies.is_some() {
            "from the browser"
        } else {
            "from the command line"
        };
        let size = cmd.size;
        // A queued download with only its address's guess for a name asks its server now: the
        // list shows the real name and size before it ever starts.
        let lookup = (later && guessed).then(|| self.request_parts(&url, None, &cmd));
        let asked = url.clone();
        let id = self.push_item(url, dest, String::new(), size, None, cmd, source);
        if let Some(parts) = lookup {
            self.look_up(id, asked, parts);
        }
        self.name_guessed(id, guessed);
        self.number_at_start(id);
        self.selection.set(id);
        if later {
            self.queues[queue].items.push(id);
            self.dirty = true;
        } else {
            self.start(id, true);
        }
    }

    /// Download `id`'s name and size asked of its server, a few at a time (`poll_lookups` takes
    /// the answer); a server that doesn't answer leaves the guess.
    fn look_up(&self, id: u64, url: url::Url, parts: RequestParts) {
        let (tx, slots) = (self.name_asks.0.clone(), self.lookup_slots.clone());
        self.rt.spawn(async move {
            let Ok(_slot) = slots.acquire().await else {
                return;
            };
            if let Ok(info) = cdm_engine::probe(url, parts.headers, &parts.opts).await {
                let _ = tx.send((id, info));
            }
        });
    }

    /// The names and sizes the servers gave queued downloads: a download still queued under its
    /// guess takes them (one started meanwhile gets its own from its run).
    pub(super) fn poll_lookups(&mut self) {
        while let Ok((id, info)) = self.name_asks.1.try_recv() {
            let Some(item) = self.items.iter_mut().find(|i| i.id == id) else {
                continue;
            };
            if item.status != Status::Queued || !item.name_from_url || item.live.is_some() {
                continue;
            }
            let name = cdm_engine::naming::sanitize(&info.file_name);
            if let (false, Some(dir)) = (name.is_empty(), item.dest.parent()) {
                item.dest = cdm_engine::naming::guess(dir, &name);
                item.file_name = item
                    .dest
                    .file_name()
                    .map_or(name, |n| n.to_string_lossy().into_owned());
            }
            item.size = item.size.or(info.size);
            self.dirty = true;
        }
    }

    /// The headers and options `url`'s requests go with: the download's own `login`, else an
    /// FTP address's own (its resume state keeps the address without the password); the
    /// browser's Referer, Cookie, User-Agent and form (`context`).
    pub fn request_parts(
        &self,
        url: &url::Url,
        login: Option<&(String, String)>,
        context: &ipc::Command,
    ) -> RequestParts {
        let url_login = cdm_engine::ftp::is_ftp(url)
            .then(|| url_login(url))
            .flatten();
        let login = login.or(url_login.as_ref());
        let mut headers = auth_headers(login);
        let post_type = context.post.as_ref().and(context.post_type.as_ref());
        let referer = context
            .referer
            .as_deref()
            .and_then(|r| sent_referrer(url, r));
        for (name, v) in [
            (reqwest::header::REFERER, &referer),
            // A video's file or stream, with the Origin its page's player sent (#900).
            (reqwest::header::ORIGIN, &context.origin),
            (reqwest::header::COOKIE, &context.cookies),
            (reqwest::header::CONTENT_TYPE, &post_type.cloned()),
        ] {
            if let Some(v) = v.as_deref().and_then(|v| HeaderValue::from_str(v).ok()) {
                headers.insert(name, v);
            }
        }
        let opts = Options {
            global: Some(self.global.clone()),
            max_connections: self
                .settings
                .connections
                .clamp(1, cdm_engine::download::MAX_CONNECTIONS),
            host_limits: Some(self.host_limits.clone()),
            // The browser's own User-Agent when it handed the download over, else the automatic
            // one (the default browser's, #668).
            user_agent: context
                .user_agent
                .clone()
                .unwrap_or_else(cdm_engine::agent::automatic),
            automatic_agent: context.user_agent.is_none(),
            // A browser's User-Agent (handed over, or the automatic one) may be refused on this
            // connection (#372): CDM's former one (Internet Explorer 11's, which such bot checks
            // let through) is tried once then.
            agent_fallback: Some(cdm_engine::agent::IE11_USER_AGENT.to_owned()),
            // A site whose bot check refuses the browser's User-Agent and the browser-like
            // connection too (#1422, SourceForge's): asked once more under CDM's own name.
            own_agent: Some(cdm_engine::agent::OWN_USER_AGENT.to_owned()),
            // Where the browser's own download of it ended: asked when the link itself is
            // refused (#630, a one-time or session-bound token the browser already used).
            browser_final: context
                .final_url
                .as_deref()
                .and_then(|u| url::Url::parse(u).ok())
                .filter(|f| f != url && cdm_engine::supported(f)),
            post: context.post.clone().map(|body| body.into_bytes().into()),
            on_file_created: Some(mark_hook(url, context.referer.as_deref())),
            // The browser's own download's type: a web page instead is an error (#533).
            expected_type: context.mime.clone(),
            // And the size it announced: larger than any waiting page, a page in its place is
            // the site's (#701).
            expected_size: context.size,
            // The page a media file was played on (#800): a file whose address names nothing
            // (a script, a bare id) is named by its title when the engine names it.
            page_title: context.video_title.clone(),
            // The page it was started from (#607): a site whose links expire gives a fresh one
            // there (Rapidgator's file page, `cdm_engine` `sites::origin`).
            page: context
                .page_url
                .as_deref()
                .and_then(|p| url::Url::parse(p).ok()),
            allowed_certs: self.settings.allowed_certs.clone(),
            // The browser's cookies for each host the download goes through (#1540): the
            // address's, its redirects', where they ended; each to its own hosts only.
            cookie_jar: browser_jar(&context.cookie_jar),
            ..Options::default()
        };
        RequestParts { headers, opts }
    }

    /// The automation API's answer (a JSON line, shaped by `ipc::api`): `api` turns it on or
    /// off; `query: "list"` gives every download and the total speed, `action` acts on
    /// downloads ([`App::act`]) — only while it is on.
    pub(super) fn answer(&mut self, cmd: &ipc::Command, ctx: &egui::Context) -> String {
        use ipc::api::{ApiAnswer, ErrorAnswer, ListAnswer, line};
        // The browser's quality menu (its native host asks): whatever the automation API's
        // switch.
        if cmd.video_lookup.is_some() || cmd.video_poll.is_some() || cmd.video_pick.is_some() {
            return line(&self.quality_menu(cmd));
        }
        // The browser popup's list and its buttons (#1496, its native host asks): whatever the
        // automation API's switch.
        if let Some(ask) = &cmd.recent {
            return line(&self.recent_answer(ask));
        }
        if let Some(act) = &cmd.recent_act {
            return line(&self.recent_act(act));
        }
        if let Some(on) = cmd.api {
            self.settings.automation_api = on;
            self.dirty = true;
            return line(&ApiAnswer { api: on });
        }
        // An add carrying the checksum its finished file must have (the command line's
        // `--checksum`): read before the automation API's switch, as an add itself is — the
        // command line's `/d` adds with the switch off. One that can't be read is answered
        // (`bad-request`) instead of being dropped; a readable one goes on with the add.
        if cmd.url.is_some() && cmd.checksum.is_some() {
            return self.answer_add(cmd, ctx);
        }
        if cmd.api.is_none() && !self.settings.automation_api {
            return line(&ErrorAnswer {
                error: "the automation API is off (customdownloadmanager-cli api on)".into(),
                code: Some(ipc::api::API_OFF.into()),
            });
        }
        if let Some(action @ ("start_queue" | "stop_queue")) = cmd.action.as_deref() {
            let at = match cmd.queue.as_deref() {
                Some(n) => self.queues.iter().position(|q| q.name == n),
                None => (!self.queues.is_empty()).then_some(0),
            };
            let Some(q) = at else {
                return line(&ErrorAnswer {
                    error: "no such queue".into(),
                    code: Some("unknown-queue".into()),
                });
            };
            if action == "start_queue" {
                self.start_queue(q);
            } else {
                self.stop_queue(q);
            }
            self.dirty = true;
            return line(&ipc::api::ActAnswer::default());
        }
        if let Some(action) = cmd.action.as_deref() {
            return match self.act(action, &cmd.ids) {
                Ok(done) => line(&done),
                Err(e) => line(&e),
            };
        }
        match cmd.query.as_deref() {
            Some("list") => {
                let downloads = self
                    .items
                    .iter()
                    .map(|i| crate::recent::info(i, self.on_disk.last(&i.dest)))
                    .collect();
                let speed: f64 = self
                    .items
                    .iter()
                    .filter(|i| i.live.is_some())
                    .map(|i| i.rate())
                    .sum();
                let queues = self
                    .queues
                    .iter()
                    .map(|q| ipc::api::QueueInfo {
                        name: q.name.clone(),
                        running: q.running,
                        ids: q.items.clone(),
                    })
                    .collect();
                line(&ListAnswer {
                    downloads,
                    speed: speed as u64,
                    queues,
                    free: self.free_space(),
                })
            }
            other => line(&ErrorAnswer {
                error: format!("unknown query {other:?}"),
                code: None,
            }),
        }
    }

    /// The browser popup's list (#1496): the newest downloads for its search and filter, whether
    /// the finished ones answered still have their file (looked at off this thread, a few
    /// seconds old at most: [`crate::recent::OnDisk`]), and the system's icons of their types
    /// the popup lacks (looked up off this thread too: one missing now comes with a later
    /// answer). Within a native message's room ([`ipc::api::RECENT_BUDGET`]).
    pub(super) fn recent_answer(&mut self, ask: &ipc::RecentAsk) -> ipc::api::RecentAnswer {
        let rows = self
            .items
            .iter()
            .map(|i| ipc::api::DownloadInfo {
                icon: Some(crate::recent::icon_key(i)),
                ..crate::recent::info(i, None)
            })
            .collect();
        let speed: f64 = self
            .items
            .iter()
            .filter(|i| i.live.is_some())
            .map(|i| i.rate())
            .sum();
        let mut answer = ipc::api::RecentAnswer::of(rows, ask, speed as u64);
        let finished: Vec<(usize, PathBuf)> = answer
            .downloads
            .iter()
            .enumerate()
            .filter(|(_, d)| d.status == "Complete")
            .filter_map(|(at, d)| {
                let i = self.items.iter().find(|i| i.id == d.id)?;
                Some((at, i.dest.clone()))
            })
            .collect();
        let paths: Vec<&std::path::Path> = finished.iter().map(|(_, p)| p.as_path()).collect();
        let seen = self.on_disk.there_all(&paths, &self.rt);
        for ((at, _), there) in finished.iter().zip(seen) {
            answer.downloads[*at].exists = there;
        }
        let px = ask.px.clamp(16, 64);
        let keys: std::collections::BTreeSet<String> = answer
            .downloads
            .iter()
            .filter_map(|d| d.icon.clone())
            .filter(|k| !ask.have.contains(k))
            .collect();
        for key in keys {
            let what = crate::recent::icon_what(&key);
            if let Some(url) = crate::fileicons::data_url(&what, px) {
                answer.icons.insert(key, url);
            }
        }
        answer.share = crate::fileclip::CAN_SHARE;
        answer.fit(ipc::api::RECENT_BUDGET);
        answer
    }

    /// One of the browser popup's buttons on a download (#1496). Opening the file, its folder,
    /// the share sheet and a download started again pass on the right to come to the front
    /// that the browser's native host gave CDM, so what opens isn't left behind the browser.
    pub(super) fn recent_act(&mut self, a: &ipc::RecentAct) -> ipc::api::RecentActAnswer {
        use crate::fileclip::Refused;
        use ipc::api::{RecentActAnswer as Answer, recent_why as why};
        if a.act == "clear-done" {
            // Every finished download off the list, their files kept (as Remove).
            let ids: Vec<u64> = self
                .items
                .iter()
                .filter(|i| i.status == Status::Complete && i.live.is_none())
                .map(|i| i.id)
                .collect();
            return match self.act("remove", &ids) {
                Ok(_) => Answer::done(),
                Err(_) => Answer::not(why::FAILED),
            };
        }
        let Some(item) = self.items.iter().find(|i| i.id == a.id) else {
            return Answer::not(why::GONE);
        };
        let (dest, moved_away) = (item.dest.clone(), item.moved_away);
        let (complete, live) = (item.status == Status::Complete, item.live.is_some());
        // As last seen (the popup asked a moment ago); looked at now if never.
        let missing = || match self.on_disk.last(&dest) {
            Some(there) => !there,
            None => !dest.exists(),
        };
        let handed = |done: Result<(), Refused>| match done {
            Ok(()) => Answer::done(),
            Err(Refused::Unsupported) => Answer::not(why::UNSUPPORTED),
            Err(Refused::Failed(_)) => Answer::not(why::FAILED),
        };
        match a.act.as_str() {
            "open" | "copy-file" | "share" if !complete => Answer::not(why::CANT),
            "share" if !crate::fileclip::CAN_SHARE => Answer::not(why::UNSUPPORTED),
            "open" | "copy-file" | "share" if missing() => Answer::not(why::MISSING),
            // An off-screen run (the tests) opens nothing on the person's screen: it logs.
            "open" | "folder" if crate::offscreen() => {
                tracing::info!("{} (off-screen, not opened): {}", a.act, dest.display());
                Answer::done()
            }
            "open" => {
                crate::recent::pass_foreground();
                crate::dialogs::open_download_in_front(&dest, moved_away);
                Answer::done()
            }
            "folder" => {
                crate::recent::pass_foreground();
                crate::dialogs::show_download_in_folder(&dest, moved_away);
                Answer::done()
            }
            "copy-file" => handed(crate::fileclip::copy_file(&dest)),
            "share" => {
                crate::recent::pass_foreground();
                handed(crate::fileclip::share(&dest))
            }
            "redownload" if live => Answer::not(why::RUNNING),
            "redownload" if !self.can_redownload(a.id) => Answer::not(why::CANT),
            "redownload" => {
                crate::recent::pass_foreground();
                self.redownload(a.id);
                Answer::done()
            }
            act @ ("pause" | "resume" | "remove" | "delete") => {
                let action = if act == "resume" { "start" } else { act };
                match self.act(action, &[a.id]) {
                    Ok(r) if r.done.contains(&a.id) => Answer::done(),
                    Ok(r) => match r.skipped.first().map(|s| s.why.as_str()) {
                        Some("no such download") => Answer::not(why::GONE),
                        Some(w) if w.starts_with("running") => Answer::not(why::RUNNING),
                        _ => Answer::not(why::CANT),
                    },
                    Err(_) => Answer::not(why::UNKNOWN),
                }
            }
            _ => Answer::not(why::UNKNOWN),
        }
    }

    /// Free space where downloads go (General's folder), looked up off this thread at most every
    /// 10 s (a network share can be slow to answer).
    pub(super) fn free_space(&mut self) -> Option<u64> {
        let (checked, free) = *self.free_space.lock().unwrap();
        if checked.is_none_or(|t| t.elapsed() >= Duration::from_secs(10)) {
            self.free_space.lock().unwrap().0 = Some(Instant::now());
            let dir = self.settings.save_dir(&self.downloads);
            let slot = self.free_space.clone();
            self.rt.spawn_blocking(move || {
                // The folder may not exist yet: its nearest existing parent's volume.
                let at = dir
                    .ancestors()
                    .find(|d| d.is_dir())
                    .map(std::path::Path::to_owned);
                let free = at
                    .and_then(|d| cdm_engine::disk::volume_of(&d))
                    .map(|v| v.free);
                slot.lock().unwrap().1 = free;
            });
        }
        free
    }

    /// An add carrying the checksum its finished file must have (the command line's
    /// `--checksum`): [`add_checksum`] reads it before anything is added, so one the app can't
    /// read fails the request (`bad-request`) instead of being dropped; a readable one goes on
    /// with the add, kept on the download ([`Item::checksum`]).
    pub(super) fn answer_add(&mut self, cmd: &ipc::Command, ctx: &egui::Context) -> String {
        use ipc::api::{AddAnswer, ErrorAnswer, line};
        if let Err((code, error)) = add_checksum(cmd) {
            return line(&ErrorAnswer {
                error: error.into(),
                code: Some(code.into()),
            });
        }
        self.handle_command(cmd.clone(), ctx);
        line(&AddAnswer::default())
    }

    /// The automation API's actions on downloads by id: pause one running, start one stopped,
    /// queued or failed, remove one (its file kept) or delete it with its file; one that runs
    /// is paused first by the caller.
    pub(super) fn act(
        &mut self,
        action: &str,
        ids: &[u64],
    ) -> Result<ipc::api::ActAnswer, ipc::api::ErrorAnswer> {
        if !matches!(action, "pause" | "start" | "remove" | "delete") {
            return Err(ipc::api::ErrorAnswer {
                error: format!("unknown action {action:?}"),
                code: None,
            });
        }
        let mut answer = ipc::api::ActAnswer::default();
        // The deleted ones' files, together beside the window (#1170).
        let mut doomed = Vec::new();
        for &id in ids {
            let busy = self
                .items
                .iter()
                .find(|i| i.id == id)
                .and_then(|i| i.torrent.as_ref())
                .is_some_and(|t| self.torrent_host.busy(&t.hash));
            let Some(item) = self.item(id) else {
                answer.skipped.push(ipc::api::Skipped {
                    id,
                    why: "no such download".into(),
                });
                continue;
            };
            let running = item.live.is_some();
            let startable = running || item.can_start();
            let why = match action {
                "start" | "remove" | "delete" if busy => Some("busy"),
                "pause" if !running => Some("not running"),
                "pause" => {
                    self.stop_by_hand(id);
                    None
                }
                "start" if running => Some("already running"),
                "start" if !startable => Some("complete"),
                "start" => {
                    self.start(id, false);
                    None
                }
                _ if running => Some("running: pause it first"),
                _ => {
                    doomed.extend(self.take_off_list(id, action == "delete"));
                    None
                }
            };
            match why {
                Some(why) => answer.skipped.push(ipc::api::Skipped {
                    id,
                    why: why.into(),
                }),
                None => answer.done.push(id),
            }
        }
        self.deleter.delete(doomed);
        Ok(answer)
    }

    /// Options → OK: keep the new settings and act on what changed.
    pub(super) fn apply_options(&mut self, new: Settings) {
        // Portable mode writes nothing outside its folder (the option is off there).
        if new.launch_on_startup != self.settings.launch_on_startup
            && cdm_ipc::portable_dir().is_none()
        {
            crate::win32::set_run_at_startup(new.launch_on_startup);
        }
        let theme = new.always_dark != self.settings.always_dark
            || new.dark_mode_support != self.settings.dark_mode_support;
        let assoc = new.torrent_associations != self.settings.torrent_associations;
        self.apply_torrent_choice(
            new.torrent_keep_sharing,
            new.torrent_associations == Some(true),
            assoc,
        );
        self.settings = new;
        if theme {
            self.theme_checked = None;
        }
        crate::webmark::set(self.settings.mark_downloads);
        self.reapply_helper_limits();
        self.dirty = true;
    }
}

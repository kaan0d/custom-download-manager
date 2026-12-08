//! The app's other windows: setup, Options and the dialogs over the main one.

use super::*;

impl App {
    /// Options, opened from elsewhere, comes to the front once shown.
    pub(super) fn raise_options_when_shown(&mut self, ctx: &egui::Context) {
        if self.options.is_some() {
            if self.raise_options && crate::dialogs::focus_when_shown(ctx, "options") {
                self.raise_options = false;
            }
        } else {
            self.raise_options = false;
        }
    }

    /// The first start's setup (#1839, setup.rs): weighed once per run, shown while it is open.
    /// It is due while the helpers were never asked; its steps are what this start needs.
    /// Whether it is finished or closed, the helpers count as asked from then on, and the browser extension's own window waits for a later start.
    pub(super) fn first_start_setup(&mut self, ctx: &egui::Context) {
        if !self.setup_weighed {
            if self.hidden || ctx.input(|i| i.viewport().minimized == Some(true)) {
                return;
            }
            self.setup_weighed = true;
            if crate::setup::due(self.settings.helpers_asked) {
                let need = crate::setup::Need {
                    helpers: !self.settings.helpers_asked && crate::helpers::worth_asking(),
                    extension: !self.extension_weighed
                        && crate::extension::worth_asking(&self.settings),
                };
                tracing::info!("first start's setup: {need:?}");
                self.setup = crate::setup::Setup::new(need);
                self.extension_weighed = true;
                if self.setup.is_none() {
                    self.setup_done();
                } else {
                    // On a phone, smoke.sh fails on this line: the desktop's window, not the
                    // phone's page.
                    tracing::info!("first start: the setup window");
                }
            }
        }
        let Some(setup) = &mut self.setup else {
            return;
        };
        let out = setup.show(ctx, &self.rt);
        if !matches!(out, Outcome::Open) {
            self.setup = None;
            self.setup_done();
        }
    }

    /// The setup is over (finished, closed, or nothing to ask): not asked again.
    pub(super) fn setup_done(&mut self) {
        self.settings.helpers_asked = true;
        self.dirty = true;
    }

    pub(super) fn help_dialogs(&mut self, ctx: &egui::Context) {
        self.first_start_setup(ctx);
        if let Some(q) = &mut self.shown_existing
            && !matches!(q.show(ctx), Outcome::Open)
        {
            self.shown_existing = None;
        }
        // Then the browser extension, once per start until a browser has it (extension.rs): at
        // a start with no setup (the setup has it as a step).
        if self.setup.is_none() && self.settings.helpers_asked && !self.extension_weighed {
            self.extension_weighed = true;
            if crate::extension::worth_asking(&self.settings) {
                self.extension = Some(crate::extension::Extension::new());
            }
        }
        // It offers itself at start: it waits during a full-screen app (#1773).
        if self.extension.is_some()
            && self
                .hold
                .lets(crate::hold::PopUp::Extension, Instant::now())
            && let Some(d) = &mut self.extension
        {
            match d.show(ctx) {
                Outcome::Open => {}
                Outcome::Done(()) => {
                    self.extension = None;
                    self.settings.extension_never_ask = true;
                    self.dirty = true;
                }
                Outcome::Closed => self.extension = None,
            }
        }
    }

    pub(super) fn dialogs(&mut self, ctx: &egui::Context) {
        // The windows that come up by themselves wait while a full-screen app, a presentation or
        // the locked screen is on (#1773): the system asked, each such window below asks whether
        // it may show, and those no longer asked for leave the line at the end.
        let now = Instant::now();
        self.hold.on = self.settings.hold_popups;
        self.hold.begin(now, crate::hold::system);
        self.help_dialogs(ctx);
        if let Some((id, d)) = &mut self.confirm_redownload {
            match d.show(ctx) {
                Outcome::Open => {}
                Outcome::Closed => self.confirm_redownload = None,
                Outcome::Done(()) => {
                    let id = *id;
                    self.confirm_redownload = None;
                    self.redownload(id);
                }
            }
        }
        if let Some(t) = &mut self.turn_off {
            match t.show(ctx) {
                Outcome::Open => {}
                Outcome::Closed => self.turn_off = None,
                Outcome::Done(()) => {
                    t.execute();
                    self.turn_off = None;
                }
            }
        }
        if self.file_confirmation.is_none() {
            self.file_confirmation = dialogs::next_confirmation();
        }
        if let Some(question) = &self.file_confirmation {
            match dialogs::show_confirmation(ctx, question) {
                Outcome::Open => {}
                Outcome::Done(yes) => self.file_confirmation.take().unwrap().answer(yes),
                Outcome::Closed => self.file_confirmation.take().unwrap().answer(false),
            }
        }
        if self.file_confirmation.is_none()
            && let Some((title, text)) = &self.notice
            && !matches!(dialogs::message(ctx, "notice", title, text), Outcome::Open)
        {
            self.notice = None;
        }
        if !self.torrents_started {
            self.torrents_started = true;
            // Torrent settings' switch never decided (a list from before #1058, a new one):
            // settled once, as the user chose (the installer's task, an earlier tick, or what the
            // system opens .torrent files with now), and saved for the browser integration. An
            // instance off the screens (a test's, CDM_OFFSCREEN) never reads this computer's
            // installer value or associations: off, unless its list ticked it before.
            let system = !crate::offscreen();
            let setup = (system && cdm_ipc::portable_dir().is_none())
                .then(crate::win32::take_setup_torrents)
                .flatten();
            if let Some(on) = setup {
                self.settings.torrent_associations = Some(on);
                if !on {
                    crate::win32::set_torrent_handlers(false);
                }
                self.dirty = true;
            } else if self.settings.torrent_associations.is_none() {
                let installer = (system && cdm_ipc::portable_dir().is_none())
                    .then(crate::win32::install_torrents)
                    .flatten();
                let registered = || system && crate::win32::torrent_handler_is_ours();
                if self.settings.settle_torrent_handler(installer, registered) {
                    tracing::info!(
                        "torrents: Open magnet links and .torrent files with CDM settled {}",
                        if self.settings.torrent_associations == Some(true) {
                            "on"
                        } else {
                            "off"
                        }
                    );
                    self.dirty = true;
                }
            }
            // The handlers follow the exe (a portable copy may have moved). Never from an
            // instance off the screens (a test's build would take this computer's associations).
            if self.settings.torrent_associations == Some(true) && !crate::offscreen() {
                crate::win32::set_torrent_handlers(true);
            }
            if self.settings.torrent_keep_sharing {
                self.torrent_host.set_sharing(
                    &self.rt,
                    self.session_hashes(),
                    self.complete_torrents(),
                    true,
                );
            }
        }
        if let Some(d) = &mut self.add_trackers {
            match d.show(ctx) {
                Outcome::Open => {}
                Outcome::Closed => self.add_trackers = None,
                Outcome::Done(list) => {
                    let id = d.id;
                    self.add_trackers = None;
                    self.torrent_act(id, crate::torrents::Act::AddTrackers(list));
                }
            }
        }
        let mut torrent_files_selection = None;
        if let Some(d) = &mut self.torrent_files {
            match d.show(ctx) {
                Outcome::Open => {
                    torrent_files_selection = d.take_selection().map(|selection| (d.id, selection));
                }
                Outcome::Closed => self.torrent_files = None,
                Outcome::Done(_) => self.torrent_files = None,
            }
        }
        if let Some((id, (files, all, size))) = torrent_files_selection {
            self.choose_files(id, files, all, size);
        }
        // The next torrent handed over while Add torrent was open (#507), a frame after it
        // closed: that frame without it closes its window, and the next one opens as a window
        // of its own (opened in the same frame, the closed window would only change its
        // contents).
        if self.torrent_dlg.is_none() && !self.torrent_waiting.is_empty() {
            if std::mem::take(&mut self.torrent_closed) {
                ctx.request_repaint();
            } else {
                while self.torrent_dlg.is_none()
                    && let Some((source, remote)) = self.torrent_waiting.pop_front()
                {
                    self.open_torrent_dialog_with(Some(source), remote, ctx);
                }
            }
        }
        let (items, host) = (&self.items, &self.torrent_host);
        if let Some(t) = &mut self.torrent_dlg {
            let closed = match t.show(ctx, &self.rt, || torrent_claims(items, host, None)) {
                Outcome::Open => false,
                Outcome::Closed => true,
                Outcome::Done(add) => {
                    if self.settings.keep_save_dir(&add.dir, &self.downloads) {
                        self.dirty = true;
                    }
                    self.torrent_dlg = None;
                    self.add_torrent(add);
                    true
                }
            };
            if closed {
                self.torrent_dlg = None;
                self.torrent_closed = true;
                ctx.request_repaint();
            }
        }
        if let Some(v) = &mut self.video_dlg {
            match v.show(ctx, &self.rt) {
                Outcome::Open => {}
                Outcome::Closed => self.video_dlg = None,
                Outcome::Done(out) => {
                    // Options' "Change the download folder to the one last selected" (#475).
                    if self
                        .settings
                        .keep_save_dir(&v.save_folder(), &self.downloads)
                    {
                        self.dirty = true;
                    }
                    self.video_dlg = None;
                    match out {
                        crate::videodlg::VideoOut::One(add) => {
                            self.add_video_checked(*add);
                        }
                        crate::videodlg::VideoOut::Many(add) => self.add_playlist(*add),
                    }
                }
            }
        }
        if let Some(d) = &mut self.options {
            match d.show(ctx, &self.downloads, &self.rt) {
                Outcome::Open => {}
                Outcome::Closed => self.options = None,
                Outcome::Done(new) => {
                    let new = Settings::merge_changes(&self.settings, &d.from, &new);
                    self.options = None;
                    self.apply_options(new);
                }
            }
        }
        if self.cert_ask.is_none() {
            self.cert_ask = self.cert_asks.pop_front();
        }
        if let Some((id, info, reason)) = self.cert_ask.clone() {
            match crate::dialogs::cert_warning(ctx, &info, &reason, None) {
                Outcome::Open => {}
                Outcome::Done(crate::dialogs::CertChoice::Once) => {
                    self.cert_ask = None;
                    self.once_certs
                        .entry(id)
                        .or_default()
                        .push(cdm_engine::AllowedCert {
                            host: info.host.to_ascii_lowercase(),
                            port: info.port,
                            sha256: info.sha256,
                            problem: info.problem,
                        });
                    self.start(id, true);
                }
                Outcome::Done(crate::dialogs::CertChoice::Always) => {
                    self.cert_ask = None;
                    self.settings
                        .allow_cert(info.host, info.port, info.sha256, info.problem);
                    self.dirty = true;
                    self.start(id, true);
                }
                Outcome::Done(crate::dialogs::CertChoice::Cancel) | Outcome::Closed => {
                    self.cert_ask = None;
                }
            }
        }
        let mut actions = Vec::new();
        // A progress window can be hidden in the tray only when there is one to bring it back.
        // Off-screen test copies have no tray icon: their windows are drawn as if they had one
        // (the captures and the accessibility checks see the hide button).
        let tray = (self.tray.is_some() || crate::offscreen()) && crate::tray::available();
        // The limit each one's download is under (#1191), for its Transfer rate.
        let running = self.running();
        let limits: HashMap<u64, model::Limit> = self
            .progress
            .iter()
            .filter_map(|p| {
                let it = self.items.iter().find(|i| i.id == p.id)?;
                Some((p.id, self.limit_of(it, running)?))
            })
            .collect();
        for p in &mut self.progress {
            p.limit = limits.get(&p.id).copied();
            p.keep_sharing = self.settings.torrent_keep_sharing;
            if p.host.is_none() {
                p.host = Some(self.torrent_host.clone());
            }
            p.tray = tray;
            p.minimize_to_tray = self.settings.minimize_to_tray;
            p.main_shown = !self.hidden;
            // Hidden: not shown (its window is gone) until the tray or the list brings it back.
            if p.hidden && tray {
                continue;
            }
            p.hidden = false;
            if let Some(item) = self.items.iter().find(|i| i.id == p.id) {
                actions.push((p.id, p.show(ctx, item, item.snap.as_ref())));
            }
        }
        for (id, a) in actions {
            match a {
                progress::Action::None => {}
                progress::Action::Pause => self.stop_by_hand(id),
                progress::Action::Keep => self.keep_by_hand(id),
                progress::Action::Resume => self.start(id, true),
                progress::Action::Cancel => self.cancel_download(id),
                progress::Action::Close => self.progress.retain(|p| p.id != id),
                progress::Action::Hide => {
                    if let Some(p) = self.progress.iter_mut().find(|p| p.id == id) {
                        p.hidden = true;
                    }
                }
                progress::Action::Choose { files, all, size } => {
                    self.choose_files(id, files, all, size)
                }
            }
        }
        self.show_corner(ctx);
        self.hold.end();
    }
}

//! Total speed, the notification area and showing or hiding the window.

use super::*;

impl App {
    /// The global cap's rate now: on, and (if asked) only while the user is active (input in
    /// the last minute).
    ///
    /// Torrents share it with file downloads (D-012, "one limit for all downloads together"),
    /// evenly: each side may take half of it, and more when the other uses less (`share`).
    /// Both sides' speeds are measured each frame: the torrents' as the torrent session's
    /// download limit, file downloads' as the global limiter they wait on.
    pub(super) fn apply_global_limit(&mut self) {
        let s = &self.settings;
        let active = crate::win32::idle_seconds() < 60;
        let rate = (s.global_limit_on && (!s.global_only_active || active))
            .then(|| s.global_limit_kb.max(1) * 1024);
        if let Some(cap) = rate
            && self.global_cap != rate
        {
            self.limit_shown_speeds(cap as f64);
        }
        self.global_cap = rate;
        let torrents = self.torrent_speed();
        let files = self.file_speed();
        // The torrents' limit moves in eighths of the cap, at most every 3 s: librqbit starts
        // each new limit with a second's burst, so following the other side's speed closely
        // let torrents run far past their share (measured: 773 KB/s for a 400 KB/s half).
        let want = rate.map(|cap| {
            let step = (cap / 8).max(1);
            (share(cap, files) / step * step).max(1024)
        });
        let (had, when) = self.torrent_cap;
        // Down at once (the other side has started: give way now), up only 3 s after the last
        // change.
        let moved = match (had, want) {
            (Some(a), Some(b)) => b < a || (b > a && when.elapsed() >= Duration::from_secs(3)),
            (a, b) => a != b,
        };
        if moved {
            self.torrent_cap = (want, Instant::now());
        }
        self.torrent_host.set_cap(self.torrent_cap.0);
        let up = self.settings.torrent_upload_kb;
        self.torrent_host
            .set_up_cap((up > 0).then(|| up.saturating_mul(1024)));
        let for_files = rate.map(|cap| share(cap, torrents));
        if self.global.get() != for_files {
            self.global.set(for_files);
        }
    }

    /// "Share the speed equally" ([`crate::equalshare`]), once a second: while two or more
    /// downloads run, each file download is held to an equal part of their speed together (or
    /// to its own limit, if lower); otherwise each has only its own limit.
    pub(super) fn share_equally(&mut self) {
        use crate::equalshare::{Flow, level};
        if self.equal.1.elapsed() < Duration::from_secs(1) {
            return;
        }
        self.equal.1 = Instant::now();
        let on = self.settings.share_equally && self.global_cap.is_none();
        let flows: Vec<(u64, Flow, Option<u64>)> = self
            .items
            .iter()
            .filter(|i| i.status == Status::Downloading)
            .filter_map(|i| {
                let l = i.live.as_ref()?;
                let file = match &*l.dl {
                    model::Job::File(d) => Some(d),
                    _ => None,
                };
                // What the sharing gave it last: the limit the engine has, if it is not its own.
                let held = file
                    .and_then(|d| d.speed_limit())
                    .filter(|c| Some(*c) != i.speed_limit);
                let flow = Flow {
                    rate: i.rate(),
                    cap: held.map(|c| c as f64),
                    own: i.speed_limit.map(|o| o as f64),
                    holdable: file.is_some(),
                };
                Some((i.id, flow, file.and(held)))
            })
            .collect();
        let total: f64 = flows.iter().map(|f| f.1.rate).sum();
        let capacity = if on {
            self.equal.0.look(total, flows.len())
        } else {
            self.equal.0 = Default::default();
            None
        };
        let part = capacity.and_then(|c| {
            let all: Vec<Flow> = flows.iter().map(|f| f.1).collect();
            level(c, &all)
        });
        for (id, _, _) in &flows {
            let Some(i) = self.items.iter().find(|i| i.id == *id) else {
                continue;
            };
            let Some(model::Job::File(d)) = i.live.as_ref().map(|l| &*l.dl) else {
                continue;
            };
            let own = i.speed_limit;
            let want = match (part, own) {
                (Some(s), Some(o)) => Some((s as u64).min(o)),
                (Some(s), None) => Some(s as u64),
                (None, o) => o,
            };
            if d.speed_limit() != want {
                d.set_speed_limit(want);
            }
        }
    }

    /// The limit for all was just set to `cap`: the running downloads' shown speeds come down
    /// to it together, each by the same share ([`model::Speed::limit`]).
    fn limit_shown_speeds(&mut self, cap: f64) {
        let live = || self.items.iter().filter_map(|i| i.live.as_ref());
        let sum: f64 = live().map(|l| l.speed.average()).sum();
        if sum > cap {
            for l in self.items.iter_mut().filter_map(|i| i.live.as_mut()) {
                l.speed.limit(l.speed.average() * cap / sum);
            }
        }
    }

    /// File downloads' speed together, bytes/s, smoothed over about two seconds: the bytes that
    /// went through the global limiter, which every file download waits on. (Their progress
    /// rates read high and low by a quarter, which tipped the split.)
    pub(super) fn file_speed(&mut self) -> f64 {
        let now = Instant::now();
        let taken = self.global.taken();
        let (speed, at, before) = self.file_speed;
        let dt = now.duration_since(at).as_secs_f64();
        if dt <= 0.0 {
            return speed;
        }
        let mut speed = model::average(speed, taken.saturating_sub(before), dt, model::SPLIT_TAU);
        // None running: 0 at once, so the torrents take the whole cap back in one step.
        if !self
            .items
            .iter()
            .any(|i| matches!(i.live.as_ref().map(|l| &*l.dl), Some(model::Job::File(_))))
        {
            speed = 0.0;
        }
        self.file_speed = (speed, now, taken);
        speed
    }

    /// The torrents' download speed together, bytes/s, smoothed over about two seconds (from
    /// the bytes librqbit says each fetched; it counts from 0 again each time a torrent
    /// resumes, so a smaller count is all new).
    pub(super) fn torrent_speed(&mut self) -> f64 {
        let now = Instant::now();
        let mut seen = HashMap::new();
        let mut new = 0u64;
        for i in &self.items {
            let Some(model::Job::Torrent(run)) = i.live.as_ref().map(|l| &*l.dl) else {
                continue;
            };
            let Some(fetched) = run.fetched() else {
                continue;
            };
            if let Some(&before) = self.torrent_fetched.get(&i.id) {
                new += fetched.checked_sub(before).unwrap_or(fetched);
            }
            seen.insert(i.id, fetched);
        }
        self.torrent_fetched = seen;
        let dt = now.duration_since(self.torrent_speed.1).as_secs_f64();
        self.torrent_speed.1 = now;
        self.torrent_speed.0 = model::average(self.torrent_speed.0, new, dt, model::SPLIT_TAU);
        if self.torrent_fetched.is_empty() {
            self.torrent_speed.0 = 0.0;
        }
        self.torrent_speed.0
    }

    /// Progress of all running downloads together (bytes done / bytes in all), None when
    /// nothing runs or no size is known. For the system's progress on CDM's button or icon
    /// (sysprogress.rs): the taskbar button (#1777).
    pub(super) fn overall_progress(&self) -> Option<f64> {
        let (done, total) = self
            .items
            .iter()
            .filter(|i| i.live.is_some())
            .filter_map(|i| i.size.map(|s| (i.downloaded, s)))
            .fold((0u64, 0u64), |(d, t), (di, si)| (d + di.min(si), t + si));
        (total > 0).then(|| done as f64 / total as f64)
    }

    /// Close every open menu (the bar's or a context menu) and hide its windows: the main
    /// window is going where no pass will draw them again (hidden to the tray, minimized), and
    /// their windows are the app's, always on top: they would stay on the screen.
    pub(super) fn close_menus(&mut self, ctx: &egui::Context) {
        if self.popup.is_none() {
            return;
        }
        self.popup = None;
        crate::chrome::hide_menu_windows(ctx);
    }

    /// The main window into the tray: downloads, queues and schedules go on.
    pub(super) fn hide_to_tray(&mut self, ctx: &egui::Context) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        self.hidden = true;
    }

    /// Out of sight, the windows' memory sits unused until one shows again: it goes back to the
    /// system when [`Trim`] says (#72, #2446). `away`: every window of CDM's out of sight now;
    /// `commanded`: a command from outside came in at this tick. Windows pages the memory back in
    /// from RAM when it's touched again.
    pub(super) fn trim_tick(&mut self, away: bool, commanded: bool) {
        let running = self.items.iter().any(|i| i.status == Status::Downloading);
        if self.trim.step(Instant::now(), away, commanded, running) {
            tracing::debug!(
                "out of sight: memory given back (#{}, downloads running: {running})",
                self.trim.done
            );
            trim_memory();
        }
    }

    /// The window back from the tray (or from minimized), in front.
    pub(super) fn show_window(&mut self, ctx: &egui::Context) {
        // Asked for (a second launch, the tray icon): no start with the session or browser to settle.
        self.tray_wait = None;
        self.hidden = false;
        // The freeze watchdog: from here a stall is seen (no longer the computer's, #1126).
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        crate::dialogs::focus(ctx, egui::ViewportId::ROOT);
        ctx.request_repaint();
    }

    /// Before a handoff's dialog: the main window stays where it is (hidden, minimized, or
    /// behind other windows) and only the dialog opens, as dialogs are windows of their own.
    pub(super) fn show_for_dialog(&mut self, ctx: &egui::Context) {
        ctx.request_repaint();
    }

    /// What the shell says of the tray icon. The icon itself is asked: the shell can
    /// accept it and still show nothing, and a window hidden with no icon to click has no way
    /// back. The answer comes from a thread of its own and is never waited for (#747).
    pub(super) fn tray_icon(&self) -> crate::tray::Icon {
        if let Some(tray) = &self.tray {
            return tray.icon();
        }
        Self::tray_host()
    }

    /// [`tray_icon`] for the close decision.
    pub(super) fn tray_icon_now(&self) -> crate::tray::Icon {
        if let Some(tray) = &self.tray {
            return tray.icon_now();
        }
        Self::tray_host()
    }

    /// Whether a tray shows icons at all, as [`crate::tray::available`] says.
    pub(super) fn tray_host() -> crate::tray::Icon {
        if crate::tray::available() {
            crate::tray::Icon::There
        } else {
            crate::tray::Icon::Gone
        }
    }

    /// Started with the session (#226) or from the browser (#1333): once a second, until it is known,
    /// where the window goes ([`at_login`]): it stays hidden in the notification area, or shows minimized.
    pub(super) fn settle_at_login(&mut self, ctx: &egui::Context) {
        let Some(started) = self.tray_wait else {
            return;
        };
        ctx.request_repaint_after(Duration::from_secs(1));
        if self
            .tray_wait_checked
            .is_some_and(|t| t.elapsed() < Duration::from_secs(1))
        {
            return;
        }
        self.tray_wait_checked = Some(Instant::now());
        if self.tray.is_some() && self.tray_wait_icon.is_none() {
            self.tray_wait_icon = Some(Instant::now());
        }
        let icon = self.tray_wait_icon.map(|t| t.elapsed());
        let since = started.elapsed();
        let shown = icon.is_some() && self.tray_icon() == crate::tray::Icon::There;
        let why = if self.tray_wait_browser {
            "started from the browser"
        } else {
            "started with the session"
        };
        match at_login(since, icon, shown) {
            AtLogin::Wait => {}
            AtLogin::Tray => {
                tracing::info!(
                    "{why}: in the notification area ({} ms on)",
                    since.as_millis()
                );
                self.tray_wait = None;
            }
            AtLogin::Minimize => {
                tracing::info!(
                    "{why}: no notification area within {} s of the icon: minimized ({} ms on)",
                    TRAY_GRACE.as_secs(),
                    since.as_millis()
                );
                self.tray_wait = None;
                self.hidden = false;
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            }
        }
    }

    /// The tray icon: created once, its commands run, and closing the window hides it there.
    pub(super) fn tray(&mut self, ctx: &egui::Context) {
        // Off-screen test copies have none, but for CDM_TEST_TRAY=1 (#226's check: a start with
        // the session shows the icon, and no window).
        let wanted =
            !crate::offscreen() || std::env::var_os("CDM_TEST_TRAY").is_some_and(|v| v == "1");
        if self.tray.is_none() && self.tray_limiter.is_none() && wanted {
            {
                self.tray = crate::tray::Tray::new(ctx, self.settings.global_limit_on);
                if self.tray.is_some() {
                    tracing::info!("tray icon shown");
                }
            }
            // The limiter the menu is made with (set again below once it changes).
            self.tray_limiter = Some(self.settings.global_limit_on);
        }
        if let Some(t) = &self.tray
            && self.tray_limiter != Some(self.settings.global_limit_on)
        {
            t.set_limiter(self.settings.global_limit_on);
            self.tray_limiter = Some(self.settings.global_limit_on);
        }
        if let (Some(t), Some(q)) = (&self.tray, self.queues.first()) {
            t.set_queue(q.running);
        }
        // The panel is drawn in the main window's pass, which a hidden or minimized main window
        // runs only when asked (#1365): asked until the panel is on the screen. From then on
        // eframe runs that pass with each of the panel's frames (its beat, an input on it), as it
        // does for any window of ours that shows, so nothing is asked every frame.
        if self.tray_panel.as_ref().is_some_and(|p| !p.up(ctx)) {
            ctx.request_ui_pass(egui::ViewportId::ROOT);
        }
        if let Some(t) = &self.tray {
            let mut tip = match self.activity() {
                Some(a) => format!("{}\n{a}", crate::MAIN_TITLE),
                None => crate::MAIN_TITLE.to_owned(),
            };
            // The Speed Limiter while on (#1191).
            if let Some(hint) = self.limiter_hint() {
                tip.push('\n');
                tip.push_str(&hint);
            }
            // Windows waiting for the user to be back from a full-screen app (#1773).
            let waiting = self.hold.waiting();
            if waiting > 0 {
                tip.push('\n');
                let line = {
                    let n = waiting as u64;
                    if n == 1 {
                        format!("{n} window waits until you're back")
                    } else {
                        format!("{n} windows wait until you're back")
                    }
                };
                tip.push_str(&line);
            }
            t.set_tooltip(&tip);
            // "Downloads in progress": each running download, to show it in the main window.
            let running: Vec<(u64, String)> = self
                .items
                .iter()
                .filter(|i| i.live.is_some())
                .map(|i| {
                    let name = i.file_name.clone();
                    (i.id, name)
                })
                .collect();
            t.set_downloads(&running);
        }
        self.settle_at_login(ctx);
        // Hidden in the notification area, and the shell, running and answering, has said for
        // some seconds that it has no icon of CDM's (lost, and not added back): the window comes
        // back to the taskbar, minimized. Never on no answer, or while Explorer isn't running
        // (it gives the icon back as it starts again).
        if self.hidden && self.tray_wait.is_none() && self.tray.as_ref().is_some_and(|t| t.rescue())
        {
            tracing::info!(
                "hidden, and the shell has no tray icon of CDM's: back in the taskbar, minimized"
            );
            self.hidden = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }
        // When the window was last focused, for Toggle below. Kept every frame:
        // by the time a tray click arrives the taskbar already took the focus.
        if ctx.input(|i| i.viewport().focused) == Some(true) {
            self.tray_last_focused = Some(Instant::now());
        }
        let cmds = self.tray.as_ref().map(|t| t.poll()).unwrap_or_default();
        for c in cmds {
            use crate::tray::TrayCmd;
            tracing::info!("tray: {c:?}");
            let cmd = match c {
                TrayCmd::Show => {
                    self.show_window(ctx);
                    continue;
                }
                // A click on the icon: the downloads panel there (#1365), or with Options' "Show
                // downloads when the notification area icon is clicked" unticked the window shown
                // or hidden, as before.
                TrayCmd::Click(at) if self.settings.tray_panel => {
                    let at =
                        at.map(|(x, y)| egui::pos2(x as f32, y as f32) / ctx.pixels_per_point());
                    self.toggle_tray_panel(at, ctx);
                    continue;
                }
                // The panel's double click: the window (the click before it opened the panel).
                TrayCmd::DoubleClick => {
                    if self.settings.tray_panel {
                        self.tray_panel = None;
                        self.show_window(ctx);
                    }
                    continue;
                }
                TrayCmd::Click(..) => {
                    let minimized = ctx.input(|i| i.viewport().minimized == Some(true));
                    // Behind other windows it still reads as shown: only hide when
                    // frontmost, otherwise bring it forward. On Windows the tray
                    // click itself takes the focus first, so a window focused just
                    // now still counts as in front (#520).
                    let focus = ctx.input(|i| i.viewport().focused);
                    let since_focused = self.tray_last_focused.map(|t| t.elapsed());
                    // With the icon under the taskbar's ^, the flyout took the focus well
                    // before the click: Windows is asked whether anything covers the window.
                    let in_front = crate::win32::main_window_in_front() == Some(true);
                    if tray_toggle_hide(self.hidden, minimized, focus, since_focused)
                        || (!self.hidden && !minimized && in_front)
                    {
                        self.hide_to_tray(ctx);
                    } else {
                        self.show_window(ctx);
                    }
                    continue;
                }
                TrayCmd::LimiterOn => Cmd::LimiterOn,
                TrayCmd::LimiterOff => Cmd::LimiterOff,
                TrayCmd::StartQueue => Cmd::StartQueue(0),
                TrayCmd::StopQueue => Cmd::StopQueue(0),
                TrayCmd::Options => Cmd::Options,
                TrayCmd::Exit => Cmd::Exit,
                // The main window, the download selected in it (the inspector shows it).
                TrayCmd::ShowDownload(id) => {
                    if self.item(id).is_some() {
                        self.selection.set(id);
                        self.show_window(ctx);
                    }
                    continue;
                }
            };
            self.run(cmd, None, ctx);
        }
        // Closing hides the window in the tray; downloads and queues go on. When the shell says it
        // has no icon (a tray that exists, and the shell says it has none) the
        // window goes to the taskbar instead: still reachable, downloads still going.
        // No answer from the shell is not such a "no" (#750, `tray::on_close`). Everywhere else
        // closing closes, as any window's does: Options' "Keep running when closing the window"
        // off, or no tray at all (#59: a hidden window couldn't come back).
        // Asked to quit (`quit`: File → Exit, Cmd+Q, CDM → Quit, Exit when done…), the close quits
        // whatever the option.
        if ctx.input(|i| i.viewport().close_requested()) {
            use crate::tray::OnClose;
            let quitting = self.exiting;
            let keep = self.settings.close_to_tray;
            let tray = self.tray.is_some();
            if self.settings.clear_finished == 1 {
                self.clear_finished(|_| true);
            }
            // The shell's answer, only when it matters.
            let icon = if keep && tray && !quitting {
                self.tray_icon_now()
            } else {
                crate::tray::Icon::Gone
            };
            match crate::tray::on_close(quitting, keep, tray, icon) {
                OnClose::Hide => {
                    tracing::info!("close: hidden to the notification area (tray icon: {icon:?})");
                    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                    self.hide_to_tray(ctx);
                }
                OnClose::Minimize => {
                    tracing::info!("close: no visible tray icon; minimizing to the taskbar");
                    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                    crate::dialogs::minimize(ctx, None);
                }
                OnClose::Quit => {
                    tracing::info!("close: quitting");
                    self.exiting = true;
                }
            }
        }
        let wanted = self.tray.is_some()
            && self.settings.minimize_to_tray
            && !self.exiting
            && self.tray_icon() != crate::tray::Icon::Gone;
        // Windows: the minimize command itself is caught (win32), so the window goes straight to
        // the tray, never minimized (an idle app runs no frame while minimized: it wouldn't see).
        let minimize = crate::win32::main_minimize_to_tray(ctx, wanted);
        if minimize && !self.hidden {
            tracing::info!("minimized to the notification area");
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            self.hidden = true;
        }
        // Hidden, the window gets no paint messages: keep the clock (queues, scheduler,
        // download limits) running.
        if self.hidden {
            ctx.request_repaint_after(Duration::from_secs(1));
        }
    }

    /// While an assistive technology is listening (a screen reader running, #131), every window
    /// builds its accessibility tree with each frame, so the first time one is read it answers
    /// with its contents rather than an empty window (egui keeps the last tree for that). Asked
    /// once a second; never turned off here (the platform says when nobody listens any more).
    pub(super) fn follow_assistive_technology(&mut self, ctx: &egui::Context) {
        if self
            .assistive_checked
            .is_some_and(|t| t.elapsed() < Duration::from_secs(1))
        {
            return;
        }
        self.assistive_checked = Some(Instant::now());
        let listening = crate::win32::assistive_technology_listening();
        if listening {
            ctx.enable_accesskit();
        }
    }
}

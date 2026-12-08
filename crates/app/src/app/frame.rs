//! One frame: the clock's work and the painting.

use super::*;

impl App {
    /// What runs at every frame, window or not (`logic`).
    pub fn tick(&mut self, ctx: &egui::Context) {
        // The freeze watchdog times this as it times `ui` (crash.rs): a command or the clock
        // that hangs is reported too, minimized or not (#202).
        // A menu open while the main window hides (to the tray) or minimizes would stay on the
        // screen: its windows are the app's, not the window's (chrome::popup), and no pass
        // draws or closes them once the window is hidden. Closed here, as Windows' menus close
        // with their window. `ui` doesn't run minimized, and a hidden window runs no pass that
        // draws; tick does, so the menus close at once whichever way the window went. Asked
        // only with a menu open (macOS asks AppKit whether the window is minimized).
        if self.popup.is_some() && (self.hidden || main_minimized(ctx)) {
            self.close_menus(ctx);
        }
        let mut handled = false;
        // A command that may open a window (not a question answered at once).
        let mut opens = false;
        while !self.commands_wait
            && let Ok(inc) = self.commands.try_recv()
        {
            handled = true;
            match inc.reply {
                Some(reply) => {
                    let _ = reply.send(self.answer(&inc.cmd, ctx));
                }
                None => {
                    opens = true;
                    self.handle_command(inc.cmd, ctx);
                }
            }
        }
        let _ = opens;
        if handled {
            ctx.request_ui_pass(egui::ViewportId::ROOT);
        }
        self.lookups.prune(Instant::now());
        // The clock: what must go on whatever the main window's state (#174). Minimized, egui
        // runs no `ui`, and the queues, the Scheduler's starts and stops, the download limits,
        // the kill switch, saving the list, the clipboard monitor, the update check, the tray and
        // the taskbar's progress all stood still until the window was restored.
        self.follow_assistive_technology(ctx);
        self.limit_restart_tick();
        // What the last copy ran when its graphics device was lost goes on (#2278).
        self.resume_pending();
        self.clear_finished_tick(crate::clock::now().timestamp());
        self.remove_cancelled();
        if self.settings.clear_finished >= 2 {
            ctx.request_repaint_after(Duration::from_secs(60));
        }
        // What runs now, for a copy that ends to start again (renderer.rs `start_again`): the
        // downloads aren't the window's, and go on in the next copy.
        crate::interrupted::share_running(
            self.items
                .iter()
                .filter(|i| i.status == Status::Downloading)
                .map(|i| i.id),
        );
        // What was read and looked at beside the window: resume states, videos' places.
        self.apply_state_reads();
        self.apply_video_places();
        self.apply_gone_looks(ctx);
        self.poll(ctx);
        // What failed in any window, told here (dialogs::tell).
        if let Some((title, text)) = dialogs::told().pop() {
            self.notice = Some((title, text));
        }
        self.show_private_notice();
        self.apply_global_limit();
        // CDM's own helpers kept up to date (#1544), a server's too (its image doesn't hold them).
        self.keeper.tick(&self.rt, self.started, Some(ctx));
        self.raise_options_when_shown(ctx);
        self.tray(ctx);
        // The taskbar button's green bar: everything running, as one. Linux docks and the
        // macOS Dock show the same on CDM's icon (#1777); a progress window has no icon of
        // its own there.
        {
            crate::win32::taskbar_progress(crate::MAIN_TITLE, self.overall_progress());
            for window in &mut self.progress {
                window.update_taskbar(self.items.iter().find(|item| item.id == window.id));
            }
        }
        if self
            .ticked
            .is_none_or(|t| t.elapsed() > Duration::from_secs(2))
        {
            self.ticked = Some(Instant::now());
            // For a crash report: what CDM has open and running (sent when it changes).
            self.torrent_tick();
            // Minimized, the windows these open (Download complete, a limit's notice, Download
            // File Info for a copied link, an update) are made by a pass of the main window's
            // UI, which egui runs then only when asked: every 2 s, as the clock repaints.
            if ctx.input(|i| i.viewport().minimized == Some(true)) {
                ctx.request_ui_pass(egui::ViewportId::ROOT);
            }
        }
        // Windows waiting for the user (#1773): the system is asked again, and once back they
        // show one by one, by passes of the main window's UI (asked for: a minimized or hidden
        // window runs none by itself).
        if let Some(after) = self.hold.next_pass(Instant::now()) {
            if after.is_zero() {
                ctx.request_ui_pass(egui::ViewportId::ROOT);
            } else {
                ctx.request_repaint_after(after);
            }
        }
        // Out of sight (no window of ours to be seen), the memory goes back to the system (#2446).
        let away =
            (self.hidden || main_minimized(ctx)) && ctx.input(|i| i.raw.viewports.len()) <= 1;
        self.trim_tick(away, handled);
        ctx.request_repaint_after(Duration::from_secs(2));
    }

    pub(super) fn paint_frame(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        // The freeze watchdog times every frame's drawing, as it times its logic (crash.rs).
        // A lost graphics device is noticed before this frame paints (renderer.rs).
        crate::renderer::frame_begin();
        // Off-screen test runs: no window of ours may become the foreground one (win32.rs). Linux
        // and macOS need no such pass: their off-screen windows open inactive (lib.rs `quiet`)
        // and nothing raises them then (dialogs::raise).
        if crate::offscreen() {
            crate::win32::keep_from_foreground();
        }
        let ctx = ui.ctx().clone();
        // Clicked without the keyboard (X11, the main window back from the notification area):
        // the keyboard comes with the click.
        dialogs::keyboard_to_click(&ctx);
        // Incoming commands and the clock (downloads, queues, Scheduler, saving…): `logic`, just
        // before, which runs minimized too.
        self.poll_picks(&ctx);
        self.show_tray_panel(&ctx);
        self.main_drops(&ctx);
        self.remember_layout(&ctx);
        // Light or dark: IDM follows Windows' app mode (checked every 2 s) unless View → Dark
        // Mode support is off. Switches live (IDM asks to restart). On Linux the desktop's own
        // change wakes a frame, and the check runs in it rather than at its next 2 s (#156).
        let desktop_changed = crate::theme::system_changed();
        if desktop_changed
            || self
                .theme_checked
                .is_none_or(|t| t.elapsed() > Duration::from_secs(2))
        {
            self.theme_checked = Some(Instant::now());
            let changed = crate::theme::update(
                self.settings.dark_mode_support,
                self.settings.always_dark,
                &ctx,
            );
            // The caption follows (first check: the window may not exist yet; retried). Only
            // then: asking DWM every 2 s caught the window's thread in a stalled system (#633).
            if changed || !self.caption_set {
                crate::theme::apply_mode(&ctx);
                {
                    self.caption_set =
                        crate::win32::caption_dark(crate::MAIN_TITLE, crate::theme::dark());
                    let bg = crate::ink::bg();
                    self.frame =
                        crate::win32::resizable_frame(crate::MAIN_TITLE, [bg.r(), bg.g(), bg.b()]);
                    // The menus Windows draws (the tray icon's, the window menu) too (#682).
                    crate::win32::menus_dark(crate::theme::dark());
                }
            }
            if changed {
                ctx.request_repaint();
            }
        }
        winui::name_window(ui, crate::MAIN_TITLE);
        egui::CentralPanel::no_frame()
            .frame(egui::Frame::new().fill(crate::ink::bg()))
            .show(ui, |ui| self.paint_ink(ui));
        // A menu opened from the keyboard, said to screen readers (#328).
        chrome::tell_screen_readers(&ctx);
        self.dialogs(&ctx);
        crate::renderer::frame_done(&ctx);
    }
}

//! The corner cards, the tray panel, drops and the system's file dialogs.

use super::*;

impl App {
    /// A click on the tray icon with Options' "Show downloads when the notification area icon is
    /// clicked" ticked (#1365): the panel at `at` (screen, points; None where the tray didn't
    /// say), or closed when it shows, or just closed by this very click (which took the focus
    /// from it).
    pub(super) fn toggle_tray_panel(&mut self, at: Option<egui::Pos2>, ctx: &egui::Context) {
        let just_closed = self
            .tray_panel_closed
            .take()
            .is_some_and(|t| t.elapsed() < Duration::from_millis(400));
        if self.tray_panel.take().is_none() && !just_closed {
            self.tray_panel = Some(crate::traypanel::Panel::new(at));
            ctx.request_ui_pass(egui::ViewportId::ROOT);
        }
    }

    /// The corner panel while it has cards, and what was asked in it.
    pub(super) fn show_corner(&mut self, ctx: &egui::Context) {
        use crate::corner::Event;
        // Cards wait during a full-screen app like the other windows that come by themselves.
        let now = Instant::now();
        let held: Vec<u64> = self
            .corner
            .ids()
            .into_iter()
            .filter(|&id| !self.hold.lets(crate::hold::PopUp::Card(id), now))
            .collect();
        let events = self
            .corner
            .show(ctx, &self.items, &held, self.settings.notify_corner);
        for event in events {
            let id = match event {
                Event::Accept(serial) | Event::Queue(serial) | Event::Decline(serial) => {
                    let offer = self.corner.take(serial);
                    if let Some((url, cmd)) = offer
                        && !matches!(event, Event::Decline(_))
                    {
                        self.add_from_command(url, cmd, matches!(event, Event::Queue(_)));
                    }
                    continue;
                }
                Event::SaveAs(serial) => {
                    self.offer_save_as(serial);
                    continue;
                }
                Event::Note(serial, button) => {
                    if let Some(crate::corner::NoteTag::Redownload(id)) =
                        self.corner.take_note(serial)
                        && button == 0
                    {
                        self.redownload(id);
                    }
                    continue;
                }
                Event::DeclineAll(_) => {
                    // Yes: every waiting offer goes, this one with them.
                    drop(self.corner.take_all());
                    continue;
                }
                Event::Open(id) | Event::OpenFolder(id) | Event::Show(id) => id,
            };
            let Some(i) = self.items.iter().find(|i| i.id == id) else {
                continue;
            };
            let (id, dest, moved) = (i.id, i.dest.clone(), i.moved_away);
            match event {
                Event::Open(_) => {
                    self.corner.forget(id);
                    crate::dialogs::open_download(&dest, moved);
                }
                Event::OpenFolder(_) => {
                    self.corner.forget(id);
                    crate::dialogs::show_download_in_folder(&dest, moved);
                }
                Event::Show(_) => {
                    self.show_window(ctx);
                    if !self.shown_ids().contains(&id) {
                        self.view = View::All;
                    }
                    self.selection.set(id);
                }
                _ => {}
            }
        }
    }

    /// The tray icon's downloads panel while it shows (#1365), and what was asked in it.
    pub(super) fn show_tray_panel(&mut self, ctx: &egui::Context) {
        let Some(panel) = &mut self.tray_panel else {
            return;
        };
        use crate::traypanel::Event;
        for event in panel.show(ctx, &self.items) {
            tracing::info!("tray panel: {event:?}");
            match event {
                Event::Pause(id) => {
                    if let Some(p) = &mut self.tray_panel {
                        p.paused(id);
                    }
                    self.stop_by_hand(id);
                }
                // No card for it: it would take the focus and close the panel under the pointer.
                Event::Resume(id) => {
                    if let Some(p) = &mut self.tray_panel {
                        p.forget(id);
                    }
                    self.start(id, false);
                }
                Event::Cancel(id) => {
                    if let Some(p) = &mut self.tray_panel {
                        p.forget(id);
                    }
                    self.cancel_download(id);
                }
                Event::OpenMain => {
                    self.tray_panel = None;
                    self.show_window(ctx);
                    return;
                }
                Event::Close => {
                    self.tray_panel = None;
                    self.tray_panel_closed = Some(Instant::now());
                    return;
                }
            }
        }
    }

    /// The window's place and size, the Categories pane and the node shown, kept in the
    /// settings as they change (so they come back at the next start).
    pub(super) fn remember_layout(&mut self, ctx: &egui::Context) {
        let s = &mut self.settings;
        if s.view != Some(self.view) {
            s.view = Some(self.view);
            self.dirty = true;
        }
        // Not a test instance's off-screen window, nor one zoomed for screenshots (CDM_ZOOM).
        if crate::offscreen() || crate::scale::test_zoom().is_some() {
            return;
        }
        // Kept at 100 % interface size (the system's logical pixels), as the window is made
        // before the zoom applies (lib.rs).
        let zoom = ctx.zoom_factor();
        let (outer, inner, maximized, minimized) = ctx.input(|i| {
            let v = i.viewport();
            (v.outer_rect, v.inner_rect, v.maximized, v.minimized)
        });
        if minimized == Some(true) {
            return;
        }
        if let Some(m) = maximized {
            self.maximized = Some(m);
            if s.window_maximized != m {
                s.window_maximized = m;
                self.dirty = true;
            }
        }
        if self.maximized == Some(false)
            && let (Some(outer), Some(inner)) = (outer, inner)
        {
            let rect = [
                (outer.min.x * zoom).round() as i32,
                (outer.min.y * zoom).round() as i32,
                (inner.width() * zoom).round() as i32,
                (inner.height() * zoom).round() as i32,
            ];
            if s.window != Some(rect) {
                s.window = Some(rect);
                self.dirty = true;
            }
        }
    }

    /// What was dropped on the main window (its OLE drop target).
    pub(super) fn main_drops(&mut self, ctx: &egui::Context) {
        let got = self.drops.poll(ctx, crate::MAIN_TITLE);
        if !got.is_empty() {
            self.dropped(got, ctx);
        }
    }

    /// Links or files dropped (on the main window, on the drop target): each address, magnet
    /// link or .torrent file goes the usual way (the corner card, Add torrent).
    pub(crate) fn dropped(&mut self, items: Vec<String>, ctx: &egui::Context) {
        let (links, other): (Vec<String>, Vec<String>) = items
            .into_iter()
            .partition(|s| url::Url::parse(s.trim()).is_ok_and(|u| cdm_engine::supported(&u)));
        for url in links {
            self.handle_command(
                ipc::Command {
                    url: Some(url),
                    ..Default::default()
                },
                ctx,
            );
        }
        for s in other {
            let torrent = cdm_torrent::Source::magnet(&s).is_some() || torrent_file_path(&s);
            if torrent {
                self.handle_command(
                    ipc::Command {
                        url: Some(s),
                        ..Default::default()
                    },
                    ctx,
                );
            } else {
                // A file CDM can't download (a picture, a program).
                self.notice = Some((
                    "Custom Download Manager",
                    format!(
                        "Nothing to download in {item}: drop links or a .torrent file.",
                        item = s
                    ),
                ));
            }
        }
    }

    /// The system dialogs opened from the main window, answered (winui::start_pick): their
    /// work goes on.
    pub(super) fn poll_picks(&mut self, ctx: &egui::Context) {
        if let Some(f) = winui::picked(ctx, "app-torrent-file") {
            self.open_torrent_dialog(Some(f.display().to_string()), ctx);
        }
        if let Some(target) = winui::picked(ctx, "app-move-rename")
            && let Some(id) = self.move_rename_for.take()
        {
            self.start_move(id, target);
        }
        if let Some(path) = winui::picked(ctx, "app-offer-save-as")
            && let Some(serial) = self.offer_save_for.take()
        {
            self.corner.set_dest(serial, path);
        }
        if let Some(dir) = winui::picked(ctx, "app-move-many") {
            let ids = std::mem::take(&mut self.move_many_for);
            self.move_many_to(ids, dir);
        }
    }
}

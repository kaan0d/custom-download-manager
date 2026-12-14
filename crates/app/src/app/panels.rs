//! The corner cards, the tray panel, drops and the system's file dialogs.

use super::*;

impl App {
    /// A click on the tray icon with Options' "Show downloads when the notification area icon is
    /// clicked" ticked (#1365): each running download as a card in the corner, or the cards gone
    /// when they all show. With nothing running, a note says so.
    pub(super) fn toggle_tray_cards(&mut self, ctx: &egui::Context) {
        let running: Vec<u64> = self
            .items
            .iter()
            .filter(|i| i.live.is_some())
            .map(|i| i.id)
            .collect();
        let shown = self.corner.ids();
        if running.is_empty() {
            self.corner.note(
                "Downloads",
                "No download is running.".to_owned(),
                Vec::new(),
                crate::corner::NoteTag::Plain,
                5,
            );
        } else if running.iter().all(|id| shown.contains(id)) {
            running.iter().for_each(|&id| self.corner.forget(id));
        } else {
            // Until each download finishes, as Options' "until the download finishes".
            running.iter().for_each(|&id| self.corner.started(id, 0, 0));
        }
        // A hidden or minimized main window runs its pass only when asked.
        ctx.request_ui_pass(egui::ViewportId::ROOT);
    }

    /// A newer version found (the check at start, or Options' Check now): a card in the corner
    /// tells of it once, with Update (an installed copy) or Download (the release's page).
    pub(super) fn offer_update(&mut self) {
        let crate::update::State::Newer(v) = crate::update::state() else {
            return;
        };
        if self.update_offered.as_deref() == Some(v.as_str()) {
            return;
        }
        self.update_card(&v, crate::update::can_install());
        self.update_offered = Some(v);
    }

    /// The card telling of version `v`, with Update when this copy can `install` it.
    pub(super) fn update_card(&mut self, v: &str, install: bool) {
        let how = if install {
            "Update downloads and installs it, and CDM restarts by itself."
        } else {
            "Download opens its page."
        };
        self.corner.note(
            "Update available",
            format!("Custom Download Manager {v} is out. {how}"),
            vec![if install { "Update" } else { "Download" }, "Later"],
            crate::corner::NoteTag::Update,
            120,
        );
    }

    /// Update (or Download), pressed: the setup of an installed copy, else the release's page.
    pub(super) fn update_now(&mut self, ctx: &egui::Context) {
        if crate::update::can_install() {
            crate::update::install(&self.rt, ctx);
        } else {
            crate::launch::open_page(&crate::update::page());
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
                    use crate::corner::NoteTag;
                    match (self.corner.take_note(serial), button) {
                        (Some(NoteTag::Redownload(id)), 0) => self.redownload(id),
                        (Some(NoteTag::UpdateYtdlp(id)), 0) => self.update_ytdlp(id, ctx),
                        (Some(NoteTag::Setup), 0) => {
                            self.setup = crate::setup::Setup::new(crate::setup::Need::ALL);
                        }
                        (Some(NoteTag::Extension), 0) => {
                            self.setup = crate::setup::Setup::new(crate::setup::Need {
                                helpers: false,
                                extension: true,
                            });
                        }
                        (Some(NoteTag::Update), 0) => self.update_now(ctx),
                        (Some(NoteTag::Extension), _) => {
                            self.settings.extension_never_ask = true;
                            self.dirty = true;
                        }
                        _ => {}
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

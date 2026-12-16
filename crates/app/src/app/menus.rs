//! The menus and what their commands do.

use super::*;

impl App {
    /// Files dragged out of Download complete (#869) or the list (#1210) that the drop target
    /// moved: the download follows its file where the shell said it went, or remembers it went
    /// where CDM couldn't learn. Only while the download still points where the drag took the
    /// file from.
    pub(super) fn poll_dragged_out(&mut self) {
        use dialogs::DraggedFrom;
        for dialogs::Followed {
            id,
            from,
            out,
            dragged_from,
        } in dialogs::dragged_out()
        {
            let Some(item) = self.item(id).filter(|i| i.dest == from) else {
                continue;
            };
            match &out {
                dialogs::DraggedOut::Moved(to) => {
                    tracing::info!("drag out: download {id} moved with its file");
                    take_place(item, to.clone());
                    let folder = to.parent().unwrap_or(to).display().to_string();
                    item.note(match dragged_from {
                        DraggedFrom::Complete => {
                            format!("Moved to {folder}")
                        }
                        DraggedFrom::List => {
                            format!("Moved to {folder}")
                        }
                    });
                }
                dialogs::DraggedOut::MovedAway => {
                    tracing::info!("drag out: download {id}'s file moved where CDM can't follow");
                    item.moved_away = true;
                    item.note(match dragged_from {
                        DraggedFrom::Complete => "Moved out of CDM (new location unknown)",
                        DraggedFrom::List => "Moved out of CDM (new location unknown)",
                    });
                }
            }
            self.dirty = true;
        }
    }

    pub(super) fn open_item(&mut self, id: u64) {
        let Some(i) = self.items.iter().find(|i| i.id == id) else {
            return;
        };
        if i.status == Status::Complete {
            // A file that is gone opens nothing and says nothing: its row says so.
            if self.gone(i) {
                return;
            }
            let (path, moved_away) = (i.dest.clone(), i.moved_away);
            let on_disk = self.on_disk.clone();
            crate::launch::spawn("open file", move || {
                if path.exists() {
                    crate::dialogs::open_download_now(&path, moved_away);
                } else {
                    on_disk.look_now(&[path]);
                }
            });
        } else {
            // An unfinished one has nothing to open: its own window shows it.
            self.selection.set(id);
            self.show_details(id);
        }
    }

    /// `target`: the right-clicked download, if any. Stop, Resume, Remove and the queue
    /// commands act on every selected download (or the right-clicked one outside the
    /// selection); the others on one download.
    pub(super) fn run(&mut self, cmd: Cmd, target: Option<u64>, ctx: &egui::Context) {
        // The log a crash report quotes: what was asked for (commands carry no addresses).
        tracing::info!("command {cmd:?}");
        let many = self.targets(target);
        let target = target.or(self.selection.one());
        let dest = target
            .and_then(|id| self.items.iter().find(|i| i.id == id))
            .map(|i| i.dest.clone());
        // Its file dragged out of Download complete to a place CDM couldn't learn (#869).
        let moved_away = target
            .and_then(|id| self.items.iter().find(|i| i.id == id))
            .is_some_and(|i| i.moved_away);
        match cmd {
            Cmd::Exit => self.quit(ctx),
            Cmd::AddLink => {
                self.add.get_or_insert_with(|| {
                    adding::AddDownload::new(&self.settings.save_dir(&self.downloads))
                });
            }
            Cmd::UpdateNow => self.update_now(ctx),
            Cmd::SetUp => {
                self.setup = crate::setup::Setup::new(crate::setup::Need::ALL);
            }
            Cmd::ReportProblem => {
                // The log is read off the window's thread: the window never waits on the disk.
                std::thread::spawn(|| {
                    crate::set_clipboard(&crate::logs::report_text(crate::version::VERSION));
                    crate::launch::open(
                        "https://github.com/kaan0d/custom-download-manager/issues/new/choose",
                    );
                });
                self.notice = Some((
                    "Custom Download Manager",
                    "The version and the end of the log are copied. Read them, then paste them into the form that opened: nothing is sent by CDM.".to_owned(),
                ));
            }
            Cmd::CheckUpdates => {
                crate::update::check(&self.rt, ctx);
                self.run(Cmd::Options, None, ctx);
                if let Some(o) = &mut self.options {
                    o.on_tab("general");
                }
            }
            Cmd::QueueEnd(at) => self.set_queue_end(at),
            Cmd::Theme(theme) => {
                crate::options::set_theme(&mut self.settings, theme);
                self.theme_checked = None;
                self.dirty = true;
            }
            Cmd::ResumeAll => {
                let ids: Vec<u64> = self
                    .items
                    .iter()
                    .filter(|i| i.can_start())
                    .map(|i| i.id)
                    .collect();
                if !ids.is_empty() {
                    self.selection.set_many(&ids);
                    self.run(Cmd::Resume, None, ctx);
                }
            }
            Cmd::ClearFinished => self.clear_finished_by_hand(),
            Cmd::CopyAddress => {
                if let Some(i) = target.and_then(|id| self.items.iter().find(|i| i.id == id)) {
                    crate::copy_text(ctx, i.url.to_string());
                }
            }
            Cmd::Stop => {
                for id in many {
                    if self.item(id).is_some_and(|i| i.live.is_some()) {
                        self.stop_by_hand(id);
                    }
                }
            }
            Cmd::Remove => self.ask_delete(many, self.settings.delete_files),
            Cmd::Resume => {
                for id in many {
                    if self.item(id).is_some_and(|i| i.can_start()) {
                        self.start(id, true);
                    }
                }
            }
            Cmd::StopAll => self.stop_all(),
            Cmd::StartQueue(q) => self.start_queue(q),
            Cmd::QueueIn(n) => self.delay(true, &[], n),
            Cmd::StartIn(n) => self.delay(false, &many, n),
            Cmd::QueueInCustom => self.start_later = Some(dialogs::StartLater::new(Vec::new())),
            Cmd::StartInCustom => {
                if !many.is_empty() {
                    self.start_later = Some(dialogs::StartLater::new(many.clone()));
                }
            }
            Cmd::QueueAtOnce(n) => {
                self.queues[0].files_at_once = n.max(1);
                self.dirty = true;
            }
            Cmd::CancelQueueDelay => self.queue_delay = None,
            Cmd::OwnLimit(n) => self.set_own_limit(&many, model::OWN_LIMITS[n]),
            Cmd::OwnLimitCustom => {
                let chosen = self.chosen(target);
                let what = match chosen.as_slice() {
                    [one] => one.file_name.clone(),
                    more => format!("{} downloads", more.len()),
                };
                let now = chosen.first().and_then(|i| i.speed_limit);
                if !many.is_empty() {
                    self.own_limit = Some(dialogs::OwnLimit::new(many.clone(), what, now));
                    // Its own window asks in its Settings tab: shown there.
                    if let [id] = many.as_slice()
                        && self.details.contains(id)
                    {
                        super::details::details_tab(ctx, *id, 1);
                    }
                }
            }
            Cmd::CancelDelay => {
                for id in &many {
                    self.delays.remove(id);
                }
            }
            Cmd::StopQueue(q) => self.stop_queue(q),
            Cmd::AddToQueue(q) => {
                // "Move to queue" for a download already in one: it leaves that queue.
                let done: Vec<u64> = many
                    .iter()
                    .copied()
                    .filter(|id| {
                        self.items
                            .iter()
                            .any(|i| i.id == *id && i.status == Status::Complete)
                    })
                    .collect();
                for id in many {
                    // Finished files stay out of the queue.
                    if done.contains(&id) {
                        continue;
                    }
                    for (k, other) in self.queues.iter_mut().enumerate() {
                        if k != q {
                            other.items.retain(|x| *x != id);
                        }
                    }
                    if !self.queues[q].items.contains(&id) {
                        self.queues[q].items.push(id);
                    }
                }
                self.dirty = true;
            }
            Cmd::RemoveFromQueue => {
                for id in many {
                    for q in &mut self.queues {
                        q.items.retain(|x| *x != id);
                    }
                }
                self.dirty = true;
            }
            Cmd::Open => {
                if let Some(id) = target {
                    self.open_item(id);
                }
            }
            Cmd::Details => {
                if let Some(id) = target {
                    self.show_details(id);
                }
            }
            Cmd::Keep => {
                if let Some(id) = target {
                    self.keep_by_hand(id);
                }
            }
            Cmd::RefreshAddress => {
                // As IDM: the page the link came from opens, so a fresh link can be taken
                // there, and the download resumes from it.
                // The page the browser started it from, whole, not its Referer, which is often
                // the site's home page alone (#607); the Referer when that isn't known.
                // Until it starts again, it waits for a new address: the browser's next download
                // of the same file gives it one (`take_fresh_address`).
                if let Some(id) = target {
                    let page = self
                        .items
                        .iter()
                        .find(|i| i.id == id)
                        .and_then(|i| i.web_page().map(str::to_owned));
                    if let Some(item) = self
                        .item(id)
                        .filter(|i| i.live.is_none() && i.status != Status::Complete)
                    {
                        if !item.waits_for_address {
                            item.note("Waiting for a new link from the browser");
                        }
                        item.waits_for_address = true;
                        self.dirty = true;
                    }
                    if let Some(page) = page {
                        crate::launch::open(page);
                    }
                }
            }
            Cmd::OpenWith => {
                if let Some(d) = dest {
                    dialogs::open_download_with(&d, moved_away);
                }
            }
            Cmd::OpenFolder => {
                if let Some(d) = dest {
                    dialogs::show_download_in_folder(&d, moved_away);
                }
            }
            Cmd::LimiterOn | Cmd::LimiterOff => {
                self.settings.global_limit_on = cmd == Cmd::LimiterOn;
                self.reapply_helper_limits();
                self.dirty = true;
            }
            Cmd::LimiterSettings => {
                self.run(Cmd::Options, None, ctx);
                if let Some(o) = &mut self.options {
                    o.on_tab("speed");
                }
            }
            Cmd::VideoPage => {
                if self.video_dlg.is_none() {
                    self.video_dlg = Some(self.video_dialog(None));
                }
            }
            Cmd::AddMagnet => self.open_torrent_dialog(None, ctx),
            Cmd::TorrentRecheck => {
                if let Some(id) = target {
                    self.torrent_act(id, crate::torrents::Act::Recheck);
                }
            }
            Cmd::TorrentReannounce => {
                if let Some(id) = target {
                    self.torrent_act(id, crate::torrents::Act::Reannounce);
                }
            }
            Cmd::TorrentInOrder | Cmd::TorrentEndsFirst => {
                if let Some(id) = target {
                    self.toggle_torrent_order(id, matches!(cmd, Cmd::TorrentInOrder));
                }
            }
            // Its files are listed in its own window, and the trackers are added in its Settings.
            Cmd::TorrentAddTrackers => {
                let torrent = |i: &&Item| i.torrent.is_some();
                if let Some(i) = target
                    .and_then(|id| self.items.iter().find(|i| i.id == id))
                    .filter(torrent)
                {
                    let id = i.id;
                    self.add_trackers = Some(crate::torrentdlg::AddTrackers::new(id));
                    self.show_details(id);
                    super::details::details_tab(ctx, id, 1);
                }
            }
            Cmd::TorrentFiles => {
                if let Some(id) =
                    target.filter(|id| self.item(*id).is_some_and(|i| i.torrent.is_some()))
                {
                    self.show_details(id);
                    super::details::details_tab(ctx, id, 0);
                }
            }
            Cmd::TorrentCopyMagnet => {
                // With its trackers, from the .torrent kept for it; else the list's address.
                let found = target.and_then(|id| self.items.iter().find(|i| i.id == id));
                if let Some((spec, url)) = found.and_then(|i| i.torrent.as_ref().zip(Some(&i.url)))
                {
                    let link =
                        crate::torrents::magnet_of(&spec.hash).unwrap_or_else(|| url.to_string());
                    crate::copy_text(ctx, link);
                }
            }
            Cmd::OpenTorrentFile => {
                let kind = "Torrent files".to_owned();
                let title = "Open torrent file".to_owned();
                winui::start_pick(ctx, "app-torrent-file", move || {
                    crate::winui::file_dialog(&title)
                        .add_filter(kind, &["torrent"])
                        .pick_file()
                });
            }
            Cmd::Options => {
                if self.options.is_none() {
                    self.options = Some(crate::options::OptionsDialog::new(
                        &self.settings,
                        &self.downloads,
                    ));
                } else {
                    dialogs::raise(ctx, dialogs::dialog_viewport("options"));
                }
            }
            Cmd::Redownload => {
                if let Some(id) = target
                    && self.can_redownload(id)
                    && let Some(item) = self.items.iter().find(|i| i.id == id)
                {
                    let text = format!(
                        "Download \"{name}\" again from the start? The finished file is replaced when the new one completes.",
                        name = item.file_name
                    );
                    self.corner.note(
                        "Download again",
                        text,
                        vec!["Download again", "Cancel"],
                        crate::corner::NoteTag::Redownload(id),
                        30,
                    );
                }
            }
            Cmd::MoveRename => {
                if many.len() > 1 {
                    self.move_many(many);
                } else if let Some(id) = target {
                    self.move_rename(id);
                }
            }
            Cmd::Arrange(col) => self.list.sort = col.map(|c| (c, true)),
            Cmd::SelectAll => {
                let ids = self.shown_ids();
                self.selection.apply(crate::selection::Pick::All, &ids);
            }
        }
    }

    /// IDM 6.42's list menu (notes/ui-spec/menus.md "Context menus"): on a row, or on blank
    /// space (`None`: nothing selected, almost everything greyed).
    /// The list's right-click menu. With several downloads selected it acts on all of them
    /// (Resume, Stop, Remove, queues); commands for one download need one.
    /// View → Arrange files, also on the list's blank space.
    pub(super) fn arrange_menu(&self) -> MenuEntry<Cmd> {
        use MenuEntry::{Item as I, Sub};
        Sub("Sort by", true, {
            let sorted = self.list.sort.map(|s| s.0);
            let by = |label, col: Option<usize>| I(label, Cmd::Arrange(col), true, sorted == col);
            vec![
                by("&Order added", None),
                by("File &name", Some(0)),
                by("&Size", Some(2)),
                by("Stat&us", Some(3)),
                by("&Time left", Some(4)),
                by("Sp&eed", Some(5)),
                by("&Last try", Some(6)),
                by("Date &added", Some(list::ADDED)),
                by("&Description", Some(7)),
                by("&Folder", Some(list::SAVE_TO)),
            ]
        })
    }

    /// The entries of the popup menu `kind`, and the download it acts on.
    pub(super) fn popup_entries(&self, kind: Popup) -> (Vec<MenuEntry<Cmd>>, Option<u64>) {
        match kind {
            Popup::Item(None) => (self.blank_entries(), None),
            Popup::Item(id) => (self.item_entries(id), id),
            Popup::More(id) => (self.file_entries(id), Some(id)),
            Popup::Bar(n) => (self.bar_entries(n), None),
        }
    }

    /// Speed limit ▸ for the chosen downloads (`target`, else the selection): the one they all
    /// have is ticked.
    pub(super) fn limit_menu(&self, target: Option<u64>) -> MenuEntry<Cmd> {
        use MenuEntry::{Item as I, Sep, Sub};
        const LABELS: [&str; 5] = ["&No limit", "100 KB/s", "500 KB/s", "1 MB/s", "5 MB/s"];
        let chosen = self.chosen(target);
        let first = chosen.first().map(|i| i.speed_limit);
        let same = first.filter(|f| chosen.iter().all(|i| i.speed_limit == *f));
        let mut entries: Vec<MenuEntry<Cmd>> = (LABELS.iter().enumerate())
            .map(|(n, l)| {
                I(
                    l,
                    Cmd::OwnLimit(n),
                    true,
                    same == Some(model::OWN_LIMITS[n]),
                )
            })
            .collect();
        entries.insert(1, Sep);
        let custom = same.is_some_and(|s| !model::OWN_LIMITS.contains(&s));
        entries.extend([Sep, I("&Custom...", Cmd::OwnLimitCustom, true, custom)]);
        Sub("Speed limit", !chosen.is_empty(), entries)
    }

    /// The menu bar's menu `n` ([`main_window::BAR`]): File, Tasks, Options (the everyday settings, and All options for the window), Help.
    pub(super) fn bar_entries(&self, n: usize) -> Vec<MenuEntry<Cmd>> {
        use MenuEntry::{Item as I, Sep, Sub};
        let queue = &self.queues[0];
        match n {
            0 => vec![
                I("Add link...", Cmd::AddLink, true, false),
                I("Open torrent file...", Cmd::OpenTorrentFile, true, false),
                I("Add magnet link...", Cmd::AddMagnet, true, false),
                I("Download video from a page...", Cmd::VideoPage, true, false),
                Sep,
                I("Exit", Cmd::Exit, true, false),
            ],
            1 => {
                let end = self.queue_end();
                vec![
                    I(
                        "Resume all",
                        Cmd::ResumeAll,
                        self.items.iter().any(|i| i.can_start()),
                        false,
                    ),
                    I("Pause all", Cmd::StopAll, self.can_stop_all(), false),
                    Sep,
                    I(
                        if self.queue_paused {
                            "Resume queue"
                        } else {
                            "Start queue"
                        },
                        Cmd::StartQueue(0),
                        !queue.running && !queue.items.is_empty(),
                        false,
                    ),
                    I("Pause queue", Cmd::StopQueue(0), queue.running, false),
                    Sub(
                        "Downloads at once",
                        true,
                        (1..=16)
                            .map(|n| {
                                I(
                                    crate::chrome::label(&n.to_string()),
                                    Cmd::QueueAtOnce(n),
                                    true,
                                    n == queue.files_at_once.clamp(1, 16),
                                )
                            })
                            .collect(),
                    ),
                    if self.queue_delay.is_some() {
                        I("Cancel delayed start", Cmd::CancelQueueDelay, true, false)
                    } else {
                        Sub(
                            "Start queue in",
                            !queue.running && !queue.items.is_empty(),
                            (crate::queue::DELAYS.iter().enumerate())
                                .map(|(n, (l, _))| I(l, Cmd::QueueIn(n), true, false))
                                .chain([I("Custom...", Cmd::QueueInCustom, true, false)])
                                .collect(),
                        )
                    },
                    Sub(
                        "When all downloads finish",
                        true,
                        (main_window::QUEUE_ENDS.iter().enumerate())
                            .map(|(n, l)| I(l, Cmd::QueueEnd(n), true, n == end))
                            .collect(),
                    ),
                    Sep,
                    I(
                        "Select all",
                        Cmd::SelectAll,
                        !self.shown_ids().is_empty(),
                        false,
                    ),
                    I(
                        "Clear finished",
                        Cmd::ClearFinished,
                        self.items.iter().any(|i| i.status == Status::Complete),
                        false,
                    ),
                ]
            }
            2 => {
                let theme = crate::options::theme_of(&self.settings);
                let on = self.settings.global_limit_on;
                vec![
                    I(
                        "Limit all downloads",
                        if on { Cmd::LimiterOff } else { Cmd::LimiterOn },
                        true,
                        on,
                    ),
                    I("Speed limit settings...", Cmd::LimiterSettings, true, false),
                    Sep,
                    Sub(
                        "Theme",
                        true,
                        (crate::options::THEMES.iter().enumerate())
                            .map(|(n, l)| I(l, Cmd::Theme(n), true, n == theme))
                            .collect(),
                    ),
                    Sep,
                    I("All options...", Cmd::Options, true, false),
                ]
            }
            _ => vec![
                I("Set up video and browser", Cmd::SetUp, true, false),
                I("Report a problem", Cmd::ReportProblem, true, false),
                if matches!(crate::update::state(), crate::update::State::Newer(_)) {
                    I("Install update", Cmd::UpdateNow, true, false)
                } else {
                    I(
                        "Check for updates",
                        Cmd::CheckUpdates,
                        crate::update::state() != crate::update::State::Checking,
                        false,
                    )
                },
            ],
        }
    }

    /// Right-click on the list's blank space: what applies to the whole list (IDM greys the
    /// download menu there).
    pub(super) fn blank_entries(&self) -> Vec<MenuEntry<Cmd>> {
        use MenuEntry::{Item as I, Sep};
        vec![
            I(
                "Select &all",
                Cmd::SelectAll,
                !self.shown_ids().is_empty(),
                false,
            ),
            self.arrange_menu(),
            Sep,
            I(
                "&Clear finished",
                Cmd::ClearFinished,
                self.items.iter().any(|i| i.status == Status::Complete),
                false,
            ),
        ]
    }

    /// The menu behind a row's three dots: what is done with its file. The right-click menu
    /// ([`Self::item_entries`]) is what is done with the download.
    pub(super) fn file_entries(&self, id: u64) -> Vec<MenuEntry<Cmd>> {
        use MenuEntry::{Item as I, Sep, Sub};
        let chosen = self.chosen(Some(id));
        let it = (chosen.len() == 1).then(|| chosen[0]);
        let there = it.is_some_and(|i| !self.gone(i));
        let done = there && it.is_some_and(|i| i.status == Status::Complete);
        // A torrent's folder is there while it downloads (#354).
        let folder = done || there && it.is_some_and(|i| i.torrent.is_some());
        // Several selected: enabled when one of them can go; the others are said to stay (#333).
        let movable = chosen.iter().any(|i| can_move(i));
        let any = !chosen.is_empty();
        vec![
            I("Details", Cmd::Details, it.is_some(), false),
            Sep,
            I(
                "Resume",
                Cmd::Resume,
                chosen.iter().any(|i| i.can_start()),
                false,
            ),
            Sub(
                "Start in",
                chosen.iter().any(|i| i.can_start()),
                (crate::queue::DELAYS.iter().enumerate())
                    .map(|(n, (l, _))| I(l, Cmd::StartIn(n), true, false))
                    .chain([Sep, I("&Custom...", Cmd::StartInCustom, true, false)])
                    .collect(),
            ),
            I(
                "Cancel delayed start",
                Cmd::CancelDelay,
                chosen.iter().any(|i| self.delays.contains_key(&i.id)),
                false,
            ),
            I(
                "Stop",
                Cmd::Stop,
                chosen.iter().any(|i| i.live.is_some()),
                false,
            ),
            self.limit_menu(Some(id)),
            Sep,
            I("Open", Cmd::Open, done, false),
            I("Open with...", Cmd::OpenWith, done, false),
            I("Open folder", Cmd::OpenFolder, folder, false),
            Sep,
            I("Move or rename (Ctrl+M)", Cmd::MoveRename, movable, false),
            I("Copy link", Cmd::CopyAddress, it.is_some(), false),
            Sep,
            // A running one is cancelled and goes, as with the Delete key (`ask_delete`); with
            // files, after the question.
            I("Delete", Cmd::Remove, any, false),
        ]
    }

    /// Its finished file was last seen to be gone from its place (looked at beside the window).
    pub(super) fn gone(&self, i: &Item) -> bool {
        i.status == Status::Complete && self.on_disk.last(&i.dest) == Some(false)
    }

    pub(super) fn item_entries(&self, id: Option<u64>) -> Vec<MenuEntry<Cmd>> {
        use MenuEntry::{Item as I, Sep, Sub};
        let chosen = if id.is_some() {
            self.chosen(id)
        } else {
            Vec::new()
        };
        let it = (chosen.len() == 1).then(|| chosen[0]);
        let sel = it.is_some();
        let done = it.is_some_and(|i| i.status == Status::Complete);
        let live = it.is_some_and(|i| i.live.is_some());
        let any = !chosen.is_empty();
        let any_live = chosen.iter().any(|i| i.live.is_some());
        let any_resumable = chosen.iter().any(|i| i.can_start());
        let all_done = any && chosen.iter().all(|i| i.status == Status::Complete);
        let queue_of = |q: &Queue| chosen.iter().all(|i| q.items.contains(&i.id)) && any;
        let in_queue = self
            .queues
            .iter()
            .any(|q| chosen.iter().any(|i| q.items.contains(&i.id)));
        // The queue they can go to, when not in it already; finished files stay out.
        let targets: Vec<MenuEntry<Cmd>> = self
            .queues
            .iter()
            .enumerate()
            .filter(|(_, q)| !queue_of(q) && !all_done)
            .map(|(q, queue)| {
                I(
                    crate::chrome::label(&queue.name.replace('&', "&&")),
                    Cmd::AddToQueue(q),
                    true,
                    false,
                )
            })
            .collect();
        let redo = it.is_some_and(|i| self.can_redownload(i.id));
        let torrent = it.and_then(|i| i.torrent.as_ref().map(|t| (i, t)));
        let there = done && it.is_some_and(|i| !self.gone(i));
        let mut entries = vec![
            I("Open", Cmd::Open, there, false),
            I("Open folder", Cmd::OpenFolder, there, false),
            I("Details", Cmd::Details, sel, false),
            Sep,
            I("Resume download", Cmd::Resume, any_resumable, false),
            I("Stop download", Cmd::Stop, any_live, false),
            I("Download again", Cmd::Redownload, redo, false),
            I(
                "Get new link",
                Cmd::RefreshAddress,
                sel && !live && !done,
                false,
            ),
            Sep,
            Sub(
                if in_queue {
                    "Move to queue"
                } else {
                    "Add to queue"
                },
                any,
                targets,
            ),
            I("Remove from queue", Cmd::RemoveFromQueue, in_queue, false),
            Sep,
            self.limit_menu(id),
            Sep,
            I("Delete", Cmd::Remove, any, false),
            Sep,
            I(
                "Select &all",
                Cmd::SelectAll,
                !self.shown_ids().is_empty(),
                false,
            ),
        ];
        // A torrent's own actions (#39), after Refresh download address.
        if let Some((i, spec)) = torrent {
            let busy = self.torrent_host.busy(&spec.hash);
            // Running or shared now (the session has it going): Reannounce has someone to ask.
            let going = self
                .torrent_host
                .get()
                .and_then(|t| t.seen(&spec.hash))
                .is_some_and(|s| {
                    matches!(
                        s.phase,
                        cdm_torrent::Phase::Downloading | cdm_torrent::Phase::Finished
                    )
                });
            let at = entries
                .iter()
                .position(|e| matches!(e, I(_, Cmd::RefreshAddress, _, _)))
                .map_or(entries.len(), |p| p + 1);
            entries.insert(
                at,
                Sub(
                    "Torrent",
                    true,
                    vec![
                        I("Files...", Cmd::TorrentFiles, true, false),
                        Sep,
                        I(
                            "Check files again",
                            Cmd::TorrentRecheck,
                            !busy && i.status != Status::Queued,
                            false,
                        ),
                        I(
                            "Contact trackers again",
                            Cmd::TorrentReannounce,
                            !busy && going,
                            false,
                        ),
                        I("Add trackers...", Cmd::TorrentAddTrackers, !busy, false),
                        Sep,
                        I(
                            "Download in order",
                            Cmd::TorrentInOrder,
                            true,
                            spec.in_order,
                        ),
                        I(
                            "Download first and last pieces first",
                            Cmd::TorrentEndsFirst,
                            spec.in_order,
                            spec.in_order && spec.ends_first,
                        ),
                        Sep,
                        I("Copy magnet link", Cmd::TorrentCopyMagnet, true, false),
                    ],
                ),
            );
        }
        entries
    }

    // ---- painting --------------------------------------------------------------------------

    pub(super) fn open_popup(&mut self, kind: Popup, at: Pos2) {
        self.popup_serial += 1;
        self.popup = Some((kind, at, self.popup_serial));
    }
}

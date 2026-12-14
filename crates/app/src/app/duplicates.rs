//! The same download asked for again, and files gone from the disk.

use super::*;

impl App {
    /// A new download that the first row `same` finds already is: what becomes of it
    /// ([`duplicate_step`]). One whose finished file is gone is replaced (its row goes) here.
    pub(super) fn duplicate_of(&mut self, same: impl Fn(&Item) -> bool) -> DupStep {
        let found = self
            .items
            .iter()
            .find(|i| same(i))
            .map(|i| (i.id, i.status, i.dest.clone()));
        let found = match found {
            // Whether its finished file is still there: looked at beside the window, never here.
            Some((dup, Status::Complete, dest)) => match &self.gone_known {
                Some((id, at, gone)) if *id == dup && *at == dest => Some((dup, *gone)),
                _ => {
                    self.look_gone(dup, dest);
                    return DupStep::Look(dup);
                }
            },
            Some((dup, ..)) => Some((dup, false)),
            None => None,
        };
        let step = duplicate_step(found);
        match step {
            // #342: a finished file moved or deleted leaves nothing to duplicate: the old row
            // goes and this is an ordinary new download.
            DupStep::Replace(dup) => self.replace(dup, false),
            DupStep::Add | DupStep::Look(_) => {}
        }
        step
    }

    /// Look beside the window whether finished download `dup`'s file at `dest` is gone (#342),
    /// once for all the adds that wait for it ([`Self::wait_gone`]).
    pub(super) fn look_gone(&mut self, dup: u64, dest: PathBuf) {
        if self
            .gone_looks
            .iter()
            .any(|l| l.dup == dup && l.dest == dest)
        {
            return;
        }
        let (tx, answer) = std::sync::mpsc::channel();
        let (check, at, repaint) = (self.gone_check.clone(), dest.clone(), self.ui_ctx.clone());
        crate::launch::spawn("duplicate", move || {
            let began = Instant::now();
            let gone = check(&at);
            // What a disk held, for a report's log.
            if began.elapsed() >= Duration::from_secs(1) {
                tracing::info!(
                    "duplicate: a finished file took {} ms to look at, beside the window",
                    began.elapsed().as_millis()
                );
            }
            let _ = tx.send(gone);
            repaint.request_repaint();
        });
        self.gone_looks.push(GoneLook {
            dup,
            dest,
            answer,
            waiting: Vec::new(),
        });
    }

    /// `pending` is checked again once `dup`'s file has been looked at ([`DupStep::Look`]).
    pub(super) fn wait_gone(&mut self, dup: u64, pending: Pending) {
        match self.gone_looks.iter_mut().find(|l| l.dup == dup) {
            Some(look) => look.waiting.push(pending),
            // `look_gone` always leaves a look for `dup` before this.
            None => debug_assert!(false, "no look for {dup}"),
        }
    }

    /// Each frame: the finished files looked at for the duplicate check that answered; the adds
    /// that waited go through the check again with the answer (the row may have left the list,
    /// or changed, meanwhile: then they are checked afresh).
    pub(super) fn apply_gone_looks(&mut self, ctx: &egui::Context) {
        let mut came = Vec::new();
        self.gone_looks.retain_mut(|l| match l.answer.try_recv() {
            Ok(gone) => {
                came.push((l.dup, l.dest.clone(), gone, std::mem::take(&mut l.waiting)));
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                came.push((l.dup, l.dest.clone(), false, std::mem::take(&mut l.waiting)));
                false
            }
        });
        for (dup, dest, gone, waiting) in came {
            for pending in waiting {
                self.gone_known = Some((dup, dest.clone(), gone));
                self.duplicate_again(pending, ctx);
            }
            self.gone_known = None;
        }
    }

    /// A download whose address is already in the list: true when adding `url` goes on now
    /// (under a numbered name); false while the one there is looked at (`pending` waits).
    pub(super) fn duplicate_gate(
        &mut self,
        url: &url::Url,
        name: Option<&str>,
        pending: impl FnOnce() -> Pending,
    ) -> bool {
        let same = |i: &Item| {
            i.url == *url
                && match (name, i.browser_file_name.as_deref()) {
                    (Some(new), Some(old)) => new == old,
                    // A list saved before #2244 has only the local name. A positively identified
                    // browser download with a different name should not overwrite that older file.
                    (Some(new), None)
                        if (i.context.size.is_some() || i.context.mime.is_some())
                            && i.page.is_some() =>
                    {
                        new == i.file_name
                    }
                    _ => true,
                }
        };
        match self.duplicate_of(same) {
            DupStep::Add | DupStep::Replace(..) => true,
            DupStep::Look(dup) => {
                self.wait_gone(dup, pending());
                false
            }
        }
    }

    /// Download video's Download now / Later, or the browser's quality menu's choice
    /// (`from_menu`), through the same check as any other download: the same page in the same
    /// quality is a duplicate, another quality is not. A question opens its own window (CDM's
    /// stays where it is). What became of it.
    pub(super) fn add_video_checked(&mut self, mut add: crate::videodlg::VideoAdd) -> DupStep {
        // The Subtitles choice is offered again for the next video (#68), whatever comes of
        // this one.
        if let Some(subs) = add.remember.take() {
            self.settings.video_subs = subs;
            self.dirty = true;
        }
        // Picked again for a video that waits for a new address: it takes it and goes on from
        // what it has, not a new row.
        if let Some(id) = waiting_video(&self.items, &add)
            && self.item(id).is_some()
        {
            let preloaded = kept_lookup(add.preloaded.take(), VideoGoes::Start, Instant::now());
            let item = self.item(id).expect("just found");
            item.note("New address from the browser: going on from it");
            if let Some(page) = add.context.page_url.clone().filter(|p| !p.is_empty()) {
                item.page = Some(page);
            }
            item.context = add.context;
            item.preloaded = preloaded;
            take_address(item, add.page);
            self.dirty = true;
            self.start(id, true);
            return DupStep::Add;
        }
        let (address, selector) = (add.page.clone(), add.selector.clone());
        let page = add.context.page_url.clone().filter(|p| !p.is_empty());
        let duration = add.duration;
        // A part (#1662) is another file than the whole video, or than another part of it.
        let part = add.part;
        let same = |i: &Item| {
            same_video(i, &address, page.as_deref(), duration, &selector)
                .filter(|_| i.video.as_ref().is_some_and(|v| v.part == part))
        };
        // Its very address, as any download's; a video only likely the same is added beside it.
        let step = self.duplicate_of(|i| same(i) == Some(SameVideo::Address));
        match video_route(step, add) {
            VideoRoute::Add(add) => self.add_video(*add),
            VideoRoute::Look(dup, pending) => self.wait_gone(dup, pending),
        }
        step
    }

    /// What was asked about a download that has left the list meanwhile: checked afresh, as
    /// when it came (it may be a duplicate of another, or of nothing now).
    pub(super) fn duplicate_again(&mut self, pending: Pending, ctx: &egui::Context) {
        match pending {
            Pending::Command(cmd) => self.handle_command(*cmd, ctx),
            Pending::Video(add) => {
                self.add_video_checked(*add);
            }
        }
    }

    /// [`Self::overwrite`]; `yt_dlp`: a video's files left by yt-dlp go too, so that the new
    /// copy takes the same name ([`replaced_files`]).
    /// Its files go beside the window (#1170), in order with the other deletes; the new copy
    /// that comes under its name looks at the folder, and starts writing, once they are gone.
    pub(super) fn replace(&mut self, id: u64, yt_dlp: bool) {
        let Some(doomed) = replaced(&self.items, id, yt_dlp) else {
            return;
        };
        self.deleter.delete(vec![doomed]);
        self.delete(id);
    }
}

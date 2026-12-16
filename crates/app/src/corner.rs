//! The corner panel (Options → Notifications): a small window in a corner of the screen, never
//! one in the middle, with a card for each download it tells of. A card slides in from the
//! screen's edge, has a × of its own, and goes once its time is up (a line along its foot runs
//! down; the pointer over it holds the time). A running download's card shows how far it is; a
//! finished one's offers Open and Open folder, and a grip to drag the file out into a folder or
//! an app. A download the browser hands over, when Options asks first, is a card too (an
//! offer): its name, size and site, and Download or Cancel. Its time up queues it for later,
//! never loses it (the browser gave its own copy up). Save as picks its name and folder first;
//! Cancel with other offers waiting asks whether to cancel them too.
//!
//! A note is a card too: what the app tells (a move that was refused, a file that could not
//! be deleted) or asks (Download again?) in place of a window of its own. It has a title, a
//! few lines of text and, for a question, buttons; its time up closes it unanswered.
//!
//! A borderless window that never takes the focus ([`crate::chrome::PopupLook::Menu`]): a card
//! that comes while you type never steals the keys.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::{CornerRadius, Pos2, Rect, Stroke, StrokeKind, Vec2, ViewportId, pos2, vec2};
use url::Url;

use crate::ink::{self, Look};
use crate::model::{self, Item};

/// The panel's width, a card's heights, and the room between cards and round the panel.
const W: f32 = 320.0;
const RUNNING_H: f32 = 58.0;
const DONE_H: f32 = 88.0;
const OFFER_H: f32 = 88.0;
const GAP: f32 = 8.0;
/// How long a card takes to slide in.
const SLIDE: Duration = Duration::from_millis(220);
/// The most cards shown at once; older ones go first.
const MOST: usize = 4;

/// What a card tells of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Running,
    Finished,
}

struct Card {
    id: u64,
    kind: Kind,
    born: Instant,
    /// When it goes; none: while its download runs (Options' "Until the download finishes").
    until: Option<Instant>,
    /// Its whole time, for the line along its foot.
    span: Duration,
}

/// A download the browser handed over, asking whether to download it.
struct OfferCard {
    serial: u64,
    url: Url,
    cmd: cdm_ipc::Command,
    name: String,
    size: Option<u64>,
    site: String,
    born: Instant,
    until: Option<Instant>,
    span: Duration,
    /// Where Save as put it; none: the folder and name the app chooses.
    dest: Option<PathBuf>,
    /// Cancel was pressed with other offers waiting: the card asks whether to cancel them too.
    asking: bool,
}

/// What a note is about, given back with the button pressed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoteTag {
    /// Only told: no button.
    Plain,
    /// Download this one again from the start.
    Redownload(u64),
    /// Bring yt-dlp up to date and try this video again.
    UpdateYtdlp(u64),
    /// The first start's offer: the video helpers and the browser extension (setup.rs).
    Setup,
    /// A week on, the browser extension offered again (extension.rs).
    Extension,
    /// A newer version of CDM is out (update.rs).
    Update,
}

/// What the app tells or asks, in a card of its own.
struct NoteCard {
    serial: u64,
    title: String,
    text: String,
    /// The first is the main one.
    buttons: Vec<&'static str>,
    tag: NoteTag,
    born: Instant,
    until: Instant,
    span: Duration,
}

/// What a card asks the app to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Open(u64),
    OpenFolder(u64),
    /// The card itself was clicked: the main window, with the download selected.
    Show(u64),
    /// An offer's Download (the serial [`Corner::take`] answers to).
    Accept(u64),
    /// An offer's time is up: it goes to the queue to download later.
    Queue(u64),
    /// An offer's Cancel or ×.
    Decline(u64),
    /// An offer's Save as: the app asks for the file name and folder ([`Corner::set_dest`]).
    SaveAs(u64),
    /// An offer's Cancel, and the answer Yes to cancelling every other waiting one too.
    DeclineAll(u64),
    /// A note's button (its serial, the button's place in its list): [`Corner::take_note`].
    Note(u64, usize),
}

/// The panel's cards; nothing shows while there are none.
#[derive(Default)]
pub struct Corner {
    cards: Vec<Card>,
    offers: Vec<OfferCard>,
    notes: Vec<NoteCard>,
    serial: u64,
    /// The pointer (screen pixels) when the latest card came: the panel is on its screen, and
    /// stays there while the pointer goes elsewhere.
    pointer: Option<(i32, i32)>,
}

/// One row of the panel.
enum Slot<'a> {
    Card(&'a Card),
    Offer(&'a OfferCard),
    Note(&'a NoteCard),
}

impl Slot<'_> {
    fn height(&self, ctx: &egui::Context) -> f32 {
        match self {
            Slot::Card(c) => card_h(c.kind),
            Slot::Offer(_) => OFFER_H,
            Slot::Note(n) => note_h(ctx, n),
        }
    }
}

/// Its viewport.
fn viewport() -> ViewportId {
    ViewportId::from_hash_of("corner-panel")
}

/// Its window's title: never shown (it has no title bar), read out by screen readers.
fn title() -> &'static str {
    "Downloads"
}

impl Corner {
    /// A download started. `mode`: Options' `notify_mode`; `secs`: how long a card shows.
    pub fn started(&mut self, id: u64, mode: u8, secs: u32) {
        let until = match mode {
            0 => None,
            1 | 2 => Some(Duration::from_secs(u64::from(secs))),
            _ => return,
        };
        self.put(id, Kind::Running, until);
    }

    /// A download finished: its card says so for `secs` (its running card turns into it).
    pub fn finished(&mut self, id: u64, mode: u8, secs: u32) {
        if matches!(mode, 1 | 4) {
            self.cards.retain(|c| c.id != id);
            return;
        }
        self.put(
            id,
            Kind::Finished,
            Some(Duration::from_secs(u64::from(secs))),
        );
    }

    /// The download is gone, stopped or failed: its running card goes.
    pub fn forget(&mut self, id: u64) {
        self.cards.retain(|c| c.id != id);
    }

    fn put(&mut self, id: u64, kind: Kind, span: Option<Duration>) {
        let now = Instant::now();
        let born = match self.cards.iter().position(|c| c.id == id) {
            // A running card that turns into a finished one stays where it is, without sliding.
            Some(at) => self.cards.remove(at).born,
            None => now,
        };
        let span = span.unwrap_or_default();
        self.pointer = None;
        self.cards.push(Card {
            id,
            kind,
            born,
            until: (!span.is_zero()).then(|| now + span),
            span,
        });
        while self.cards.len() > MOST {
            self.cards.remove(0);
        }
    }

    #[cfg(test)]
    pub fn offered(&self) -> usize {
        self.offers.len()
    }

    /// The browser handed over `url` (`cmd`): a card asks whether to download it. `mode`, `secs`:
    /// as for [`Corner::started`]; a card that asks has no time limit while "until the download
    /// finishes" is chosen. The same address again adds no second card.
    pub fn offer(&mut self, url: Url, cmd: cdm_ipc::Command, mode: u8, secs: u32) {
        if self.offers.iter().any(|o| o.url == url) {
            return;
        }
        tracing::info!("window opened: offer-card");
        let name = cmd
            .name
            .clone()
            .unwrap_or_else(|| model::browser_guess(&url, &cmd));
        let span = Duration::from_secs(if mode == 0 { 0 } else { u64::from(secs) });
        let now = Instant::now();
        self.serial += 1;
        self.pointer = None;
        self.offers.push(OfferCard {
            serial: self.serial,
            name: cdm_engine::naming::sanitize(&name),
            size: cmd.size,
            site: crate::freshlink::site(&url).unwrap_or_default(),
            born: now,
            until: (!span.is_zero()).then(|| now + span),
            span,
            dest: None,
            asking: false,
            url,
            cmd,
        });
    }

    /// Tell or ask: a note with `title` and `text`, and `buttons` (none: only told). It goes
    /// after `secs`, unanswered. The same words again add no second note. Its serial.
    pub fn note(
        &mut self,
        title: &str,
        text: String,
        buttons: Vec<&'static str>,
        tag: NoteTag,
        secs: u64,
    ) -> u64 {
        if let Some(n) = self
            .notes
            .iter()
            .find(|n| n.title == title && n.text == text)
        {
            return n.serial;
        }
        tracing::info!("window opened: note-card {title}");
        let now = Instant::now();
        self.serial += 1;
        self.pointer = None;
        let span = Duration::from_secs(secs);
        self.notes.push(NoteCard {
            serial: self.serial,
            title: title.to_owned(),
            text,
            buttons,
            tag,
            born: now,
            until: now + span,
            span,
        });
        self.serial
    }

    /// The note answered: what it was about.
    pub fn take_note(&mut self, serial: u64) -> Option<NoteTag> {
        let at = self.notes.iter().position(|n| n.serial == serial)?;
        Some(self.notes.remove(at).tag)
    }

    /// An offer's Save as box starts in this folder (none: the app's) with this name.
    pub fn save_start(&self, serial: u64) -> Option<(Option<PathBuf>, String)> {
        let o = self.offers.iter().find(|o| o.serial == serial)?;
        let dir = o
            .dest
            .as_ref()
            .and_then(|d| d.parent().map(PathBuf::from))
            .or_else(|| o.cmd.dir.clone().map(PathBuf::from));
        Some((dir, o.name.clone()))
    }

    /// The offer's file is saved at `path` (Save as).
    pub fn set_dest(&mut self, serial: u64, path: PathBuf) {
        if let Some(o) = self.offers.iter_mut().find(|o| o.serial == serial) {
            if let Some(n) = path.file_name() {
                o.name = cdm_engine::naming::sanitize(&n.to_string_lossy());
            }
            o.dest = Some(path);
        }
    }

    /// The offer answered: its address and the browser's request.
    pub fn take(&mut self, serial: u64) -> Option<(Url, cdm_ipc::Command)> {
        let at = self.offers.iter().position(|o| o.serial == serial)?;
        Some(answered(self.offers.remove(at)))
    }

    /// Every offer still open (the app quits): none is lost.
    pub fn take_all(&mut self) -> Vec<(Url, cdm_ipc::Command)> {
        self.offers.drain(..).map(answered).collect()
    }

    /// The downloads its cards are of.
    pub fn ids(&self) -> Vec<u64> {
        self.cards.iter().map(|c| c.id).collect()
    }

    /// Draw the panel in screen corner `corner` (0 top left, 1 top right, 2 bottom left, 3
    /// bottom right) of the pointer's screen, without the cards `held` back (a full-screen
    /// app is on); what its cards asked this frame.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        items: &[Item],
        held: &[u64],
        corner: u8,
    ) -> Vec<Event> {
        let now = Instant::now();
        self.cards.retain(|c| {
            c.until.is_none_or(|u| now < u)
                && items
                    .iter()
                    .any(|i| i.id == c.id && (c.kind == Kind::Finished || i.live.is_some()))
        });
        self.notes.retain(|n| now < n.until);
        let mut events: Vec<Event> = self
            .offers
            .iter()
            .filter(|o| o.until.is_some_and(|u| now >= u))
            .map(|o| Event::Queue(o.serial))
            .collect();
        let offers: Vec<&OfferCard> = self
            .offers
            .iter()
            .filter(|o| o.until.is_none_or(|u| now < u))
            .take(MOST)
            .collect();
        let cards: Vec<&Card> = self
            .cards
            .iter()
            .filter(|c| !held.contains(&c.id))
            .collect();
        let notes: Vec<&NoteCard> = self
            .notes
            .iter()
            .take(MOST.saturating_sub(offers.len()).max(1))
            .collect();
        let skip = cards
            .len()
            .saturating_sub(MOST.saturating_sub(offers.len() + notes.len()));
        // The offers and notes nearest the screen's edge, a question before news.
        let slots: Vec<Slot> = cards
            .into_iter()
            .skip(skip)
            .map(Slot::Card)
            .chain(notes.into_iter().map(Slot::Note))
            .chain(offers.into_iter().map(Slot::Offer))
            .collect();
        if slots.is_empty() {
            return events;
        }
        let heights: Vec<f32> = slots.iter().map(|s| s.height(ctx)).collect();
        let size = vec2(
            W,
            heights.iter().sum::<f32>() + GAP * (heights.len() - 1) as f32,
        );
        let (x, y) = *self
            .pointer
            .get_or_insert_with(|| crate::win32::cursor_pos().unwrap_or_default());
        let near = pos2(x as f32, y as f32) / ctx.pixels_per_point();
        let area = crate::scale::work_area(ctx, near).unwrap_or_else(|| {
            let s = ctx
                .input(|i| i.viewport().monitor_size)
                .unwrap_or(vec2(1280.0, 800.0));
            Rect::from_min_size(Pos2::ZERO, s)
        });
        // A test copy (CDM_OFFSCREEN) keeps it off the screens with its other windows.
        let at = if crate::offscreen() {
            Pos2::from(crate::offscreen_at())
        } else {
            place(corner, size, area)
        };
        let bottom = corner >= 2;
        let name = title();
        let builder = crate::chrome::popup_viewport(name)
            .with_position(at)
            .with_inner_size(size)
            .with_transparent(true);
        let mut closed = Vec::new();
        let mut hovered = Vec::new();
        let mut hovered_offers = Vec::new();
        let mut asked = Vec::new();
        let mut hovered_notes = Vec::new();
        let mut closed_notes = Vec::new();
        let others = self.offers.len().saturating_sub(1);
        let mut styled = false;
        ctx.show_viewport_immediate(viewport(), builder, |ui, _| {
            styled = crate::chrome::style_popup(name, crate::chrome::PopupLook::Menu);
            ink::style(ui);
            let o = ui.max_rect().min;
            let px = ui.ctx().pixels_per_point();
            let mut cut = Vec::new();
            // Newest nearest the screen's edge the panel sits against.
            let mut y = if bottom { size.y } else { 0.0 };
            for (slot, h) in slots.iter().zip(&heights).rev() {
                let top = if bottom { y - h } else { y };
                y = if bottom { top - GAP } else { top + h + GAP };
                // Slides in from the screen's side it sits on.
                let born = match slot {
                    Slot::Card(c) => c.born,
                    Slot::Offer(o) => o.born,
                    Slot::Note(n) => n.born,
                };
                let k = (now.duration_since(born).as_secs_f32() / SLIDE.as_secs_f32()).min(1.0);
                let ease = 1.0 - (1.0 - k).powi(3);
                let from = if corner % 2 == 1 { W } else { -W };
                let r = Rect::from_min_size(o + vec2(from * (1.0 - ease), top), vec2(W, *h));
                let at = (r
                    .intersect(Rect::from_min_size(o, size))
                    .translate(-o.to_vec2()))
                    * px;
                cut.push([
                    at.left().floor() as i32,
                    at.top().floor() as i32,
                    at.right().ceil() as i32,
                    at.bottom().ceil() as i32,
                ]);
                match slot {
                    Slot::Card(card) => {
                        let Some(item) = items.iter().find(|i| i.id == card.id) else {
                            continue;
                        };
                        let resp = ui.interact(
                            r,
                            egui::Id::unique(("corner-card", card.id)),
                            egui::Sense::click(),
                        );
                        if resp.hovered() {
                            hovered.push(card.id);
                        }
                        if resp.clicked() {
                            events.push(Event::Show(card.id));
                        }
                        if paint_card(ui, r, card, item, now, &mut events) {
                            closed.push(card.id);
                        }
                    }
                    Slot::Note(note) => {
                        let resp = ui.interact(
                            r,
                            egui::Id::unique(("corner-note", note.serial)),
                            egui::Sense::hover(),
                        );
                        if resp.hovered() {
                            hovered_notes.push(note.serial);
                        }
                        if paint_note(ui, r, note, now, &mut events) {
                            closed_notes.push(note.serial);
                        }
                    }
                    Slot::Offer(offer) => {
                        let resp = ui.interact(
                            r,
                            egui::Id::unique(("corner-offer", offer.serial)),
                            egui::Sense::hover(),
                        );
                        if resp.hovered() {
                            hovered_offers.push(offer.serial);
                        }
                        paint_offer(ui, r, offer, others, now, &mut events, &mut asked);
                    }
                }
            }
            // The cards' time lines run smoothly: the next frame is asked for by this window.
            // With the main window in the tray, eframe paints a hidden window's own requests only
            // ten times a second, which made the lines jump.
            ui.ctx().request_repaint_after(Duration::from_millis(16));
            // The gaps between the cards are the desktop's.
            crate::win32::clip_to(name, &cut);
        });
        if styled {
            crate::chrome::show_popup(ctx, viewport());
        }
        // The pointer over a card holds its time; a × closes it.
        let held_for = now + Duration::from_millis(1500);
        let until = self
            .cards
            .iter_mut()
            .filter(|c| hovered.contains(&c.id))
            .map(|c| &mut c.until)
            .chain(
                self.offers
                    .iter_mut()
                    .filter(|o| hovered_offers.contains(&o.serial))
                    .map(|o| &mut o.until),
            );
        for u in until.flatten() {
            *u = (*u).max(held_for);
        }
        for n in self
            .notes
            .iter_mut()
            .filter(|n| hovered_notes.contains(&n.serial))
        {
            n.until = n.until.max(held_for);
        }
        self.notes.retain(|n| !closed_notes.contains(&n.serial));
        self.cards.retain(|c| !closed.contains(&c.id));
        for o in self.offers.iter_mut().filter(|o| asked.contains(&o.serial)) {
            o.asking = true;
        }
        ctx.request_repaint_after(Duration::from_millis(33));
        events
    }
}

/// An answered offer's address and request, with the file name and folder Save as chose.
fn answered(o: OfferCard) -> (Url, cdm_ipc::Command) {
    let mut cmd = o.cmd;
    if let Some(d) = o.dest {
        cmd.dir = d.parent().map(|p| p.to_string_lossy().into_owned());
        cmd.name = Some(o.name);
    }
    (o.url, cmd)
}

/// A note's height: its title, its lines of text, and a row of buttons for a question.
fn note_h(ctx: &egui::Context, n: &NoteCard) -> f32 {
    let text = note_text(ctx, &n.text);
    let buttons = if n.buttons.is_empty() { 0.0 } else { 40.0 };
    (34.0 + text.size().y + 14.0 + buttons).ceil()
}

/// A note's text laid out in the width its card leaves.
fn note_text(ctx: &egui::Context, text: &str) -> std::sync::Arc<egui::Galley> {
    ctx.layer_painter(egui::LayerId::background()).layout(
        text.to_owned(),
        ink::sans(11.5),
        ink::mute(),
        W - 48.0,
    )
}

/// One note in `r`; true when its × was pressed.
fn paint_note(
    ui: &mut egui::Ui,
    r: Rect,
    n: &NoteCard,
    now: Instant,
    events: &mut Vec<Event>,
) -> bool {
    let p = ui.painter().clone();
    p.rect(
        r,
        CornerRadius::ZERO,
        ink::panel(),
        Stroke::new(1.0, ink::edge()),
        StrokeKind::Inside,
    );
    let left = r.left() + 16.0;
    let g = ink::elide(&p, &n.title, ink::semi(13.0), ink::ink(), W - 48.0);
    p.galley(pos2(left, r.top() + 17.0 - g.size().y / 2.0), g, ink::ink());
    let text = note_text(ui.ctx(), &n.text);
    let below = r.top() + 34.0 + text.size().y;
    p.galley(pos2(left, r.top() + 34.0), text, ink::mute());
    let close = close_x(ui, r, egui::Id::unique(("corner-note-close", n.serial)));
    if !n.buttons.is_empty() {
        let row = button_row(r, below + 10.0);
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(row)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
            |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let w = share(ui, n.buttons.len(), 0.0);
                for (k, label) in n.buttons.iter().enumerate() {
                    let look = if k == 0 { Look::Solid } else { Look::Plain };
                    if ink::button_sized(ui, label, look, w, 28.0).clicked() {
                        events.push(Event::Note(n.serial, k));
                    }
                }
                dividers(ui, row, n.buttons.len(), w);
            },
        );
    }
    timer_line(&p, r, Some(n.until), n.span, now);
    close.clicked()
}

/// A card's row of buttons: across the whole card, each button an equal share of it.
fn button_row(r: Rect, top: f32) -> Rect {
    Rect::from_min_max(
        pos2(r.left() + 10.0, top),
        pos2(r.right() - 10.0, top + 28.0),
    )
}

/// The thin upright lines between `n` buttons of width `w` sharing `row`, as in the main window's
/// toolbar.
fn dividers(ui: &egui::Ui, row: Rect, n: usize, w: f32) {
    let gap = ui.spacing().item_spacing.x;
    for k in 1..n {
        let x = row.left() + k as f32 * (w + gap) - gap / 2.0;
        ui.painter().vline(
            x.round() + 0.5,
            (row.top() + 7.0)..=(row.bottom() - 7.0),
            Stroke::new(1.0, ink::edge()),
        );
    }
}

/// The width of each of `n` buttons sharing a row, after `reserve` for whatever ends it.
fn share(ui: &egui::Ui, n: usize, reserve: f32) -> f32 {
    let gap = ui.spacing().item_spacing.x;
    (ui.available_width() - reserve - gap * (n as f32 - 1.0)) / n as f32
}

fn card_h(kind: Kind) -> f32 {
    match kind {
        Kind::Running => RUNNING_H,
        Kind::Finished => DONE_H,
    }
}

/// The panel's top left in corner `corner` of the work area `area`.
fn place(corner: u8, size: Vec2, area: Rect) -> Pos2 {
    let x = if corner % 2 == 1 {
        area.max.x - size.x - GAP * 1.6
    } else {
        area.min.x + GAP * 1.6
    };
    let y = if corner >= 2 {
        area.max.y - size.y - GAP * 1.6
    } else {
        area.min.y + GAP * 1.6
    };
    pos2(x, y).round()
}

/// One card in `r`; true when its × was pressed.
fn paint_card(
    ui: &mut egui::Ui,
    r: Rect,
    card: &Card,
    item: &Item,
    now: Instant,
    events: &mut Vec<Event>,
) -> bool {
    let p = ui.painter().clone();
    p.rect(
        r,
        CornerRadius::ZERO,
        ink::panel(),
        Stroke::new(1.0, ink::edge()),
        StrokeKind::Inside,
    );
    let done = card.kind == Kind::Finished;
    let ext = ink::file_ext(&item.file_name, item.torrent.is_some());
    let tile = pos2(r.left() + 24.0, r.top() + 25.0);
    if done {
        drag_grip(
            ui,
            Rect::from_center_size(tile, vec2(36.0, 30.0)),
            card,
            item,
        );
    }
    ink::file_tile(&p, tile, &ext);
    let left = r.left() + 48.0;
    let room = r.right() - 32.0 - left;
    let g = ink::elide(&p, &item.file_name, ink::semi(13.0), ink::ink(), room);
    p.galley(pos2(left, r.top() + 17.0 - g.size().y / 2.0), g, ink::ink());
    let sub = if done {
        format!(
            "{size} · Done",
            size = model::size(item.size.unwrap_or(item.downloaded))
        )
    } else {
        let pct = item
            .list_fraction()
            .map_or_else(String::new, |f| format!("{:.*}%", 0, 100.0 * f));
        [pct, model::rate(item.rate()), item.time_left()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
    };
    // The list's second line: green once the file is in.
    let color = if done { ink::ok() } else { ink::mute() };
    let g = ink::elide(&p, &sub, ink::num(11.5), color, room);
    p.galley(pos2(left, r.top() + 34.0 - g.size().y / 2.0), g, color);

    let close = close_x(ui, r, egui::Id::unique(("corner-close", card.id)));

    if done {
        let row = button_row(r, r.top() + 49.0);
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(row)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
            |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let w = share(ui, 2, 0.0);
                if ink::button_sized(ui, "Open", Look::Accent, w, 28.0).clicked() {
                    events.push(Event::Open(card.id));
                }
                if ink::button_sized(ui, "Open folder", Look::Plain, w, 28.0).clicked() {
                    events.push(Event::OpenFolder(card.id));
                }
                dividers(ui, row, 2, w);
            },
        );
    } else if let Some(f) = item.list_fraction() {
        let bar = Rect::from_min_size(
            pos2(left, r.top() + 46.0),
            vec2(r.right() - 12.0 - left, 3.0),
        );
        p.rect_filled(bar, CornerRadius::ZERO, ink::raise());
        p.rect_filled(
            Rect::from_min_size(bar.min, vec2(bar.width() * f as f32, 3.0)),
            CornerRadius::ZERO,
            ink::amber(),
        );
    }

    timer_line(&p, r, card.until, card.span, now);
    close.clicked()
}

/// A card's ×, in its top right corner.
fn close_x(ui: &mut egui::Ui, r: Rect, id: egui::Id) -> egui::Response {
    ink::close_x(ui, pos2(r.right() - 16.0, r.top() + 16.0), id)
}

/// A card's time running down along its foot.
fn timer_line(p: &egui::Painter, r: Rect, until: Option<Instant>, span: Duration, now: Instant) {
    if let Some(u) = until
        && !span.is_zero()
    {
        let left = u.saturating_duration_since(now).as_secs_f32() / span.as_secs_f32();
        let w = (r.width() - 20.0) * left.clamp(0.0, 1.0);
        p.hline(
            (r.left() + 10.0)..=(r.left() + 10.0 + w),
            r.bottom() - 2.0,
            Stroke::new(2.0, ink::amber_a(150)),
        );
    }
}

/// An offer's card in `r`: its file, size and site, and Download or Cancel.
fn paint_offer(
    ui: &mut egui::Ui,
    r: Rect,
    o: &OfferCard,
    others: usize,
    now: Instant,
    events: &mut Vec<Event>,
    asked: &mut Vec<u64>,
) {
    let p = ui.painter().clone();
    p.rect(
        r,
        CornerRadius::ZERO,
        ink::panel(),
        Stroke::new(1.0, ink::edge()),
        StrokeKind::Inside,
    );
    ink::file_tile(
        &p,
        pos2(r.left() + 24.0, r.top() + 25.0),
        &ink::file_ext(&o.name, false),
    );
    let left = r.left() + 48.0;
    let room = r.right() - 32.0 - left;
    let g = ink::elide(&p, &o.name, ink::semi(13.0), ink::ink(), room);
    p.galley(pos2(left, r.top() + 17.0 - g.size().y / 2.0), g, ink::ink());
    let size = o
        .size
        .map_or_else(|| "Size unknown".to_owned(), model::size);
    // A folder chosen with Save as takes the site's place: where it will go matters more.
    let place = match &o.dest {
        Some(d) => d
            .parent()
            .map(|p| p.display().to_string())
            .unwrap_or_default(),
        None => o.site.clone(),
    };
    let asking = o.asking && others > 0;
    let sub = if asking {
        if (others as u64) == 1 {
            format!("Also cancel {n} waiting download?", n = (others as u64))
        } else {
            format!("Also cancel {n} waiting downloads?", n = (others as u64))
        }
    } else {
        [size, place]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
    };
    let g = ink::elide(&p, &sub, ink::num(11.5), ink::mute(), room);
    p.galley(
        pos2(left, r.top() + 34.0 - g.size().y / 2.0),
        g,
        ink::mute(),
    );
    let close = close_x(ui, r, egui::Id::unique(("corner-offer-close", o.serial))).clicked();
    let mut cancel = close;
    let row = button_row(r, r.top() + 49.0);
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(row)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
        |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let w = share(ui, if asking { 2 } else { 3 }, 0.0);
            if asking {
                if ink::button_sized(ui, "Yes", Look::Solid, w, 28.0).clicked() {
                    events.push(Event::DeclineAll(o.serial));
                }
                if ink::button_sized(ui, "No", Look::Plain, w, 28.0).clicked() {
                    events.push(Event::Decline(o.serial));
                }
                dividers(ui, row, 2, w);
                return;
            }
            if ink::button_sized(ui, "Download", Look::Solid, w, 28.0).clicked() {
                events.push(Event::Accept(o.serial));
            }
            if ink::button_sized(ui, "Save as…", Look::Plain, w, 28.0).clicked() {
                events.push(Event::SaveAs(o.serial));
            }
            if ink::button_sized(ui, "Cancel", Look::Plain, w, 28.0).clicked() {
                cancel = true;
            }
            dividers(ui, row, 3, w);
        },
    );
    if close && asking {
        events.push(Event::Decline(o.serial));
    }
    if cancel && !asking {
        if others > 0 {
            asked.push(o.serial);
        } else {
            events.push(Event::Decline(o.serial));
        }
    }
    timer_line(&p, r, o.until, o.span, now);
}

/// A finished file's type tile is the grip it is dragged out by, into a folder, a mail or a chat:
/// the drop target decides, as for a file dragged in Explorer, and the download follows a move
/// (#869).
fn drag_grip(ui: &mut egui::Ui, rect: Rect, card: &Card, item: &Item) {
    let grip = ui
        .interact(
            rect,
            egui::Id::unique(("corner-drag", card.id)),
            crate::winui::pointer_drag(),
        )
        .on_hover_text("Drag the file to a folder or app");
    if grip.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, ink::raise());
    }
    if grip.drag_started() {
        let files: Vec<(u64, PathBuf)> = vec![(item.id, item.dest.clone())];
        crate::dialogs::drag_downloads_out(
            ui.ctx(),
            title(),
            files,
            crate::dialogs::DraggedFrom::Complete,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_panel_sits_in_its_corner_inside_the_work_area() {
        let area = Rect::from_min_max(pos2(0.0, 0.0), pos2(1920.0, 1040.0));
        let size = vec2(W, 200.0);
        let br = place(3, size, area);
        assert!(br.x + size.x < 1920.0 && br.y + size.y < 1040.0);
        assert!(br.x > 1500.0 && br.y > 800.0);
        let tl = place(0, size, area);
        assert!(tl.x < 30.0 && tl.y < 30.0);
    }

    #[test]
    fn the_modes_choose_which_cards_come() {
        let mut c = Corner::default();
        c.started(1, 3, 10);
        assert!(
            c.cards.is_empty(),
            "only when it finishes: nothing as it starts"
        );
        c.finished(1, 3, 10);
        assert_eq!(c.cards[0].kind, Kind::Finished);
        c.started(2, 0, 10);
        assert!(
            c.cards.iter().any(|k| k.id == 2 && k.until.is_none()),
            "stays while it runs"
        );
        c.finished(2, 4, 10);
        assert!(!c.cards.iter().any(|k| k.id == 2), "never: its card goes");
    }

    #[test]
    fn a_note_shows_once_and_answers_with_what_it_is_about() {
        let mut c = Corner::default();
        let a = c.note(
            "Download again",
            "Again?".into(),
            vec!["Yes"],
            NoteTag::Redownload(7),
            30,
        );
        let b = c.note(
            "Download again",
            "Again?".into(),
            vec!["Yes"],
            NoteTag::Redownload(7),
            30,
        );
        assert_eq!(a, b, "the same words add no second note");
        assert_eq!(c.take_note(a), Some(NoteTag::Redownload(7)));
        assert!(c.take_note(a).is_none());
    }

    #[test]
    fn save_as_sets_the_name_and_folder_the_download_goes_to() {
        let mut c = Corner::default();
        let url = Url::parse("https://example.com/a.zip").unwrap();
        c.offer(url, cdm_ipc::Command::default(), 1, 10);
        let serial = c.serial;
        c.set_dest(serial, PathBuf::from("C:/Test/Docs/b.zip"));
        let (dir, name) = c.save_start(serial).unwrap();
        assert_eq!(dir, Some(PathBuf::from("C:/Test/Docs")));
        assert_eq!(name, "b.zip");
        let (_, cmd) = c.take(serial).unwrap();
        assert_eq!(cmd.name.as_deref(), Some("b.zip"));
        assert_eq!(cmd.dir.as_deref(), Some("C:/Test/Docs"));
    }

    #[test]
    fn an_offer_without_save_as_keeps_the_apps_choice() {
        let mut c = Corner::default();
        let url = Url::parse("https://example.com/a.zip").unwrap();
        c.offer(url, cdm_ipc::Command::default(), 1, 10);
        let (_, cmd) = c.take_all().remove(0);
        assert!(cmd.dir.is_none() && cmd.name.is_none());
    }
}

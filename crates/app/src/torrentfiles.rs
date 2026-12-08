//! File list for any torrent, including ones no longer held in the torrent session.
use std::{
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, TryRecvError},
};

use egui::{CornerRadius, Rect, Stroke, StrokeKind, Ui, pos2, vec2};

use crate::{
    dialogs::{self, Outcome},
    ink::{self, Look, Tick},
    model::{Item, Status},
    winui,
};

use crate::torrents::FileRow;
type FileSnapshot = (
    Vec<cdm_torrent::FileEntry>,
    Option<Vec<usize>>,
    Option<Vec<u64>>,
);

enum FileLoad {
    Loading(Receiver<Option<Vec<FileRow>>>),
    Ready,
    Unavailable,
}

impl FileLoad {
    fn status(&self) -> Option<&'static str> {
        match self {
            Self::Loading(_) => Some("Loading torrent files..."),
            Self::Unavailable => Some("Torrent files could not be read."),
            Self::Ready => None,
        }
    }
}

pub struct TorrentFiles {
    pub id: u64,
    rows: Vec<FileRow>,
    load: FileLoad,
    base: PathBuf,
    complete: bool,
    pending: Option<(Vec<usize>, bool, u64)>,
    /// The torrent's name, and how many files and bytes it holds (the window's first line).
    heading: String,
}

/// Rows the list shows at once.
const SHOWN: usize = 12;
const WIDTH: f32 = 560.0;
const PAD: f32 = 16.0;
const TOP: f32 = 14.0;
const FOOT: f32 = 52.0;
const GAP: f32 = 6.0;
const HEIGHT: f32 = TOP + 24.0 + GAP + 288.0 + GAP + 24.0 + FOOT;

impl TorrentFiles {
    pub fn new(
        item: &Item,
        host: &crate::torrents::Host,
        rt: &tokio::runtime::Handle,
        ctx: &egui::Context,
    ) -> Option<Self> {
        let spec = item.torrent.as_ref()?;
        let root = spec.folder.clone();
        let complete = item.status == Status::Complete;
        let (tx, rx) = mpsc::channel();
        let (ctx, host, hash, chosen, folder) = (
            ctx.clone(),
            host.clone(),
            spec.hash.clone(),
            spec.files.clone(),
            root.clone(),
        );
        rt.spawn_blocking(move || {
            // Read only the session snapshot, and fall back to disk off the window thread.
            let rows = host
                .get()
                .and_then(|t| {
                    let (files, chosen, _) = t.seen_files(&hash)?;
                    let done = t
                        .seen(&hash)
                        .map(|stats| stats.file_done)
                        .unwrap_or_default();
                    Some(file_rows((files, chosen, Some(done)), &folder, complete))
                })
                .or_else(|| rows_on_disk(&hash, chosen, &folder, complete));
            if tx.send(rows).is_ok() {
                ctx.request_repaint();
            }
        });
        Some(Self {
            id: item.id,
            heading: item.file_name.clone(),
            rows: Vec::new(),
            load: FileLoad::Loading(rx),
            base: root,
            complete,
            pending: None,
        })
    }

    fn poll_load(&mut self) {
        let FileLoad::Loading(rx) = &self.load else {
            return;
        };
        match rx.try_recv() {
            Ok(Some(rows)) => {
                let total = rows.iter().map(|row| row.1.size).sum();
                self.heading = format!(
                    "{}  ({}, {})",
                    self.heading,
                    {
                        let n = rows.len() as u64;
                        if n == 1 {
                            format!("{n} file")
                        } else {
                            format!("{n} files")
                        }
                    },
                    crate::model::size(total)
                );
                self.rows = rows;
                self.load = FileLoad::Ready;
            }
            Ok(None) | Err(TryRecvError::Disconnected) => self.load = FileLoad::Unavailable,
            Err(TryRecvError::Empty) => {}
        }
    }

    pub fn take_selection(&mut self) -> Option<(Vec<usize>, bool, u64)> {
        self.pending.take()
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Outcome<Option<(Vec<usize>, bool, u64)>> {
        self.poll_load();
        let mut changed = None;
        let outcome = dialogs::window(
            ctx,
            &format!("torrent-files-{}", self.id),
            "Torrent files",
            [WIDTH, HEIGHT],
            false,
            ink::bg(),
            |ui, o| {
                ink::style(ui);
                ui.painter().rect_filled(
                    Rect::from_min_size(o, vec2(WIDTH, HEIGHT)),
                    0.0,
                    ink::bg(),
                );
                let inner = Rect::from_min_size(
                    o + vec2(PAD, TOP),
                    vec2(WIDTH - 2.0 * PAD, HEIGHT - TOP - FOOT),
                );
                let foot = Rect::from_min_size(
                    o + vec2(PAD, HEIGHT - FOOT),
                    vec2(WIDTH - 2.0 * PAD, FOOT),
                );
                let mut all = self.rows.iter().all(|r| r.2);
                let mut select_all = false;
                let before: Vec<bool> = self.rows.iter().map(|r| r.2).collect();
                let mut double = None;
                ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, GAP);
                    let heading = self.heading.clone();
                    let resp = ink::line(ui, 24.0, |ui| {
                        ink::text_line(ui, &heading, ink::semi(14.0), ink::ink())
                    });
                    winui::copyable(ui, resp.rect, "torrent-files-heading", &self.heading, false);
                    if let Some(status) = self.load.status() {
                        ink::line(ui, 24.0, |ui| {
                            ink::text_line(ui, status, ink::sans(12.5), ink::mute())
                        });
                        return;
                    }
                    let table_rows: Vec<Vec<String>> = self
                        .rows
                        .iter()
                        .map(|(_, f, on, done)| {
                            vec![
                                f.path.display().to_string(),
                                crate::model::size(f.size),
                                if !on {
                                    "Skipped".into()
                                } else {
                                    format!(
                                        "{:.*}%",
                                        1,
                                        100.0
                                            * (if f.size == 0 {
                                                1.0
                                            } else {
                                                *done as f64 / f.size as f64
                                            })
                                    )
                                },
                            ]
                        })
                        .collect();
                    let ticks: Vec<bool> = self.rows.iter().map(|r| r.2).collect();
                    let events = files_table(ui, "torrent-files", &table_rows, &ticks, SHOWN);
                    if let Some(row) = events.clicked {
                        self.rows[row].2 = !self.rows[row].2;
                        if !self.rows.iter().any(|row| row.2) {
                            self.rows[row].2 = true;
                        }
                    }
                    double = events.double;
                    select_all = ink::checkbox(ui, &mut all, "Select all", true).changed();
                });
                if self.load.status().is_none() {
                    if select_all {
                        for row in &mut self.rows {
                            row.2 = all;
                        }
                        if !all && let Some(last) = self.rows.last_mut() {
                            last.2 = true;
                        }
                    }
                    if self.complete
                        && let Some(row) = double
                        && let Some((_, file, _, _)) = self.rows.get(row)
                    {
                        dialogs::open_file(&self.base.join(&file.path));
                    }
                }
                let ready = self.load.status().is_none();
                let (open, folder, close) = ink::footer(ui, foot, |ui| {
                    let close = ink::button_sized(ui, "Close", Look::Solid, 72.0, 28.0).clicked();
                    (false, false, close)
                });
                let (open_b, folder_b) = ui
                    .scope_builder(
                        egui::UiBuilder::new()
                            .max_rect(foot)
                            .layout(egui::Layout::left_to_right(egui::Align::Center)),
                        |ui| {
                            // Nothing says which of several files: those open by a double click.
                            let open = ui
                                .add_enabled_ui(
                                    ready && self.complete && self.rows.len() == 1,
                                    |ui| {
                                        ink::button_sized(ui, "Open", Look::Plain, 72.0, 28.0)
                                            .clicked()
                                    },
                                )
                                .inner;
                            let folder =
                                ink::button_sized(ui, "Open folder", Look::Plain, 96.0, 28.0)
                                    .clicked();
                            (open, folder)
                        },
                    )
                    .inner;
                let _ = (open, folder);
                if open_b
                    && self.complete
                    && self.rows.len() == 1
                    && let Some((_, f, _, _)) = self.rows.first()
                {
                    dialogs::open_file(&self.base.join(&f.path));
                }
                if folder_b {
                    dialogs::show_in_folder(&self.base);
                }
                if winui::escape_pressed(ui) || close {
                    Outcome::Closed
                } else {
                    if ready {
                        let after: Vec<bool> = self.rows.iter().map(|r| r.2).collect();
                        if after != before {
                            let chosen = self.rows.iter().filter(|r| r.2);
                            let files = chosen.clone().map(|r| r.0).collect::<Vec<_>>();
                            let all = files.len() == self.rows.len();
                            let size = chosen.map(|r| r.1.size).sum();
                            changed = Some((files, all, size));
                        }
                    }
                    Outcome::Open
                }
            },
        );
        match outcome {
            Outcome::Open => {
                self.pending = changed;
                Outcome::Open
            }
            Outcome::Closed => Outcome::Closed,
            Outcome::Done(()) => Outcome::Done(None),
        }
    }
}

/// A table's row, and the header above them.
const TABLE_ROW: f32 = 22.0;
const TABLE_HEAD: f32 = 22.0;

/// What [`files_table`] reports this frame.
#[derive(Default)]
struct TableEvents {
    /// The row whose check box was clicked.
    clicked: Option<usize>,
    /// The row a name was double-clicked in.
    double: Option<usize>,
}

/// A torrent's files in the room the line has, `shown` rows at once: File, Size and Done
/// columns, a check box and the file's icon before each name, text cut to its column (whole on
/// hover), scrolled by the wheel or a slim bar.
fn files_table(
    ui: &mut Ui,
    id: &str,
    rows: &[Vec<String>],
    checks: &[bool],
    shown: usize,
) -> TableEvents {
    let cols = [("File", 0.0), ("Size", 84.0), ("Done", 64.0)];
    let mut out = TableEvents::default();
    let (outer, _) = ui.allocate_exact_size(
        vec2(
            ui.available_width(),
            TABLE_HEAD + TABLE_ROW * shown as f32 + 2.0,
        ),
        egui::Sense::hover(),
    );
    ui.painter().rect(
        outer,
        CornerRadius::same(6),
        ink::panel(),
        Stroke::new(1.0, ink::edge()),
        StrokeKind::Inside,
    );
    let inner = outer.shrink(1.0);
    let bar = rows.len() > shown;
    let right = inner.right() - if bar { ink::SCROLL_W } else { 0.0 };
    // Columns of a set width, the one of none taking what is left.
    let gap = 8.0;
    let fixed: f32 = cols.iter().map(|c| c.1).sum();
    let flex = (right - inner.left() - 20.0 - fixed - gap * (cols.len() - 1) as f32).max(40.0);
    let mut x = inner.left() + 10.0;
    let spans: Vec<(f32, f32)> = cols
        .iter()
        .map(|c| {
            let w = if c.1 == 0.0 { flex } else { c.1 };
            let span = (x, x + w);
            x += w + gap;
            span
        })
        .collect();
    let head = Rect::from_min_size(inner.min, vec2(inner.width(), TABLE_HEAD));
    for (k, ((title, _), (x0, x1))) in cols.iter().zip(&spans).enumerate() {
        let g = ink::elide(
            ui.painter(),
            &title.to_uppercase(),
            ink::semi(10.0),
            ink::dim(),
            x1 - x0,
        );
        // The first header stands over the names, after the boxes and icons.
        let dx = if k == 0 { 44.0 } else { 0.0 };
        ui.painter().galley(
            pos2(x0 + dx, head.center().y - g.size().y / 2.0),
            g,
            ink::dim(),
        );
    }
    ui.painter().hline(
        inner.x_range(),
        head.bottom(),
        Stroke::new(1.0, ink::edge()),
    );
    let key = egui::Id::unique(("torrent-table", id, ui.ctx().viewport_id()));
    let body = Rect::from_min_max(
        pos2(inner.left(), head.bottom() + 1.0),
        pos2(right, inner.bottom()),
    );
    let first = first_row(ui, key, body, rows.len(), shown);
    let clip = ui.painter().with_clip_rect(body);
    for (k, row) in rows.iter().skip(first).take(shown + 1).enumerate() {
        let mid = body.top() + TABLE_ROW * k as f32 + TABLE_ROW / 2.0;
        for (c, cell) in row.iter().enumerate() {
            let Some(&(x0, x1)) = spans.get(c) else { break };
            let mut x = x0;
            // Each name after its check box and its type's icon (#39). Only rows wholly shown
            // take a click (the one cut off under the frame doesn't).
            if c == 0 {
                if let Some(&ticked) = checks.get(first + k) {
                    let tick = if ticked { Tick::On } else { Tick::Off };
                    if k < shown
                        && ink::row_check(
                            ui,
                            &clip,
                            pos2(x, mid - 7.0),
                            tick,
                            cell,
                            (id, first + k),
                        )
                    {
                        out.clicked = Some(first + k);
                    }
                }
                x += 22.0;
                crate::fileicons::paint_at(
                    ui,
                    &clip,
                    crate::fileicons::Kind::File(cell),
                    pos2(x, mid - 8.0),
                    16.0,
                );
                x += crate::fileicons::INDENT;
            }
            let whole = clip.layout_no_wrap(cell.clone(), ink::sans(12.5), ink::ink());
            let room = (x1 - x).max(0.0);
            let cut = whole.size().x > room;
            let g = if cut {
                ink::elide(&clip, cell, ink::sans(12.5), ink::ink(), room)
            } else {
                whole
            };
            let rect = Rect::from_min_size(pos2(x, mid - g.size().y / 2.0), g.size());
            clip.galley(rect.min, g, ink::ink());
            winui::copyable(ui, rect.intersect(body), (id, first + k, c), cell, cut);
        }
    }
    if bar {
        let track = Rect::from_min_max(pos2(right, body.top()), inner.max);
        let mut pos = first as f32;
        if ink::scroll_bar(
            ui,
            key.with("bar"),
            track,
            rows.len() as f32,
            shown as f32,
            &mut pos,
        ) {
            let first = (pos.round().max(0.0) as usize).min(last_first_row(rows.len(), shown));
            ui.ctx().data_mut(|d| d.insert_temp(key, first));
        }
    }
    // A name double-clicked: past the check box, short of the scroll bar.
    let double = ui.input(|i| {
        i.pointer
            .button_double_clicked(egui::PointerButton::Primary)
            .then(|| i.pointer.interact_pos())
            .flatten()
    });
    if let Some(pos) = double
        && body.contains(pos)
        && pos.x >= body.left() + 32.0
    {
        let row = first + ((pos.y - body.top()) / TABLE_ROW) as usize;
        out.double = Some(row).filter(|r| *r < rows.len());
    }
    out
}

/// The first row a table of `rows` rows showing `visible` at once can start at: the last ones
/// fill its body.
fn last_first_row(rows: usize, visible: usize) -> usize {
    rows.saturating_sub(visible)
}

/// The first row the table (`key`) shows: where it was left, moved by the wheel over its
/// `body`, never past the last rows. The header stays where it is: only the rows scroll.
fn first_row(ui: &Ui, key: egui::Id, body: Rect, rows: usize, visible: usize) -> usize {
    let last = last_first_row(rows, visible);
    let mut first = ui
        .ctx()
        .data(|d| d.get_temp::<usize>(key))
        .unwrap_or(0)
        .min(last);
    if ui.rect_contains_pointer(body) {
        let step = winui::wheel_steps(ui, key, body.height() / visible as f32, visible as f32);
        first = first.saturating_add_signed(step).min(last);
        ui.ctx().data_mut(|d| d.insert_temp(key, first));
    }
    first
}

/// A torrent's files read from disk (its kept .torrent and saved piece map), for one the session
/// doesn't hold. Not on the window's thread.
pub fn rows_on_disk(
    hash: &str,
    chosen: Option<Vec<usize>>,
    folder: &Path,
    complete: bool,
) -> Option<Vec<FileRow>> {
    let torrent = crate::torrents::torrent_file(hash)?;
    let map =
        crate::torrents::state_dir().map(|d| cdm_torrent::piece_map_file(&d.join("session"), hash));
    read_snapshot(&torrent, map.as_deref(), chosen).map(|s| file_rows(s, folder, complete))
}

fn read_snapshot(
    torrent: &Path,
    map: Option<&Path>,
    chosen: Option<Vec<usize>>,
) -> Option<FileSnapshot> {
    let bytes = cdm_torrent::read_file(torrent).ok()?;
    let files = cdm_torrent::files_from_bytes(&bytes).ok()?;
    Some((files, chosen, map_done(&bytes, map)))
}

fn file_rows(
    (files, chosen, known_done): FileSnapshot,
    root: &Path,
    complete: bool,
) -> Vec<FileRow> {
    files
        .into_iter()
        .enumerate()
        .filter(|(_, file)| !file.padding)
        .map(|(i, file)| {
            let selected = chosen.as_ref().is_none_or(|indices| indices.contains(&i));
            let done = if complete {
                file.size
            } else if let Some(file_done) = &known_done {
                file_done.get(i).copied().unwrap_or(0).min(file.size)
            } else {
                // Without a piece map, fall back to the current file length.
                std::fs::metadata(root.join(&file.path))
                    .map(|m| m.len().min(file.size))
                    .unwrap_or(0)
            };
            (i, file, selected, done)
        })
        .collect()
}

/// What each file has, from the torrent's saved piece map at `map` (`cdm_torrent::piece_map_file`):
/// None without a map, or with one that isn't this torrent's.
fn map_done(torrent: &[u8], map: Option<&std::path::Path>) -> Option<Vec<u64>> {
    cdm_torrent::file_done_from_map(torrent, &std::fs::read(map?).ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// More rows than fit scroll as far as their last; fewer than fit don't scroll.
    #[test]
    fn a_table_scrolls_to_its_last_rows() {
        assert_eq!(last_first_row(1, 6), 0);
        assert_eq!(last_first_row(6, 6), 0);
        assert_eq!(last_first_row(8, 6), 2);
        assert_eq!(last_first_row(32, 6), 26);
        assert_eq!(last_first_row(0, 6), 0);
    }

    /// A .torrent of `files` (name, length) in pieces of `piece` bytes, bencoded by hand.
    fn torrent_of(files: &[(&str, u64)], piece: u64) -> Vec<u8> {
        let total: u64 = files.iter().map(|f| f.1).sum();
        let mut list = Vec::new();
        for (name, len) in files {
            list.extend(format!("d6:lengthi{len}e4:pathl{}:{name}ee", name.len()).bytes());
        }
        let mut out = b"d4:infod5:filesl".to_vec();
        out.extend(list);
        out.extend(format!("e4:name3:set12:piece lengthi{piece}e6:pieces").bytes());
        let hashes = total.div_ceil(piece) * 20;
        out.extend(format!("{hashes}:").bytes());
        out.extend(std::iter::repeat_n(0u8, hashes as usize));
        out.extend(b"ee");
        out
    }

    /// #1624: a file ticked later is made at its full length at once; out of the session, its
    /// pieces say what came, not its length.
    #[test]
    fn a_torrent_file_made_at_full_length_shows_only_its_pieces() {
        let piece = 16 * 1024;
        let torrent = torrent_of(&[("a.bin", 64 * 1024), ("b.bin", 1024 * 1024)], piece);
        let tmp = tempfile::tempdir().unwrap();
        // The sparse b.bin at its full length, as the engine makes it.
        let b = std::fs::File::create(tmp.path().join("b.bin")).unwrap();
        b.set_len(1024 * 1024).unwrap();
        assert_eq!(
            std::fs::metadata(tmp.path().join("b.bin")).unwrap().len(),
            1024 * 1024
        );
        // 68 pieces: a's four (0-3) and one of b's (34).
        let mut bits = vec![0u8; 9];
        bits[0] = 0xf0;
        bits[4] = 0x20;
        let map = tmp.path().join("hash.bitv");
        std::fs::write(&map, &bits).unwrap();
        assert_eq!(map_done(&torrent, Some(&map)), Some(vec![64 * 1024, piece]));
    }

    #[test]
    fn saved_torrent_rows_keep_selection_and_piece_progress() {
        let tmp = tempfile::tempdir().unwrap();
        let torrent = tmp.path().join("set.torrent");
        let map = tmp.path().join("set.bitv");
        std::fs::write(
            &torrent,
            torrent_of(&[("a.bin", 16_384), ("b.bin", 16_384)], 16_384),
        )
        .unwrap();
        std::fs::write(&map, [0x80]).unwrap();

        let snapshot = read_snapshot(&torrent, Some(&map), Some(vec![1])).unwrap();
        let rows = file_rows(snapshot, tmp.path(), false);
        let selection_and_progress: Vec<_> = rows
            .into_iter()
            .map(|(i, _, selected, done)| (i, selected, done))
            .collect();
        assert_eq!(selection_and_progress, [(0, false, 16_384), (1, true, 0)]);
    }

    /// No map (or one not of this torrent): nothing from it; the window falls back to what is on
    /// the disk.
    #[test]
    fn a_torrent_without_its_piece_map_says_nothing() {
        let torrent = torrent_of(&[("a.bin", 64 * 1024)], 16 * 1024);
        let tmp = tempfile::tempdir().unwrap();
        let map = tmp.path().join("hash.bitv");
        assert_eq!(map_done(&torrent, Some(&map)), None);
        assert_eq!(map_done(&torrent, None), None);
        std::fs::write(&map, []).unwrap();
        assert_eq!(map_done(&torrent, Some(&map)), None);
    }
}

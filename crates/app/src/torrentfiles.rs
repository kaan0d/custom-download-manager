//! File list for any torrent, including ones no longer held in the torrent session.
use std::{
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, TryRecvError},
};

use egui::{Rect, vec2};

use crate::{
    dialogs::{self, Outcome},
    ink::{self, Look},
    model::{Item, Status},
    winui,
};

type FileRow = (usize, mdm_torrent::FileEntry, bool, u64);
type FileSnapshot = (
    Vec<mdm_torrent::FileEntry>,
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
            Self::Loading(_) => Some(crate::i18n::t("Loading torrent files...")),
            Self::Unavailable => Some(crate::i18n::t("Torrent files could not be read.")),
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
            let snapshot = host
                .get()
                .and_then(|t| {
                    let (files, chosen, _) = t.seen_files(&hash)?;
                    let done = t
                        .seen(&hash)
                        .map(|stats| stats.file_done)
                        .unwrap_or_default();
                    Some((files, chosen, Some(done)))
                })
                .or_else(|| {
                    let torrent = crate::torrents::torrent_file(&hash)?;
                    let map = crate::torrents::state_dir()
                        .map(|d| mdm_torrent::piece_map_file(&d.join("session"), &hash));
                    read_snapshot(&torrent, map.as_deref(), chosen)
                });
            let rows = snapshot.map(|snapshot| file_rows(snapshot, &folder, complete));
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
                    crate::i18n::tn(rows.len() as u64, "{n} file", "{n} files"),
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
            // i18n: title of the separate window listing a torrent's files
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
                                    // i18n: status of a torrent file the user chose not to download
                                    crate::i18n::t("Skipped").into()
                                } else {
                                    crate::i18n::percent(
                                        if f.size == 0 {
                                            1.0
                                        } else {
                                            *done as f64 / f.size as f64
                                        },
                                        1,
                                    )
                                },
                            ]
                        })
                        .collect();
                    let ticks: Vec<bool> = self.rows.iter().map(|r| r.2).collect();
                    let events = crate::progress::files_table(
                        ui,
                        "torrent-files",
                        &table_rows,
                        &ticks,
                        SHOWN,
                    );
                    if let Some(row) = events.clicked {
                        self.rows[row].2 = !self.rows[row].2;
                        if !self.rows.iter().any(|row| row.2) {
                            self.rows[row].2 = true;
                        }
                    }
                    double = events.double;
                    // i18n: check or uncheck all file rows in the torrent file list
                    select_all =
                        ink::checkbox(ui, &mut all, crate::i18n::t("Select all"), true).changed();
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
                    let close = ink::button_sized(
                        ui,
                        // i18n: button that closes the torrent file list window
                        crate::i18n::t("Close"),
                        Look::Solid,
                        72.0,
                        28.0,
                    )
                    .clicked();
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
                                        ink::button_sized(
                                            ui,
                                            crate::i18n::t("Open"),
                                            Look::Plain,
                                            72.0,
                                            28.0,
                                        )
                                        .clicked()
                                    },
                                )
                                .inner;
                            let folder = ink::button_sized(
                                ui,
                                // i18n: button that opens the torrent's containing folder in the file manager
                                crate::i18n::t("Open folder"),
                                Look::Plain,
                                96.0,
                                28.0,
                            )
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

fn read_snapshot(
    torrent: &Path,
    map: Option<&Path>,
    chosen: Option<Vec<usize>>,
) -> Option<FileSnapshot> {
    let bytes = mdm_torrent::read_file(torrent).ok()?;
    let files = mdm_torrent::files_from_bytes(&bytes).ok()?;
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

/// What each file has, from the torrent's saved piece map at `map` (`mdm_torrent::piece_map_file`):
/// None without a map, or with one that isn't this torrent's.
fn map_done(torrent: &[u8], map: Option<&std::path::Path>) -> Option<Vec<u64>> {
    mdm_torrent::file_done_from_map(torrent, &std::fs::read(map?).ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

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

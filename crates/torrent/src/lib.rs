//! BitTorrent and magnet downloads (D-014): librqbit, pure Rust, behind the few calls the app
//! needs. Read what a torrent holds without starting it, add it with the files and folder the
//! person chose, then watch it (stats, peers, trackers, pieces), pause, resume and remove it.
//! Torrents are named by their info hash (40 hex digits), which the app keeps in its own list.

use librqbit::storage::filesystem::open_files::OpenFiles;
use std::collections::HashSet;
use std::net::{Ipv4Addr, SocketAddr};
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

/// The library itself, for what this wrapper doesn't cover (making torrents, tests).
pub use librqbit;
/// The order a torrent's pieces are downloaded in (#39): in order (the file's start first, for
/// playing it while it downloads) or the rarest first.
pub use librqbit::PieceOrder;
use librqbit::api::{Api, TorrentIdOrHash};
use librqbit::{
    AddTorrent, AddTorrentOptions, AddTorrentResponse, ListenerMode, ListenerOptions, Session,
    SessionOptions, SessionPersistenceConfig, TorrentStatsState,
};

pub mod authorized_storage;
mod names;
pub mod rename_plugin;
mod tracker_http;
pub mod trackers;
mod watch;
pub use names::{UnsafeName, check as check_names};

/// Check that a single file or folder name (one path component, with no `/` or `\`) is safe to
/// write on this system (`names::check`). When `folder_rules` is true, characters and trailing
/// dots that [`Meta::folder_in`] would otherwise rewrite are also refused so the chosen folder
/// name matches what is created on disk.
pub fn check_single_name(name: &str, folder_rules: bool) -> Result<(), UnsafeName> {
    if folder_rules {
        if name.chars().any(|c| r#":<>"|?*"#.contains(c)) {
            return Err(UnsafeName {
                path: name.to_owned(),
                why: "a character Windows doesn't allow in a name",
            });
        }
        if name.ends_with(['.', ' ']) {
            return Err(UnsafeName {
                path: name.to_owned(),
                why: "a name ending with a dot or a space",
            });
        }
    }
    names::check([[name.to_owned()]])
}

/// Check that a relative file or folder path has no root, prefix, `.` or `..`, and passes
/// [`names::check`] for this system.
pub fn check_relative_path(path: &Path) -> Result<(), UnsafeName> {
    let raw = path.to_string_lossy();
    let has_drive_prefix = raw
        .split(['/', '\\'])
        .next()
        .is_some_and(|first| first.as_bytes().get(1) == Some(&b':'));
    if path.is_absolute()
        || raw.starts_with(['/', '\\'])
        || has_drive_prefix
        || path
            .components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
    {
        return Err(UnsafeName {
            path: raw.into_owned(),
            why: "an empty, `.` or `..` name",
        });
    }
    let parts: Vec<String> = raw.split(['/', '\\']).map(str::to_owned).collect();
    names::check([parts])
}

#[derive(Debug, thiserror::Error)]
pub enum TorrentError {
    #[error("this is not a magnet link or a .torrent file")]
    NotATorrent,
    /// A .torrent whose pieces don't fit its files, or that librqbit can't count (a piece length
    /// of 0, or too large): refused before librqbit reads it (`check_pieces`).
    #[error("this .torrent file is damaged: its pieces don't match its files")]
    BadPieces,
    /// A file name this system can't write safely (`names`, #40): the torrent is refused, nothing
    /// is written.
    #[error("this torrent has a file name that isn't safe to write here: {} ({})", .0.path, .0.why)]
    UnsafeName(UnsafeName),
    #[error("no peer sent the torrent's file list in time")]
    MetadataTimeout,
    #[error("this torrent is not in the list")]
    Unknown,
    #[error("{0}")]
    Engine(String),
}

fn engine(e: impl std::fmt::Display) -> TorrentError {
    TorrentError::Engine(e.to_string())
}

/// The most a .torrent file may be (#40): the largest real ones (a great many files) are a few
/// MB; anything bigger isn't one, and would be read whole into memory.
pub const MAX_TORRENT_FILE: u64 = 10 << 20;

/// A .torrent file from disk, at most `MAX_TORRENT_FILE` (a bigger one: `InvalidData`).
pub fn read_file(path: &Path) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(MAX_TORRENT_FILE + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_TORRENT_FILE {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "larger than a .torrent file can be",
        ));
    }
    Ok(bytes)
}

/// The largest piece a torrent may have: many times the largest that tools make (64 or 128 MiB).
/// librqbit counts a piece's 16 KiB blocks and keeps a piece's data whole while it checks it.
const MAX_PIECE_LENGTH: u64 = 512 << 20;

/// The size of the blocks librqbit asks peers for, which it counts (`Lengths`).
const BLOCK: u64 = 16 << 10;

/// Whether a torrent's pieces are ones librqbit can work with: a piece length it can divide by
/// ([`MAX_PIECE_LENGTH`] at most), files whose sizes add up, as many pieces and blocks as its
/// counts hold (`u32`), and exactly one hash for each piece (20 bytes each), so the file's own
/// size bounds how many pieces it can claim. Read before librqbit reads them (`validate`).
fn check_pieces<B: AsRef<[u8]>>(info: &librqbit::TorrentMetaV1Info<B>) -> Result<(), TorrentError> {
    let piece = u64::from(info.piece_length);
    if piece == 0 || piece > MAX_PIECE_LENGTH {
        return Err(TorrentError::BadPieces);
    }
    let total = match (info.length, info.files.as_ref()) {
        (Some(length), None) => Some(length),
        (None, Some(files)) => files
            .iter()
            .try_fold(0u64, |sum, f| sum.checked_add(f.length)),
        // librqbit's own error says which (none, both, an empty list).
        _ => return Ok(()),
    }
    .ok_or(TorrentError::BadPieces)?;
    let pieces = total.div_ceil(piece);
    let blocks = pieces.saturating_mul(piece.div_ceil(BLOCK));
    let hashes = info.pieces.as_ref().len() as u64;
    if pieces > u64::from(u32::MAX) || blocks > u64::from(u32::MAX) || hashes != pieces * 20 {
        return Err(TorrentError::BadPieces);
    }
    Ok(())
}

/// A .torrent file's bytes: a torrent, whose pieces librqbit can work with ([`check_pieces`])
/// and whose names are safe for this system (`names`).
fn check_bytes(torrent: &[u8]) -> Result<(), TorrentError> {
    let meta = librqbit::torrent_from_bytes(torrent).map_err(|_| TorrentError::NotATorrent)?;
    check_pieces(&meta.info.data)?;
    safe_names(
        meta.info
            .data
            .validate()
            .map_err(engine)?
            .iter_file_details(),
    )
}

/// A magnet link for a .torrent: its hash, its name and its trackers (`trackers::listed`).
pub fn magnet_link(torrent: &[u8]) -> Option<String> {
    let meta = librqbit::torrent_from_bytes(torrent).ok()?;
    check_pieces(&meta.info.data).ok()?;
    let enc = |s: &str| url::form_urlencoded::byte_serialize(s.as_bytes()).collect::<String>();
    let mut link = format!("magnet:?xt=urn:btih:{}", meta.info_hash.as_string());
    if let Some(name) = meta.info.data.validate().ok()?.name() {
        link.push_str(&format!("&dn={}", enc(&name)));
    }
    for t in trackers::listed(torrent) {
        link.push_str(&format!("&tr={}", enc(&t)));
    }
    Some(link)
}

/// Read the safe file list from a saved torrent without starting a session.
pub fn files_from_bytes(torrent: &[u8]) -> Result<Vec<FileEntry>, TorrentError> {
    check_bytes(torrent)?;
    let meta = librqbit::torrent_from_bytes(torrent).map_err(|_| TorrentError::NotATorrent)?;
    let hash = meta.info_hash.as_string();
    let info = meta.info.data.validate().map_err(engine)?;
    let mut entries: Vec<FileEntry> = info
        .iter_file_details()
        .map(|f| FileEntry {
            path: f.filename.to_pathbuf(),
            size: f.len,
            padding: f.attrs().padding,
        })
        .collect();
    rename_plugin::apply_from_memory(&hash, &mut entries);
    Ok(entries)
}

/// librqbit's saved piece map of a torrent, in its session folder: one bit a piece, the first
/// piece in the first byte's highest bit, set once the piece is checked. It is written while the
/// torrent is in the session and stays there when the session stops; removing the torrent from
/// the session removes it.
pub fn piece_map_file(session_dir: &Path, hash: &str) -> PathBuf {
    session_dir.join(format!("{}.bitv", hash.to_ascii_lowercase()))
}

/// What each of a saved torrent's files (as [`files_from_bytes`] lists them, padding included)
/// has of the pieces its piece map (`map`, from [`piece_map_file`]) says are there: the numbers
/// the session shows ([`Stats::file_done`]), for a torrent out of it. None: not a torrent, or a
/// map too short for it.
pub fn file_done_from_map(torrent: &[u8], map: &[u8]) -> Option<Vec<u64>> {
    check_bytes(torrent).ok()?;
    let meta = librqbit::torrent_from_bytes(torrent).ok()?;
    let info = meta.info.data.validate().ok()?;
    let sizes: Vec<u64> = info.iter_file_details().map(|f| f.len).collect();
    file_done_of(&sizes, info.lengths().default_piece_length().into(), map)
}

/// [`file_done_from_map`]'s count, for files of `sizes` laid end to end in pieces of
/// `piece_length` bytes (the last one shorter): each file has the bytes of each piece it shares
/// that the map has, as librqbit counts them (`size_of_piece_in_file`). None: no piece size, or a
/// map with fewer bits than the torrent has pieces.
pub fn file_done_of(sizes: &[u64], piece_length: u64, map: &[u8]) -> Option<Vec<u64>> {
    if piece_length == 0 {
        return None;
    }
    let total: u64 = sizes.iter().sum();
    if (map.len() as u64).saturating_mul(8) < total.div_ceil(piece_length) {
        return None;
    }
    let have = |p: u64| map[(p / 8) as usize] & (0x80 >> (p % 8)) != 0;
    let mut start = 0;
    Some(
        sizes
            .iter()
            .map(|&len| {
                let end = start + len;
                let first = start / piece_length;
                let done = (first..end.div_ceil(piece_length))
                    .filter(|&p| have(p))
                    .map(|p| {
                        let piece = p * piece_length;
                        (piece + piece_length).min(end) - piece.max(start)
                    })
                    .sum();
                start = end;
                done
            })
            .collect(),
    )
}

/// Replace `path` with `bytes` through `tmp`, which is flushed to the disk before it takes
/// `path`'s place (#1357): a crash or a power cut then leaves the old file or the new one, never
/// an empty one (a rename can reach the disk before the data it names). Only off the window's
/// thread: a sync can wait on everything else the disk has to write.
fn replace_file(path: &Path, tmp: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let written = std::fs::File::create(tmp).and_then(|mut f| {
        f.write_all(bytes)?;
        f.sync_all()
    });
    if let Err(e) = written {
        let _ = std::fs::remove_file(tmp);
        return Err(e);
    }
    std::fs::rename(tmp, path)
}

/// librqbit's list of the torrents it saved, in the session folder (its JSON store).
const SESSION_FILE: &str = "session.json";

/// Whether librqbit can read its saved list: JSON with a `torrents` object (#1357). An empty
/// file (a write cut short by a crash or a power cut) or anything else stops the session from
/// starting, every time.
fn session_list_error(raw: &[u8]) -> Option<String> {
    match serde_json::from_slice::<serde_json::Value>(raw) {
        Err(e) => Some(e.to_string()),
        Ok(doc) if !doc.get("torrents").is_some_and(|t| t.is_object()) => {
            Some("no list of torrents in it".into())
        }
        Ok(_) => None,
    }
}

/// Move a saved list librqbit can't read aside (#1357), kept beside it as
/// `session.json.broken-<seconds since 1970>`, so the session starts with a new one. The list's
/// torrents aren't lost: the app adds each again from its own .torrent when it starts, and its
/// pieces already on disk are found again (their piece map, `<hash>.bitv`, stays where it is).
fn set_aside_broken(db: &Path, len: usize, why: &str) {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let mut aside = db.with_file_name(format!("{SESSION_FILE}.broken-{secs}"));
    let mut n = 1;
    while aside.exists() {
        aside = db.with_file_name(format!("{SESSION_FILE}.broken-{secs}-{n}"));
        n += 1;
    }
    match std::fs::rename(db, &aside) {
        Ok(()) => tracing::warn!(
            "torrents: the saved torrent list {} could not be read ({len} bytes: {why}); kept as \
             {}, and the session starts with a new one. The download list's torrents are added \
             again from CDM's own .torrent copies when they start",
            db.display(),
            aside.display()
        ),
        Err(e) => tracing::warn!(
            "torrents: the saved torrent list {} could not be read ({len} bytes: {why}), nor moved \
             aside ({e})",
            db.display()
        ),
    }
}

/// Before librqbit restores its saved torrents (`session.json` and a `<hash>.torrent` for each,
/// in `dir`), take out the ones the name check refuses, and those saved without their .torrent
/// (whose names it can't check): the app adds those again itself, through `add` and its own
/// copy. The rest keep only the trackers CDM may contact (`trackers`), in the list and
/// in their .torrent; one whose .torrent can't be filtered is taken out as well. Rewritten
/// through a temporary file (`replace_file`). A list librqbit couldn't read is set aside
/// (`set_aside_broken`, #1357); one that can't be opened is left to librqbit, whose error says
/// why.
fn prepare_saved(dir: &Path) {
    let db = dir.join(SESSION_FILE);
    let Ok(raw) = std::fs::read(&db) else {
        return;
    };
    if let Some(why) = session_list_error(&raw) {
        set_aside_broken(&db, raw.len(), &why);
        return;
    }
    let Ok(mut doc) = serde_json::from_slice::<serde_json::Value>(&raw) else {
        return;
    };
    let Some(saved) = doc.get_mut("torrents").and_then(|t| t.as_object_mut()) else {
        return;
    };
    let mut changed = false;
    saved.retain(|_, entry| {
        let Some(hash) = entry.get("info_hash").and_then(|h| h.as_str()) else {
            changed = true;
            return false;
        };
        let hash = hash.to_ascii_lowercase();
        let file = dir.join(format!("{hash}.torrent"));
        let bytes = std::fs::read(&file).ok().filter(|b| check_bytes(b).is_ok());
        let Some(bytes) = bytes else {
            for ext in ["torrent", "bitv"] {
                let _ = std::fs::remove_file(dir.join(format!("{hash}.{ext}")));
            }
            changed = true;
            return false;
        };
        // Its trackers filtered, or it is taken out (the app adds it again through `add`).
        let kept = match trackers::filter_torrent(&bytes) {
            Some(filtered) if filtered == bytes => true,
            Some(filtered) => {
                let tmp = dir.join(format!("{hash}.torrent.cdm-tmp"));
                replace_file(&file, &tmp, &filtered).is_ok()
            }
            None => false,
        };
        if !kept {
            changed = true;
            return false;
        }
        if let Some(list) = entry.get_mut("trackers").and_then(|t| t.as_array_mut()) {
            let before = list.len();
            list.retain(|t| t.as_str().is_some_and(trackers::allowed));
            changed |= list.len() != before;
        }
        true
    });
    if !changed {
        return;
    }
    let Ok(out) = serde_json::to_string(&doc) else {
        return;
    };
    let _ = replace_file(&db, &dir.join("session.json.cdm-tmp"), out.as_bytes());
}

/// The torrent's file names checked for this system (`names`); padding files are never written.
fn safe_names<'a, B: AsRef<[u8]> + 'a>(
    files: impl Iterator<Item = librqbit::FileDetails<'a, B>>,
) -> Result<(), TorrentError> {
    names::check(files.filter(|f| !f.attrs().padding).map(|f| {
        f.filename
            .iter_components()
            .map(|part| part.into_owned())
            .collect::<Vec<String>>()
    }))
    .map_err(TorrentError::UnsafeName)
}

/// Where a torrent comes from.
#[derive(Clone, Debug)]
pub enum Source {
    Magnet(String),
    /// The bytes of a .torrent file.
    File(Vec<u8>),
}

impl Source {
    /// A magnet link, or nothing.
    pub fn magnet(text: &str) -> Option<Source> {
        let t = text.trim();
        t.get(..8)
            .is_some_and(|s| s.eq_ignore_ascii_case("magnet:?"))
            .then(|| Source::Magnet(t.to_owned()))
    }
}

/// One file inside a torrent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileEntry {
    /// Relative to the torrent's folder.
    pub path: PathBuf,
    pub size: u64,
    /// BEP 47 padding files: never shown, never chosen.
    pub padding: bool,
}

/// What a torrent holds, before anything is downloaded.
#[derive(Clone, Debug)]
pub struct Meta {
    pub name: String,
    pub info_hash: String,
    pub files: Vec<FileEntry>,
    pub piece_length: u32,
    /// A .torrent file for it (for a magnet: built from the metadata the peers sent), kept by the
    /// app so the torrent can be added again without asking the swarm.
    pub torrent: Vec<u8>,
    /// Peers already met while fetching the metadata.
    pub peers: Vec<SocketAddr>,
}

impl Meta {
    pub fn total(&self) -> u64 {
        self.files
            .iter()
            .filter(|f| !f.padding)
            .map(|f| f.size)
            .sum()
    }

    /// Where its files go when saved in `dir`: a torrent of several files gets its own folder
    /// (named after it), a single file goes straight in.
    pub fn folder_in(&self, dir: &Path) -> PathBuf {
        self.folder_in_with_subfolder(dir, true)
    }

    /// Where files go with the chosen outer-folder policy. Internal paths are kept;
    /// choosing files does not turn a multi-file torrent into a single-file torrent.
    pub fn folder_in_with_subfolder(&self, dir: &Path, create_subfolder: bool) -> PathBuf {
        if create_subfolder && self.files.iter().filter(|f| !f.padding).count() > 1 {
            let name: String = self
                .name
                .chars()
                .map(|c| {
                    if r#"<>:"/\|?*"#.contains(c) || c.is_control() {
                        '_'
                    } else {
                        c
                    }
                })
                .collect();
            let name = name.trim().trim_end_matches('.');
            dir.join(if name.is_empty() {
                &self.info_hash
            } else {
                name
            })
        } else {
            dir.to_owned()
        }
    }

    /// Its files (padding never counts) that already exist where it would write them in `dir`
    /// (`folder_in`). Unticked ones count too: librqbit opens every file of the torrent, and
    /// writes into an unticked one the parts of a piece it shares with a ticked one.
    pub fn existing_in(&self, dir: &Path) -> Vec<PathBuf> {
        self.existing_in_with_subfolder(dir, true)
    }

    /// Existing files at the same layout used for preview and the session's output.
    /// Includes unselected files: pieces shared with selected files may write there.
    pub fn existing_in_with_subfolder(&self, dir: &Path, create_subfolder: bool) -> Vec<PathBuf> {
        let base = self.folder_in_with_subfolder(dir, create_subfolder);
        self.files
            .iter()
            .filter(|f| !f.padding)
            .map(|f| base.join(&f.path))
            .filter(|p| p.exists())
            .collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Checking the pieces already on disk.
    Checking,
    Downloading,
    /// Everything chosen is there (it may still share).
    Finished,
    Paused,
    Error,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stats {
    pub phase: Phase,
    /// Bytes read and verified so far while the session is initializing or rechecking.
    pub checked: Option<u64>,
    /// Bytes of the chosen files that are there and checked.
    pub done: u64,
    /// Bytes of the chosen files.
    pub total: u64,
    pub uploaded: u64,
    /// Bytes received from peers since it last started (0 while paused; it starts again at 0
    /// each time it resumes).
    pub fetched: u64,
    /// Bytes/s.
    pub down_speed: f64,
    pub up_speed: f64,
    /// Per file, bytes there (same order as `Meta::files`).
    pub file_done: Vec<u64>,
    pub peers_live: usize,
    pub peers_seen: usize,
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Peer {
    pub addr: String,
    pub client: Option<String>,
    /// Bytes received from it so far.
    pub fetched: u64,
    pub uploaded: u64,
    /// "tcp" or "utp".
    pub kind: Option<String>,
}

/// A torrent's peers, trackers and pieces (the progress window's tabs), as last read
/// ([`Torrents::seen_swarm`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Swarm {
    pub peers: Vec<Peer>,
    pub trackers: Vec<String>,
    /// Which pieces are there (empty while it isn't checked yet).
    pub pieces: Vec<bool>,
}

/// How the session runs (#40: each of these is the person's to choose, Torrent settings).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    /// App storage must use ownership-checked handles, including restored sessions.
    pub require_authorization: bool,
    /// How many of the torrents' files may be open at once, in a budget of this session's
    /// own; None (the app): the process's budget, sized from the system's limit.
    pub open_files: Option<usize>,
    /// Where librqbit keeps its resume data and DHT nodes (in our data folder, portable-aware).
    pub state_dir: PathBuf,
    /// Accept connections from peers (better speed; Windows may ask about the firewall once).
    pub listen: bool,
    /// Ask the router (UPnP) to forward the listening port.
    pub upnp: bool,
    /// The port to listen on; None: one picked at each start.
    pub port: Option<u16>,
    /// The address to listen on; None: every address of the computer (IPv4 and IPv6), as
    /// BitTorrent clients do. Tests and test tools set 127.0.0.1: a listener on every address
    /// makes Windows Firewall ask about each new program (each new test build is one).
    pub listen_ip: Option<std::net::IpAddr>,
    /// uTP (#1384): BitTorrent over UDP beside TCP, for the many peers that take only uTP.
    /// librqbit's uTP socket is the listener's, so it is there only while the session listens
    /// (`listen`), for outgoing connections too.
    pub utp: bool,
    /// The DHT: finding peers without trackers.
    pub dht: bool,
    /// Local peer discovery (LSD): it tells the local network which torrents this computer has.
    pub lsd: bool,
    /// A blocklist CDM converted (`blocklist::convert`, P2P lines): peers in it are refused.
    pub blocklist: Option<PathBuf>,
    /// Tests: no trackers, local peers only, everything on loopback; no DHT unless
    /// `dht_bootstrap` names its nodes.
    pub offline: bool,
    /// The DHT's first nodes (`host:port`); None: librqbit's own (public routers). Tests and test
    /// tools name nodes on loopback.
    pub dht_bootstrap: Option<Vec<String>>,
    /// Tests: UDP trackers on this computer or the local network are sent to as well. Off (always,
    /// outside tests): only those on the internet (`udp_tracker_filter`).
    pub local_udp_trackers: bool,
}

impl Config {
    /// Everything on, as BitTorrent clients usually are; no blocklist.
    pub fn new(state_dir: PathBuf) -> Config {
        Config {
            // Storage opens only the files CDM hands over; a session that has no grant to give
            // (the command line's throwaway one, the examples) turns this off itself.
            require_authorization: true,
            open_files: None,
            state_dir,
            listen: true,
            upnp: true,
            port: None,
            listen_ip: None,
            utp: true,
            dht: true,
            lsd: true,
            blocklist: None,
            offline: false,
            dht_bootstrap: None,
            local_udp_trackers: false,
        }
    }
}

/// A magnet's metadata lookup as it goes (`Torrents::metadata`), shared with whoever shows the
/// wait (#92): the sources asked, the peers they gave, and how many answered.
#[derive(Default)]
pub struct Lookup {
    engine: Arc<librqbit::MetadataProgress>,
    trackers: AtomicUsize,
    dht_on: AtomicBool,
    dht: OnceLock<librqbit::dht::Dht>,
}

/// What a lookup has got so far (`Lookup::status`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LookupStatus {
    /// The trackers asked (those CDM may contact, `trackers`).
    pub trackers: usize,
    /// Whether the DHT is asked (Torrent settings).
    pub dht: bool,
    /// The nodes the DHT knows now: few or none means it can't reach the network.
    pub dht_nodes: usize,
    /// Peer addresses each source gave (repeats included).
    pub from_trackers: usize,
    pub from_dht: usize,
    pub from_lsd: usize,
    /// Different peers asked for the file list.
    pub peers: usize,
    /// Peers that answered.
    pub connected: usize,
    /// Peers given up on.
    pub failed: usize,
}

impl Lookup {
    pub fn status(&self) -> LookupStatus {
        let e = &self.engine;
        let n = |c: &AtomicUsize| c.load(Ordering::Relaxed);
        LookupStatus {
            trackers: n(&self.trackers),
            dht: self.dht_on.load(Ordering::Relaxed),
            dht_nodes: self.dht.get().map_or(0, |d| {
                let s = d.stats();
                s.routing_table_size + s.routing_table_size_v6
            }),
            from_trackers: n(&e.from_trackers),
            from_dht: n(&e.from_dht),
            from_lsd: n(&e.from_lsd),
            peers: n(&e.peers),
            connected: n(&e.connected),
            failed: n(&e.failed),
        }
    }
}

pub struct Torrents {
    session: Arc<Session>,
    api: Api,
    /// librqbit's saved state (`session.json`, and each torrent's .torrent and piece map).
    session_dir: PathBuf,
    /// Each checking torrent's bytes checked and when they last moved: librqbit leaves a check
    /// it was asked to pause in Initializing, its count frozen, which isn't checking any more.
    /// Shared with the thread that reads every torrent (`watch`).
    checks: Arc<Checks>,
    /// Every torrent as last read, on a thread of its own (#693): what the window's thread
    /// asks ([`Torrents::seen`] and the rest that never wait).
    watch: watch::Watch,
    /// Torrents waiting for their check to end before they pause ([`Torrents::pause`]); a Start
    /// meanwhile takes the pause back ([`Torrents::resume`]).
    pause_after_check: Arc<std::sync::Mutex<std::collections::HashSet<String>>>,
    /// Torrents being added again with their pieces kept ([`Torrents::readd`]): they read as
    /// before until the session has them back. Shared with `watch`'s thread.
    readding: Arc<Readding>,
    /// The open files of the torrents count in this ([`Config::open_files`]).
    budget: &'static OpenFiles,
    /// Serializes lifecycle operations per info hash so background releases and user actions
    /// cannot race on `<hash>.bitv`.
    ops: std::sync::Mutex<std::collections::HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

pub(crate) type Handle = Arc<librqbit::ManagedTorrent>;

/// Torrents taken out of the session and added again with their pieces kept (a file ticked,
/// Add trackers), by info hash (lowercase), and how they read before. Meanwhile librqbit has
/// nothing to say of one (out of the session), then counts the bytes it checks of a sample of
/// the pieces kept, from 0, without its files' progress: the list read 0.00 % for a moment
/// (#1648). So until it is back and checked, the window reads it as before.
type Readding = std::sync::Mutex<std::collections::HashMap<String, Before>>;

/// A torrent as it read before a re-add ([`Readding`]).
struct Before {
    stats: Stats,
    chosen: Option<Vec<usize>>,
    /// The handle taken out of the session: its metadata (the files the progress window lists)
    /// stays; its state, files and piece map went with the delete.
    handle: Handle,
    swarm: Option<Swarm>,
}

impl Before {
    /// Its numbers meanwhile: being checked (librqbit checks the pieces kept), nothing moving,
    /// as much as it had.
    fn stats(&self) -> Stats {
        Stats {
            phase: Phase::Checking,
            checked: None,
            down_speed: 0.0,
            up_speed: 0.0,
            peers_live: 0,
            ..self.stats.clone()
        }
    }
}

/// What the window reads of `hash` when a reading of `h` says `now`: as before while it is
/// re-added ([`Readding`]); librqbit's own once it is back and checked, which ends the re-add.
/// It is back when `h` isn't the handle taken out. That one, listed before the delete and read
/// after, says Error: not Checking either, and it ends nothing.
fn held(readding: &Readding, h: &Handle, hash: &str, now: Stats) -> Stats {
    let mut r = readding.lock().unwrap();
    let key = hash.to_ascii_lowercase();
    match r.get(&key) {
        Some(b) if !Arc::ptr_eq(h, &b.handle) && now.phase != Phase::Checking => {
            r.remove(&key);
            now
        }
        Some(b) => b.stats(),
        None => now,
    }
}

type Checks = std::sync::Mutex<std::collections::HashMap<String, (u64, std::time::Instant)>>;

/// A paused torrent whose checked bytes haven't moved for this long has stopped checking.
const CHECK_HALTED_AFTER: Duration = Duration::from_secs(5);

/// The lowest limit a torrent can have, bytes/s: librqbit's limiter holds one second's budget
/// and asks it for a whole 16 KiB block at once; under that, every request fails and each peer
/// is dropped, so the torrent would stall instead of going slowly.
pub const MIN_RATE: u64 = 16 * 1024;

/// A rate for librqbit's limiter: 0 and None are unlimited; at least `MIN_RATE`, and above
/// u32::MAX bytes/s is clamped.
fn rate(bps: Option<u64>) -> Option<NonZeroU32> {
    bps.filter(|b| *b > 0)
        .and_then(|b| NonZeroU32::new(b.clamp(MIN_RATE, u32::MAX as u64) as u32))
}

fn id(hash: &str) -> Result<TorrentIdOrHash, TorrentError> {
    TorrentIdOrHash::parse(hash).map_err(|_| TorrentError::Unknown)
}

/// The DHT's first nodes on the internet (#650): the public routers BitTorrent clients use. Any
/// one that answers is enough; they are asked together, and the rest no more once one has
/// answered. librqbit's own two alone left the DHT empty where neither answered (a name
/// resolving to an old address, a network blocking one), and magnet links without trackers
/// then found no peer. Later starts begin with the nodes saved in `dht.json`.
pub const DHT_BOOTSTRAP: &[&str] = &[
    "dht.libtorrent.org:25401",
    "dht.transmissionbt.com:6881",
    "router.bittorrent.com:6881",
    "router.utorrent.com:6881",
];

/// The DHT's first nodes: the ones a test names, else [`DHT_BOOTSTRAP`].
fn bootstrap_nodes(cfg: &Config) -> Vec<String> {
    cfg.dht_bootstrap
        .clone()
        .unwrap_or_else(|| DHT_BOOTSTRAP.iter().map(|a| (*a).to_owned()).collect())
}

/// The file in the state folder that keeps the port picked when Torrent settings name none
/// (#650): the next session listens on it again, so peers that learned it, and a router's or
/// firewall's rule for it, still reach CDM.
const PORT_FILE: &str = "listen-port";

fn saved_port(state_dir: &Path) -> Option<u16> {
    std::fs::read_to_string(state_dir.join(PORT_FILE))
        .ok()?
        .trim()
        .parse()
        .ok()
        .filter(|p| *p != 0)
}

/// Where the session listens, in CDM's log (#650): a listener on every address is one IPv6
/// socket that takes IPv4 too, which Windows' `netstat -p tcp` (IPv4 only) doesn't list.
/// `saved_nodes`: the DHT started from the nodes the last session saved (`dht.json`). `utp`:
/// asked to listen on uTP too (when its UDP port can't be had, librqbit's error is just before:
/// TCP only then).
fn log_network(session: &Session, saved_nodes: bool, utp: bool) {
    let on = if utp { "TCP and uTP (UDP)" } else { "TCP" };
    match session.listen_addr() {
        Some(a) if a.ip().is_unspecified() && a.is_ipv6() => tracing::info!(
            "torrents: listening for peers on {on} port {} (every address, IPv4 and IPv6: {a})",
            a.port()
        ),
        Some(a) => tracing::info!("torrents: listening for peers on {on} {a}"),
        None => tracing::info!("torrents: not listening for peers (Torrent settings)"),
    }
    if let Some(dht) = session.get_dht() {
        tracing::info!(
            "torrents: DHT on UDP {}, starting from {}",
            dht.listen_addr(),
            if saved_nodes {
                "the nodes the last session saved, and the bootstrap nodes"
            } else {
                "the bootstrap nodes"
            }
        );
    } else {
        // Said as plainly as "on": a log silent about it can't be told from an older one.
        tracing::info!("torrents: DHT off (Torrent settings)");
    }
}

/// How the session listens (Torrent settings, #40): None when it doesn't (switched off). On `port` (0: any).
fn listener(cfg: &Config, port: u16) -> Option<ListenerOptions> {
    if !cfg.listen {
        return None;
    }
    // Offline (tests): loopback only. A set address: that one (with the port asked for).
    let ip = cfg.listen_ip.or(cfg
        .offline
        .then_some(std::net::IpAddr::V4(Ipv4Addr::LOCALHOST)));
    Some(ListenerOptions {
        // TCP, and uTP on the same port (#1384): many peers (libtorrent's, µTorrent's) take
        // only uTP.
        mode: if cfg.utp {
            ListenerMode::TcpAndUtp
        } else {
            ListenerMode::TcpOnly
        },
        listen_addr: match ip {
            Some(ip) => (ip, port).into(),
            None => {
                let mut any = ListenerOptions::default().listen_addr;
                any.set_port(port);
                any
            }
        },
        // UPnP forwards a port on the router: pointless (and noisy) on loopback.
        enable_upnp_port_forwarding: cfg.upnp
            && !cfg.offline
            && ip.is_none_or(|i| !i.is_loopback()),
        ipv4_only: cfg.offline || ip.is_some_and(|i| i.is_ipv4()),
        ..Default::default()
    })
}

/// Which UDP tracker addresses the session may send to: those on the internet
/// (`trackers::public`), as for the trackers a torrent names. None (every address) for a test's
/// session: offline (no trackers asked at all) or with its trackers on loopback.
fn udp_tracker_filter(any: bool) -> Option<librqbit::UdpTrackerAddrFilter> {
    (!any).then(|| {
        Arc::new(|tracker: SocketAddr| trackers::public(tracker.ip()))
            as librqbit::UdpTrackerAddrFilter
    })
}

/// How many ports [`port_for_both`] asks the system for before leaving the choice to librqbit.
const PORT_TRIES: usize = 20;

/// How long a session waits for the port it asks (Torrent settings', or the one saved) to be free
/// for TCP and UDP: the session before it, stopped, may still be letting its uTP socket go.
const PORT_WAIT: Duration = Duration::from_secs(2);

/// How many ports a session whose port CDM picked tries before it keeps TCP alone (#1589):
/// between the pick and librqbit's own binds (its TCP listener, then uTP's socket on the same
/// number) another program can take the port for UDP. Until the last try librqbit is told to
/// fail then (`require_utp`, CDM's rqbit fork) instead of going on without uTP, silently for the
/// session's whole run, and the session starts again on another port; the last try may keep
/// TCP alone, as before.
const UTP_TRIES: usize = 3;

/// The address the session's listeners bind on: the listener's own, with every IPv4 address for
/// an IPv4-only session on every one.
fn listener_ip(l: &ListenerOptions) -> std::net::IpAddr {
    match l.listen_addr.ip() {
        std::net::IpAddr::V6(v6) if l.ipv4_only && v6.is_unspecified() => {
            std::net::IpAddr::V4(Ipv4Addr::UNSPECIFIED)
        }
        ip => ip,
    }
}

/// `port` on the listener `l`'s address (0: one the system gives, read back), when it is free
/// for TCP and UDP alike, tried as librqbit binds them (`librqbit::listen`: the TCP listener,
/// then librqbit-utp's socket on the same number) and let go of at once for it. A system-given
/// port is asked of the TCP side, or of UDP's with `from_udp` ([`port_for_both`] takes turns,
/// #1589): on Windows each allocator can hand out numbers in a range the system has taken from
/// the other (Hyper-V's, WSL's — `netsh int ipv4 show excludedportrange`, and those move as
/// they start and stop), and a whole run of [`PORT_TRIES`] picks from one side alone could find
/// nothing.
fn free_for_both(l: &ListenerOptions, port: u16, from_udp: bool) -> Option<u16> {
    use librqbit_dualstack_sockets::{BindOpts, UdpSocket};
    // Without the adapter's device: a port free without it is free with it.
    let ip = listener_ip(l);
    let dualstack = !l.ipv4_only;
    if port != 0 || from_udp {
        let udp = UdpSocket::bind_udp((ip, port).into(), BindOpts::default()).ok()?;
        let port = udp.bind_addr().port();
        tcp_free(ip, port, dualstack)?;
        return Some(port);
    }
    let port = tcp_free(ip, 0, dualstack)?;
    UdpSocket::bind_udp((ip, port).into(), BindOpts::default()).ok()?;
    Some(port)
}

/// The TCP port `port` (0: one the system gives) bound on `ip` as librqbit's listener binds it,
/// dual-stack on IPv6's every address unless `dualstack` is false (a plain IPv6 bind is IPv6
/// only on Windows, and a port another program has on IPv4 would probe free), and let go of at
/// once: the port, when it was free. Without the address reuse `librqbit-dualstack-sockets` sets
/// on every TCP socket, on Windows (#1589): there a bind with it takes a port another socket
/// that set it too is listening on (another of CDM's sessions), so a probe with it saw such a
/// port as free, and two sessions could pick the same one. Elsewhere the reuse only lets a bind
/// take a port whose last connections are still closing (as librqbit's own bind and Rust's
/// `TcpListener` do), never one something listens on: kept, or the port of the session just
/// stopped would probe taken for a minute.
fn tcp_free(ip: std::net::IpAddr, port: u16, dualstack: bool) -> Option<u16> {
    use socket2::{Domain, Socket, Type};
    let addr = SocketAddr::new(ip, port);
    let socket = Socket::new(Domain::for_address(addr), Type::STREAM, None).ok()?;
    #[cfg(not(windows))]
    socket.set_reuse_address(true).ok()?;
    if ip.is_ipv6() {
        socket
            .set_only_v6(!(dualstack && ip.is_unspecified()))
            .ok()?;
    }
    socket.bind(&addr.into()).ok()?;
    socket.listen(1).ok()?;
    Some(socket.local_addr().ok()?.as_socket()?.port())
}

/// A port the listener `l` can have for TCP and uTP (UDP) alike (#1384). librqbit binds TCP
/// first, on `l`'s port (0: any the system gives), then UDP on the same number; when that number
/// is taken for UDP (another program's socket: TCP and UDP ports are handed out apart; a range
/// Windows keeps for UDP only), it goes on without uTP for the whole session, saying so in its
/// log only, and the peers that take only uTP are never reached. `l`'s own port when that is free
/// for both; else (or with port 0) one the system gives for TCP, read back, that UDP has free
/// too (#1589). None when none was found.
fn port_for_both(l: &ListenerOptions) -> Option<u16> {
    let asked = l.listen_addr.port();
    if asked != 0
        && let Some(port) = free_for_both(l, asked, false)
    {
        return Some(port);
    }
    (0..PORT_TRIES).find_map(|i| free_for_both(l, 0, i % 2 == 1))
}

/// Tests only: what happens in the moment between the port's pick and librqbit's own binds
/// ([`Torrents::start`]), for the session whose state folder it is: another program taking the
/// port for UDP there, as in #1589.
#[cfg(test)]
mod gap {
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};

    type Hook = Arc<dyn Fn(u16) + Send + Sync>;
    static HOOKS: Mutex<Vec<(PathBuf, Hook)>> = Mutex::new(Vec::new());

    /// Run `f` with the port each time the session of `state` is about to bind it.
    pub(crate) fn on(state: &Path, f: impl Fn(u16) + Send + Sync + 'static) {
        HOOKS.lock().unwrap().push((state.to_owned(), Arc::new(f)));
    }

    pub(crate) fn reached(state: &Path, port: u16) {
        let hooks: Vec<Hook> = HOOKS
            .lock()
            .unwrap()
            .iter()
            .filter(|(s, _)| s == state)
            .map(|(_, f)| f.clone())
            .collect();
        for f in hooks {
            f(port);
        }
    }
}

impl Torrents {
    pub async fn start(cfg: Config) -> Result<Torrents, TorrentError> {
        std::fs::create_dir_all(&cfg.state_dir).map_err(engine)?;
        // The single files renamed in Add torrent, for the lists read without waiting
        // (`seen_files`, `files_from_bytes`) before a torrent's storage first asks for them.
        rename_plugin::load_into_memory(&cfg.state_dir.join("session"));
        // The torrents' files are opened when used, at most so many at once (#484, #525).
        let budget: &'static OpenFiles = match cfg.open_files {
            // Tests: a budget of the session's own, kept for the process's life.
            Some(max) => Box::leak(Box::new(OpenFiles::new(max))),
            None => librqbit::storage::filesystem::open_files::global(),
        };
        // Offline only without one named: a test's DHT on loopback is still on.
        let dht_on = cfg.dht && (!cfg.offline || cfg.dht_bootstrap.is_some());
        let dht = || {
            dht_on.then(|| librqbit::DhtSessionConfig {
                bootstrap_addrs: Some(bootstrap_nodes(&cfg)),
                persistence: Some(librqbit::dht::DhtPersistenceConfig {
                    dump_interval: None,
                    config_filename: Some(cfg.state_dir.join("dht.json")),
                }),
                ..Default::default()
            })
        };
        let listening = listener(&cfg, 0).is_some();
        // No port in Torrent settings: the one the last session listened on, when there was one.
        let saved = if listening && cfg.port.is_none() {
            saved_port(&cfg.state_dir)
        } else {
            None
        };
        // A list librqbit can't read would stop the session from starting: only a file there.
        let blocklist_url = cfg
            .blocklist
            .as_deref()
            .filter(|p| p.is_file())
            .and_then(|p| url::Url::from_file_path(p).ok())
            .map(|u| u.to_string());
        let guard = tracker_http::Guard::new();
        // `require_utp`: uTP's bind failing fails the start, so another port is tried (#1589).
        let opts = |port: u16, require_utp: bool| SessionOptions {
            dht: dht(),
            listen: listener(&cfg, port).map(|l| ListenerOptions { require_utp, ..l }),
            blocklist_url: blocklist_url.clone(),
            disable_trackers: cfg.offline,
            // A set listen address: that one (tests, on loopback). Else librqbit's choice
            // (every address, or loopback offline).
            udp_tracker_bind_ip: cfg.listen_ip,
            disable_local_service_discovery: cfg.offline || !cfg.lsd,
            ipv4_only: cfg.offline,
            fastresume: true,
            default_storage_factory: Some(rename_plugin::storage_factory(
                cfg.state_dir.join("session"),
                cfg.require_authorization,
                budget,
            )),
            persistence: Some(SessionPersistenceConfig::Json {
                folder: Some(cfg.state_dir.join("session")),
            }),
            // Major and minor only: the exact build would help someone aiming at one (#40).
            client_name_and_version: Some(format!(
                "CustomDownloadManager/{}.{}",
                env!("CARGO_PKG_VERSION_MAJOR"),
                env!("CARGO_PKG_VERSION_MINOR")
            )),
            // Its HTTP clients (trackers, UPnP) with CDM's TLS setup: on a system without CA
            // certificates librqbit's own can't be built and the session wouldn't start; with
            // it, plain HTTP trackers work and HTTPS ones fail saying why (cdm_engine::tls).
            // A tracker's redirects and the addresses its name leads to are held to the same
            // rule as the trackers a torrent names (`tracker_http`).
            configure_http_client: Some({
                let guard = guard.clone();
                Arc::new(move |b| guard.configure(b))
            }),
            // UPnP's own: the router is on the local network, which the trackers' client keeps
            // away from. librqbit asks only the device that answered its search, at its own
            // address; this client looks up no name and follows no redirect off it.
            configure_upnp_http_client: Some(Arc::new(tracker_http::configure_upnp)),
            // A UDP tracker's addresses, as its name resolves, held to the rule of the trackers
            // a torrent names: a name that leads to this computer or the local network isn't
            // sent anything (HTTP trackers: `tracker_http`).
            udp_tracker_filter: udp_tracker_filter(cfg.offline || cfg.local_udp_trackers),
            // The peers others name (trackers, the DHT, other peers), only at addresses on the
            // internet: one on this computer or the local network would let a torrent make CDM
            // connect into the network it sits in, as a tracker there would (`trackers`). The
            // local network's peers come from local peer discovery, which isn't asked. A test's
            // session has its peers on loopback.
            peer_filter: (!cfg.offline).then(|| {
                Arc::new(|peer: SocketAddr| trackers::public(peer.ip())) as librqbit::PeerFilter
            }),
            // librqbit notices the network coming back (a new address, a wake from sleep, the
            // DHT answering again) and dials the peers that died with it at once. A test's
            // session is on loopback and is told itself (`Session::network_changed`): the
            // computer running the tests changing networks doesn't reach it.
            disable_network_watch: cfg.offline,
            ..Default::default()
        };
        prepare_saved(&cfg.state_dir.join("session"));
        let saved_nodes = dht_on && cfg.state_dir.join("dht.json").is_file();
        let output = cfg.state_dir.join("unsorted");
        // With uTP, a port that UDP has free too (`port_for_both`), else librqbit's choice.
        let with_utp = |port: u16| listener(&cfg, port).filter(|_| cfg.utp);
        let for_both = |port: u16| with_utp(port).and_then(|l| port_for_both(&l));
        // The port asked, once free for both (or after `PORT_WAIT`).
        let asked_free = match cfg.port.or(saved).and_then(|p| with_utp(p).map(|l| (p, l))) {
            Some((port, l)) => {
                let deadline = std::time::Instant::now() + PORT_WAIT;
                loop {
                    let free = free_for_both(&l, port, false).is_some();
                    if free || std::time::Instant::now() >= deadline {
                        break free;
                    }
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            }
            None => true,
        };
        let port = match (cfg.port, saved) {
            // A port set in Torrent settings is kept: TCP only while UDP can't have it.
            (Some(port), _) => {
                if !asked_free {
                    tracing::warn!(
                        "torrents: port {port} is taken for UDP; uTP is off until it is free"
                    );
                }
                port
            }
            (None, Some(saved)) if asked_free => saved,
            // The saved port taken for UDP (or TCP): another that both have free.
            (None, Some(saved)) => match for_both(0) {
                Some(port) => {
                    tracing::warn!(
                        "torrents: port {saved} is no longer free for TCP and UDP; taking {port}"
                    );
                    port
                }
                None => saved,
            },
            (None, None) => for_both(0).unwrap_or(0),
        };
        // The session, with its uTP made sure of (#1589): a port free for both when it was
        // picked can be taken for UDP in the moment before librqbit binds it (another program,
        // or a parallel session's own pick in a test run full of them), and librqbit would then
        // keep TCP alone, without uTP, silently for the session's whole run. (It can't be held
        // until then: librqbit binds its own UDP.) So a port CDM picked is asked with uTP
        // required, and a start that fails on it (uTP's bind, or the port taken for TCP since)
        // tries another, UTP_TRIES ports in all; the last keeps TCP alone if it must, as before.
        // A port set in Torrent settings is kept as asked for (warned above): TCP alone while
        // UDP can't have it, never moved away from.
        let picked = cfg.port.is_none();
        let mut port = port;
        let mut try_ = 1;
        let session = loop {
            let last = !picked || try_ == UTP_TRIES;
            #[cfg(test)]
            gap::reached(&cfg.state_dir, port);
            match Session::new_with_opts(output.clone(), opts(port, !last)).await {
                Ok(started) => break started,
                Err(e) if !last => {
                    tracing::warn!(
                        "torrents: can't listen on port {port} for TCP and uTP ({e:#}); taking another one"
                    );
                    port = for_both(0).unwrap_or(0);
                    try_ += 1;
                    if try_ == UTP_TRIES {
                        tracing::warn!(
                            "torrents: last port tried; the session keeps TCP alone if uTP can't have it"
                        );
                    }
                }
                // With its causes: "error starting listeners: error binding: …" says why (an
                // adapter's address gone, #143).
                Err(e) => return Err(engine(format!("{e:#}"))),
            }
        };
        log_network(&session, saved_nodes, listening && cfg.utp);
        if let (true, None, Some(addr)) = (listening, cfg.port, session.listen_addr())
            && saved != Some(addr.port())
        {
            let _ = std::fs::write(cfg.state_dir.join(PORT_FILE), addr.port().to_string());
        }
        let api = Api::new(session.clone(), None);
        let checks: Arc<Checks> = Default::default();
        let readding: Arc<Readding> = Default::default();
        // The first reading here, so the torrents restored are known from the start.
        let first = read_all(&session, &api, &checks, &readding, &HashSet::new());
        let watch = {
            let (session, api, checks, readding) = (
                session.clone(),
                api.clone(),
                checks.clone(),
                readding.clone(),
            );
            watch::Watch::start(first, watch::EVERY, move |wanted| {
                read_all(&session, &api, &checks, &readding, wanted)
            })
        };
        Ok(Torrents {
            session,
            api,
            session_dir: cfg.state_dir.join("session"),
            checks,
            watch,
            pause_after_check: Default::default(),
            readding,
            budget,
            ops: Default::default(),
        })
    }

    fn op_lock(&self, hash: &str) -> Arc<tokio::sync::Mutex<()>> {
        self.ops
            .lock()
            .unwrap()
            .entry(hash.to_ascii_lowercase())
            .or_default()
            .clone()
    }

    /// How many of the torrents' files are open now (its budget's count).
    pub fn open_files(&self) -> usize {
        self.budget.open_count()
    }

    /// The file list, without downloading. A magnet asks the swarm, for at most `wait`; how
    /// that goes counts in `lookup`, if given.
    pub async fn metadata(
        &self,
        src: &Source,
        wait: Duration,
        lookup: Option<&Lookup>,
    ) -> Result<Meta, TorrentError> {
        let add = match src {
            // Only the trackers CDM may contact (#40, `trackers`).
            Source::Magnet(m) => {
                let m = trackers::filter_magnet(m);
                if let Some(l) = lookup {
                    l.trackers
                        .store(trackers::in_magnet(&m).len(), Ordering::Relaxed);
                }
                AddTorrent::from_url(m)
            }
            Source::File(b) => {
                // Read here before librqbit reads it (`check_pieces`).
                check_bytes(b)?;
                AddTorrent::from_bytes(
                    trackers::filter_torrent(b).ok_or(TorrentError::NotATorrent)?,
                )
            }
        };
        if let Some(l) = lookup {
            let dht = self.session.get_dht();
            l.dht_on.store(dht.is_some(), Ordering::Relaxed);
            if let Some(d) = dht {
                let _ = l.dht.set(d.clone());
            }
        }
        let opts = AddTorrentOptions {
            list_only: true,
            metadata_progress: lookup.map(|l| l.engine.clone()),
            ..Default::default()
        };
        let res = tokio::time::timeout(wait, self.session.add_torrent(add, Some(opts)))
            .await
            .map_err(|_| TorrentError::MetadataTimeout)?
            .map_err(|e| {
                let text = format!("{e:#}");
                if text.contains("decoding torrent") || text.contains("valid magnet") {
                    TorrentError::NotATorrent
                } else {
                    engine(text)
                }
            })?;
        let AddTorrentResponse::ListOnly(r) = res else {
            return Err(engine("the torrent was started instead of listed"));
        };
        // Refused before anyone picks files from it (#40).
        safe_names(r.info.iter_file_details())?;
        let files = r
            .info
            .iter_file_details()
            .map(|f| FileEntry {
                path: f.filename.to_pathbuf(),
                size: f.len,
                padding: f.attrs().padding,
            })
            .collect();
        Ok(Meta {
            name: r
                .info
                .name()
                .map(|n| n.into_owned())
                .unwrap_or_else(|| r.info_hash.as_string()),
            info_hash: r.info_hash.as_string(),
            files,
            piece_length: r.info.lengths().default_piece_length(),
            torrent: r.torrent_bytes.to_vec(),
            peers: r.seen_peers,
        })
    }

    /// Start (or keep) a torrent: `files` are indexes into `Meta::files` (None: all), each saved
    /// at `folder` + its path (see `Meta::folder_in`).
    pub async fn add(
        &self,
        torrent: &[u8],
        folder: &Path,
        files: Option<Vec<usize>>,
        peers: Vec<SocketAddr>,
        paused: bool,
    ) -> Result<String, TorrentError> {
        // Checked here too, whatever the caller (the app, the command line, a saved torrent).
        let wanted = torrent_hash(torrent)?;
        let lock = self.op_lock(&wanted);
        let _guard = lock.lock().await;
        self.add_unlocked(torrent, folder, files, peers, paused)
            .await
    }

    async fn add_unlocked(
        &self,
        torrent: &[u8],
        folder: &Path,
        files: Option<Vec<usize>>,
        peers: Vec<SocketAddr>,
        paused: bool,
    ) -> Result<String, TorrentError> {
        let wanted = torrent_hash(torrent)?;
        // One whose trackers can't be read to be checked isn't started.
        let torrent = trackers::filter_torrent(torrent).ok_or(TorrentError::NotATorrent)?;
        let opts = AddTorrentOptions {
            paused,
            only_files: files,
            output_folder: Some(folder.to_string_lossy().into_owned()),
            // Resuming after a restart finds our own partial files there.
            overwrite: true,
            initial_peers: (!peers.is_empty()).then_some(peers),
            ..Default::default()
        };
        // Adds run side by side: librqbit gives each torrent an id of its own (rqbit #711; two
        // adds at once took the same id, and the second got the first's handle, #39).
        let res = self
            .session
            .add_torrent(AddTorrent::from_bytes(torrent), Some(opts))
            .await
            .map_err(engine)?;
        let handle = res
            .into_handle()
            .ok_or_else(|| engine("the torrent was listed instead of started"))?;
        let got = handle.info_hash().as_string();
        if got != wanted {
            return Err(engine(format!(
                "the session answered with another torrent ({got}) for {wanted}"
            )));
        }
        self.refresh(&got);
        Ok(got)
    }

    /// Whether the session still has it (resume data from an earlier run).
    pub fn has(&self, hash: &str) -> bool {
        id(hash).is_ok_and(|i| self.session.get(i).is_some())
    }

    /// Its numbers now, from librqbit: this waits while the torrent's state is held (a pause
    /// waits for the writes under way, #693), so never on the window's thread, which takes
    /// [`Self::seen`].
    pub fn stats(&self, hash: &str) -> Result<Stats, TorrentError> {
        let h = self.session.get(id(hash)?).ok_or(TorrentError::Unknown)?;
        Ok(stats_of(&h, hash, &self.checks))
    }

    /// Read it again now, after a change made here: what the window takes ([`Self::seen`])
    /// says so at once, not at the next reading. Waits as [`Self::stats`] does.
    fn refresh(&self, hash: &str) {
        let seen = id(hash)
            .ok()
            .and_then(|i| self.session.get(i))
            .map(|h| read_one(&h, hash, &self.checks, &self.readding));
        self.watch.put(hash, seen);
    }

    /// Its numbers as last read (None: not in the session). They are read every 200 ms on a
    /// thread of their own, and at once after each change made here (#693). Never waits on
    /// librqbit: the window's thread asks this.
    pub fn seen(&self, hash: &str) -> Option<Stats> {
        self.watch.get(hash).map(|s| s.stats.clone())
    }

    /// Its files (as in `Meta::files`), which are chosen (None: all), and the piece size, as
    /// last read. Never waits, as [`Self::seen`].
    pub fn seen_files(&self, hash: &str) -> Option<(Vec<FileEntry>, Option<Vec<usize>>, u32)> {
        let seen = self.watch.get(hash)?;
        let (mut files, piece) = files_of(seen.handle.as_ref()?)?;
        // A single file renamed in Add torrent, from memory: no disk read here.
        rename_plugin::apply_from_memory(hash, &mut files);
        Some((files, seen.chosen.clone(), piece))
    }

    /// Its peers, trackers and pieces as last read; asking keeps them read for 2 s more (the
    /// first time, they come with the next reading: empty until then). Never waits, as
    /// [`Self::seen`].
    pub fn seen_swarm(&self, hash: &str) -> Swarm {
        self.watch.want(hash);
        self.watch
            .get(hash)
            .and_then(|s| s.swarm.clone())
            .unwrap_or_default()
    }

    /// Its librqbit handle as last read: for what doesn't wait on its state (its limits, its
    /// piece order, its metadata). librqbit's own list waits while an add opens the files.
    fn handle(&self, hash: &str) -> Option<Handle> {
        self.watch.get(hash)?.handle.clone()
    }

    /// The peers it is talking to.
    pub fn peers(&self, hash: &str) -> Vec<Peer> {
        match id(hash) {
            Ok(i) => peers_of(&self.api, i),
            Err(_) => Vec::new(),
        }
    }

    /// Its files (as in `Meta::files`), which are chosen (None: all), and the piece size.
    pub fn files(&self, hash: &str) -> Option<(Vec<FileEntry>, Option<Vec<usize>>, u32)> {
        let h = self.session.get(id(hash).ok()?)?;
        let (mut files, piece) = files_of(&h)?;
        rename_plugin::apply_to_entries(&self.session_dir, hash, &mut files);
        Some((files, h.only_files(), piece))
    }

    pub fn trackers(&self, hash: &str) -> Vec<String> {
        match id(hash).ok().and_then(|i| self.session.get(i)) {
            Some(h) => trackers_of(&h),
            None => Vec::new(),
        }
    }

    /// Which pieces are there (empty while it isn't checked yet).
    pub fn pieces(&self, hash: &str) -> Vec<bool> {
        match id(hash) {
            Ok(i) => pieces_of(&self.api, i),
            Err(_) => Vec::new(),
        }
    }

    pub async fn pause(&self, hash: &str) -> Result<(), TorrentError> {
        let res = self.pause_now(hash).await;
        self.refresh(hash);
        res
    }

    async fn pause_now(&self, hash: &str) -> Result<(), TorrentError> {
        let h = self.session.get(id(hash)?).ok_or(TorrentError::Unknown)?;
        match h.stats().state {
            TorrentStatsState::Paused => Ok(()),
            // librqbit pausing a check stops it where it is and leaves the torrent Initializing
            // for good (a Recheck stuck at 17 %): the check ends first, then it is paused.
            // Still so with rqbit #721, which keeps only a pause that comes after the check's
            // last piece: without this, `pausing_during_the_check_lets_it_finish` stops at 0 %.
            TorrentStatsState::Initializing { .. } => {
                let session = self.session.clone();
                let (wanted, hash) = (self.pause_after_check.clone(), hash.to_owned());
                wanted.lock().unwrap().insert(hash.clone());
                tokio::spawn(async move {
                    let checked = h.wait_until_initialized().await.is_ok();
                    let still_wanted = wanted.lock().unwrap().remove(&hash);
                    if checked
                        && still_wanted
                        && !matches!(h.stats().state, TorrentStatsState::Paused)
                    {
                        let _ = session.pause(&h).await;
                    }
                });
                Ok(())
            }
            _ => self.session.pause(&h).await.map_err(engine),
        }
    }

    /// Start it again. One still checking its files (added paused, or restored at start) is
    /// waited for: it is Paused only once checked, and unpausing it before did nothing, so it
    /// stayed paused (seen on Linux, where the check took longer than the call).
    pub async fn resume(&self, hash: &str) -> Result<(), TorrentError> {
        let res = self.resume_now(hash).await;
        self.refresh(hash);
        res
    }

    async fn resume_now(&self, hash: &str) -> Result<(), TorrentError> {
        let h = self.session.get(id(hash)?).ok_or(TorrentError::Unknown)?;
        // A pause waiting for the check to end is taken back: the last click wins.
        self.pause_after_check.lock().unwrap().remove(hash);
        let st = h.stats();
        // A check librqbit stopped (paused while checking) never ends by itself: starting the
        // torrent starts the check again. One still checking is waited for, as above.
        let halted = matches!(st.state, TorrentStatsState::Initializing { paused: true })
            && check_halted(&self.checks, hash, st.progress_bytes);
        if matches!(st.state, TorrentStatsState::Initializing { .. }) && !halted {
            h.wait_until_initialized().await.map_err(engine)?;
        }
        if !halted && !matches!(h.stats().state, TorrentStatsState::Paused) {
            return Ok(());
        }
        self.session.unpause(&h).await.map_err(engine)
    }

    /// The order its pieces are downloaded in (#39). Never waits, as [`Self::seen`].
    pub fn order(&self, hash: &str) -> Option<PieceOrder> {
        Some(self.handle(hash)?.piece_order())
    }

    /// Change the order its pieces are downloaded in, running or not: the next piece each peer
    /// is asked for follows it (#39). Never waits, as [`Self::seen`].
    pub fn set_order(&self, hash: &str, order: PieceOrder) -> Result<(), TorrentError> {
        let h = self.handle(hash).ok_or(TorrentError::Unknown)?;
        h.set_piece_order(order);
        Ok(())
    }

    /// Change which files are downloaded.
    pub async fn choose(&self, hash: &str, files: &HashSet<usize>) -> Result<(), TorrentError> {
        let h = self.session.get(id(hash)?).ok_or(TorrentError::Unknown)?;
        let res = self
            .session
            .update_only_files(&h, files)
            .await
            .map_err(engine);
        self.refresh(hash);
        res
    }

    /// Take it out of the session and add it again from `torrent` (its .torrent, perhaps with
    /// trackers added): the same folder, chosen files, paused or not, own limits and piece
    /// order. With
    /// `recheck`, every piece is read and checked again (Recheck); without, the pieces it had
    /// are kept (librqbit's saved piece map, which it checks on a sample) and only the .torrent
    /// changes (Add trackers).
    pub async fn readd(
        &self,
        hash: &str,
        torrent: &[u8],
        recheck: bool,
    ) -> Result<(), TorrentError> {
        let lock = self.op_lock(hash);
        let _guard = lock.lock().await;
        let res = self.readd_now(hash, torrent, recheck).await;
        if res.is_err() {
            // Not back (or never out): it reads as librqbit says.
            self.readding
                .lock()
                .unwrap()
                .remove(&hash.to_ascii_lowercase());
        }
        self.refresh(hash);
        res
    }

    async fn readd_now(
        &self,
        hash: &str,
        torrent: &[u8],
        recheck: bool,
    ) -> Result<(), TorrentError> {
        check_bytes(torrent)?;
        let h = self.session.get(id(hash)?).ok_or(TorrentError::Unknown)?;
        let folder = PathBuf::from(
            self.api
                .api_torrent_details(id(hash)?)
                .map_err(engine)?
                .output_folder,
        );
        let (files, paused) = (h.only_files(), h.is_paused());
        let limits = self.torrent_limits(hash);
        let order = h.piece_order();
        // The peers it is talking to are asked again at once: a file ticked while it downloads
        // re-adds it, and its download goes on without waiting for trackers or the DHT.
        let peers: Vec<SocketAddr> = peers_of(&self.api, id(hash)?)
            .iter()
            .filter_map(|p| p.addr.parse().ok())
            .collect();
        let map = self.piece_map_path(hash);
        let kept = if recheck {
            None
        } else {
            self.piece_map_now(hash, &h).await
        };
        // Its pieces kept, it reads as now (paused, every piece it has) until it is back; a
        // Recheck counts its check from 0, which is what it shows.
        if !recheck {
            let before = Before {
                stats: stats_of(&h, hash, &self.checks),
                chosen: files.clone(),
                handle: h.clone(),
                swarm: self.watch.get(hash).and_then(|s| s.swarm.clone()),
            };
            self.readding
                .lock()
                .unwrap()
                .insert(hash.to_ascii_lowercase(), before);
        }
        drop(h);
        self.session
            .delete(id(hash)?, false)
            .await
            .map_err(engine)?;
        // librqbit removes the piece map with the torrent; on Windows a file still mapped is
        // removed only once unmapped, so it is waited for: a recheck that found it would check
        // only a sample.
        if recheck {
            remove_piece_map(&map).await;
        } else if let Some(bits) = kept {
            put_piece_map(&map, &bits).await;
        }
        // The op lock for this torrent is held (`readd`): added without taking it again.
        self.add_unlocked(torrent, &folder, files, peers, paused)
            .await?;
        if let Some((down, up)) = limits {
            let _ = self.set_torrent_limits(hash, down, up);
        }
        let _ = self.set_order(hash, order);
        Ok(())
    }

    /// Ask its trackers (and the DHT) for peers again now: a running torrent is paused and
    /// started again, which announces it afresh; a paused one announces when it starts.
    pub async fn reannounce(&self, hash: &str) -> Result<(), TorrentError> {
        let h = self.session.get(id(hash)?).ok_or(TorrentError::Unknown)?;
        if !matches!(h.stats().state, TorrentStatsState::Live) {
            return Ok(());
        }
        let res = match self.session.pause(&h).await {
            Ok(()) => self.session.unpause(&h).await,
            Err(e) => Err(e),
        };
        self.refresh(hash);
        res.map_err(engine)
    }

    /// Take it out of the session; the files stay unless `delete_files`.
    pub async fn remove(&self, hash: &str, delete_files: bool) -> Result<(), TorrentError> {
        let lock = self.op_lock(hash);
        let _guard = lock.lock().await;
        self.readding
            .lock()
            .unwrap()
            .remove(&hash.to_ascii_lowercase());
        let res = self
            .session
            .delete(id(hash)?, delete_files)
            .await
            .map_err(engine);
        self.refresh(hash);
        res
    }

    /// Take a finished torrent out of the session while keeping its piece map (`.bitv`), so
    /// ticking another file later fastresumes verified pieces instead of hashing everything again.
    pub async fn release(&self, hash: &str) -> Result<(), TorrentError> {
        let lock = self.op_lock(hash);
        let _guard = lock.lock().await;
        let tid = id(hash)?;
        let h = self.session.get(tid).ok_or(TorrentError::Unknown)?;
        let kept = self.piece_map_now(hash, &h).await;
        drop(h);
        self.readding
            .lock()
            .unwrap()
            .remove(&hash.to_ascii_lowercase());
        self.session.delete(tid, false).await.map_err(engine)?;
        if let Some(bits) = kept {
            put_piece_map(&self.piece_map_path(hash), &bits).await;
        }
        self.refresh(hash);
        Ok(())
    }

    /// Delete any saved piece map (`.bitv`) for `hash` so the next add runs a full piece check.
    pub async fn clear_piece_map(&self, hash: &str) {
        let lock = self.op_lock(hash);
        let _guard = lock.lock().await;
        remove_piece_map(&self.piece_map_path(hash)).await;
    }

    /// librqbit's saved piece map of a torrent, `<session>/<hash>.bitv`.
    fn piece_map_path(&self, hash: &str) -> PathBuf {
        self.session_dir
            .join(format!("{}.bitv", hash.to_ascii_lowercase()))
    }

    /// Its piece map with every piece it has now, as the `.bitv` file librqbit reads back (one
    /// bit a piece, the first piece the high bit of the first byte), before it is taken out of
    /// the session. librqbit keeps the map in memory and writes it to disk only every 16 MiB of
    /// pieces (and once more when it is dropped, after the file is gone), so the file alone
    /// lacks the pieces since: they would be fetched again. A running torrent is paused first,
    /// so no piece comes between this map and its removal. Without a map in memory (still
    /// being checked), the file as it is.
    async fn piece_map_now(&self, hash: &str, h: &Handle) -> Option<Vec<u8>> {
        if matches!(h.stats().state, TorrentStatsState::Live) {
            let _ = self.session.pause(h).await;
        }
        match self.api.api_dump_haves(id(hash).ok()?) {
            Ok((bits, _)) => Some(bits.as_raw_slice().to_vec()),
            Err(_) => std::fs::read(self.piece_map_path(hash)).ok(),
        }
    }

    /// Every torrent the session holds (to forget ones the app no longer lists).
    pub fn hashes(&self) -> Vec<String> {
        self.session
            .with_torrents(|all| all.map(|(_, h)| h.info_hash().as_string()).collect())
    }

    /// The whole session's download limit, bytes/s (None: unlimited): every torrent together.
    /// Setting the same rate again changes nothing (a new limiter would start a new burst), so
    /// it may be called often.
    pub fn set_download_limit(&self, bps: Option<u64>) {
        let want = rate(bps);
        if self.session.ratelimits.get_config().download_bps != want {
            self.session.ratelimits.set_download_bps(want);
        }
    }

    /// The whole session's download limit now, bytes/s (None: unlimited).
    pub fn download_limit(&self) -> Option<u64> {
        let c = self.session.ratelimits.get_config();
        c.download_bps.map(|b| u64::from(b.get()))
    }

    /// The whole session's upload limit, bytes/s (None: unlimited): every torrent together.
    /// The same rate again changes nothing, as for [`Self::set_download_limit`].
    pub fn set_upload_limit(&self, bps: Option<u64>) {
        let want = rate(bps);
        if self.session.ratelimits.get_config().upload_bps != want {
            self.session.ratelimits.set_upload_bps(want);
        }
    }

    /// The whole session's upload limit now, bytes/s (None: unlimited).
    pub fn upload_limit(&self) -> Option<u64> {
        let c = self.session.ratelimits.get_config();
        c.upload_bps.map(|b| u64::from(b.get()))
    }

    /// One torrent's own limits, bytes/s (None: unlimited), on top of the session's. They apply
    /// at once, running or paused, and last while the session runs (librqbit doesn't save them).
    /// Never waits, as [`Self::seen`].
    pub fn set_torrent_limits(
        &self,
        hash: &str,
        down: Option<u64>,
        up: Option<u64>,
    ) -> Result<(), TorrentError> {
        let h = self.handle(hash).ok_or(TorrentError::Unknown)?;
        let want = librqbit::limits::LimitsConfig {
            download_bps: rate(down),
            upload_bps: rate(up),
        };
        // The same limits again change nothing (a new limiter would start a new burst), so
        // they may be set often.
        if h.ratelimits() != want {
            h.set_ratelimits(want);
        }
        Ok(())
    }

    /// One torrent's own limits (down, up), as `set_torrent_limits` stored them. Never waits.
    pub fn torrent_limits(&self, hash: &str) -> Option<(Option<u64>, Option<u64>)> {
        let h = self.handle(hash)?;
        let c = h.ratelimits();
        let get = |v: Option<NonZeroU32>| v.map(|b| u64::from(b.get()));
        Some((get(c.download_bps), get(c.upload_bps)))
    }

    /// Where peers can reach us (None when not listening).
    pub fn listen_addr(&self) -> Option<SocketAddr> {
        self.session.listen_addr()
    }

    pub async fn stop(&self) {
        let mut entries: Vec<_> = self
            .ops
            .lock()
            .unwrap()
            .iter()
            .map(|(h, l)| (h.clone(), l.clone()))
            .collect();
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        let mut guards = Vec::with_capacity(entries.len());
        for (_, lock) in entries {
            guards.push(lock.lock_owned().await);
        }
        self.watch.close();
        self.session.stop().await;
    }
}

/// Whether a paused torrent's check has stopped: its bytes checked haven't moved for
/// [`CHECK_HALTED_AFTER`].
fn check_halted(checks: &Checks, hash: &str, checked: u64) -> bool {
    let now = std::time::Instant::now();
    let mut checks = checks.lock().unwrap();
    let seen = checks.entry(hash.to_owned()).or_insert((checked, now));
    if seen.0 != checked {
        *seen = (checked, now);
    }
    now.duration_since(seen.1) >= CHECK_HALTED_AFTER
}

/// The bytes there and the size of the files chosen (#2080), what the list and Properties count:
/// librqbit counts whole pieces, so an unticked file inside a piece it shares with a ticked one
/// counts as chosen, and a torrent whose unticked files are small reads as its whole size. None
/// when every file is chosen. Padding files left out; one pass over the files, whatever their
/// number. While it is checked there are no per-file numbers yet (`file_done` empty): the check's
/// count (`checked` of `checking`, every piece of the torrent) is given in the same proportion of
/// the chosen size, so its progress still shows and the size stays the chosen one.
fn chosen_counts(
    h: &librqbit::ManagedTorrent,
    file_done: &[u64],
    checked: u64,
    checking: u64,
) -> Option<(u64, u64)> {
    let chosen = h.only_files()?;
    h.with_metadata(|m| {
        let mut ticked = vec![false; m.file_infos.len()];
        for i in &chosen {
            if let Some(t) = ticked.get_mut(*i) {
                *t = true;
            }
        }
        let (mut done, mut total) = (0u64, 0u64);
        for (i, f) in m.file_infos.iter().enumerate() {
            if ticked[i] && !f.attrs.padding {
                total += f.len;
                done += file_done.get(i).copied().unwrap_or(0).min(f.len);
            }
        }
        if file_done.is_empty() && checking > 0 {
            let part = u128::from(checked.min(checking)) * u128::from(total) / u128::from(checking);
            done = u64::try_from(part).unwrap_or(total);
        }
        (done, total)
    })
    .ok()
}

/// A torrent's numbers now: waits while librqbit holds its state (#693).
fn stats_of(h: &librqbit::ManagedTorrent, hash: &str, checks: &Checks) -> Stats {
    let s = h.stats();
    let live = s.live.as_ref();
    let mib = |m: f64| m * 1024.0 * 1024.0;
    let phase = match s.state {
        // Paused while checking: librqbit stopped the check (it stays Initializing).
        TorrentStatsState::Initializing { paused } => {
            if paused && check_halted(checks, hash, s.progress_bytes) {
                Phase::Paused
            } else {
                Phase::Checking
            }
        }
        TorrentStatsState::Paused => Phase::Paused,
        TorrentStatsState::Error => Phase::Error,
        TorrentStatsState::Live if s.finished => Phase::Finished,
        TorrentStatsState::Live => Phase::Downloading,
    };
    if !matches!(s.state, TorrentStatsState::Initializing { .. }) {
        checks.lock().unwrap().remove(hash);
    }
    let (done, total) = chosen_counts(h, &s.file_progress, s.progress_bytes, s.total_bytes)
        .unwrap_or((s.progress_bytes, s.total_bytes));
    Stats {
        phase,
        checked: (phase == Phase::Checking).then_some(done),
        done,
        total,
        uploaded: s.uploaded_bytes,
        fetched: live.map_or(0, |l| l.snapshot.fetched_bytes),
        down_speed: live.map_or(0.0, |l| mib(l.download_speed.mbps)),
        up_speed: live.map_or(0.0, |l| mib(l.upload_speed.mbps)),
        file_done: s.file_progress.clone(),
        peers_live: live.map_or(0, |l| l.snapshot.peer_stats.live as usize),
        peers_seen: live.map_or(0, |l| l.snapshot.peer_stats.seen as usize),
        error: s.error.clone(),
    }
}

/// A torrent's files and piece size, from its metadata (which doesn't wait on its state).
fn files_of(h: &librqbit::ManagedTorrent) -> Option<(Vec<FileEntry>, u32)> {
    h.with_metadata(|m| {
        let files = m
            .info
            .iter_file_details()
            .map(|f| FileEntry {
                path: f.filename.to_pathbuf(),
                size: f.len,
                padding: f.attrs().padding,
            })
            .collect::<Vec<_>>();
        (files, m.info.lengths().default_piece_length())
    })
    .ok()
}

fn trackers_of(h: &librqbit::ManagedTorrent) -> Vec<String> {
    let mut t: Vec<String> = h.shared().trackers.iter().map(|u| u.to_string()).collect();
    t.sort();
    t
}

fn peers_of(api: &Api, i: TorrentIdOrHash) -> Vec<Peer> {
    let Ok(snap) = api.api_peer_stats(i, Default::default()) else {
        return Vec::new();
    };
    let mut out: Vec<Peer> = snap
        .peers
        .into_iter()
        .map(|(addr, p)| Peer {
            addr,
            client: p.client_name,
            fetched: p.counters.fetched_bytes,
            uploaded: p.counters.uploaded_bytes,
            kind: p.conn_kind.map(|k| format!("{k:?}").to_lowercase()),
        })
        .collect();
    out.sort_by(|a, b| b.fetched.cmp(&a.fetched).then(a.addr.cmp(&b.addr)));
    out
}

fn torrent_hash(torrent: &[u8]) -> Result<String, TorrentError> {
    check_bytes(torrent)?;
    Ok(librqbit::torrent_from_bytes(torrent)
        .map_err(|_| TorrentError::NotATorrent)?
        .info_hash
        .as_string())
}

async fn remove_piece_map(map: &Path) {
    for i in 0..50 {
        if std::fs::remove_file(map).is_ok() || !map.exists() {
            return;
        }
        if i + 1 < 50 {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
    tracing::warn!(
        "torrents: could not remove old piece map at {}",
        map.display()
    );
}

/// Write a piece map back where librqbit has just removed it, for the torrent added again to
/// find. On Windows the old file can stay, delete-pending, until librqbit's writer lets go of
/// it, and the name can't be made again until then: it is tried for up to five seconds. Given
/// up, the pieces it held are only fetched again, but the log says so (#1648).
async fn put_piece_map(map: &Path, bits: &[u8]) {
    put_piece_map_tries(map, bits, 50, Duration::from_millis(100)).await;
}

async fn put_piece_map_tries(map: &Path, bits: &[u8], tries: u32, apart: Duration) -> bool {
    let tmp = map.with_extension("bitv.cdm-tmp");
    let mut last = None;
    for i in 0..tries {
        match replace_file(map, &tmp, bits) {
            Ok(()) => return true,
            Err(e) => last = Some(e),
        }
        if i + 1 < tries {
            tokio::time::sleep(apart).await;
        }
    }
    let _ = std::fs::remove_file(&tmp);
    tracing::warn!(
        "torrents: can't write the piece map back to {} ({}); its pieces will be fetched again",
        map.display(),
        last.map_or_else(|| "not tried".to_owned(), |e| e.to_string())
    );
    false
}

fn pieces_of(api: &Api, i: TorrentIdOrHash) -> Vec<bool> {
    match api.api_dump_haves(i) {
        Ok((bits, len)) => bits.iter().by_vals().take(len as usize).collect(),
        Err(_) => Vec::new(),
    }
}

/// One torrent read now, for the window's [`Torrents::seen`] (its details only when wanted, by
/// [`read_all`]). Waits as [`stats_of`] does.
fn read_one(h: &Handle, hash: &str, checks: &Checks, readding: &Readding) -> watch::Seen {
    watch::Seen {
        stats: held(readding, h, hash, stats_of(h, hash, checks)),
        chosen: h.only_files(),
        handle: Some(h.clone()),
        swarm: None,
    }
}

/// Every torrent of the session read now, by info hash; with its peers, trackers and pieces
/// when `wanted`. On the watch's thread (and once as the session starts): it waits as
/// [`stats_of`] does.
fn read_all(
    session: &Session,
    api: &Api,
    checks: &Checks,
    readding: &Readding,
    wanted: &HashSet<String>,
) -> std::collections::HashMap<String, Arc<watch::Seen>> {
    let all: Vec<(String, Handle)> = session.with_torrents(|all| {
        all.map(|(_, h)| (h.info_hash().as_string(), h.clone()))
            .collect()
    });
    let mut out: std::collections::HashMap<String, watch::Seen> = all
        .into_iter()
        .map(|(hash, h)| {
            let mut seen = read_one(&h, &hash, checks, readding);
            if wanted.contains(&hash) {
                let i = TorrentIdOrHash::Hash(h.info_hash());
                seen.swarm = Some(Swarm {
                    peers: peers_of(api, i),
                    trackers: trackers_of(&h),
                    pieces: pieces_of(api, i),
                });
            }
            (hash, seen)
        })
        .collect();
    // Being re-added (still there after `read_one`): out of the session, it reads as before;
    // back but still checked, its pieces too (librqbit has none to show until checked).
    for (hash, b) in readding.lock().unwrap().iter() {
        match out.get_mut(hash) {
            Some(seen) => {
                if b.swarm.is_some() {
                    seen.swarm = b.swarm.clone();
                }
            }
            None => {
                out.insert(
                    hash.clone(),
                    watch::Seen {
                        stats: b.stats(),
                        chosen: b.chosen.clone(),
                        handle: Some(b.handle.clone()),
                        swarm: b.swarm.clone(),
                    },
                );
            }
        }
    }
    out.into_iter().map(|(h, s)| (h, Arc::new(s))).collect()
}

#[cfg(test)]
#[path = "tests/tests.rs"]
mod tests;

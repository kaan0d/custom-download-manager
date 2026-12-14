//! The main window (notes/ui-spec/main-window.md): menu bar, toolbar, Categories tree and the
//! download list at IDM 6.42's measured positions, plus the download actions behind them.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine as _;
use cdm_engine::state::state_path;
use cdm_engine::{Destination, Download, Options, Request};
use egui::{Pos2, Ui};
use reqwest::header::{AUTHORIZATION, HeaderMap, HeaderValue};

use crate::chrome::{self, MenuEntry};
use crate::dialogs::{self, Outcome};
use crate::list;
use crate::model::{self, Item, Live, Status};
use crate::queue::{self, Member, Queue};
use crate::settings::Settings;
use crate::store;
use crate::winui;
use cdm_ipc as ipc;

mod adding;
mod commands;
mod details;
mod duplicates;
mod ending;
mod frame;
mod main_window;
mod menus;
mod moving;
mod panels;
mod polling;
mod removing;
mod running;
mod shell;
mod torrenting;
mod videos;
mod windows;

/// A node of the Categories tree, what the list shows (saved: the last one comes back).
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) enum View {
    All,
    Unfinished,
    Finished,
    /// A queue (index into `App::queues`).
    Queue(usize),
}

/// What was being added when its address turned out to be in the list already.
enum Pending {
    /// From the browser or the command line.
    Command(Box<ipc::Command>),
    /// A video from Download video from a page, or the browser's quality menu, with
    /// the menu's look-up: it goes with the new download only, never to the one already there.
    Video(Box<crate::videodlg::VideoAdd>),
}

/// How long the delete question stands.
const ARMED_FOR: Duration = Duration::from_secs(600);
/// How long Clear finished can be taken back.
const UNDO_FOR: Duration = Duration::from_secs(6);

/// Delete pressed, the question waiting for its answer.
struct ArmedDelete {
    ids: Vec<u64>,
    /// "Delete with files" asked for it.
    files: bool,
    at: Instant,
}

/// What a new download whose address is already in the list becomes ([`duplicate_step`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DupStep {
    /// Added: no duplicate, or added again under a numbered name.
    Add,
    /// Added once the one already there has gone: its finished file is gone (#342, nothing to
    /// duplicate), so its row, state and part file go first.
    Replace(u64),
    /// Not added yet: whether the one there still has its finished file (#342) is looked at
    /// beside the window ([`GoneLook`]); the add is checked again with the answer.
    Look(u64),
}

/// A finished download's file looked at beside the window for the duplicate check (#342): a
/// file on a network share that doesn't answer, or a sleeping drive, held the window for as long
/// as it took (21 s for a share that is off). The adds of its address wait for the answer, then
/// go through the check again with it.
struct GoneLook {
    dup: u64,
    dest: PathBuf,
    answer: std::sync::mpsc::Receiver<bool>,
    waiting: Vec<Pending>,
}

/// How a finished file is looked at for [`GoneLook`] (`model::finished_file_gone`; a test's).
type GoneCheck = std::sync::Arc<dyn Fn(&std::path::Path) -> bool + Send + Sync>;

/// Only the browser's intercepted file name identifies a response. A command-line /f is the
/// user's choice of where to save it and does not change a download's identity.
fn captured_name(cmd: &ipc::Command) -> Option<&str> {
    cmd.name
        .as_deref()
        .filter(|name| cmd.browser_handoff && !name.is_empty())
}

/// [`DupStep`] for a new download when `found` is the download already there and whether its
/// finished file is gone (#342): a duplicate is added under a numbered name.
fn duplicate_step(found: Option<(u64, bool)>) -> DupStep {
    match found {
        Some((dup, true)) => DupStep::Replace(dup),
        None | Some((_, false)) => DupStep::Add,
    }
}

/// How a listed video is the one a choice would download ([`same_video`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SameVideo {
    /// Its very address: a duplicate, as for any download.
    Address,
    /// Most likely, its address being another: added beside it all the same, as it may still be
    /// another video.
    Likely,
}

/// The shortest video known by its length ([`same_video`]): a second either way is much of a
/// short clip's, and short clips of one length are many.
const LENGTH_TELLS_FROM: u32 = 10;

/// Whether a video already in the list is the one `address` (what yt-dlp looks up) in quality
/// `selector` would download (another quality of the same video is another download, not a
/// duplicate). Its very address; or (`Likely`) the same video picked on the same page (`page`,
/// the browser's, #607; its `#part` aside) whose stream's address is another: a page's stream is
/// often looked up by an address signed for each load of it, in its query
/// (`master.m3u8?hash=…&expires=…`, from another of the site's servers: [`same_stream`]) or in
/// its path (`/<signature>/<video>/hls.m3u8`), so the same video in two tabs never has the same
/// address. Signed in its path, the same kind of stream ([`same_shape`]) as long (`duration`,
/// whole seconds, within a second, of [`LENGTH_TELLS_FROM`] or more) tells it. The page alone is
/// never enough: a page may play several videos, each its own stream. Videos listed before their
/// page was kept are known by their address only.
fn same_video(
    item: &Item,
    address: &url::Url,
    page: Option<&str>,
    duration: Option<u32>,
    selector: &str,
) -> Option<SameVideo> {
    let video = item.video.as_ref().filter(|v| v.selector == selector)?;
    if item.url == *address {
        return Some(SameVideo::Address);
    }
    let whole = |p: &str| p.split_once('#').map_or(p, |(p, _)| p).to_owned();
    if page.is_none_or(|p| item.page.as_deref().map(whole) != Some(whole(p))) {
        return None;
    }
    let as_long = matches!((video.duration, duration),
        (Some(a), Some(b)) if a.min(b) >= LENGTH_TELLS_FROM && a.abs_diff(b) <= 1);
    (same_stream(&item.url, address) || (as_long && same_shape(&item.url, address)))
        .then_some(SameVideo::Likely)
}

/// The video row waiting for a new address (Refresh download address) that the pick `add` is
/// for: the same video in the same quality and part, stopped or failed, from the same kind of
/// window.
fn waiting_video(items: &[Item], add: &crate::videodlg::VideoAdd) -> Option<u64> {
    let page = add.context.page_url.as_deref().filter(|p| !p.is_empty());
    items
        .iter()
        .find(|i| {
            i.waits_for_address
                && i.live.is_none()
                && i.status != Status::Complete
                && i.is_private_window() == add.context.private
                && i.video.as_ref().is_some_and(|v| v.part == add.part)
                && same_video(i, &add.page, page, add.duration, &add.selector).is_some()
        })
        .map(|i| i.id)
}

/// The site a stream's server is of: its host but for its first label (`cdn-7.videos.test` is
/// `videos.test`'s); an address by number as it is.
fn stream_site(u: &url::Url) -> Option<String> {
    match u.host()? {
        url::Host::Domain(d) => {
            let labels: Vec<&str> = d.split('.').collect();
            Some(if labels.len() >= 3 {
                labels[1..].join(".")
            } else {
                d.to_owned()
            })
        }
        ip => Some(ip.to_string()),
    }
}

/// A stream address's query but for its signature's parameters ([`SIGNATURE_PARAMS`]), in order.
fn unsigned_query(u: &url::Url) -> Vec<(String, String)> {
    let mut q: Vec<(String, String)> = u
        .query_pairs()
        .filter(|(k, _)| {
            let k = k.to_ascii_lowercase();
            !SIGNATURE_PARAMS.contains(&k.as_str())
                && !k.starts_with("x-amz-")
                && !k.starts_with("x-goog-")
        })
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    q.sort();
    q
}

/// Whether `a` and `b` are from the same server family the same way: the same scheme, site
/// ([`stream_site`]), port and query but for the signature, and paths as many parts long ending
/// in the same file (`/<signature>/<video>/hls.m3u8`): what a stream signed in its path keeps
/// from one load to the next.
fn same_shape(a: &url::Url, b: &url::Url) -> bool {
    let parts = |u: &url::Url| -> Vec<String> {
        u.path_segments()
            .map(|s| s.filter(|p| !p.is_empty()).map(str::to_owned).collect())
            .unwrap_or_default()
    };
    let (pa, pb) = (parts(a), parts(b));
    a.scheme() == b.scheme()
        && stream_site(a).is_some()
        && stream_site(a) == stream_site(b)
        && a.port_or_known_default() == b.port_or_known_default()
        && pa.len() == pb.len()
        && pa.last().is_some()
        && pa.last() == pb.last()
        && unsigned_query(a) == unsigned_query(b)
}

/// The query parameters a video server signs a stream's address with for one load of its page
/// (until when, from where, its signature): two loads of the same video differ only in these.
/// Lowercase; `x-amz-` and `x-goog-` parameters too. A short name (`t`, `e`, `s`) is never one
/// of them: it may well name the video.
const SIGNATURE_PARAMS: [&str; 22] = [
    "hash",
    "expires",
    "expire",
    "exp",
    "ip",
    "token",
    "sig",
    "signature",
    "st",
    "md5",
    "auth",
    "policy",
    "key-pair-id",
    "hdnts",
    "hdnea",
    "__token__",
    "validfrom",
    "validto",
    "ttl",
    "secure",
    "wmsauthsign",
    "nva",
];

/// Whether `a` and `b` are one stream, signed for two loads of its page: the same scheme, the
/// same site (its server may be another of the site's: `cdn-1.videos.test`, `cdn-7.videos.test`),
/// the same path, and the same query but for the signature's parameters ([`SIGNATURE_PARAMS`]),
/// so `master.m3u8?id=1` and `master.m3u8?id=2` stay two videos.
fn same_stream(a: &url::Url, b: &url::Url) -> bool {
    a.scheme() == b.scheme()
        && a.path() == b.path()
        && stream_site(a).is_some()
        && stream_site(a) == stream_site(b)
        && a.port_or_known_default() == b.port_or_known_default()
        && unsigned_query(a) == unsigned_query(b)
}

/// Where a video's choice goes after the duplicate check: added now, kept for the user's
/// answer, or (the one already there opened or resumed) dropped with the menu's look-up, which
/// only ever goes with the download born from its own choice.
enum VideoRoute {
    Add(Box<crate::videodlg::VideoAdd>),
    /// Checked again once the one there is looked at ([`DupStep::Look`]).
    Look(u64, Pending),
}

fn video_route(step: DupStep, add: crate::videodlg::VideoAdd) -> VideoRoute {
    match step {
        DupStep::Add | DupStep::Replace(..) => VideoRoute::Add(Box::new(add)),
        DupStep::Look(dup) => VideoRoute::Look(dup, Pending::Video(Box::new(add))),
    }
}

/// The menu's look-up for a video being added: it goes with a download started now only, and
/// only while fresh ([`crate::videolookup::TTL`], as at its start): a question answered long
/// after, or a download queued, looks the page up afresh.
fn kept_lookup(
    preloaded: Option<cdm_tools::video::Preloaded>,
    goes: VideoGoes,
    now: Instant,
) -> Option<cdm_tools::video::Preloaded> {
    preloaded.filter(|p| {
        goes == VideoGoes::Start
            && now.saturating_duration_since(p.slot.born()) < crate::videolookup::TTL
    })
}

/// What replacing download `id` takes from the disk; None when it isn't in `items` or runs (it
/// is left alone, the new copy then gets a numbered name). Its finished file, state and part
/// file, as for any download; with `yt_dlp` (Options' overwrite, chosen: never #342's automatic
/// one), for a video also what yt-dlp left for it (`cdm_tools::video::own_files`). Never a file
/// another download may own: its file, or one named after its name or stem and a dot (its part
/// files, running or paused) in that folder, letter case aside.
///
/// No disk here: the files go beside the window ([`crate::deleter`]), the new copy's start at
/// that name after them ([`crate::deleter::Doomed::clearing`]).
fn replaced(items: &[Item], id: u64, yt_dlp: bool) -> Option<crate::deleter::Doomed> {
    let item = items.iter().find(|i| i.id == id)?;
    if item.live.is_some() {
        return None;
    }
    let later = yt_dlp
        .then(|| LeftoverSearch::of(items, id, true))
        .flatten()
        .map(|s| Box::new(move || s.find()) as crate::deleter::Later);
    let others = items
        .iter()
        .filter(|i| i.id != id)
        .map(|o| o.dest.clone())
        .collect();
    Some(
        crate::deleter::Doomed::clearing(
            item.file_name.clone(),
            item.dest.clone(),
            item.status == Status::Complete,
            later,
        )
        .sparing(others),
    )
}

/// [`replaced`]'s files, looked for now, in the order they go (tests).
#[cfg(test)]
fn replaced_files(items: &[Item], id: u64, yt_dlp: bool) -> Option<Vec<PathBuf>> {
    replaced(items, id, yt_dlp).map(crate::deleter::Doomed::all_files)
}

/// What yt-dlp left beside video download `id`'s file (`cdm_tools::video::own_files`): the
/// streams of an unfinished run or a failed merge, their part files, the merge's file; with
/// `outputs`, also the finished file and its subtitles. Never a file another download in that
/// folder may own: one named after its name or stem and a dot, letter case aside. Nothing for a
/// download that isn't a video.
#[cfg(test)]
fn video_leftovers(items: &[Item], id: u64, outputs: bool) -> Vec<PathBuf> {
    LeftoverSearch::of(items, id, outputs).map_or_else(Vec::new, LeftoverSearch::find)
}

/// [`video_leftovers`] in two steps: what to look for, from the list (no disk), then the look in
/// the folder, which can be made beside the window (a deleted video's, #1170).
struct LeftoverSearch {
    dir: PathBuf,
    stem: String,
    outputs: bool,
    /// Lowercase `name.` and `stem.` of the other downloads in that folder: their files.
    named: Vec<String>,
    /// Lowercase: the other downloads' own places in that folder.
    others: Vec<String>,
    /// The parts its failed merge kept, by name (yt-dlp names some, `Talk.faud-English.mp4`, as
    /// no other leftover is named), in its folder and named after its stem.
    kept: Vec<PathBuf>,
    /// The chapter files its split made (yt-dlp's own list, `VideoSpec::chapter_files`): only
    /// those still in its folder and named `<stem> - ...` (checked again here, a list from an
    /// older run or edited by hand never reaches another file).
    chapter_files: Vec<PathBuf>,
}

impl LeftoverSearch {
    fn of(items: &[Item], id: u64, outputs: bool) -> Option<LeftoverSearch> {
        let low = |p: &std::path::Path| p.to_string_lossy().to_lowercase();
        let item = items.iter().find(|i| i.id == id && i.video.is_some())?;
        let (dir, stem) = (item.dest.parent()?, item.dest.file_stem()?);
        let folder = low(dir);
        let stem = stem.to_string_lossy().into_owned();
        // The other downloads in that folder (one elsewhere has no file there).
        let others: Vec<&Item> = items
            .iter()
            .filter(|i| i.id != id && i.dest.parent().is_some_and(|p| low(p) == folder))
            .collect();
        let named = others
            .iter()
            .flat_map(|o| [o.dest.file_name(), o.dest.file_stem()])
            .flatten()
            .map(|n| format!("{}.", n.to_string_lossy().to_lowercase()))
            .collect();
        let prefix = format!("{}.", stem.to_lowercase());
        let kept = item
            .video
            .iter()
            .flat_map(|v| &v.parts)
            .filter(|p| {
                p.parent().is_some_and(|p| low(p) == folder)
                    && p.file_name()
                        .is_some_and(|n| n.to_string_lossy().to_lowercase().starts_with(&prefix))
            })
            .cloned()
            .collect();
        let chapter = format!("{} - ", stem.to_lowercase());
        let chapter_files = item
            .video
            .iter()
            .flat_map(|v| &v.chapter_files)
            .filter(|p| {
                p.parent().is_some_and(|p| low(p) == folder)
                    && p.file_name()
                        .is_some_and(|n| n.to_string_lossy().to_lowercase().starts_with(&chapter))
            })
            .cloned()
            .collect();
        Some(LeftoverSearch {
            dir: dir.to_owned(),
            stem,
            outputs,
            named,
            others: others.iter().map(|o| low(&o.dest)).collect(),
            kept,
            chapter_files,
        })
    }

    /// The look in the folder (the disk).
    fn find(self) -> Vec<PathBuf> {
        let low = |p: &std::path::Path| p.to_string_lossy().to_lowercase();
        let mut found = cdm_tools::video::own_files(&self.dir, &self.stem, self.outputs);
        for p in self.kept {
            if p.is_file() && !found.iter().any(|f| low(f) == low(&p)) {
                found.push(p);
            }
        }
        // The chapter files its split made, by their recorded paths (never a pattern).
        for p in self.chapter_files {
            if p.is_file() && !found.iter().any(|f| low(f) == low(&p)) {
                found.push(p);
            }
        }
        found
            .into_iter()
            .filter(|f| {
                let name = f
                    .file_name()
                    .map(|n| n.to_string_lossy().to_lowercase())
                    .unwrap_or_default();
                !self.named.iter().any(|n| name.starts_with(n))
                    && !self.others.iter().any(|o| *o == low(f))
            })
            .collect()
    }
}

/// The quality menu's answer for its choice after the duplicate check: a new download started or
/// queued; else `sent` (the one already there was opened or resumed, or CDM asks what to do in its
/// Duplicate window), which the extension shows as sent to CDM.
fn menu_answer(step: DupStep, start_now: bool) -> &'static str {
    use ipc::api::lookup;
    match step {
        DupStep::Add | DupStep::Replace(..) if start_now => lookup::STARTED,
        DupStep::Add | DupStep::Replace(..) => lookup::QUEUED,
        DupStep::Look(_) => lookup::SENT,
    }
}

/// Menu, toolbar and context-menu commands.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Cmd {
    Exit,
    /// The links in the clipboard added, as if pasted into the search box.
    AddLink,
    /// The main menu's: ask GitHub for a newer version (Options → General shows the answer);
    /// what CDM does when all downloads finish (`main_window::QUEUE_ENDS`); the theme
    /// (`options::THEMES`).
    CheckUpdates,
    /// Help → Update: the newer version's setup run, or its page opened (update.rs).
    UpdateNow,
    /// Help → Set up: the video helpers and the browser extension, in one window (setup.rs).
    SetUp,
    QueueEnd(usize),
    Theme(usize),
    Stop,
    Remove,
    /// Shift+Delete: Remove with "Also delete the files from disk" ticked.
    Resume,
    StopAll,
    /// Start / stop a queue (index into `App::queues`).
    StartQueue(usize),
    StopQueue(usize),
    /// Start the queue, or the chosen downloads, after `queue::DELAYS[n]`; or no longer.
    QueueIn(usize),
    StartIn(usize),
    /// Start in → Custom...: for the queue, and for the chosen downloads.
    QueueInCustom,
    StartInCustom,
    /// The number of files the queue downloads at once.
    QueueAtOnce(u32),
    CancelQueueDelay,
    CancelDelay,
    /// Download again from the start (File menu, right-click), after asking.
    Redownload,
    /// Move the file or rename it (right-click, Ctrl+M).
    MoveRename,
    /// Right-click → Add to queue → queue index; Delete from queue.
    AddToQueue(usize),
    RemoveFromQueue,
    Open,
    /// The download's own window.
    Details,
    OpenWith,
    OpenFolder,
    /// Header right-click → Columns..., View → Customize URL List...: the Columns dialog.
    /// Downloads → Speed Limiter.
    LimiterOn,
    LimiterOff,
    LimiterSettings,
    /// Downloads → Options (also the toolbar button).
    Options,
    /// Tasks → Download video from a page… (yt-dlp, M9).
    VideoPage,
    /// Add torrent → Add magnet link… (M15): the Add torrent dialog, empty or with the
    /// clipboard's magnet.
    AddMagnet,
    /// Add torrent → Open torrent file…: pick a .torrent, then the Add torrent dialog.
    OpenTorrentFile,
    /// Right-click → Torrent (#39): read every piece again; ask the trackers again; add
    /// trackers (a window); copy its magnet link.
    TorrentRecheck,
    TorrentReannounce,
    /// Right-click → Torrent → Download in order, and its first and last pieces first (#39).
    TorrentInOrder,
    TorrentEndsFirst,
    TorrentAddTrackers,
    TorrentFiles,
    TorrentCopyMagnet,
    /// Right-click → Refresh download address: open the source page, edit the address.
    RefreshAddress,
    /// View → Arrange files: sort by a column (data slot), or by order of addition.
    Arrange(Option<usize>),
    /// Every download the list shows (Ctrl+A).
    SelectAll,
    /// Every download that can go on.
    ResumeAll,
    /// The finished ones off the list, their files kept.
    ClearFinished,
    CopyAddress,
    /// The download window's Stop and keep: an endless stream ends and what arrived is its file (#1780).
    Keep,
    /// Speed limit → one of `model::OWN_LIMITS` for the chosen downloads; Custom... asks.
    OwnLimit(usize),
    OwnLimitCustom,
}

/// A download's standing (a gone one counts as complete: nothing to start).
fn member_in(members: &std::collections::HashMap<u64, Member>, id: u64) -> Member {
    members.get(&id).copied().unwrap_or(Member::Complete)
}

/// What Stop All stops (#1164): every queue that runs (the main queue, synchronization queues,
/// the user's: one left running would start its next download as soon as this one stopped),
/// with its downloads; then, by hand, the other downloads that run (`live`) or would start
/// again by themselves (`pending`), each once. A running queue's downloads aren't stopped by
/// hand: starting the queue again, by hand or on its schedule, goes on with them.
fn stop_all_plan(
    queues: &[Queue],
    live: impl IntoIterator<Item = u64>,
    pending: impl IntoIterator<Item = u64>,
) -> (Vec<usize>, Vec<u64>) {
    let running: Vec<usize> = (0..queues.len()).filter(|q| queues[*q].running).collect();
    let in_running = |id: &u64| running.iter().any(|q| queues[*q].items.contains(id));
    let mut ids: Vec<u64> = Vec::new();
    for id in live.into_iter().chain(pending) {
        if !in_running(&id) && !ids.contains(&id) {
            ids.push(id);
        }
    }
    (running, ids)
}

/// Why CDM stops a running download by itself, to start it again later.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AutoStop {
    /// A new speed limit for a helper program, taken only as it starts (#708).
    SpeedLimit,
}

/// CDM's own stop (`why`) leaves this download running: a live stream's recording being saved
/// (a stop does nothing to it, and a start after a save that failed would record over what is
/// left of it), and, for a new speed limit, a live stream being recorded (starting it again would
/// end its recording: the limit applies from its next start). A recording counts from the moment
/// its recorder opens its file, before its first block is written (0 bytes recorded): ffmpeg is
/// connected and holds what it has read, which a restart would drop. A network change
/// still restarts a recording (its next start sets the recording so far aside).
fn auto_stop_spares(why: AutoStop, live: Option<cdm_tools::video::LiveState>) -> bool {
    use cdm_tools::video::LiveState;
    match live {
        Some(LiveState::Saving) => true,
        Some(LiveState::Recording) => why == AutoStop::SpeedLimit,
        None => false,
    }
}

/// `halt`'s stop began to save a live stream's recording: it was recording as it was stopped
/// (`before`), or is being saved now (`after`: its recording had begun in between).
fn halt_saved(
    before: Option<cdm_tools::video::LiveState>,
    after: Option<cdm_tools::video::LiveState>,
) -> bool {
    use cdm_tools::video::LiveState;
    before == Some(LiveState::Recording) || after == Some(LiveState::Saving)
}

/// A file move's answer, from its thread.
type MoveDone = std::sync::mpsc::Receiver<Result<(), String>>;

/// Where each download of a selection goes, from the thread that looks at the folder.
/// The way to send a probe's answer, and where it is taken (`App::poll_lookups`).
type NameAsks = (
    std::sync::mpsc::Sender<(u64, cdm_engine::ProbeInfo)>,
    std::sync::mpsc::Receiver<(u64, cdm_engine::ProbeInfo)>,
);

type Placed = std::sync::mpsc::Receiver<Vec<(u64, PathBuf)>>;

/// Whether Move/Rename can take a download now ([`Item::move_refused`]).
fn can_move(i: &Item) -> bool {
    i.move_refused().is_none()
}

fn torrent_shares_folder(item: &Item) -> bool {
    item.torrent
        .as_ref()
        .is_some_and(|t| t.shares_folder(&item.dest))
}

fn torrent_claims(
    items: &[Item],
    host: &crate::torrents::Host,
    except: Option<u64>,
) -> Vec<PathBuf> {
    let mut paths = host.deletion_claims();
    for item in items.iter().filter(|i| Some(i.id) != except) {
        item_claims(item, &mut paths);
    }
    paths
}

/// What one row claims on the disk: the files of a torrent with a record, else its path.
fn item_claims(item: &Item, paths: &mut Vec<PathBuf>) {
    if let Some(spec) = &item.torrent
        && let Some(owner) = &spec.ownership
    {
        paths.extend(owner.paths(&spec.folder, &item.dest));
    } else if !item.dest.as_os_str().is_empty() {
        paths.push(item.dest.clone());
    }
}

/// What is said when a download that was to replace the file `old` as it completed (a
/// Redownload, #1698) couldn't, and was saved beside it as `new`: both names, both kept.
fn not_replaced_text(old: &std::path::Path, new: &std::path::Path) -> String {
    let name = |p: &std::path::Path| {
        p.file_name().map_or_else(
            || p.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        )
    };
    format!(
        "{file} could not be replaced: another program may have it open. The new download is saved beside it as {new}, and both files are kept.",
        file = name(old),
        new = name(new)
    )
}

/// What is said when a download can't move, or stays while the others of a selection move: why
/// ([`Item::move_refused`]).
fn cant_move_notice(why: &str) -> (&'static str, String) {
    ("Move/Rename", why.to_owned())
}

/// Where one download of a selection goes in `dir`: a name free there (on disk, what
/// `naming::destination` checks) and not one the selection has taken (two not started under one
/// name have no file yet to be seen).
fn place_in(
    dir: &std::path::Path,
    name: &str,
    taken: &mut std::collections::HashSet<PathBuf>,
) -> PathBuf {
    // Shortened to the folder's path limit before it is numbered: numbering the whole name and
    // shortening it after cut " (n)" off again on every try, for ever.
    let fitted = cdm_engine::naming::fit_name(dir, name).unwrap_or_else(|| name.to_owned());
    let (stem, ext) = match fitted.rfind('.') {
        Some(i) if i > 0 => (&fitted[..i], &fitted[i..]),
        _ => (fitted.as_str(), ""),
    };
    let mut at = cdm_engine::naming::unique_path(dir, &fitted);
    let mut n = 1u32;
    while !taken.insert(at.clone()) {
        at = cdm_engine::naming::unique_path(dir, &format!("{stem} ({n}){ext}"));
        n += 1;
    }
    at
}

/// What a drag of the list's selected rows carries out (#1210): the files of the finished
/// downloads among them, in the list's order (`rows`), as they are where CDM put them. A row not
/// finished has no file to give yet and stays out (a drag of only those carries nothing, so none
/// starts), and so does a file a drop took where CDM couldn't follow (#869: it isn't at its
/// path). Whether each file is still there is the drag's to see, off the window's thread (#743).
fn drag_carries(
    items: &[Item],
    rows: &[u64],
    selected: impl Fn(u64) -> bool,
) -> Vec<(u64, PathBuf)> {
    rows.iter()
        .filter(|id| selected(**id))
        .filter_map(|id| items.iter().find(|i| i.id == *id))
        .filter(|i| i.status == Status::Complete && !i.moved_away)
        .map(|i| (i.id, i.dest.clone()))
        .collect()
}

/// Download `item` goes on from `url` (Refresh download address, by hand in File Properties or
/// from the browser's next download of the file): no longer waiting for one, its failure behind
/// it. Its resume state follows (`App::rewrite_state`).
fn take_address(item: &mut Item, url: url::Url) {
    // Its state names the new address now: what was read at start (or is still to come)
    // doesn't hold.
    item.state_here = None;
    item.url = url;
    item.error = None;
    item.waits_for_address = false;
    if item.status == Status::Error {
        item.status = Status::Stopped;
    }
}

/// A download's new place (its name from it). A name the user gave is no longer the address's
/// guess (`Item::name_from_url`); another folder alone keeps the server's say.
fn take_place(item: &mut Item, target: PathBuf) {
    let old_dest = item.dest.clone();
    if let Some(name) = target.file_name() {
        let name = name.to_string_lossy().into_owned();
        if name != item.file_name {
            item.name_from_url = false;
        }
        item.file_name = name;
    }
    if let Some(spec) = item.torrent.as_mut() {
        if spec.folder == old_dest {
            spec.folder = target.clone();
        } else if let Some(parent) = target.parent() {
            spec.folder = parent.to_owned();
            if target.file_name() != old_dest.file_name() {
                crate::torrent_rename::on_single_move(&spec.hash, &target);
            }
        }
    }
    item.dest = target;
    item.moved_away = false;
}

/// The place a download about to start takes instead of its own, when its own belongs to
/// another row (#442): two can wait under one name (nothing was on the disk when each was added,
/// and they can start in the same moment, before the engine has reserved anything). None: it
/// stays. A row with data of its own never moves, so a resume finds its pieces.
fn place_to_take(item: &Item, items: &[Item]) -> Option<PathBuf> {
    // Several torrents may intentionally share a destination directory. It must
    // not be numbered as if it were a single file owned by one row.
    if torrent_shares_folder(item) || item.downloaded > 0 || item.owns_resume_state() {
        return None;
    }
    let dir = item.dest.parent()?;
    let others = || {
        items
            .iter()
            .filter(|o| o.id != item.id && o.dest.parent() == Some(dir))
    };
    let lower = |p: &std::path::Path| p.to_string_lossy().to_lowercase();
    let stem = |o: &Item| {
        o.dest
            .file_stem()
            .map(|s| s.to_string_lossy().to_lowercase())
    };
    if let Some(video) = &item.video {
        // yt-dlp takes any `<stem>.*` there as its own (#32): the stem has to be free. A page's
        // title named before titles were fitted to the path limits with the files a video has
        // beside it (#1102) is shortened now; a name the user typed stays as typed.
        let too_long = !video.named
            && !item
                .dest
                .file_stem()
                .is_some_and(|s| cdm_engine::naming::stem_fits(dir, &s.to_string_lossy()));
        let in_use = |s: &str| {
            let s = s.to_lowercase();
            others().any(|o| stem(o).as_ref() == Some(&s) && o.holds_place())
        };
        (too_long || others().any(|o| stem(o) == stem(item) && o.holds_place())).then(|| {
            if video.named {
                cdm_engine::naming::typed_stem_destination(dir, &item.file_name, in_use)
            } else {
                cdm_engine::naming::stem_destination(dir, &item.file_name, in_use)
            }
        })
    } else {
        others()
            .any(|o| lower(&o.dest) == lower(&item.dest) && o.holds_place())
            .then(|| {
                let mut taken: std::collections::HashSet<PathBuf> = others()
                    .filter(|o| o.holds_place())
                    .map(|o| o.dest.clone())
                    .collect();
                taken.insert(item.dest.clone());
                place_in(dir, &item.file_name, &mut taken)
            })
    }
}

/// Where video `item` goes as it starts, given copies of it and of the other rows in its folder:
/// on the disk, so beside the window (videoplace.rs). A name given before its folder was looked
/// at (`number_at_start`: Download video's) is numbered on past what the folder holds and the
/// stems of the other downloads there whose names are settled, as Download video named it at
/// once before (#32, #1102); any other takes a free place when another row holds its own
/// (`place_to_take`). None: it stays.
///
/// A file download's start asks the same when another row has its name (`claim_place`): it
/// takes a free place when that row holds its own.
fn video_place(item: &Item, items: &[Item]) -> Option<PathBuf> {
    // Its folder, made here too (yt-dlp runs in it): beside the window as well; looked at once
    // the old files being deleted there for a new start are gone (a duplicate overwritten: the
    // new copy takes its name, `naming::clear`).
    if let Some(dir) = item.dest.parent().filter(|d| !d.as_os_str().is_empty()) {
        cdm_engine::naming::wait_cleared(dir);
        if item.video.is_some() {
            let _ = std::fs::create_dir_all(dir);
        }
    }
    if !item.number_at_start {
        return place_to_take(item, items);
    }
    let dir = item.dest.parent()?;
    let in_use = |stem: &str| {
        let stem = stem.to_lowercase();
        items.iter().any(|o| {
            o.id != item.id
                && !o.number_at_start
                && o.dest.parent() == Some(dir)
                && o.dest
                    .file_stem()
                    .is_some_and(|s| s.to_string_lossy().to_lowercase() == stem)
        })
    };
    Some(if item.video.as_ref().is_some_and(|v| v.named) {
        cdm_engine::naming::typed_stem_destination(dir, &item.file_name, in_use)
    } else {
        cdm_engine::naming::stem_destination(dir, &item.file_name, in_use)
    })
}

/// The open popup menu (other than the menu bar's); notes/ui-spec/menus.md "Context menus".
#[derive(Clone, Copy, PartialEq, Debug)]
enum Popup {
    /// One of the menu bar's menus (`main_window::BAR`).
    Bar(usize),
    /// List right-click on a row, or on blank space (None).
    Item(Option<u64>),
    /// A row's three dots.
    More(u64),
}

/// Out of sight (hidden to the tray, or minimized, and no other window open: #72, #2446), the
/// window's memory is given back [`TRIM_QUIET`] after it went (its last frames done, and never
/// within 5 s of the click that took it away), again 2 minutes after (the clock's ticks page some
/// back in, about 5 MB in the first minute, and the process takes 4 MB more once, about 2 minutes
/// after start), then every 10 minutes while it stays out of sight. `done` is how many times it
/// was given back since.
fn next_trim(done: u32) -> Duration {
    match done {
        0 => TRIM_QUIET,
        1 => Duration::from_secs(115),
        _ => Duration::from_secs(600),
    }
}

/// How long every window of CDM's must have been out of sight, with no command from outside
/// either, before its memory is given back (#2446): the pages a click or a window that comes back
/// needs are then not taken away under it.
const TRIM_QUIET: Duration = Duration::from_secs(5);

/// Out of sight, the memory is given back again this long after the last download ended
/// (#2446): what the downloads paged in (buffers, connections) is unused then.
const TRIM_AFTER_DOWNLOADS: Duration = Duration::from_secs(20);

/// When to give the windows' memory back to the system (#72, #2446), looked at with each tick
/// ([`Trim::step`]): only while every window of CDM's is out of sight (hidden to the tray, or
/// minimized, no other window open), so no visible window is ever trimmed, downloading or not;
/// on the schedule of [`next_trim`], and [`TRIM_AFTER_DOWNLOADS`] after the downloads end; never
/// within [`TRIM_QUIET`] of the windows going or of a command from outside.
#[derive(Debug, Default)]
struct Trim {
    /// Since when every window is out of sight (a command from outside counts as a new start).
    since: Option<Instant>,
    /// When to give the memory back next.
    next: Option<Instant>,
    /// How many times it was given back since the windows went.
    done: u32,
    /// Whether a download ran at the last look.
    running: bool,
}

impl Trim {
    /// A tick at `now`: every window out of sight (`away`), a command from outside handled
    /// (`commanded`), a download running (`running`). True: give the memory back now.
    fn step(&mut self, now: Instant, away: bool, commanded: bool, running: bool) -> bool {
        let ended = std::mem::replace(&mut self.running, running) && !running;
        if !away {
            self.since = None;
            self.next = None;
            return false;
        }
        if self.since.is_none() {
            self.done = 0;
            self.next = Some(now + next_trim(0));
        }
        if commanded || self.since.is_none() {
            self.since = Some(now);
        }
        if ended {
            let after = now + TRIM_AFTER_DOWNLOADS;
            self.next = Some(self.next.map_or(after, |t| t.min(after)));
        }
        let quiet = self
            .since
            .is_some_and(|t| now.duration_since(t) >= TRIM_QUIET);
        if !quiet || self.next.is_none_or(|t| now < t) {
            return false;
        }
        self.done += 1;
        self.next = Some(now + next_trim(self.done));
        true
    }
}

/// Started with the session (#226), the window waits hidden until the notification area is
/// known: CDM's own tray icon created and a tray there to show it. The taskbar can come
/// after CDM at sign-in, and CDM's icon after its own first look: this long they are waited for,
/// counted from CDM's icon (from the start while it has none), the window still hidden,
/// before it shows minimized.
const TRAY_GRACE: Duration = Duration::from_secs(30);

/// How long after the main window loses focus a tray toggle still counts it as in
/// front (#520): clicking the icon makes the taskbar the foreground window first,
/// so `focused` is always false by the time Toggle runs on Windows. Unknown focus
/// (`None`) never counts: unsure means show, never hide.
const TRAY_TOGGLE_GRACE: Duration = Duration::from_millis(500);

/// Whether a tray left-click hides the window instead of showing it: hidden or
/// minimized never hides; a focused window does; an unfocused one does only when
/// it just lost the focus (the click itself took it), else it is behind other
/// windows and comes forward. Unknown focus never hides.
fn tray_toggle_hide(
    hidden: bool,
    minimized: bool,
    focused: Option<bool>,
    since_focused: Option<Duration>,
) -> bool {
    if hidden || minimized {
        return false;
    }
    if focused == Some(true) {
        return true;
    }
    focused == Some(false) && since_focused.is_some_and(|d| d < TRAY_TOGGLE_GRACE)
}

/// Where a start with the session (#226) leaves the window, decided here alone.
#[derive(Debug, PartialEq)]
enum AtLogin {
    /// Not known yet: hidden, looked at again in a second.
    Wait,
    /// CDM's icon is in a notification area: the window stays hidden there.
    Tray,
    /// No notification area within [`TRAY_GRACE`]: shown, minimized.
    Minimize,
}

/// `since` the start, and since CDM's tray `icon` was created (None: not yet): whether a tray
/// `host` shows it (#59). The
/// grace counts from the icon, so a slow start of CDM's own doesn't eat the desktop's time.
fn at_login(since: Duration, icon: Option<Duration>, host: bool) -> AtLogin {
    if icon.is_some() && host {
        AtLogin::Tray
    } else if icon.unwrap_or(since) >= TRAY_GRACE {
        AtLogin::Minimize
    } else {
        AtLogin::Wait
    }
}

/// Hand the memory the process isn't using now back to the system (#72).
fn trim_memory() {
    crate::win32::trim_working_set();
}

/// A newer helper for a failing download: found and ready, none, or why it couldn't be looked for.
type HealSlot = Arc<Mutex<Option<Result<Option<cdm_tools::Installed>, String>>>>;

/// A failing download's helper being brought up to date (#1544, [`App::heal_if_outdated`]).
struct Healing {
    tool: cdm_tools::autoupdate::Tool,
    /// The newer version found and ready, none, or why it couldn't be looked for.
    slot: HealSlot,
    /// The download's error as it failed, put back when nothing newer is found.
    error: Option<String>,
}

pub struct App {
    rt: tokio::runtime::Handle,
    items: Vec<Item>,
    next_id: u64,
    /// The list's selection (several downloads, Ctrl / Shift).
    selection: crate::selection::Selection,
    view: View,
    /// The download Move/Rename's dialog is for (winui::start_pick answers later).
    move_rename_for: Option<u64>,
    /// The corner card whose Save as box is open.
    offer_save_for: Option<u64>,
    /// The downloads Move/Rename's folder dialog is for, several selected (#333).
    move_many_for: Vec<u64>,
    /// The app's context, to reach its windows from anywhere (bring one to the front).
    ui_ctx: egui::Context,
    /// Maximized as last seen (the saved size is the restored window's, not the screen's).
    maximized: Option<bool>,
    /// Certificates allowed for one download only ("Continue once", #1964).
    once_certs: std::collections::HashMap<u64, Vec<cdm_engine::AllowedCert>>,
    /// Downloads started interactively (not by a queue/scheduler), which may prompt on a
    /// refused certificate (#1964).
    interactive_starts: std::collections::HashSet<u64>,
    /// Refused-certificate prompts waiting to be shown (#1964).
    cert_asks: std::collections::VecDeque<(u64, cdm_engine::CertInfo, String)>,
    /// The refused-certificate prompt currently open (#1964).
    cert_ask: Option<(u64, cdm_engine::CertInfo, String)>,
    /// The first start's setup (#1839): the video helpers and the browser
    /// extension in one window, and whether this run has weighed it.
    setup: Option<crate::setup::Setup>,
    setup_weighed: bool,
    /// The commands wait for a tick with the window.
    commands_wait: bool,
    /// "Files already there", opened on its own by `/show existing-files` (screenshots and the
    /// fit check); Add torrent asks it itself.
    shown_existing: Option<crate::dialogs::ExistingFiles>,
    /// The newer version a card in the corner already told of (update.rs).
    update_offered: Option<String>,
    /// Whether this run has weighed the browser extension's offer (extension.rs).
    extension_weighed: bool,
    /// Options was asked for from outside (the extension's Button settings..., `/show`): it comes
    /// to the front once shown, or it would open behind the browser (#77).
    raise_options: bool,
    /// When CDM started.
    started: Instant,
    /// The queue's delayed start (Start queue in…): when, in unix seconds. Not kept over a
    /// restart.
    queue_delay: Option<i64>,
    /// The queue was paused by hand (Pause queue, Pause all): its button says Resume queue until
    /// it starts again.
    queue_paused: bool,
    /// The list shows the queue's downloads under its line (opened with its arrow); closed, the
    /// line alone stands for them.
    queue_open: bool,
    /// Watches for the moment every download is over (When all downloads finish).
    all_finish: crate::queue::AllFinish,
    /// Downloads' delayed starts (Start in…), by id: when, in unix seconds.
    delays: HashMap<u64, i64>,
    /// The windows that wait while a full-screen app, a presentation or the locked screen is on
    /// (#1773, hold.rs).
    hold: crate::hold::Hold,
    /// The list's type filter: an index into `fileicons::FILE_TYPES`, 0 every type.
    file_type: usize,
    /// The Add download window, while it is open.
    add: Option<adding::AddDownload>,
    /// The Bulk add window, while it is open.
    bulk: Option<adding::BulkAdd>,
    /// The total speed, one a second, for the main window's trace (`main_window::TRACE_LEN`).
    trace: std::collections::VecDeque<f32>,
    trace_at: Instant,
    settings: Settings,
    options: Option<crate::options::OptionsDialog>,
    /// Links and files dropped on the main window.
    drops: crate::droptarget::Drops,
    /// When `follow_assistive_technology` last asked (#131).
    assistive_checked: Option<Instant>,
    /// Deleted downloads' files, deleted beside the window (#1170).
    deleter: crate::deleter::Deleter,
    /// Finished files looked at beside the window for the duplicate check, the adds waiting.
    gone_looks: Vec<GoneLook>,
    /// How they are looked at.
    gone_check: GoneCheck,
    /// A look's answer while the adds that waited for it are checked again: (row, place, gone).
    gone_known: Option<(u64, PathBuf, bool)>,
    /// The unfinished downloads' resume states, read beside the window at start
    /// (`read_resume_states`).
    state_reads: crate::resumeread::StateReads,
    /// Videos' places, looked at beside the window; their starts waiting for them.
    video_places: crate::videoplace::VideoPlaces,
    video_dlg: Option<crate::videodlg::VideoDialog>,
    /// The browser's quality menu's look-ups (videolookup.rs).
    lookups: crate::videolookup::Lookups,
    torrent_dlg: Option<crate::torrentdlg::TorrentDialog>,
    /// Magnet links and .torrents handed over while Add torrent was open (#507), oldest first:
    /// each opens in Add torrent when the one before it closes.
    torrent_waiting: std::collections::VecDeque<(String, Option<crate::torrents::Remote>)>,
    /// Add torrent closed this frame: the next waiting one opens after a frame without it.
    torrent_closed: bool,
    /// Right-click → Torrent → Add trackers… (#39).
    add_trackers: Option<crate::torrentdlg::AddTrackers>,
    /// Speed limit → Custom...: the chosen downloads' own limit, typed.
    own_limit: Option<dialogs::OwnLimit>,
    /// Start in → Custom...: a delay typed, for the queue or the chosen downloads.
    start_later: Option<dialogs::StartLater>,
    /// A stopped torrent's files for the download window, read beside the window: by hash, folder and
    /// whether it finished.
    torrent_disk_files:
        crate::launch::Asked<(String, PathBuf, bool), Option<Vec<crate::torrents::FileRow>>>,
    /// Torrents whose list numbers wait for the session after an action (Recheck, files
    /// chosen; `torrent_resync`), by info hash: true when what the check found goes in the
    /// event log.
    torrent_resync: HashMap<String, bool>,
    /// Since when no torrent has needed the torrent engine (`torrent_tick`).
    torrent_idle_since: Option<Instant>,
    /// What each torrent sent, run after run (`torrent_accounts`), when last counted (whole
    /// seconds), and when its totals last made the list be saved.
    accountant: crate::torrents::Accountant,
    account_at: Instant,
    account_saved: Instant,
    /// Each running torrent's bytes from peers as last seen (by item id), and the torrents'
    /// smoothed speed with when it was measured (`torrent_speed`, for the global cap).
    torrent_fetched: HashMap<u64, u64>,
    torrent_speed: (f64, Instant),
    /// The torrents' share of the global cap as last set, and when (`apply_global_limit`).
    torrent_cap: (Option<u64>, Instant),
    /// The limit for all downloads together while it applies now (bytes/s; off, or "only while
    /// I'm at the computer" and the user away: None), as `apply_global_limit` last worked it out:
    /// what the Transfer rates and the status strip name (#1191).
    global_cap: Option<u64>,
    /// File downloads' smoothed speed, when measured, and the global limiter's byte count
    /// then (`file_speed`).
    file_speed: (f64, Instant, u64),
    /// "Share the speed equally" ([`crate::equalshare`]): the estimate of the line, and when the
    /// downloads were last looked at.
    equal: (crate::equalshare::Capacity, Instant),
    /// Startup work for torrents done (associations refreshed, sharing resumed).
    torrents_started: bool,
    /// The torrent session, started on first use (D-014).
    torrent_host: crate::torrents::Host,
    /// Free space where downloads go, and when it was last looked up (`free_space`).
    free_space: std::sync::Arc<std::sync::Mutex<(Option<Instant>, Option<u64>)>>,
    /// Whether finished downloads' files are still where they were saved, for the browser
    /// popup's list and the automation API's (#1496).
    on_disk: crate::recent::OnDisk,
    /// Videos (#708): yt-dlp take a speed limit only as they start
    /// (`--limit-rate`). The limits each running one was started under (`helper_limits`), and the ones
    /// stopped to start again at a new limit, started once their jobs have ended
    /// (`limit_restart_tick`). #769 moves their downloads to the engine, whose limits follow a
    /// change by themselves.
    helper_rates: HashMap<u64, (Option<u64>, Option<u64>)>,
    /// The rate each running video was started with (`helper_rate`).
    helper_started: HashMap<u64, Option<u64>>,
    limit_restarts: Vec<u64>,
    /// A message with OK: its window title and message: "Cannot find …", an export that failed…
    notice: Option<(&'static str, String)>,
    /// The work area the main window was last seen on, in points (`follow_screen`).
    screen_work: Option<egui::Rect>,
    /// The first private-window download came (#1581): the notice saying they are kept, and
    /// where to turn that off, waits for the message window to be free (`App::private_added`).
    private_notice: bool,
    file_confirmation: Option<dialogs::Confirmation>,
    /// Why the last save of the download list failed (told once per reason).
    save_failed: Option<String>,
    /// Finished files being moved (Move/Rename, Properties → Move): where to, and the answer.
    moving: Vec<(u64, PathBuf, MoveDone)>,
    /// Selections whose names in their new folder are being picked.
    placing: Vec<Placed>,
    /// Queued downloads' names and sizes, asked of their servers off the window's thread: what
    /// came back (`poll_lookups`), the way to send one, and how many are asked at once.
    name_asks: NameAsks,
    lookup_slots: Arc<tokio::sync::Semaphore>,
    /// A finished queue asked to turn the computer off: the countdown, cancellable.
    turn_off: Option<dialogs::TurnOffCountdown>,
    /// The global speed cap shared by every download (Speed Limiter settings).
    global: std::sync::Arc<cdm_engine::limiter::Limiter>,
    /// Connection caps learned per host, shared by every download.
    host_limits: std::sync::Arc<cdm_engine::hosts::HostLimits>,
    /// The notification-area icon (created on the first frame), the window hidden in it, and
    /// a real exit under way (closing the window otherwise only hides it, as IDM does).
    tray: Option<crate::tray::Tray>,
    tray_limiter: Option<bool>,
    /// When the main window was last seen focused: a tray click steals the focus first
    /// (the taskbar becomes foreground), so a click on a frontmost window reads as
    /// unfocused by the time Toggle runs. Within [`TRAY_TOGGLE_GRACE`] it still counts
    /// as in front.
    tray_last_focused: Option<Instant>,
    hidden: bool,
    /// When to give the windows' memory back to the system, out of sight (#72, #2446).
    trim: Trim,
    /// Started with the session or from the browser (#226, #1333): hidden until the notification
    /// area is known ([`at_login`]): when, whether started from the browser host, when CDM's
    /// tray icon was first seen, and when it was last looked at.
    tray_wait: Option<Instant>,
    tray_wait_browser: bool,
    tray_wait_icon: Option<Instant>,
    tray_wait_checked: Option<Instant>,
    exiting: bool,
    /// Delete pressed and not yet confirmed.
    armed_delete: Option<ArmedDelete>,
    /// The window that asks it.
    delete_question: Option<dialogs::Confirm>,
    /// The downloads whose own window is open (double-click), and the one to bring to the front.
    details: Vec<u64>,
    details_raise: Option<u64>,
    /// Running downloads Delete cancelled, removed once they have stopped; with their files when
    /// true.
    cancelled: Vec<(u64, bool)>,
    /// What the last Clear finished took (each with its place), and when.
    cleared: Option<(Instant, Vec<(usize, serde_json::Value)>)>,
    /// The Columns dialog (header right-click).
    downloads: PathBuf,
    dirty: bool,
    last_save: Instant,
    /// Writes the list off the window's thread.
    saver: store::Saver,
    /// When the light/dark mode was last checked against Windows' app mode.
    theme_checked: Option<Instant>,
    /// When `logic`'s every-2-seconds work last ran (crash state, torrents, #174).
    ticked: Option<Instant>,
    /// The downloads the last copy ran when it started this one again after its graphics device
    /// was lost (#2278, `crate::interrupted`): they go on at the first tick.
    interrupted: Vec<u64>,
    /// The main window's caption matches the mode.
    caption_set: bool,
    /// The main window, once its frame is ours ([`crate::win32::resizable_frame`]).
    frame: Option<isize>,
    list: list::ListState,
    /// The corner panel's cards (Options → Notifications).
    corner: crate::corner::Corner,
    /// The open context / drop-down menu, and its top-left.
    popup: Option<(Popup, Pos2, u64)>,
    /// Counts menu opens: each open is a new menu window, even at the same place.
    popup_serial: u64,
    /// Main download queue (0), synchronization queue (1).
    queues: Vec<Queue>,
    /// Failure time and count per download, for queue retries.
    failures: HashMap<u64, Instant>,
    /// Sites resting after their bot check refused a download (`crate::sitewait`).
    site_waits: crate::sitewait::SiteWaits,
    /// CDM's own helpers kept up to date while it runs (#1544).
    keeper: crate::helpers::Keeper,
    /// Videos that failed with words meaning their helper is out of date (#1544):
    /// a newer one being looked for, then the download tried again once ([`Healing`]).
    healing: HashMap<u64, Healing>,
    /// The downloads started again after that: a second such failure stands.
    heal_retry: std::collections::HashSet<u64>,
    /// What Preview made for downloads taken off the list (`Item::preview_made`), still to
    /// remove: a player holds it open (Windows), so it is tried again every few seconds. Kept
    /// on the disk too ([`save_preview_leftovers`]): what CDM closed on goes at the next start.
    preview_leftovers: Vec<PathBuf>,
    preview_sweep_at: Instant,
    /// The yt-dlp version each video last started with.
    started_with: HashMap<u64, String>,
    /// Stopped by hand while they could have run: a running queue leaves them alone until
    /// they are started again or the queue is started anew (#341).
    stopped_by_hand: std::collections::HashSet<u64>,
    /// Live streams whose recording a stop (`halt`: by hand, Stop All, a queue's stop, the
    /// Scheduler's) began to save: one whose saving failed is never started again by a queue,
    /// even one started anew (a start would record over what is left of it), only by the user's
    /// own start of it. Memory only: after a restart CDM's next start of it sets the recording
    /// aside (never over it).
    saved_by_hand: std::collections::HashSet<u64>,
    /// Keeps the computer awake while downloads run (#939).
    wake: crate::wake::Waker,
    /// Commands from ipc.rs (command line, second launch, browser).
    commands: std::sync::mpsc::Receiver<ipc::Incoming>,
}

/// The login written in an address (`ftp://user:pass@host/…`), decoded.
fn url_login(url: &url::Url) -> Option<(String, String)> {
    let password = url.password()?;
    let decode = |s: &str| {
        percent_encoding::percent_decode_str(s)
            .decode_utf8_lossy()
            .into_owned()
    };
    Some((decode(url.username()), decode(password)))
}

/// `Authorization: Basic …` for "Use authorization".
/// What a download's requests carry: its headers (a login, the browser's Referer and Cookie, a
/// form's Content-Type) and the options its requests go with (User-Agent, proxy, a form's body).
#[derive(Clone)]
pub struct RequestParts {
    pub headers: HeaderMap,
    pub opts: Options,
}

/// The Referer a browser would send for `url` from page `referrer` (its default policy,
/// strict-origin-when-cross-origin): the whole address on the same site, only the site's origin
/// to another, nothing from https to http.
fn sent_referrer(url: &url::Url, referrer: &str) -> Option<String> {
    let from = url::Url::parse(referrer).ok()?;
    if !matches!(from.scheme(), "http" | "https") {
        return None;
    }
    if from.scheme() == "https" && url.scheme() == "http" {
        return None;
    }
    if from.origin() == url.origin() {
        let mut full = from.clone();
        full.set_fragment(None);
        let _ = full.set_username("");
        let _ = full.set_password(None);
        return Some(full.to_string());
    }
    Some(format!("{}/", from.origin().ascii_serialization()))
}

/// Marks each file the engine starts writing as downloaded from the web (Mark-of-the-Web:
/// `webmark::mark`, as the option and Windows' policy say), as browsers mark theirs.
/// Every download, whatever its address (web, FTP), and
/// what is extracted from it; the mark names the address without its login (`webmark::source`).
/// Also what a video's jobs show their saved files to, on their own threads
/// before they say they are done (#1103): never on the window's thread, where a disk slow to take
/// the mark froze the window (#510), and always before the file can be opened or renamed (a
/// rename keeps the mark).
pub(crate) fn mark_hook(url: &url::Url, referrer: Option<&str>) -> cdm_engine::FileHook {
    let (url, referrer) = (url.to_string(), referrer.map(str::to_owned));
    cdm_engine::FileHook::new(move |path: &std::path::Path| {
        crate::webmark::mark(path, &url, referrer.as_deref());
    })
}

/// The links in a copied text, each once: a whole line that is one (a path with spaces), else the
/// words of a line that are.
fn links_in(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let found: Vec<&str> = if is_link(line) {
            vec![line]
        } else {
            line.split_whitespace().filter(|w| is_link(w)).collect()
        };
        for link in found {
            if !out.iter().any(|o| o == link) {
                out.push(link.to_owned());
            }
        }
    }
    out
}

/// Whether `s` is something to download: an address CDM fetches, a magnet link or a .torrent.
fn is_link(s: &str) -> bool {
    url::Url::parse(s).is_ok_and(|u| cdm_engine::supported(&u))
        || cdm_torrent::Source::magnet(s).is_some()
        || torrent_file_path(s)
}

/// A video's page handed over as a plain link (pasted, dropped, Add link, `/d`: a YouTube watch
/// address, `pages::is_video_page`) is the video, not a web page to save: it becomes the page
/// Download video looks up, as the browser's video button sends it. Silent and queued adds too:
/// the page saved as a file is never what was meant, and only that window picks a quality.
fn link_to_video_page(cmd: &mut ipc::Command) {
    if cmd.video_page.is_some() || cmd.video_direct {
        return;
    }
    let page = cmd
        .url
        .as_deref()
        .and_then(|u| url::Url::parse(u.trim()).ok())
        .filter(cdm_tools::pages::is_video_page);
    if let Some(page) = page {
        tracing::info!("a video's page as a link: Download video looks it up");
        cmd.url = None;
        cmd.video_page = Some(page.to_string());
    }
}

/// Whether `s` names a .torrent file on this computer (a path, as a file association or a drop
/// hands it over), not one on the web: by its form, without asking the disk on the window's
/// thread (#1292). Add torrent reads it beside the window, and says so when it isn't there.
fn torrent_file_path(s: &str) -> bool {
    let s = s.trim().trim_matches('"');
    if !s.to_ascii_lowercase().ends_with(".torrent") {
        return false;
    }
    // `C:\x.torrent` reads as an address whose scheme is the drive letter.
    match url::Url::parse(s) {
        Ok(u) => u.scheme().len() == 1,
        Err(_) => true,
    }
}

/// The Google Drive file whose player the browser's video button was clicked over (#34, #758):
/// the page itself when it is a Drive file's (`video_page`), or, when the button sent the player's
/// own stream (on Google's hosts), the file identified by `driveid` / `docid` or the page it came from
/// (`referer`). None for any other video.
fn drive_file_behind_player(cmd: &ipc::Command) -> Option<String> {
    use cdm_engine::sites::gdrive;
    let drive_file = |s: &str| {
        url::Url::parse(s)
            .ok()
            .and_then(|u| gdrive::parse(&u))
            .is_some_and(|l| l.kind == gdrive::Kind::File)
    };
    let page = cmd.video_page.as_deref()?;
    if drive_file(page) {
        return Some(page.to_owned());
    }
    let googles = url::Url::parse(page).ok().and_then(|u| {
        u.host_str().map(|h| {
            let h = h.to_ascii_lowercase();
            [
                ".google.com",
                ".googleapis.com",
                ".googlevideo.com",
                ".googleusercontent.com",
            ]
            .iter()
            .any(|d| h.ends_with(d))
        })
    });
    if googles != Some(true) {
        return None;
    }
    // A player stream carrying the Drive file's ID in query parameters (driveid or docid) (#758).
    if let Ok(u) = url::Url::parse(page) {
        let drive_id = u
            .query_pairs()
            .find(|(k, v)| (k == "driveid" || k == "docid") && gdrive::is_id(v))
            .map(|(_, v)| v.into_owned());
        if let Some(id) = drive_id {
            let mut file_url =
                url::Url::parse(&format!("https://drive.google.com/file/d/{id}/view"))
                    .expect("valid drive view url");
            if let Some((_, v)) = u
                .query_pairs()
                .find(|(k, v)| k == "authuser" && !v.is_empty())
            {
                file_url.query_pairs_mut().append_pair("authuser", &v);
            }
            return Some(file_url.into());
        }
    }
    cmd.referer
        .as_deref()
        .filter(|r| drive_file(r))
        .map(str::to_owned)
}

/// An add's expected checksum (the command line's `--checksum`): none when the add carries none;
/// `bad-request` and what to say when it can't be read, so the add fails instead of the checksum
/// being dropped. The one place that reads it.
fn add_checksum(
    cmd: &ipc::Command,
) -> Result<Option<cdm_engine::verify::Hash>, (&'static str, &'static str)> {
    match cmd.checksum.as_deref() {
        None => Ok(None),
        Some(text) => cdm_engine::verify::Hash::parse(text).map(Some).ok_or((
            "bad-request",
            "not a readable checksum (hex MD5, SHA-1, SHA-256, SHA-512 or CRC32, optionally \
             named \"sha256:…\")",
        )),
    }
}

/// What the browser's quality menu leaves to the Download video window (the button's click, as
/// before it): a Google Drive file's player (#34: the
/// file itself, as uploaded, which the click's command downloads), and an address not on the
/// web (the browser's host sends none).
fn menu_needs_window(cmd: &ipc::Command) -> bool {
    cmd.video_lookup.as_ref().is_some_and(|ask| {
        !(ask.address.starts_with("http://") || ask.address.starts_with("https://"))
            || drive_file_behind_player(&ipc::Command {
                video_page: Some(ask.address.clone()),
                referer: cmd.referer.clone(),
                ..Default::default()
            })
            .is_some()
    })
}

/// Where a video just added goes ([`video_goes`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum VideoGoes {
    /// Downloading now.
    Start,
    /// Into the queue, nothing asked.
    MainQueue,
}

/// A download's cookie jar holding the browser's cookies the extension handed over with it
/// (#1540), each with the domain and path the browser keeps for it; none when it sent none (the
/// engine makes an empty one, for the cookies servers set on the way).
fn browser_jar(
    cookies: &[ipc::BrowserCookie],
) -> Option<std::sync::Arc<cdm_engine::cookies::CookieJar>> {
    if cookies.is_empty() {
        return None;
    }
    let jar = cdm_engine::cookies::CookieJar::new();
    for c in cookies {
        jar.add_browser(
            &c.name,
            &c.value,
            &c.domain,
            c.host_only,
            &c.path,
            c.secure,
            c.expires,
        );
    }
    Some(std::sync::Arc::new(jar))
}

pub fn auth_headers(login: Option<&(String, String)>) -> HeaderMap {
    let mut h = HeaderMap::new();
    if let Some((user, pass)) = login {
        let token = base64::engine::general_purpose::STANDARD.encode(format!("{user}:{pass}"));
        if let Ok(v) = HeaderValue::from_str(&format!("Basic {token}")) {
            h.insert(AUTHORIZATION, v);
        }
    }
    h
}

/// Sort key for Arrange files' `col` (crate::list): numbers where they sort numerically, else
/// text.
fn sort_key(it: &Item, col: usize) -> (f64, String) {
    let frac = it.list_fraction().unwrap_or(0.0);
    match col {
        0 => (0.0, it.file_name.to_lowercase()),
        2 => (it.size.unwrap_or(0) as f64, String::new()),
        3 => (
            if it.status == Status::Complete {
                2.0
            } else {
                frac
            },
            String::new(),
        ),
        // As the column shows it (at the speed shown, #1176); without a speed, by what is left.
        4 => (
            it.seconds_left().unwrap_or_else(|| {
                it.size
                    .map_or(f64::MAX, |s| s.saturating_sub(it.downloaded) as f64)
            }),
            String::new(),
        ),
        5 => (it.rate(), String::new()),
        // By time, not by the text ("Apr" would come before "Oct").
        6 => (
            it.last_try
                .as_deref()
                .and_then(model::stamp_time)
                .map_or(0.0, |t| t.and_utc().timestamp() as f64),
            String::new(),
        ),
        // Added: the order of addition itself (ids only grow), exact even without a time.
        list::ADDED => (it.id as f64, String::new()),
        list::FINISHED => (it.finished_at.unwrap_or(0) as f64, String::new()),
        list::SAVE_TO => (0.0, it.save_folder().display().to_string().to_lowercase()),
        _ => (0.0, it.description.to_lowercase()),
    }
}

impl App {
    /// Every way CDM is asked to quit comes here: File → Exit, the tray's Exit, `/exit` (the
    /// command line, a second launch), and a queue's or a download's "Exit when done".
    /// The close that follows quits whatever Options' "Keep running when closing the window" says
    /// (`tray::on_close`); only closing the window itself follows that setting. As the app goes
    /// (`Drop`: `finish`) the downloads stop where they are and the list and the settings are
    /// saved, and the crash monitor is told it's a clean exit (lib.rs). The session's end does
    /// the same at once (`end_session`).
    fn quit(&mut self, ctx: &egui::Context) {
        tracing::info!("quitting");
        self.exiting = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    pub fn new(
        ctx: &egui::Context,
        rt: tokio::runtime::Handle,
        commands: std::sync::mpsc::Receiver<ipc::Incoming>,
        loaded: store::Loaded,
        start: crate::Start,
    ) -> Self {
        crate::theme::apply(ctx);
        let mut settings = loaded.settings;
        // Screen readers speak English.
        ctx.set_language(Some("en".to_owned()));
        crate::webmark::set(settings.mark_downloads);
        // "Launch on startup" is whatever the Run key says (the installer may have set it).
        // An entry written before #226 (by versions before 0.5.0, or by their installer) starts CDM
        // with its window in front: written again, with the argument that starts it in the
        // notification area. Only an entry for this very program (not one a copy elsewhere
        // wrote), and never by a portable copy, which writes nothing outside its folder.
        {
            settings.launch_on_startup = crate::win32::run_at_startup();
            if settings.launch_on_startup && cdm_ipc::portable_dir().is_none() {
                crate::win32::update_run_at_startup();
            }
        }
        // Browser integration: a registration that leads nowhere is repaired (#818).
        crate::extension::repair_at_start();
        let mut app = Self::assemble(
            ctx,
            rt,
            commands,
            store::Loaded { settings, ..loaded },
            start,
        );
        // The unfinished downloads' resume states: beside the window, which opens with the list
        // as saved (a folder that doesn't answer held its first frame for 21 s).
        let repaint = ctx.clone();
        app.read_resume_states(
            std::sync::Arc::new(crate::resumeread::from_disk),
            move || repaint.request_repaint(),
        );
        // Not from a test copy (CDM_DATA_DIR): it stays off the internet.
        if app.settings.check_updates && std::env::var_os("CDM_DATA_DIR").is_none() {
            crate::update::check(&app.rt, ctx);
        }
        // An update an earlier run began and that did not arrive (a setup that failed after
        // this CDM quit, and started it again).
        if let Some(version) = crate::update::failed_earlier() {
            app.notice = Some((
                "Update failed",
                format!(
                    "The update to version {version} did not finish, so this version is still the one running. Update again from the main window or Options. The setup's log: {}",
                    crate::update::log_file().display()
                ),
            ));
        }
        app
    }

    /// The window's state from `loaded`, setting nothing outside it: no global, nothing of the
    /// system's, no file read ([`App::new`] does those first). The menus' test builds one.
    fn assemble(
        ctx: &egui::Context,
        rt: tokio::runtime::Handle,
        commands: std::sync::mpsc::Receiver<ipc::Incoming>,
        loaded: store::Loaded,
        start: crate::Start,
    ) -> Self {
        let settings = loaded.settings;
        // Torrent settings from the start: a command at the first frame (a magnet link Windows
        // started CDM for) may start the session before the clock's first `torrent_tick`.
        let torrent_host = crate::torrents::Host::new(
            crate::torrents::state_dir().map(|d| settings.torrent_config(d)),
        );
        let mut queues = loaded.queues;
        // One queue: the first kept, the others' downloads stay in the list.
        queues.truncate(1);
        if queues.is_empty() {
            // The built-in queues' names are saved in English
            // (`t(&queue.name)`; a name the user typed is not in the catalog and stays).
            queues = vec![Queue::new("Main download queue")];
        }
        let (next_id, items) = (loaded.next_id, loaded.items);
        let mut list = list::ListState::default();
        if let Some(cols) = loaded.columns {
            list.apply(cols);
        }
        let downloads = dirs::download_dir();
        let downloads = downloads
            .or_else(|| dirs::home_dir().map(|h| h.join("Downloads")))
            .unwrap_or_else(|| PathBuf::from("."));
        // The Categories pane as it was left, and the node shown (if it still exists).
        let view = match settings.view {
            Some(View::Queue(q)) if q < queues.len() => View::Queue(q),
            Some(v @ (View::Unfinished | View::Finished)) => v,
            _ => View::All,
        };
        App {
            rt,
            items,
            next_id,
            selection: Default::default(),
            view,
            maximized: None,
            ui_ctx: ctx.clone(),
            move_rename_for: None,
            offer_save_for: None,
            move_many_for: Vec::new(),
            setup: None,
            setup_weighed: false,
            commands_wait: false,
            shown_existing: None,
            update_offered: None,
            extension_weighed: false,
            raise_options: false,
            started: Instant::now(),
            queue_delay: None,
            queue_paused: false,
            queue_open: false,
            all_finish: Default::default(),
            delays: HashMap::new(),
            once_certs: Default::default(),
            interactive_starts: Default::default(),
            cert_asks: Default::default(),
            cert_ask: None,
            hold: crate::hold::Hold::new(settings.hold_popups),
            file_type: 0,
            add: None,
            bulk: None,
            trace: Default::default(),
            trace_at: Instant::now(),
            settings,
            options: None,
            assistive_checked: None,
            deleter: {
                // A file that couldn't go is said in the notice: drawn when it is told.
                let ctx = ctx.clone();
                crate::deleter::Deleter::new(move || ctx.request_repaint())
            },
            gone_looks: Vec::new(),
            gone_check: std::sync::Arc::new(|dest: &std::path::Path| {
                model::finished_file_gone(Status::Complete, dest)
            }),
            gone_known: None,
            state_reads: Default::default(),
            video_places: crate::videoplace::VideoPlaces::new(std::sync::Arc::new(video_place)),
            drops: Default::default(),
            video_dlg: None,
            lookups: Default::default(),
            torrent_dlg: None,
            torrent_waiting: Default::default(),
            torrent_closed: false,
            add_trackers: None,
            own_limit: None,
            start_later: None,
            torrent_disk_files: Default::default(),
            torrent_resync: HashMap::new(),
            torrent_idle_since: None,
            accountant: Default::default(),
            account_at: Instant::now(),
            account_saved: Instant::now(),
            torrent_fetched: HashMap::new(),
            torrent_speed: (0.0, Instant::now()),
            torrent_cap: (None, Instant::now()),
            global_cap: None,
            file_speed: (0.0, Instant::now(), 0),
            equal: (Default::default(), Instant::now()),
            torrents_started: false,
            torrent_host,
            free_space: Default::default(),
            on_disk: Default::default(),
            helper_rates: HashMap::new(),
            helper_started: HashMap::new(),
            limit_restarts: Vec::new(),
            notice: None,
            screen_work: None,
            private_notice: false,
            file_confirmation: None,
            save_failed: None,
            moving: Vec::new(),
            placing: Vec::new(),
            name_asks: std::sync::mpsc::channel(),
            lookup_slots: Arc::new(tokio::sync::Semaphore::new(4)),
            turn_off: None,
            global: std::sync::Arc::new(cdm_engine::limiter::Limiter::new(None)),
            host_limits: Default::default(),
            tray: None,
            tray_limiter: None,
            tray_last_focused: None,
            // Started with the session (#226) or from host (#1333): hidden from the first frame.
            hidden: matches!(start, crate::Start::Session | crate::Start::Hidden),
            trim: Trim::default(),
            tray_wait: matches!(start, crate::Start::Session | crate::Start::Hidden)
                .then(Instant::now),
            tray_wait_browser: start == crate::Start::Hidden,
            tray_wait_icon: None,
            tray_wait_checked: None,
            exiting: false,
            armed_delete: None,
            delete_question: None,
            details: Vec::new(),
            details_raise: None,
            cancelled: Vec::new(),
            cleared: None,
            downloads,
            dirty: false,
            last_save: Instant::now(),
            saver: store::Saver::new(),
            theme_checked: None,
            ticked: None,
            interrupted: Vec::new(),
            caption_set: false,
            frame: None,
            // The system's title bar is the frame's own: nothing to apply for it.
            list,
            corner: Default::default(),
            popup: None,
            popup_serial: 0,
            queues,
            failures: HashMap::new(),
            site_waits: Default::default(),
            keeper: Default::default(),
            healing: HashMap::new(),
            heal_retry: Default::default(),
            preview_leftovers: load_preview_leftovers(),
            preview_sweep_at: Instant::now(),
            started_with: HashMap::new(),
            stopped_by_hand: Default::default(),
            saved_by_hand: Default::default(),
            wake: Default::default(),
            commands,
        }
    }

    fn item(&mut self, id: u64) -> Option<&mut Item> {
        self.items.iter_mut().find(|i| i.id == id)
    }

    /// The downloads a command acts on: those selected, in list order; a right-clicked one
    /// outside the selection alone.
    fn targets(&self, target: Option<u64>) -> Vec<u64> {
        match target {
            Some(t) if !self.selection.contains(t) => vec![t],
            _ => self.selection.ids().to_vec(),
        }
    }

    /// The downloads the selection-wide commands would act on.
    fn chosen(&self, target: Option<u64>) -> Vec<&Item> {
        self.targets(target)
            .into_iter()
            .filter_map(|id| self.items.iter().find(|i| i.id == id))
            .collect()
    }

    /// "2 downloading, 1.25 MB/sec" while downloads run (the status strip, the tray's tip).
    fn activity(&self) -> Option<String> {
        let running: Vec<&Item> = self.items.iter().filter(|i| i.live.is_some()).collect();
        if running.is_empty() {
            return None;
        }
        let speed: f64 = running.iter().map(|i| i.rate()).sum();
        Some(format!(
            "{} downloading, {}",
            running.len(),
            model::rate(speed)
        ))
    }

    /// The list's rows as drawn: the view's downloads of the type filter's kind in the list's
    /// order (Select all and scrolling count these, so they match what is shown).
    fn shown_items(&self) -> Vec<&Item> {
        self.view_items().into_iter().collect()
    }

    /// Whether `i` is of the type filter's kind (every download with no filter).
    fn of_type(&self, i: &Item) -> bool {
        self.file_type == 0 || crate::fileicons::file_type(&i.file_name) == self.file_type
    }

    /// [`Self::shown_items`]' ids.
    fn shown_ids(&self) -> Vec<u64> {
        self.shown_items().iter().map(|it| it.id).collect()
    }

    /// The speed limit holding a running download back (#1191): the one for all downloads
    /// together, while it applies (bytes/s).
    fn limit_of(&self, it: &Item) -> Option<u64> {
        it.live.as_ref().and(self.global_cap)
    }

    /// The tray tip's word that the speed limit applies (#1191).
    fn limiter_hint(&self) -> Option<String> {
        self.global_cap
            .map(|all| format!("Speed limit: {} for all downloads", model::limit_rate(all)))
    }

    /// [`Self::view_ids`]'s downloads themselves (each sort key worked out once, not at
    /// every comparison).
    fn view_items(&self) -> Vec<&Item> {
        let shown = self
            .items
            .iter()
            .filter(|i| self.in_view(self.view, i) && self.of_type(i));
        let Some((col, asc)) = self.list.sort else {
            return shown.collect();
        };
        let mut keyed: Vec<((f64, String), &Item)> = shown.map(|i| (sort_key(i, col), i)).collect();
        keyed.sort_by(|(ka, _), (kb, _)| {
            let ord = ka.0.total_cmp(&kb.0).then_with(|| ka.1.cmp(&kb.1));
            if asc { ord } else { ord.reverse() }
        });
        keyed.into_iter().map(|(_, i)| i).collect()
    }

    /// Does `view` (a node of the Categories tree) hold this download?
    fn in_view(&self, view: View, i: &Item) -> bool {
        match view {
            View::All => true,
            View::Unfinished => i.status != Status::Complete,
            View::Finished => i.status == Status::Complete,
            View::Queue(q) => self.queues.get(q).is_some_and(|q| q.items.contains(&i.id)),
        }
    }

    // ---- actions ---------------------------------------------------------------------------

    /// Downloads added with Later: into the queue.
    fn queue_later(&mut self, ids: Vec<u64>) {
        if ids.is_empty() {
            return;
        }
        self.queues[0].items.extend(ids);
        self.dirty = true;
    }

    #[allow(clippy::too_many_arguments)]
    fn push_item(
        &mut self,
        url: url::Url,
        dest: PathBuf,
        description: String,
        size: Option<u64>,
        login: Option<(String, String)>,
        context: ipc::Command,
        source: &str,
    ) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        let mut item = Item::new(id, url, dest);
        item.note(format!("Added {source}"));
        item.size = size;
        item.description = description;
        item.login = login;
        // The add's expected checksum (the command line's `--checksum`), read by the same single
        // reader every add's is: the finished file is checked against it. An unreadable one failed the request before the add ([`answer_add`]).
        item.checksum = add_checksum(&context).ok().flatten();
        item.referer = context.referer.clone().filter(|r| !r.is_empty());
        // The page it was started from (#607), whole: Refresh download address opens it.
        item.page = context.page_url.clone().filter(|p| !p.is_empty());
        item.browser_file_name = captured_name(&context).map(str::to_owned);
        item.private_window = context.private;
        let private = context.private;
        item.context = context;
        self.items.push(item);
        self.dirty = true;
        if private {
            self.private_added(id);
        }
        id
    }

    /// Download `id` came from a private (incognito) window (#1581): one line in the log, with
    /// neither its name nor its address, saying whether the list keeps it; and the first time
    /// one comes, a notice that they are kept and where that is turned off (once: the flag is
    /// saved with the settings). Unticked, the user chose it in Options: no notice.
    fn private_added(&mut self, id: u64) {
        let kept = self.settings.keep_private_downloads;
        tracing::info!(
            "download {id} from a private window: {}",
            if kept { "kept" } else { "memory only" }
        );
        if !self.settings.private_notice_shown {
            self.settings.private_notice_shown = true;
            self.private_notice = kept;
        }
    }

    /// The first private-window download's notice (#1581, [`Self::private_added`]): shown
    /// once the message window is free.
    fn show_private_notice(&mut self) {
        if !self.private_notice || self.notice.is_some() {
            return;
        }
        self.private_notice = false;
        self.notice = Some((
            "Private-window downloads",
            format!(
                "Downloads from a browser's private window stay in CDM's list like any other, also after CDM restarts; their cookies are never saved. To keep them in memory only, untick {options} → {general} → {checkbox}.",
                options = "Options",
                general = "General",
                checkbox = "Keep private-window downloads in the list",
            ),
        ));
    }

    /// Download `id`'s name was given without waiting for its folder to be looked at (Download
    /// File Info, #743): it starts under it, or the next free numbered name if it is taken by
    /// then (`Item::number_at_start`).
    fn number_at_start(&mut self, id: u64) {
        if let Some(item) = self.item(id) {
            item.number_at_start = true;
        }
    }

    /// Download `id`'s name is only its address's guess (`guessed`): the server names it when
    /// it starts (`Item::name_from_url`).
    fn name_guessed(&mut self, id: u64, guessed: bool) {
        if guessed && let Some(item) = self.item(id) {
            item.name_from_url = true;
        }
    }
}

/// Whether the main window is minimized now (to the taskbar): egui's window state, read afresh
/// each frame.
fn main_minimized(ctx: &egui::Context) -> bool {
    ctx.input(|i| i.viewport().minimized == Some(true))
}

impl App {
    /// Windows moves no window for a resolution or display-scale change, so it keeps its pixels
    /// in a corner of the new screen, and the dialogs centred on it open there too. A work area of
    /// a new size remaps it at the same share. A maximized window fills the screen already, and a
    /// minimized one's rect is its icon's: neither is moved.
    fn follow_screen(&mut self, ctx: &egui::Context) {
        let (outer, maximized, minimized) = ctx.input(|i| {
            let v = i.viewport();
            (v.outer_rect, v.maximized, v.minimized)
        });
        let Some(outer) = outer.filter(|_| minimized != Some(true)) else {
            return;
        };
        let Some(area) = crate::scale::work_area(ctx, outer.center()) else {
            return;
        };
        if maximized != Some(true)
            && let Some(old) = self.screen_work
            && let Some(p) = crate::scale::remapped(old, area, outer)
            && (p - outer.min).length() > 0.5
        {
            tracing::info!("screen changed size: main window from {outer:?} moved to {p:?}");
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(p));
        }
        self.screen_work = Some(area);
    }
}

impl eframe::App for App {
    /// What comes in from outside (a second launch, the browser's native host, the automation
    /// API) is handled here, which runs at every frame: `ui` doesn't run while the main window
    /// is minimized, and a magnet or a download handed over then waited until it was restored
    /// (#162). A command that opens a window gets the UI pass that creates it, minimized or not
    /// (no window is raised or focused for it beyond what the command itself does).
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // CDM's own work: not counted as the graphics API's time to its first frame (#280).
        crate::renderer::own_work_begin();
        self.tick(ctx);
        // The windows asked to the front that show now (dialogs::focus).
        crate::dialogs::focus_pending(ctx);
        crate::renderer::own_work_end();
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        crate::dialogs::publish_main_rect(ui.ctx());
        crate::dialogs::saw_window("main");
        self.follow_screen(ui.ctx());
        self.paint_frame(ui, frame);
        crate::dialogs::log_windows();
    }
}

impl App {
    /// Quitting: downloads the browser handed over that no corner card answered (open, or
    /// arriving at the last moment) go to the main queue as Download Later, not lost (the
    /// browser gave its own copy up). Commands after this get "gone".
    fn keep_unseen(&mut self) {
        let mut unseen = self.corner.take_all();
        while let Ok(inc) = self.commands.try_recv() {
            if inc.reply.is_none()
                && let Some(url) = inc
                    .cmd
                    .url
                    .as_deref()
                    .and_then(|u| url::Url::parse(u.trim()).ok())
                    .filter(cdm_engine::supported)
            {
                unseen.push((url, inc.cmd));
            }
        }
        for (url, cmd) in unseen {
            self.add_from_command(url, cmd, true);
        }
        // The channel's receiver goes with it: later commands are answered "gone".
        self.commands = std::sync::mpsc::channel().1;
    }
}

impl Drop for App {
    /// Exit, a closed window that quits: [`App::finish`].
    fn drop(&mut self) {
        self.finish(None);
    }
}

/// How long the session's end may take ([`App::end_session`]): Windows lists a program that
/// takes 5 s over it as one that keeps the computer from shutting down.
const SESSION_END: Duration = Duration::from_millis(4000);

/// What of [`SESSION_END`] is kept for writing the list, after the downloads' last saves.
const SESSION_END_LIST: Duration = Duration::from_millis(1200);

/// How long an Exit waits for the running downloads' last saves (its window is gone by then).
const EXIT_STOP_WAIT: Duration = Duration::from_secs(10);

/// Until when an end ([`App::finish`], begun at `began`) waits for the running downloads' last
/// saves: an Exit [`EXIT_STOP_WAIT`]; the session's end until its `deadline` less the
/// [`SESSION_END_LIST`] the list's write keeps.
fn saves_by(began: Instant, deadline: Option<Instant>) -> Instant {
    deadline.map_or(began + EXIT_STOP_WAIT, |d| {
        d.checked_sub(SESSION_END_LIST).unwrap_or(d)
    })
}

/// A download's run is over, its last state saved: done, failed or stopped.
fn ended(state: &cdm_engine::download::State) -> bool {
    use cdm_engine::download::State;
    matches!(state, State::Done | State::Failed | State::Cancelled)
}

/// The event log's line when a seeding limit stops a torrent's sharing.
fn sharing_stopped_note(why: crate::torrents::Reached) -> String {
    match why {
        crate::torrents::Reached::Ratio(r) => {
            format!("Sharing stopped: the share ratio reached {r:.2}")
        }
        crate::torrents::Reached::Time(s) => format!(
            "Sharing stopped after sharing for {time}",
            time = model::time(s as f64)
        ),
    }
}

/// What one side (torrents, or file downloads) may take of the global cap (bytes/s) while the
/// other uses `other`: half of it at least, and what the other leaves when that is more; never
/// under 1 KB/s (the limiter takes 0 as no limit).
///
/// A video's speed limit as it starts (#708): the lower of `own` (its own limit) and an even
/// share of `global` (the limit as file downloads have it now) with the `others` running; never
/// under 1 KB/s.
fn helper_rate(own: Option<u64>, global: Option<u64>, others: u64) -> Option<u64> {
    let share = global.map(|g| (g / (others + 1)).max(1024));
    match (own, share) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// An other side within 15% of its half counts as using its half: measured speeds wobble, and
/// taking every dip as room to grow kept both sides over their halves (measured: 463 + 398
/// KB/s under an 800 KB/s cap).
fn share(cap: u64, other: f64) -> u64 {
    let half = cap / 2;
    let other = other.max(0.0);
    let rest = if other >= half as f64 * 0.85 {
        half
    } else {
        cap.saturating_sub(other as u64)
    };
    rest.max(half).max(1024)
}

#[cfg(test)]
#[path = "app/tests/drag_carries_tests.rs"]
mod drag_carries_tests;

#[cfg(test)]
#[path = "app/tests/move_many_tests.rs"]
mod move_many_tests;

#[cfg(test)]
#[path = "app/tests/same_name_tests.rs"]
mod same_name_tests;

#[cfg(test)]
#[path = "app/tests/at_login_tests.rs"]
mod at_login_tests;

#[cfg(test)]
#[path = "app/tests/tray_toggle_tests.rs"]
mod tray_toggle_tests;

#[cfg(test)]
#[path = "app/tests/global_cap_tests.rs"]
mod global_cap_tests;

#[cfg(test)]
#[path = "app/tests/referrer_tests.rs"]
mod referrer_tests;

#[cfg(test)]
#[path = "app/tests/duplicate_tests.rs"]
mod duplicate_tests;

#[cfg(test)]
#[path = "app/tests/add_checksum_tests.rs"]
mod add_checksum_tests;

#[cfg(test)]
#[path = "app/tests/trim_tests.rs"]
mod trim_tests;

#[cfg(test)]
#[path = "app/tests/end_tests.rs"]
mod end_tests;

#[cfg(test)]
#[path = "app/tests/mark_hook_tests.rs"]
mod mark_hook_tests;

#[cfg(test)]
#[path = "app/tests/access_key_tests.rs"]
mod access_key_tests;

#[cfg(test)]
#[path = "app/tests/stop_all_tests.rs"]
mod stop_all_tests;

#[cfg(test)]
#[path = "app/tests/live_save_tests.rs"]
mod live_save_tests;

#[cfg(test)]
#[path = "app/tests/start_disk_tests.rs"]
mod start_disk_tests;

#[cfg(test)]
#[path = "app/tests/redownload_tests.rs"]
mod redownload_tests;

#[cfg(test)]
#[path = "app/tests/fresh_address_tests.rs"]
mod fresh_address_tests;

#[cfg(test)]
#[path = "app/tests/killed_tests.rs"]
mod killed_tests;

#[cfg(test)]
#[path = "app/tests/delete_tests.rs"]
mod delete_tests;

#[cfg(test)]
#[path = "app/tests/stop_and_keep_tests.rs"]
mod stop_and_keep_tests;

/// Where Preview's leftovers of downloads taken off the list are kept (#1682), beside the list.
/// None in tests: they never read or write the user's.
fn preview_leftovers_file() -> Option<PathBuf> {
    #[cfg(test)]
    return None;
    #[cfg(not(test))]
    cdm_ipc::data_dir().map(|d| d.join("preview-leftovers.json"))
}

/// Preview's leftovers CDM closed on, to remove at this start (#1682).
fn load_preview_leftovers() -> Vec<PathBuf> {
    preview_leftovers_file()
        .and_then(|f| std::fs::read(f).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// Keep Preview's leftovers on the disk (none: the file goes).
fn save_preview_leftovers(list: &[PathBuf]) {
    let Some(f) = preview_leftovers_file() else {
        return;
    };
    let _ = if list.is_empty() {
        std::fs::remove_file(&f)
    } else {
        serde_json::to_vec(list)
            .map_err(std::io::Error::other)
            .and_then(|b| std::fs::write(&f, b))
    };
}

#[cfg(test)]
#[path = "app/tests/torrent_path_tests.rs"]
mod torrent_path_tests;

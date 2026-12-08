//! What a download reports: its state, connections, segments, snapshots and events.

#[allow(unused_imports)]
use super::*;

/// What the server's range answers have shown so far.
pub(super) const RANGES_UNKNOWN: u8 = 0;
pub(super) const RANGES_YES: u8 = 1;
pub(super) const RANGES_NO: u8 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Probing,
    Downloading,
    /// Checking the finished file against its checksum.
    Verifying,
    /// A video's streams joined into its file (ffmpeg, run by yt-dlp; #736): the app's view of a
    /// video download, never an engine download's.
    Merging,
    Completing,
    /// Stopped (paused) by [`Download::cancel`] while downloading: its connections are closed,
    /// and what they received and the resume state are still being written (#1328). A disk
    /// slower than the network takes as long as it takes; the download is stopped for whoever
    /// shows it, and a new run at its place waits for it (`naming::Settling`). `Cancelled`
    /// follows once everything is saved.
    Stopping,
    Done,
    Failed,
    Cancelled,
}

#[derive(Clone, Debug)]
pub enum ConnStatus {
    Connecting,
    Receiving,
    /// Waiting before a retry, with the last error.
    Retrying(Error),
    Finished,
    Failed(Error),
    /// Closed for good: `host` allows `cap` connections and the others fill them (learned).
    Retired {
        host: String,
        cap: u32,
    },
}

#[derive(Clone, Debug)]
pub struct ConnView {
    pub id: WorkerId,
    pub downloaded: u64,
    pub status: ConnStatus,
    /// Bytes/s over the current response (0 while not receiving).
    pub speed: u64,
}

impl ConnView {
    /// Done: nothing left for it, or every byte of the download is in (#736). One still
    /// connecting, receiving or about to retry is finished; a failed or retired one keeps saying
    /// why. None receives any more.
    pub fn finish(&mut self) {
        if matches!(
            self.status,
            ConnStatus::Connecting | ConnStatus::Receiving | ConnStatus::Retrying(_)
        ) {
            self.status = ConnStatus::Finished;
        }
        self.speed = 0;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SegmentView {
    pub start: u64,
    pub cursor: u64,
    pub end: u64,
}

/// A point-in-time view for progress displays.
#[derive(Clone, Debug)]
pub struct Snapshot {
    pub state: State,
    pub url: Url,
    pub file: Option<PathBuf>,
    pub size: Option<u64>,
    pub downloaded: u64,
    pub resumable: Option<bool>,
    pub segments: Vec<SegmentView>,
    pub connections: Vec<ConnView>,
    /// Why the download failed (state `Failed`), in English (the command line, logs).
    pub error: Option<String>,
    /// The same failure as data, for an interface that words it in its own language.
    pub failure: Option<Error>,
    /// What happened, oldest first (the last `EVENTS`): the download's event log. Never
    /// cookies or credentials.
    pub events: Vec<Event>,
    /// While a service account prepares the file's link (#44): the service, and how far it is
    /// (0 to 1) when it says. The list shows it instead of "Connecting...".
    pub at_service: Option<(String, Option<f32>)>,
    /// Where its server is, as its connections saw it (#140).
    pub server: Option<crate::Server>,
    /// How far `Verifying` (the bytes checked) or `Merging` has come, 0 to 1, when that is
    /// known (#736).
    pub finishing: Option<f64>,
    /// Done, though the file doesn't match the checksum its server announced (#2064): the
    /// hash's kind. The file is kept: a server's hash may be of the object as it stores it, not
    /// of what it sent. A hash the user gave, or a published one, fails the download instead.
    pub checksum_warning: Option<crate::verify::Algo>,
}

impl Snapshot {
    /// Downloading an answer that says no length and can't be resumed (#1780): an internet
    /// radio, a camera feed, which may never end. Once something has arrived,
    /// [`Download::keep`] ends it where it is and keeps that as the finished file; a pause would
    /// throw it away. Before, there is nothing to keep, and a stop only stops it.
    pub fn endless(&self) -> bool {
        self.state == State::Downloading
            && self.size.is_none()
            && self.resumable == Some(false)
            && self.downloaded > 0
    }
}

/// One entry of a download's event log; `seq` counts up within one `Download`.
#[derive(Clone, Debug)]
pub struct Event {
    pub seq: u64,
    pub at: std::time::SystemTime,
    pub text: String,
}

/// Events kept per download.
pub const EVENTS: usize = 50;

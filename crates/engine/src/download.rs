//! One download: probe, parallel connections driven by the planner, positional writes, progress.
//!
//! The first connection is also the probe: a plain `GET` (no Range, as IDM does — D-007) that
//! keeps streaming from byte 0 while further connections split the file (notes/ENGINE.md §1).
//! Range support is learned from the first range answer: 206 confirms it; 200 means the server
//! ignores ranges, so the file goes back to the probe connection alone.
//! One HTTP/1.1 client per download, shared by its connections: one pool (keep-alive sockets
//! reused between segments, TLS sessions resumed) with at most `connections()` requests at a
//! time, since each worker has one request in flight.
//!
//! The code is split by subject into the modules below (`download/`); what they make public is
//! this module's (`download::Options`, `download::Error`), and the shared imports and tuning
//! constants stay here.

use std::collections::HashSet;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use reqwest::header::{self, HeaderMap, HeaderValue};
use reqwest::{Client, RequestBuilder, Response, StatusCode};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::disk;
use crate::dns;
use crate::html;
use crate::limiter::Limiter;
use crate::naming;
use crate::planner::{Claim, Planner, WorkerId};
use crate::sites::{self, PageSays, Refusal};
use crate::sparse;
use crate::state::{ResumeState, Validators, state_path};

/// Bytes buffered per connection before claiming and writing them. Each batch is one buffer of
/// exactly this capacity, filled and never grown (`Writer::push`): what a connection holds in
/// memory is what it counts (`Writer::in_memory`).
const BATCH: usize = 256 * 1024;
/// Written batches a connection keeps for the next ones rather than freeing them and asking
/// the allocator again (`Writer::spare`): one write's worth.
const SPARE_MAX: usize = WRITE_MAX / BATCH;
/// Received bytes are written at least this often, so a slow connection shows progress and a
/// pause keeps what arrived.
const FLUSH_EVERY: Duration = Duration::from_secs(1);
/// While the disk takes a connection's write, what it receives meanwhile waits in memory, up to
/// the connection's share of the download's budget (`hold_budget`), and only then does it stand
/// still for the disk (`Writer`). While the resume state's flush runs the budget is at most
/// this: a flush on NTFS holds every write to the file (measured: 3-10 s on a slow disk, #361),
/// and the connections keep receiving through it. About 2 s of a 1 Gbit/s link: room for the
/// first flush, which can only be guessed (`Synced::fits` starts the others only when the
/// memory covers them). Never more than `FREE_SHARE` of the memory the computer has free.
const HOLD_MAX: u64 = 256 << 20;
/// The budget while no flush runs (#2449): each connection's write under way and the next one
/// filling, so the network and the disk both keep going. A disk behind for any other reason
/// (slower than the network, or busy) holds the writes to its own pace whatever waits in
/// memory: with `HOLD_MAX` all the time, the memory filled up and stayed full for nothing. A
/// 1 GiB download from a fast local server (the disk the slower side) held 300 MB more than
/// 0.5.2 did, and took as long (1.9 s).
const HOLD_STEADY: u64 = 32 << 20;
/// A download holds at most this share of the memory the system says is free (`crate::ram`):
/// 1/8, so `HOLD_MAX` once 2 GiB are free.
const FREE_SHARE: u64 = 8;
/// The most one write of a connection carries (`Writer::send`): what waited in memory goes to
/// a disk that sets the pace in steps this small, so the waits stay short and even.
const WRITE_MAX: usize = 4 << 20;
/// A connection that stood still this long for the disk tells the others the disk sets the
/// pace (`too_slow`).
const DISK_HELD: Duration = Duration::from_millis(50);
/// A response's speed says what one connection to this server can do once it has run this long
/// (and brought 256 KiB, `yardstick`): long enough that what was already on its way when it
/// began doesn't count for much.
const BEST_AFTER: Duration = Duration::from_millis(100);
/// What the connections of a download bring together is measured over windows this long
/// (`note_link`): the best one says what the link to this server carries, and the share of it
/// each receiving connection gets is what one connection can do while they share it (#896).
const LINK_WINDOW: Duration = Duration::from_secs(1);

/// Shedding a slow connection: after `SHED_GRACE` on a response, a
/// connection under 1/`SHED_RATIO` of what one connection can do (`shed_bar`), with more than
/// `SHED_LEFT` of work left at its own pace, reconnects. A slow TCP path (or a slow server
/// slot) rarely survives a new request, and otherwise every free connection can end up stuck
/// on one (measured: 14 s instead of ~2 s for 32 MiB when every third request was slow).
const SHED_GRACE: Duration = Duration::from_secs(2);
const SHED_RATIO: u64 = 4;
const SHED_LEFT: Duration = Duration::from_secs(2);
/// A download starts with one connection per this many bytes (at most `max_connections`).
const INITIAL_PIECE: u64 = 64 * 1024;
/// A connection silent this long while the others receive is stalled (`Planner::stalled`;
/// longer when its own pauses are; a wait for the disk isn't silence, `Planner::disk_wait`): it
/// reconnects, and a free connection takes over its last
/// piece. A stalled connection held the end of the download until it woke up or its read timed
/// out (30 s): data had to arrive for it to be found slow.
const STALL_AFTER: Duration = Duration::from_secs(2);
/// How often a receiving connection looks up from its socket: to write the bytes it holds while
/// nothing arrives, and to notice that it has stalled.
const LOOK_UP_EVERY: Duration = Duration::from_millis(250);
/// How long a free connection with nothing to take waits before it looks again: while others
/// still run, one of them may stall or fail and leave work behind.
const IDLE_LOOK: Duration = Duration::from_millis(200);
/// A pending connection is taken over after this many first-byte times of the probe (and never
/// sooner than PREEMPT_MIN).
const PREEMPT_TTFB: u32 = 2;
const PREEMPT_MIN: Duration = Duration::from_millis(20);
/// The most connections a download offers to use (IDM's ceiling too).
pub const MAX_CONNECTIONS: u32 = 32;
/// The most connections once the user allows more than `MAX_CONNECTIONS` (issue #12); the
/// engine never opens more, whatever it is given.
pub const MAX_CONNECTIONS_UNLOCKED: u32 = 128;

mod options;
pub use options::*;
mod error;
pub use error::*;
mod busy;
use busy::*;
mod request;
pub(crate) use request::*;
mod progress;
pub use progress::*;
mod probe;
pub use probe::*;
mod job;
pub use job::*;
mod fresh;
use fresh::*;
mod finish;
use finish::*;
mod saving;
use saving::*;
mod family;
use family::*;
mod first;
pub use first::*;
mod worker;
pub(crate) use worker::*;
mod pages;
pub use pages::*;
mod receive;
pub(crate) use receive::*;

#[cfg(test)]
#[path = "download/tests/tests.rs"]
mod tests;

#[cfg(test)]
mod end_check_tests {
    use super::*;

    fn h(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
        let mut m = HeaderMap::new();
        for (k, v) in pairs {
            m.insert(*k, HeaderValue::from_static(v));
        }
        m
    }

    /// #2222: the second look asks from the last byte that arrived; the size it gives says
    /// whether the file came whole.
    #[test]
    fn the_second_look_asks_from_the_last_byte() {
        assert_eq!(end_check_from(1000), 999);
        assert_eq!(end_check_from(0), 0);
    }

    #[test]
    fn a_206_says_whole_or_cut_short_by_its_total() {
        let first = HeaderMap::new();
        let part = StatusCode::PARTIAL_CONTENT;
        let whole = h(&[("content-range", "bytes 999-999/1000")]);
        assert_eq!(end_says(1000, &first, part, &whole), EndSays::Whole);
        let longer = h(&[("content-range", "bytes 999-1999/2000")]);
        assert_eq!(
            end_says(1000, &first, part, &longer),
            EndSays::Short(Some(2000))
        );
        // Its size unsaid, but bytes past the last one that arrived.
        let more = h(&[("content-range", "bytes 999-1500/*")]);
        assert_eq!(end_says(1000, &first, part, &more), EndSays::Short(None));
        // Only the last byte, size unsaid: nothing tells.
        let last = h(&[("content-range", "bytes 999-999/*")]);
        assert_eq!(end_says(1000, &first, part, &last), EndSays::Unknown);
        // Shorter than what arrived: not this file.
        let shorter = h(&[("content-range", "bytes 0-499/500")]);
        assert_eq!(end_says(1000, &first, part, &shorter), EndSays::Unknown);
        assert_eq!(
            end_says(1000, &first, part, &HeaderMap::new()),
            EndSays::Unknown
        );
    }

    #[test]
    fn a_200_says_by_its_length_and_nothing_without_one() {
        let first = HeaderMap::new();
        let ok = StatusCode::OK;
        assert_eq!(
            end_says(1000, &first, ok, &h(&[("content-length", "1000")])),
            EndSays::Whole
        );
        assert_eq!(
            end_says(1000, &first, ok, &h(&[("content-length", "10")])),
            EndSays::Unknown
        );
        assert_eq!(
            end_says(1000, &first, ok, &HeaderMap::new()),
            EndSays::Unknown
        );
    }

    /// A 200 is the file sent again, the range ignored: a file made as it is asked for (a zip
    /// built on the fly, an export) may come longer the second time. Longer counts as cut short
    /// only when both answers carry the same strong ETag or the same Last-Modified.
    #[test]
    fn a_longer_200_is_cut_short_only_for_the_same_version() {
        let ok = StatusCode::OK;
        // No validators: maybe another copy of a file made on the fly.
        let none = HeaderMap::new();
        let longer = h(&[("content-length", "4000")]);
        assert_eq!(end_says(1000, &none, ok, &longer), EndSays::Unknown);
        // The same strong ETag on both: the same file, longer than what arrived.
        let tagged = h(&[("etag", "\"v1\"")]);
        let longer_tagged = h(&[("etag", "\"v1\""), ("content-length", "4000")]);
        assert_eq!(
            end_says(1000, &tagged, ok, &longer_tagged),
            EndSays::Short(Some(4000))
        );
        // The same weak ETag: equivalent, not the same bytes.
        let weak = h(&[("etag", "W/\"v1\"")]);
        let longer_weak = h(&[("etag", "W/\"v1\""), ("content-length", "4000")]);
        assert_eq!(end_says(1000, &weak, ok, &longer_weak), EndSays::Unknown);
        // The same Last-Modified on both.
        let dated = h(&[("last-modified", "Mon, 01 Jan 2024 00:00:00 GMT")]);
        let longer_dated = h(&[
            ("last-modified", "Mon, 01 Jan 2024 00:00:00 GMT"),
            ("content-length", "4000"),
        ]);
        assert_eq!(
            end_says(1000, &dated, ok, &longer_dated),
            EndSays::Short(Some(4000))
        );
        // A validator only one answer carries proves nothing.
        assert_eq!(end_says(1000, &none, ok, &longer_tagged), EndSays::Unknown);
        assert_eq!(end_says(1000, &tagged, ok, &longer), EndSays::Unknown);
        // Equal lengths stay whole, with or without validators.
        let same = h(&[("content-length", "1000")]);
        assert_eq!(end_says(1000, &none, ok, &same), EndSays::Whole);
    }

    #[test]
    fn refusals_and_other_versions_say_nothing() {
        let first = h(&[
            ("etag", "\"a\""),
            ("last-modified", "Mon, 01 Jan 2024 00:00:00 GMT"),
        ]);
        let part = StatusCode::PARTIAL_CONTENT;
        let other_etag = h(&[("etag", "\"b\""), ("content-range", "bytes 999-1999/2000")]);
        assert_eq!(end_says(1000, &first, part, &other_etag), EndSays::Unknown);
        let other_date = h(&[
            ("last-modified", "Tue, 02 Jan 2024 00:00:00 GMT"),
            ("content-range", "bytes 999-1999/2000"),
        ]);
        assert_eq!(end_says(1000, &first, part, &other_date), EndSays::Unknown);
        // The same version (or none said) counts.
        let same = h(&[("etag", "\"a\""), ("content-range", "bytes 999-1999/2000")]);
        assert_eq!(
            end_says(1000, &first, part, &same),
            EndSays::Short(Some(2000))
        );
        // Another content coding: other bytes.
        let coded = h(&[("content-encoding", "gzip"), ("content-length", "4000")]);
        assert_eq!(
            end_says(1000, &first, StatusCode::OK, &coded),
            EndSays::Unknown
        );
        // A 416 says the file is shorter than what arrived, unless nothing did.
        let unsatisfiable = StatusCode::RANGE_NOT_SATISFIABLE;
        assert_eq!(
            end_says(1000, &first, unsatisfiable, &HeaderMap::new()),
            EndSays::Unknown
        );
        assert_eq!(
            end_says(0, &first, unsatisfiable, &HeaderMap::new()),
            EndSays::Whole
        );
        for refused in [
            StatusCode::FORBIDDEN,
            StatusCode::GONE,
            StatusCode::NOT_FOUND,
        ] {
            assert_eq!(
                end_says(1000, &first, refused, &HeaderMap::new()),
                EndSays::Unknown
            );
        }
    }
}

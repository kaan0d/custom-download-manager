//! Zip: overlapping entries (a non-recursive bomb) are found from the directory alone.

use std::io::{Read, Seek};

use zip::result::ZipError;

/// What a ZIP whose entries overlap is said to be (for the log).
pub(crate) const OVERLAP: &str = "entries overlap";

/// Whether two entries of `zip` overlap, each from its local header to the end of its compressed
/// data: every entry of such a zip would read the same bytes again (thousands of entries over one
/// compressed block make terabytes of a few megabytes), so neither extraction nor the archive
/// test (`check`) reads one. Only its directory and local headers are read. `Err`: an entry's
/// local header doesn't read (and no two of the others overlap).
pub(crate) fn overlapping<R: Read + Seek>(zip: &mut zip::ZipArchive<R>) -> Result<bool, ZipError> {
    let mut ranges = Vec::with_capacity(zip.len());
    let mut unread = None;
    for i in 0..zip.len() {
        let e = match zip.by_index_raw(i) {
            Ok(e) => e,
            Err(e) => {
                unread.get_or_insert(e);
                continue;
            }
        };
        let start = e.header_start();
        let end = e
            .data_start()
            .unwrap_or(start)
            .saturating_add(e.compressed_size());
        ranges.push((start, end));
    }
    ranges.sort_unstable();
    if ranges.windows(2).any(|w| w[1].0 < w[0].1) {
        return Ok(true);
    }
    unread.map_or(Ok(false), Err)
}

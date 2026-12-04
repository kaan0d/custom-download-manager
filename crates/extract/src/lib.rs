//! Archive tests (#1661): a finished ZIP, 7z or RAR read back and checked, nothing written,
//! and a ZIP's damaged entries placed in the file. A ZIP is tested in process; 7z and RAR (and
//! a ZIP when it is there) through an installed 7-Zip, run as its own program.
//!
//! Portable, no unsafe, no UI and no words: errors are an enum the app words.

pub mod check;
mod external;
mod supervise;
pub mod volumes;
mod zip_fmt;

use std::path::Path;

pub use check::{Damage, Verdict};
pub use external::find_7zip;
pub use volumes::{OnDisk, Volume, VolumeKind, on_disk, set_key, spanned_part, volume_key};

/// What an archive is, by its first bytes (and, for a compressed tar, its name).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Zip,
    SevenZip,
    Rar,
    Tar,
    TarGz,
    TarXz,
    /// One file compressed with gzip (not a tar).
    Gz,
    /// One file compressed with xz (not a tar).
    Xz,
}

impl Format {
    /// The format of the archive at `path` (its first volume for a split one), or None when it
    /// isn't one MDM knows.
    pub fn detect(path: &Path) -> std::io::Result<Option<Format>> {
        use std::io::Read;
        let mut head = [0u8; 512];
        let mut f = std::fs::File::open(path)?;
        let mut n = 0;
        while n < head.len() {
            let got = f.read(&mut head[n..])?;
            if got == 0 {
                break;
            }
            n += got;
        }
        let head = &head[..n];
        let name = path
            .file_name()
            .map(|s| s.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        Ok(Self::from_head(head, &name))
    }

    fn from_head(head: &[u8], name: &str) -> Option<Format> {
        let tar_named = |exts: &[&str]| exts.iter().any(|e| name.ends_with(e));
        // A spanned ZIP's first volume starts with its spanning mark (`PK\x07\x08`, or `PK00`
        // when it fitted in one volume after all), then its first entry.
        if [
            &b"PK\x03\x04"[..],
            b"PK\x05\x06",
            b"PK\x07\x08PK",
            b"PK00PK",
        ]
        .iter()
        .any(|s| head.starts_with(s))
        {
            Some(Format::Zip)
        } else if head.starts_with(&[b'7', b'z', 0xBC, 0xAF, 0x27, 0x1C]) {
            Some(Format::SevenZip)
        } else if head.starts_with(b"Rar!\x1A\x07") {
            Some(Format::Rar)
        } else if head.starts_with(&[0x1F, 0x8B]) {
            Some(if tar_named(&[".tar.gz", ".tgz"]) {
                Format::TarGz
            } else {
                Format::Gz
            })
        } else if head.starts_with(&[0xFD, b'7', b'z', b'X', b'Z', 0x00]) {
            Some(if tar_named(&[".tar.xz", ".txz"]) {
                Format::TarXz
            } else {
                Format::Xz
            })
        } else if head.len() >= 262 && &head[257..262] == b"ustar" {
            Some(Format::Tar)
        } else {
            None
        }
    }
}

/// Why an archive wasn't tested.
#[derive(Debug)]
pub enum Error {
    /// It's encrypted and no password was given.
    NeedsPassword,
    /// Volume `n` of a split archive isn't there (1-based; 0 when the tool didn't say which).
    MissingVolume(u32),
    /// Damaged or not what its name says; the decoder's words, for the log.
    Damaged(String),
    /// It would read more than the limit (a bomb).
    TooBig {
        would: u64,
        limit: u64,
    },
    /// 7z or RAR, and no 7-Zip was found.
    NoTool,
    /// Not an archive MDM tests.
    Unsupported,
    Cancelled,
    Io(std::io::Error),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::NeedsPassword => write!(f, "needs a password"),
            Error::MissingVolume(0) => write!(f, "a volume is missing"),
            Error::MissingVolume(n) => write!(f, "volume {n} is missing"),
            Error::Damaged(s) => write!(f, "damaged: {s}"),
            Error::TooBig { would, limit } => {
                write!(f, "would write {would} bytes (limit {limit})")
            }
            Error::NoTool => write!(f, "7z and RAR archives need 7-Zip, and none was found"),
            Error::Unsupported => write!(f, "not an archive MDM tests"),
            Error::Cancelled => write!(f, "cancelled"),
            Error::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

#[cfg(test)]
mod tests;

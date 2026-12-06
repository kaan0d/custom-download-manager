//! A finished file moved to another folder (Move/Rename, File Properties → Move): a rename on
//! the same drive, else a copy and the original deleted.

use std::io;
use std::path::Path;

/// How files are renamed, copied and deleted, and how much room a folder has: the disk's own
/// ([`Disk::REAL`]), or a test's (a copy that fails half-way, a drive that is full).
pub struct Disk {
    pub rename: fn(&Path, &Path) -> io::Result<()>,
    /// A copy that is on the disk when it returns (flushed).
    pub copy: fn(&Path, &Path) -> io::Result<()>,
    pub remove: fn(&Path) -> io::Result<()>,
    /// The bytes a new file may take in this folder (or the nearest one above it that exists);
    /// None when the system can't tell (then nothing is refused for it).
    pub free: fn(&Path) -> Option<u64>,
}

impl Disk {
    pub const REAL: Disk = Disk {
        rename: real_rename,
        copy: copy_flushed,
        remove: real_remove,
        free: real_free,
    };
}

fn real_rename(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::rename(from, to)
}

fn real_remove(p: &Path) -> io::Result<()> {
    std::fs::remove_file(p)
}

fn real_free(dir: &Path) -> Option<u64> {
    mdm_engine::disk::volume_of(dir).map(|v| v.free)
}

/// A copy, flushed to the disk before it counts: a power cut after the original is deleted
/// must not leave a copy whose bytes were still in the cache.
fn copy_flushed(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::copy(from, to)?;
    std::fs::OpenOptions::new().write(true).open(to)?.sync_all()
}

/// The folder `to` goes into, made if it isn't there (as a download's folder is made as it
/// starts).
fn make_folder(to: &Path) -> Result<(), String> {
    match to.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())
        }
        _ => Ok(()),
    }
}

/// `len` bytes fit in `to`'s folder, with room to spare ([`mdm_engine::disk::MARGIN`], as a new
/// download leaves): else why not, before a byte is copied.
fn fits(to: &Path, len: u64, disk: &Disk) -> Result<(), String> {
    let dir = to.parent().unwrap_or(Path::new("."));
    match (disk.free)(dir) {
        Some(free) if free < len.saturating_add(mdm_engine::disk::MARGIN) => Err(format!(
            "there isn't enough free space there ({needed} needed, {free} free)",
            needed = (&crate::dialogs::dialog_size(len)),
            free = (&crate::dialogs::dialog_size(free)),
        )),
        _ => Ok(()),
    }
}

/// Move a finished file to `to` (its name too): a rename on the same drive, else a copy (when it
/// fits) and the original deleted. A copy whose original can't go (open in another program) is
/// taken back: the file stays in one place. The folder is made if it isn't there.
pub fn move_file(from: &Path, to: &Path, disk: &Disk) -> Result<(), String> {
    make_folder(to)?;
    if (disk.rename)(from, to).is_ok() {
        return Ok(());
    }
    let len = std::fs::metadata(from).map_err(|e| e.to_string())?.len();
    fits(to, len, disk)?;
    if let Err(e) = (disk.copy)(from, to) {
        let _ = (disk.remove)(to);
        return Err(e.to_string());
    }
    (disk.remove)(from).map_err(|e| {
        let _ = (disk.remove)(to);
        e.to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PART: &[u8] = b"0123456789abcdefghij";

    fn cross_device(_: &Path, _: &Path) -> io::Result<()> {
        Err(io::Error::other("not the same device"))
    }

    /// Another drive: no rename, a copy then the original deleted.
    const OTHER_DRIVE: Disk = Disk {
        rename: cross_device,
        ..Disk::REAL
    };

    #[test]
    fn a_finished_file_moves_into_a_new_folder_and_to_another_drive() {
        let dir = tempfile::tempdir().unwrap();
        let from = dir.path().join("done.bin");
        std::fs::write(&from, PART).unwrap();
        let to = dir.path().join("x").join("y").join("done.bin");
        move_file(&from, &to, &OTHER_DRIVE).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), PART);
        assert!(!from.exists());
    }
}

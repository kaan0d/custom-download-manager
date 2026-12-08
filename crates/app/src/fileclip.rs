//! A downloaded file handed to other programs, from the browser popup's list (#1496): put on
//! the clipboard as a file, to paste into a folder, a chat, an e-mail or a web page's upload
//! box (browsers read pasted files), or offered through the system's share sheet. A popup can't
//! drag a real file out of the browser (docs/browser-integration.md says why), so these do that
//! job, with Show in folder.
//!
//! The clipboard gets the file as Explorer's Copy puts it (`CF_HDROP`, and
//! `Preferred DropEffect` = copy); the share sheet is Windows' own (DataTransferManager), for a
//! window of CDM's at the pointer (win32.rs).
//!
//! An off-screen run (CDM_OFFSCREEN, the tests) touches neither: it logs what it would do.

use std::path::Path;

/// Why a file wasn't handed over.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// This system can't.
    Unsupported,
    /// The system said no (another program holds the clipboard; the share sheet failed).
    Failed(String),
}

/// CDM can open this system's share sheet ([`share`]).
pub const CAN_SHARE: bool = true;

/// Put the file at `path` on the clipboard, as the file manager's Copy does.
pub fn copy_file(path: &Path) -> Result<(), Refused> {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    if crate::offscreen() {
        tracing::info!(
            "clipboard (off-screen, not copied): the file {}",
            path.display()
        );
        return Ok(());
    }
    let Some(_lock) = crate::clipboard_lock() else {
        return Err(Refused::Failed("the clipboard is in use in CDM".into()));
    };
    let done = crate::win32::copy_files(&[&path]).map_err(Refused::Failed);
    if let Err(e) = &done {
        tracing::warn!("clipboard: {} not copied ({e:?})", path.display());
    } else {
        tracing::info!("clipboard: the file {} copied", path.display());
    }
    done
}

/// Offer the file at `path` through Windows' share sheet, near the
/// pointer. Returns once the sheet is asked for: what the user does there is theirs.
pub fn share(path: &Path) -> Result<(), Refused> {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    if !CAN_SHARE {
        return Err(Refused::Unsupported);
    }
    if crate::offscreen() {
        tracing::info!("share (off-screen, not shown): {}", path.display());
        return Ok(());
    }
    let done = crate::win32::share_file(&path).map_err(Refused::Failed);
    match &done {
        Ok(()) => tracing::info!("share: the sheet for {} asked for", path.display()),
        Err(e) => tracing::warn!("share: {} not shared ({e:?})", path.display()),
    }
    done
}

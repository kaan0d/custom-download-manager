//! The default browser of this computer and its version (#668), found once when CDM starts, on a
//! thread of its own (reading a version can start a program: `--version`, bounded in time): its
//! User-Agent becomes the one CDM sends for links added by hand (`cdm_engine::agent`). Where to
//! look is each system's (`win32::default_browser`, `unix::default_browser`); reading what they
//! find (a command line, a `.desktop` file, a version's output) is here, the same everywhere.

use std::sync::mpsc;

use cdm_engine::agent::Found;

/// Look for the default browser on a thread of its own; the automatic User-Agent is a current
/// Chrome's until it is found. Returns a receiver told when it is done (`wait`).
pub fn start() -> mpsc::Receiver<()> {
    let (tx, rx) = mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name("default-browser".into())
        .spawn(move || {
            let started = std::time::Instant::now();
            let found = find();
            let browser = found.as_ref().map_or("none CDM knows".to_owned(), |f| {
                format!("{:?} {}", f.browser, f.version.as_deref().unwrap_or("?"))
            });
            cdm_engine::agent::set_automatic(found);
            tracing::info!(
                "default browser: {browser} ({} ms); links added by hand go as {:?}",
                started.elapsed().as_millis(),
                cdm_engine::agent::automatic()
            );
            let _ = tx.send(());
        });
    if spawned.is_err() {
        cdm_engine::agent::set_automatic(None);
    }
    rx
}

fn find() -> Option<Found> {
    crate::win32::default_browser()
}

/// The program a Windows `shell\open\command` runs: `"C:\…\brave.exe" --single-argument %1`
/// (quoted), or `C:\Program Files\Mozilla Firefox\firefox.exe -osint -url "%1"` (not quoted: up
/// to its `.exe`).
// Windows' registry only (win32.rs); tested everywhere.
pub fn windows_program(command: &str) -> Option<String> {
    let c = command.trim();
    let program = match c.strip_prefix('"') {
        Some(rest) => rest.split('"').next()?,
        None => {
            let end = c.to_ascii_lowercase().find(".exe")? + 4;
            &c[..end]
        }
    };
    let program = program.trim();
    (!program.is_empty()).then(|| program.to_owned())
}

/// The default handler of `x-scheme-handler/https` in a `mimeapps.list` (its first `.desktop`).
#[cfg(test)]
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_commands_name_their_program() {
        assert_eq!(
            windows_program(
                r#""C:\Program Files\BraveSoftware\Brave-Browser\Application\brave.exe" --single-argument %1"#
            )
            .as_deref(),
            Some(r"C:\Program Files\BraveSoftware\Brave-Browser\Application\brave.exe")
        );
        assert_eq!(
            windows_program(r#"C:\Program Files\Mozilla Firefox\firefox.EXE -osint -url "%1""#)
                .as_deref(),
            Some(r"C:\Program Files\Mozilla Firefox\firefox.EXE")
        );
        assert_eq!(windows_program(""), None);
        assert_eq!(windows_program("rundll32 url.dll"), None);
    }
}

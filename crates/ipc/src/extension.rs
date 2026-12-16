//! The browser extension's identity and whether a browser has it, shared by the native messaging
//! host (which serves it and notes each browser that starts it) and the app (which offers to
//! install it until one has).

/// The extension's ID loaded unpacked (the public key in extension/manifest.json).
pub const UNPACKED_ID: &str = "oogbclbbninliongijffeeggalppliok";
/// The ID the Chrome Web Store gave the published extension (the store assigns its own: its
/// package carries no key).
pub const STORE_ID: &str = "hjgmhnockeogapagnokmmfeamghhjkgf";
/// A Chromium extension ID: 32 letters from a to p.
pub fn valid_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| (b'a'..=b'p').contains(&b))
}

/// The Chromium extensions the native host serves: the store's and the one loaded unpacked.
pub fn chromium_ids() -> Vec<&'static str> {
    vec![STORE_ID, UNPACKED_ID]
}

/// Where the extension is added: its page in the Chrome Web Store (Chrome, Edge, Brave and the
/// other Chromium browsers install from it).
pub const INSTALL_HELP: &str =
    "https://chromewebstore.google.com/detail/hjgmhnockeogapagnokmmfeamghhjkgf";

/// Marks the data folder once a browser has started the host for the extension.
const SEEN: &str = "extension-seen";

/// The host, started by a browser for the extension: the extension is installed there. The
/// file holds one line per browser (`capture::browser_named`), with the extension's version.
pub fn mark_seen(browser: &str, version: &str) {
    let Some(dir) = crate::data_dir() else {
        return;
    };
    let file = dir.join(SEEN);
    let known = std::fs::read_to_string(&file).ok();
    let mut lines: Vec<(String, String)> = known.as_deref().map(parse_seen).unwrap_or_default();
    let entry = (browser.to_owned(), version.to_owned());
    if known.is_some() && (browser.is_empty() || lines.contains(&entry)) {
        return;
    }
    lines.retain(|(b, _)| b != browser);
    lines.push(entry);
    let text: String = lines.iter().map(|(b, v)| format!("{b}\t{v}\n")).collect();
    let _ = crate::private_dir(&dir);
    let _ = std::fs::write(file, text);
}

/// The lines of `extension-seen`: (browser, extension version). An older file holds only a
/// browser's name.
fn parse_seen(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| match l.split_once('\t') {
            Some((b, v)) => (b.to_owned(), v.to_owned()),
            None => (l.to_owned(), String::new()),
        })
        .collect()
}

/// Has any browser's extension reached the app?
pub fn seen() -> bool {
    crate::data_dir().is_some_and(|d| d.join(SEEN).exists())
}

/// The browsers whose extension has reached the app, with its version (empty when unknown).
pub fn seen_browsers() -> Vec<(String, String)> {
    crate::data_dir()
        .and_then(|d| std::fs::read_to_string(d.join(SEEN)).ok())
        .as_deref()
        .map(parse_seen)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The one extension, loaded unpacked, is the only one the host serves.
    #[test]
    fn ids_are_chromium_ids() {
        assert_eq!(chromium_ids(), [STORE_ID, UNPACKED_ID]);
        assert!(valid_id(UNPACKED_ID) && valid_id(STORE_ID));
        assert!(!valid_id("NOT_AN_ID") && !valid_id("abc"));
        assert!(chromium_ids().iter().all(|id| valid_id(id)));
    }

    #[test]
    fn seen_lines_old_and_new() {
        assert_eq!(
            parse_seen("Google Chrome\n"),
            vec![("Google Chrome".into(), String::new())]
        );
        assert_eq!(
            parse_seen("Google Chrome\t0.2.5\nMozilla Firefox\t0.2.5\n").len(),
            2
        );
    }
}

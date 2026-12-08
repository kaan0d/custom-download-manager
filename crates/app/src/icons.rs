//! Toolbar icons: Lucide outlines (ISC licence, assets/icons/lucide/, v1.63.0) composed into
//! IDM 6.42's toolbar roles, stroked with the two-tone diagonal gradients measured from IDM's
//! "Neon" toolbar (tools/pixel/gradients.py). IDM's own images are never used (D-001).

use egui::{Image, ImageSource};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    /// Options page headers (IDM draws its own artwork there; ours are Lucide outlines).
    /// The first-start helpers window (ours): yt-dlp finds a page's video,
    Video,
    /// ffmpeg joins its picture and sound,
    Merge,
    /// and both are checked before they run;
    Checked,
    /// Node.js runs YouTube's JavaScript (#1570).
    Script,
}

impl Icon {
    /// SVG body (24 × 24 user space, Lucide path data).
    fn body(self) -> &'static str {
        match self {
            // Lucide "globe".
            // Lucide "file-type".
            // Lucide "folder-open".
            // Lucide "network".
            // Lucide "key-round".
            // Lucide "volume-2".
            // Lucide "calendar-clock".
            // Lucide "package".
            // A screen with a play mark.
            Icon::Video => {
                r#"<rect x="2" y="4" width="20" height="16" rx="3"/><path d="M10 8.5v7l6-3.5z"/>"#
            }
            // Two streams (picture, sound) joining into one file.
            Icon::Merge => concat!(
                r#"<path d="M2 6h5c2.5 0 3.5 1.5 4.5 3.5L13 12h9"/>"#,
                r#"<path d="M2 18h5c2.5 0 3.5-1.5 4.5-3.5"/><path d="m18 8 4 4-4 4"/>"#,
            ),
            // Lucide "shield" with a check.
            Icon::Checked => concat!(
                r#"<path d="M20 13c0 5-3.5 7.5-7.66 8.95a1 1 0 0 1-.67-.01C7.5 20.5 4 18 4 13V6a1 1 0 0 1 1-1c2 0 4.5-1.2 6.24-2.72a1.17 1.17 0 0 1 1.52 0C14.51 3.81 17 5 19 5a1 1 0 0 1 1 1z"/>"#,
                r#"<path d="m9 12 2 2 4-4"/>"#,
            ),
            // Lucide "braces": a piece of code to run.
            Icon::Script => concat!(
                r#"<path d="M8 3H7a2 2 0 0 0-2 2v5a2 2 0 0 1-2 2 2 2 0 0 1 2 2v5c0 1.1.9 2 2 2h1"/>"#,
                r#"<path d="M16 21h1a2 2 0 0 0 2-2v-5c0-1.1.9-2 2-2a2 2 0 0 1-2-2V5a2 2 0 0 0-2-2h-1"/>"#,
            ),
        }
    }

    /// The enabled gradient, top-left → bottom-right (measured from IDM 6.42).
    fn gradient(self) -> (&'static str, &'static str) {
        match self {
            Icon::Video => ("#df6a9c", "#b07ad9"),
            Icon::Merge => ("#3d8ee6", "#2bb3a3"),
            Icon::Checked => ("#3fa864", "#2f7fcf"),
            Icon::Script => ("#e6a817", "#3fa864"),
            // The Options and Scheduler buttons' blues and violets, its neighbours on the band.
        }
    }

    fn name(self) -> &'static str {
        match self {
            Icon::Video => "helper-video",
            Icon::Merge => "helper-merge",
            Icon::Checked => "helper-checked",
            Icon::Script => "helper-script",
        }
    }

    /// The ink's two stops, top-left to bottom-right: enabled, its gradient; disabled, the
    /// theme's flat grey (as IDM).
    fn stops(self, enabled: bool) -> (String, String) {
        if !enabled {
            let grey = to_hex(crate::ink::dim());
            return (grey.clone(), grey);
        }
        let (a, b) = self.gradient();
        (a.to_owned(), b.to_owned())
    }

    /// The SVG for this icon, inked from `a` to `b`.
    fn svg(self, a: &str, b: &str) -> String {
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 24 24" fill="none" stroke="url(#g)" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><defs><linearGradient id="g" gradientUnits="userSpaceOnUse" x1="2" y1="2" x2="22" y2="22"><stop offset="0" stop-color="{a}"/><stop offset="1" stop-color="{b}"/></linearGradient></defs>{}</svg>"#,
            self.body()
        )
    }

    /// The icon, enabled or greyed.
    pub fn image(self, enabled: bool) -> Image<'static> {
        Image::new(self.source(enabled))
    }

    /// The icon as an image source (fileicons.rs shows Add Torrent's magnet for a .torrent).
    /// Made once per icon and ink (a theme's change makes new ones): drawing it again each frame
    /// allocates nothing.
    pub fn source(self, enabled: bool) -> ImageSource<'static> {
        use std::cell::RefCell;
        use std::collections::HashMap;
        type Key = (Icon, bool, [u8; 4]);
        thread_local! {
            static MADE: RefCell<HashMap<Key, ImageSource<'static>>> = RefCell::default();
        }
        let x = if enabled {
            egui::Color32::TRANSPARENT
        } else {
            crate::ink::dim()
        };
        let key = (self, enabled, x.to_array());
        MADE.with(|made| {
            made.borrow_mut()
                .entry(key)
                .or_insert_with(|| {
                    let (a, b) = self.stops(enabled);
                    // Keyed by its ink too: another theme's icon is another texture. Kept for
                    // the program's life, as its texture is (a few per theme).
                    let uri: &'static str = Box::leak(
                        format!(
                            "bytes://mdm/toolbar/{}-{}-{}{}.svg",
                            self.name(),
                            if enabled { "on" } else { "off" },
                            a.trim_start_matches('#'),
                            b.trim_start_matches('#'),
                        )
                        .into_boxed_str(),
                    );
                    ImageSource::Bytes {
                        uri: uri.into(),
                        bytes: egui::load::Bytes::Shared(self.svg(&a, &b).into_bytes().into()),
                    }
                })
                .clone()
        })
    }
}

/// A colour as `#rrggbb`, or `#rrggbbaa` when it isn't opaque.
pub fn to_hex(c: egui::Color32) -> String {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    if a == 0xff {
        format!("#{r:02x}{g:02x}{b:02x}")
    } else {
        format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
    }
}

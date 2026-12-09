//! The helper rows' icons: line drawings in the muted ink of the theme, greyed when disabled.

use egui::{Image, ImageSource};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    /// yt-dlp finds a page's video,
    Video,
    /// ffmpeg joins its picture and sound.
    Merge,
    /// Node.js runs YouTube's JavaScript (#1570).
    Script,
}

impl Icon {
    /// SVG body (24 × 24 user space, Lucide path data).
    fn body(self) -> &'static str {
        match self {
            // A screen with a play mark.
            Icon::Video => {
                r#"<rect x="2" y="4" width="20" height="16" rx="3"/><path d="M10 8.5v7l6-3.5z"/>"#
            }
            // Two streams (picture, sound) joining into one file.
            Icon::Merge => concat!(
                r#"<path d="M2 6h5c2.5 0 3.5 1.5 4.5 3.5L13 12h9"/>"#,
                r#"<path d="M2 18h5c2.5 0 3.5-1.5 4.5-3.5"/><path d="m18 8 4 4-4 4"/>"#,
            ),
            // Lucide "braces": a piece of code to run.
            Icon::Script => concat!(
                r#"<path d="M8 3H7a2 2 0 0 0-2 2v5a2 2 0 0 1-2 2 2 2 0 0 1 2 2v5c0 1.1.9 2 2 2h1"/>"#,
                r#"<path d="M16 21h1a2 2 0 0 0 2-2v-5c0-1.1.9-2 2-2a2 2 0 0 1-2-2V5a2 2 0 0 0-2-2h-1"/>"#,
            ),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Icon::Video => "helper-video",
            Icon::Merge => "helper-merge",
            Icon::Script => "helper-script",
        }
    }

    /// The line's colour: the muted ink, or the dim one when disabled.
    fn ink(enabled: bool) -> String {
        to_hex(if enabled {
            crate::ink::mute()
        } else {
            crate::ink::dim()
        })
    }

    /// The SVG for this icon, drawn in `ink`.
    fn svg(self, ink: &str) -> String {
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 24 24" fill="none" stroke="{ink}" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">{}</svg>"#,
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
        type Key = (Icon, bool, String);
        thread_local! {
            static MADE: RefCell<HashMap<Key, ImageSource<'static>>> = RefCell::default();
        }
        let ink = Self::ink(enabled);
        let key = (self, enabled, ink.clone());
        MADE.with(|made| {
            made.borrow_mut()
                .entry(key)
                .or_insert_with(|| {
                    // Keyed by its ink too: another theme's icon is another texture. Kept for
                    // the program's life, as its texture is (a few per theme).
                    let uri: &'static str = Box::leak(
                        format!(
                            "bytes://cdm/icons/{}-{}.svg",
                            self.name(),
                            ink.trim_start_matches('#'),
                        )
                        .into_boxed_str(),
                    );
                    ImageSource::Bytes {
                        uri: uri.into(),
                        bytes: egui::load::Bytes::Shared(self.svg(&ink).into_bytes().into()),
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

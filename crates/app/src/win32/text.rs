//! Classic Windows fonts for text drawn as the system draws it.

#[allow(unused_imports)]
use super::*;

/// Latin, Greek and Cyrillic text as Windows' classic controls draw it, in grey (#262, #323,
/// #334): each letter's shape and width come from the font's own hinting for this size, through
/// DirectWrite's GDI-classic mode. Before, egui placed letters by their unhinted widths rounded
/// to whole pixels while the letters themselves were fitted to pixels: the two disagreed by up to
/// a pixel, so letters touched in one place ("download") and stood apart in another ("Resum e").
///
/// A letter is drawn the classic controls' way: hinted in both directions at a whole pixel size,
/// letters on whole pixels (crisp, and coarse on a large, dense screen).
///
/// `None` from DirectWrite's factory or a font's file keeps egui's rasterizer. A cluster it isn't
/// for ([`classic_char`]) is left to egui too, which shapes it.
pub fn text_rasterizer(
    font_dir: std::path::PathBuf,
) -> Option<egui::epaint::text::GlyphRasterizer> {
    let glyphs = classic_text::Glyphs::new(font_dir)
        .map_err(|e| tracing::warn!("text: DirectWrite unavailable, egui draws the text ({e})"))
        .ok()?;
    let glyphs = std::sync::Mutex::new(glyphs);
    Some(
        egui::epaint::text::GlyphRasterizer::new(
            "cdm::win32::classic_text",
            move |req: &egui::epaint::text::GlyphRasterizerRequest<'_>| {
                glyphs.lock().ok()?.glyph(req)
            },
        )
        .with_priority(egui::epaint::text::FontPriority::Highest),
    )
}

/// Does [`text_rasterizer`] draw this character? One code point that needs no shaping: Latin,
/// Greek and Cyrillic letters, digits and punctuation, and the CJK characters (the family's own
/// face, usually the chosen file, draws them when it has them, and the interface language's
/// script font draws the rest). Scripts whose letters change shape (Arabic, Indic, ...) and the
/// invisible marks are left to egui and its shaper.
pub(super) fn classic_char(c: char) -> bool {
    matches!(c,
        ' '..='~'
        | '\u{A0}'..='\u{AC}' // Latin-1, without the soft hyphen
        | '\u{AE}'..='\u{2AF}' // Latin Extended and IPA
        | '\u{370}'..='\u{3FF}' // Greek
        | '\u{400}'..='\u{52F}' // Cyrillic
        | '\u{1E00}'..='\u{1EFF}' // Vietnamese and other precomposed Latin
        | '\u{2010}'..='\u{2027}' // dashes, quotes, bullets, ellipsis
        | '\u{2030}'..='\u{205E}' // per mille, primes, guillemets
        | '\u{20A0}'..='\u{20BF}' // currency
    ) || crate::theme::cjk_script(c).is_some()
}

/// The font file of a family `theme.rs` sets up (Segoe UI and Tahoma, the computer's own).
pub(super) fn classic_font_file(family: &egui::FontFamily) -> Option<std::path::PathBuf> {
    let font = |name: &str| crate::theme::font_dir().join(name);
    match family {
        egui::FontFamily::Proportional | egui::FontFamily::Monospace => Some(font("segoeui.ttf")),
        egui::FontFamily::Name(name) => match &**name {
            "tahoma" => Some(font("tahoma.ttf")),
            "tahoma-bold" => Some(font("tahomabd.ttf")),
            "arial-bold" => Some(font("arialbd.ttf")),
            "system-ui" => Some(font("segoeui.ttf")),
            _ => None,
        },
    }
}

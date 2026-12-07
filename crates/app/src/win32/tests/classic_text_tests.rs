use egui::FontFamily;
use egui::epaint::text::GlyphRasterizerRequest;

fn glyphs() -> super::classic_text::Glyphs {
    let dir = std::env::var_os("WINDIR")
        .map(|w| std::path::PathBuf::from(w).join("Fonts"))
        .unwrap();
    super::classic_text::Glyphs::new(dir).unwrap()
}

fn req<'a>(cluster: &'a str, family: &'a FontFamily, size: f32) -> GlyphRasterizerRequest<'a> {
    GlyphRasterizerRequest {
        cluster,
        family,
        font_size_px: size,
        subpixel_offset_px: 0.0,
    }
}

/// #334: every letter gets a whole pixel width, and is drawn within it: the two can't drift
/// apart any more. The letters of the words the report names, at the sizes of 100 % to 200 %.
#[test]
fn letters_have_whole_pixel_advances_and_stay_inside_them() {
    let mut g = glyphs();
    for family in [FontFamily::Proportional, FontFamily::Name("tahoma".into())] {
        for size in [11.0, 12.0, 13.2, 15.0, 16.5, 18.0, 24.0] {
            for ch in "downloadefaultakeDRsum".chars() {
                let text = ch.to_string();
                let glyph = g.glyph(&req(&text, &family, size)).unwrap();
                assert_eq!(glyph.advance_px.fract(), 0.0, "{ch} at {size}");
                assert!(glyph.advance_px >= 1.0, "{ch} at {size}");
                let right = glyph.bitmap.offset_px.x + glyph.bitmap.image.size[0] as f32;
                assert!(
                    right <= glyph.advance_px + 1.0,
                    "{ch} at {size}: ink ends at {right}, advance {}",
                    glyph.advance_px
                );
            }
        }
    }
}

/// #837: Chinese, Japanese and Korean characters are drawn by the same rasterizer as the
/// Latin beside them, at whole-pixel widths in the classic look. Fractional interface sizes
/// (110 %, 115 %…) round to a whole em instead of blurring the CJK fallback.
#[test]
fn cjk_letters_are_drawn_with_whole_pixel_advances() {
    let mut g = glyphs();
    let dir = std::env::var_os("WINDIR")
        .map(|w| std::path::PathBuf::from(w).join("Fonts"))
        .unwrap();
    for ch in ['中', '文', '語', 'か', '한', '，', '。'] {
        // A computer without that script's font (a CI image with no CJK fonts) draws it
        // through egui's provider, if at all: nothing to check here.
        if !crate::theme::cjk_font_files(ch)
            .iter()
            .any(|f| dir.join(f).exists())
        {
            eprintln!("no font for {ch}, not checked");
            continue;
        }
        for size in [11.0, 12.0, 13.2] {
            let text = ch.to_string();
            let glyph = g
                .glyph(&req(&text, &FontFamily::Proportional, size))
                .unwrap_or_else(|| panic!("{ch} at {size} not drawn"));
            assert_eq!(glyph.advance_px.fract(), 0.0, "{ch} at {size}");
            assert!(glyph.advance_px >= 1.0, "{ch} at {size}");
            assert!(glyph.bitmap.image.size[0] > 0, "{ch} at {size}: no bitmap");
        }
    }
}

/// #837: a mark that a shaper must place with its base, and every multi-codepoint cluster,
/// stay with egui.
#[test]
fn cjk_marks_and_clusters_stay_with_egui() {
    let mut g = glyphs();
    let f = FontFamily::Proportional;
    for not in [
        "\u{302A}",         // combining left tone mark
        "\u{3099}",         // combining voiced sound mark
        "\u{304B}\u{3099}", // か + voiced mark
        "\u{4E2D}\u{302A}", // 中 + tone mark
    ] {
        assert!(g.glyph(&req(not, &f, 12.0)).is_none(), "{not:?}");
    }
}

/// #837: the boundaries of the ranges the rasterizer takes, and the ones a shaper must keep
/// (conjoining Jamo, combining marks, halfwidth sound marks).
#[test]
fn cjk_script_boundaries() {
    use crate::theme::cjk_script;
    for not in [
        '\u{1100}',
        '\u{11FF}',
        '\u{A960}',
        '\u{A97F}',
        '\u{D7B0}',
        '\u{D7FF}',
        '\u{302A}',
        '\u{302F}',
        '\u{3099}',
        '\u{309A}',
        '\u{FF9E}',
        '\u{FF9F}',
        '\u{2000}',
        '\u{1FFFF}',
        '\u{40000}',
    ] {
        assert_eq!(cjk_script(not), None, "U+{:04X}", not as u32);
    }
    for c in ['\u{3040}', '\u{30FF}', '\u{FF9D}'] {
        assert_eq!(cjk_script(c), Some("japanese"), "U+{:04X}", c as u32);
    }
    for c in ['\u{3130}', '\u{318F}', '\u{AC00}', '\u{D7A3}'] {
        assert_eq!(cjk_script(c), Some("hangul"), "U+{:04X}", c as u32);
    }
    for c in ['\u{4E00}', '\u{9FFF}', '\u{20000}', '\u{3FFFF}'] {
        assert_eq!(cjk_script(c), Some("han"), "U+{:04X}", c as u32);
    }
}

/// #837: Han text starts with the Simplified Chinese face; kana and Hangul keep their
/// script's face.
#[test]
fn cjk_faces_follow_the_script() {
    use crate::theme::cjk_font_files;
    assert_eq!(cjk_font_files('\u{4E2D}')[0], "msyh.ttc");
    assert_eq!(cjk_font_files('\u{304B}')[0], "YuGothM.ttc");
    assert_eq!(cjk_font_files('\u{D55C}')[0], "malgun.ttf");
}

/// #837: a supplementary Han character no face has returns to egui instead of drawing tofu.
#[test]
fn an_unassigned_supplementary_han_falls_back_to_egui() {
    let mut g = glyphs();
    assert!(
        g.glyph(&req("\u{3FFFF}", &FontFamily::Proportional, 12.0))
            .is_none()
    );
}

#[test]
fn a_space_keeps_its_advance() {
    let mut g = glyphs();
    let s = g.glyph(&req(" ", &FontFamily::Proportional, 12.0)).unwrap();
    assert!(s.advance_px > 0.0);
}

#[test]
fn what_needs_shaping_stays_with_egui() {
    let mut g = glyphs();
    let f = FontFamily::Proportional;
    for not in [
        "\u{62a}",
        "\u{5d0}",
        "\u{93e}",
        "\u{e14}",
        "e\u{301}",
        "\u{1F600}",
    ] {
        assert!(g.glyph(&req(not, &f, 12.0)).is_none(), "{not:?}");
    }
    assert!(g.glyph(&req("(", &f, 12.0)).is_some());
    // A family it isn't told about stays with egui.
    let other = FontFamily::Name("other".into());
    assert!(g.glyph(&req("a", &other, 12.0)).is_none());
}

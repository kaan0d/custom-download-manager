use std::collections::HashMap;
use std::os::windows::ffi::OsStrExt as _;
use std::path::PathBuf;

use egui::epaint::text::{GlyphBitmap, GlyphRasterizerRequest, RasterizedGlyph};
use egui::epaint::{Color32, ColorImage};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_FACE_TYPE_TRUETYPE,
    DWRITE_FONT_FACE_TYPE_TRUETYPE_COLLECTION, DWRITE_FONT_METRICS, DWRITE_FONT_SIMULATIONS_NONE,
    DWRITE_GLYPH_METRICS, DWRITE_GLYPH_OFFSET, DWRITE_GLYPH_RUN, DWRITE_GRID_FIT_MODE_ENABLED,
    DWRITE_MEASURING_MODE_GDI_CLASSIC, DWRITE_RENDERING_MODE_GDI_CLASSIC,
    DWRITE_TEXT_ANTIALIAS_MODE_GRAYSCALE, DWRITE_TEXTURE_ALIASED_1x1, DWriteCreateFactory,
    IDWriteFactory2, IDWriteFontFace,
};

pub struct Glyphs {
    factory: IDWriteFactory2,
    dir: PathBuf,
}

// SAFETY: DirectWrite's shared factory and the objects it makes are free-threaded
// (documented thread-safe); `Glyphs` is only used behind a Mutex.
unsafe impl Send for Glyphs {}

/// A font file opened by DirectWrite; `None` for one it can't use.
struct Face(Option<IDWriteFontFace>);

// SAFETY: DirectWrite's objects are free-threaded (documented thread-safe).
unsafe impl Send for Face {}

/// The font files opened so far, for every rasterizer made (one is made again with each
/// change of the text's look): each file is opened once.
static FACES: std::sync::Mutex<Option<HashMap<PathBuf, Face>>> = std::sync::Mutex::new(None);

/// Open `full` as a DirectWrite face (this reads the file).
fn open_face(factory: &IDWriteFactory2, full: &std::path::Path) -> Option<IDWriteFontFace> {
    // A .ttc holds a collection: the face egui draws with too (#1483).
    let collection = full
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("ttc"));
    let index = if collection {
        crate::theme::font_face_index(full)
    } else {
        0
    };
    let path: Vec<u16> = full.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: `path` is NUL-terminated and outlives the calls; plain COM calls.
    unsafe {
        let font = factory
            .CreateFontFileReference(windows::core::PCWSTR(path.as_ptr()), None)
            .ok()?;
        factory
            .CreateFontFace(
                if collection {
                    DWRITE_FONT_FACE_TYPE_TRUETYPE_COLLECTION
                } else {
                    DWRITE_FONT_FACE_TYPE_TRUETYPE
                },
                &[Some(font)],
                index,
                DWRITE_FONT_SIMULATIONS_NONE,
            )
            .ok()
    }
}

/// Keep `file`'s face (the first one kept, when two were opened at once).
fn keep_face(file: PathBuf, face: Option<IDWriteFontFace>) -> Option<IDWriteFontFace> {
    FACES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new)
        .entry(file)
        .or_insert(Face(face))
        .0
        .clone()
}

impl Glyphs {
    pub fn new(dir: PathBuf) -> windows::core::Result<Glyphs> {
        // SAFETY: a plain COM call.
        let factory: IDWriteFactory2 = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        Ok(Glyphs { factory, dir })
    }

    /// `file`'s face, once opened. Once the window draws, a file not opened yet is opened
    /// beside its thread (#1292, `theme::beside`), and egui draws its letters until then.
    fn face(&mut self, file: &std::path::Path) -> Option<IDWriteFontFace> {
        if let Some(known) = FACES
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .and_then(|faces| faces.get(file))
        {
            return known.0.clone();
        }
        if crate::theme::beside::started() {
            let file = file.to_path_buf();
            crate::theme::beside::run(format!("face {}", file.display()), move || {
                // SAFETY: a plain COM call (the process's shared factory).
                let factory: Option<IDWriteFactory2> =
                    unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok() };
                let face = factory.and_then(|f| open_face(&f, &file));
                keep_face(file, face);
            });
            return None;
        }
        keep_face(file.to_path_buf(), open_face(&self.factory, file))
    }

    /// The face and glyph id for `ch`: the family's own face first (the chosen file, for the
    /// regular families), then the interface language's CJK face for Chinese, Japanese and
    /// Korean text. None when no face has a glyph for it: egui and its shaper draw it
    /// instead.
    fn lookup(
        &mut self,
        family: &egui::FontFamily,
        ch: char,
    ) -> Option<(IDWriteFontFace, u16, DWRITE_FONT_METRICS)> {
        let own = super::classic_font_file(family);
        let files: Vec<PathBuf> = if crate::theme::cjk_script(ch).is_some() {
            // View → Font (#1489): a chosen file that carries Chinese, Japanese or Korean
            // text draws it too, as it already draws the Latin; the language's script files
            // follow it, so a chosen file without the glyph leaves it to them. `system-ui`
            // and the bold families keep their own faces, which have no such glyph either,
            // and the search goes on to those files.
            let mut files: Vec<PathBuf> = own.into_iter().collect();
            files.extend(
                crate::theme::cjk_font_files(ch)
                    .into_iter()
                    .map(|file| self.dir.join(file)),
            );
            files
        } else {
            own.into_iter().collect()
        };
        for file in &files {
            let Some(face) = self.face(file) else {
                continue;
            };
            let mut id = 0u16;
            // SAFETY: the pointer is to one element, the count given.
            if unsafe { face.GetGlyphIndices(&(ch as u32), 1, &mut id) }.is_err() {
                continue;
            }
            if id == 0 {
                continue;
            }
            let mut font = DWRITE_FONT_METRICS::default();
            // SAFETY: the pointer is to one element.
            unsafe {
                face.GetMetrics(&mut font);
            }
            return Some((face, id, font));
        }
        None
    }

    pub fn glyph(&mut self, req: &GlyphRasterizerRequest<'_>) -> Option<RasterizedGlyph> {
        let mut chars = req.cluster.chars();
        let ch = chars.next()?;
        if chars.next().is_some() || !super::classic_char(ch) {
            return None;
        }
        if req.font_size_px.is_nan() || req.font_size_px < 1.0 {
            return None;
        }
        let (face, id, font) = self.lookup(req.family, ch)?;
        // GDI's sizes are whole pixels.
        let em = req.font_size_px.round();
        let mut metrics = DWRITE_GLYPH_METRICS::default();
        // SAFETY: each pointer is to one element, the count given.
        unsafe {
            face.GetGdiCompatibleGlyphMetrics(em, 1.0, None, false, &id, 1, &mut metrics, false)
                .ok()?;
        }
        let advance = metrics.advanceWidth as f32 * em / f32::from(font.designUnitsPerEm);
        // The whole pixels GDI's hinting gives.
        let advance_px = advance.round();
        let bitmap = self.draw(face, id, em).unwrap_or(GlyphBitmap {
            // A space: egui still wants a bitmap to carry the advance.
            image: ColorImage::new([1, 1], vec![Color32::TRANSPARENT]),
            offset_px: egui::vec2(0.0, 0.0),
            is_color: false,
        });
        Some(RasterizedGlyph { bitmap, advance_px })
    }

    /// The glyph in grey, placed from its origin; `None` when it has no ink.
    fn draw(&self, face: IDWriteFontFace, id: u16, em: f32) -> Option<GlyphBitmap> {
        let (ids, advances, offsets) = ([id], [0f32], [DWRITE_GLYPH_OFFSET::default()]);
        let run = DWRITE_GLYPH_RUN {
            fontFace: std::mem::ManuallyDrop::new(Some(face)),
            fontEmSize: em,
            glyphCount: 1,
            glyphIndices: ids.as_ptr(),
            glyphAdvances: advances.as_ptr(),
            glyphOffsets: offsets.as_ptr(),
            isSideways: false.into(),
            bidiLevel: 0,
        };
        // SAFETY: `run` and the arrays it points to live through the calls; the texture
        // buffer is exactly the bounds' size.
        let drawn = unsafe {
            self.factory
                .CreateGlyphRunAnalysis(
                    &run,
                    None,
                    DWRITE_RENDERING_MODE_GDI_CLASSIC,
                    DWRITE_MEASURING_MODE_GDI_CLASSIC,
                    DWRITE_GRID_FIT_MODE_ENABLED,
                    DWRITE_TEXT_ANTIALIAS_MODE_GRAYSCALE,
                    0.0,
                    0.0,
                )
                .and_then(|a| {
                    let r = a.GetAlphaTextureBounds(DWRITE_TEXTURE_ALIASED_1x1)?;
                    let w = (r.right - r.left).max(0) as usize;
                    let h = (r.bottom - r.top).max(0) as usize;
                    let mut coverage = vec![0u8; w * h];
                    if w > 0 && h > 0 {
                        a.CreateAlphaTexture(DWRITE_TEXTURE_ALIASED_1x1, &r, &mut coverage)?;
                    }
                    Ok((r, w, h, coverage))
                })
        };
        drop(std::mem::ManuallyDrop::into_inner(run.fontFace));
        let (r, w, h, coverage) = drawn.ok()?;
        if w == 0 || h == 0 {
            return None;
        }
        // White with alpha, premultiplied (`GlyphBitmap`).
        let pixels = coverage
            .into_iter()
            .map(|a| Color32::from_rgba_premultiplied(a, a, a, a))
            .collect();
        Some(GlyphBitmap {
            image: ColorImage::new([w, h], pixels),
            offset_px: egui::vec2(r.left as f32, r.top as f32),
            is_color: false,
        })
    }
}

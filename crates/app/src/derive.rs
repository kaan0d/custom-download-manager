//! Colour mixing and shading in OKLab (Björn Ottosson's perceptual space): hover and pressed
//! shades step evenly whatever the colour.

use egui::Color32;

fn to_linear(c: u8) -> f32 {
    let c = c as f32 / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn to_srgb(l: f32) -> u8 {
    let l = l.clamp(0.0, 1.0);
    let c = if l <= 0.003_130_8 {
        l * 12.92
    } else {
        1.055 * l.powf(1.0 / 2.4) - 0.055
    };
    (c * 255.0).round().clamp(0.0, 255.0) as u8
}

/// OKLab: lightness and two colour axes.
#[derive(Clone, Copy, Debug)]
struct Lab {
    l: f32,
    a: f32,
    b: f32,
}

fn lab(c: Color32) -> Lab {
    let (r, g, b) = (to_linear(c.r()), to_linear(c.g()), to_linear(c.b()));
    let l = 0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b;
    let m = 0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b;
    let s = 0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b;
    let (l, m, s) = (l.cbrt(), m.cbrt(), s.cbrt());
    Lab {
        l: 0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        a: 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        b: 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    }
}

fn rgb_of(c: Lab) -> Color32 {
    let l = c.l + 0.396_337_78 * c.a + 0.215_803_76 * c.b;
    let m = c.l - 0.105_561_346 * c.a - 0.063_854_17 * c.b;
    let s = c.l - 0.089_484_18 * c.a - 1.291_485_5 * c.b;
    let (l, m, s) = (l * l * l, m * m * m, s * s * s);
    Color32::from_rgb(
        to_srgb(4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s),
        to_srgb(-1.268_438 * l + 2.609_757_4 * m - 0.341_319_38 * s),
        to_srgb(-0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s),
    )
}

/// `a` moved `t` (0..=1) of the way to `b`, perceptually.
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let (x, y) = (lab(a), lab(b));
    rgb_of(Lab {
        l: x.l + (y.l - x.l) * t,
        a: x.a + (y.a - x.a) * t,
        b: x.b + (y.b - x.b) * t,
    })
}

/// `c` lighter (`dl` > 0) or darker, in OKLab lightness.
pub fn shade(c: Color32, dl: f32) -> Color32 {
    let mut x = lab(c);
    x.l = (x.l + dl).clamp(0.0, 1.0);
    rgb_of(x)
}

/// [`shade`], and its colourfulness (OKLab chroma) times `k`: Windows XP's title bar is more
/// vivid where it is lighter.
pub fn shade_chroma(c: Color32, dl: f32, k: f32) -> Color32 {
    let mut x = lab(c);
    x.l = (x.l + dl).clamp(0.0, 1.0);
    x.a *= k;
    x.b *= k;
    rgb_of(x)
}

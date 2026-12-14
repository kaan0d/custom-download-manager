//! The instrument panel look: one warm dark surface, one signal colour (sodium amber), and
//! Segoe UI for words and readouts, as the browser extension's popup has them. Every window draws
//! with these colours, fonts and controls, so they read as one system.

use egui::{
    Align2, Color32, CornerRadius, FontFamily, FontId, Response, Sense, Stroke, StrokeKind, Ui,
    pos2, text::LayoutJob, vec2,
};

/// The palette (OKLCH, hue 70: warm anthracite; the amber at 68), and its light twin: warm
/// paper and ink, with a deeper amber so it still reads on a light ground.
macro_rules! colors {
    ($($f:ident: $dark:expr, $light:expr;)*) => {
        $(
            pub fn $f() -> Color32 {
                let c = of::$f(crate::theme::dark());
                let surface = matches!(stringify!($f), "bg" | "panel" | "raise" | "edge" | "edge2");
                if surface && IN_POPUP.get() { lift(c) } else { c }
            }
        )*
        /// The same colours for a mode that isn't the current one (egui keeps a style for each).
        pub mod of {
            $(
                pub fn $f(dark: bool) -> egui::Color32 {
                    let (d, l): ((u8, u8, u8), (u8, u8, u8)) = ($dark, $light);
                    let (r, g, b) = if dark { d } else { l };
                    egui::Color32::from_rgb(r, g, b)
                }
            )*
        }
    };
}
colors! {
    bg: (17, 15, 13), (240, 236, 228);
    panel: (25, 23, 20), (250, 248, 243);
    raise: (36, 33, 30), (228, 223, 213);
    edge: (48, 45, 42), (206, 200, 189);
    // A line a tick lighter than the others: above the column titles.
    edge2: (61, 59, 55), (190, 184, 172);
    ink: (242, 238, 230), (32, 29, 25);
    mute: (175, 170, 163), (92, 86, 78);
    dim: (117, 113, 107), (121, 115, 106);
    amber: (254, 168, 59), (176, 90, 0);
    err: (255, 153, 164), (196, 43, 28);
    // Arrived: a finished download's line.
    ok: (108, 203, 95), (15, 123, 15);
    // Text on an amber fill.
    on_amber: (17, 15, 13), (255, 250, 240);
    // The line round a dialog or a menu.
    outline: (88, 82, 74), (166, 159, 146);
}

thread_local! {
    static IN_POPUP: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Draw a dialog or a menu: its surfaces one step lighter than the main window's, so that it
/// stands out over it. Viewports are drawn at once on this thread, so a flag covers one of them.
pub fn in_popup<R>(draw: impl FnOnce() -> R) -> R {
    let before = IN_POPUP.replace(true);
    let out = draw();
    IN_POPUP.set(before);
    out
}

/// A surface colour as a popup has it.
pub fn lift(c: Color32) -> Color32 {
    let [r, g, b] = if crate::theme::dark() {
        [20, 19, 18]
    } else {
        [9, 9, 9]
    };
    Color32::from_rgb(
        c.r().saturating_add(r),
        c.g().saturating_add(g),
        c.b().saturating_add(b),
    )
}

fn amber_rgb() -> [u8; 3] {
    let a = amber();
    [a.r(), a.g(), a.b()]
}

/// Amber at `a` (0–255), for fills under a line.
pub fn amber_a(a: u8) -> Color32 {
    let [r, g, b] = amber_rgb();
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

/// Words: Segoe UI at its regular weight.
pub fn sans(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SANS.into()))
}

/// Semibold words: titles, labels, the selected row.
pub fn semi(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SEMI.into()))
}

/// The instrument readouts: big numbers in Segoe UI's light cut.
pub fn display(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(DISPLAY.into()))
}

/// Numbers in rows and columns (Segoe UI's figures are all one width).
pub fn num(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(NUM.into()))
}

/// Addresses and paths: a monospace face.
pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(MONO.into()))
}

/// Inter (SIL Open Font License, assets/fonts/OFL.txt): the variable font, weight and optical size.
const INTER: &[u8] = include_bytes!("../assets/fonts/InterVariable.ttf");

pub const SANS: &str = "ink-sans";
pub const SEMI: &str = "ink-semi";
pub const DISPLAY: &str = "ink-display";
pub const NUM: &str = "ink-num";
pub const MONO: &str = "ink-mono";

/// The families this look adds, each falling back to the interface's own fonts (scripts too).
/// Windows 11's Segoe UI Variable is one file: each family is an instance of it (weight, optical
/// size); Windows 10 has Segoe UI's own files.
pub fn install_fonts(defs: &mut egui::FontDefinitions, dir: &std::path::Path) {
    use egui::epaint::text::{FontTweak, VariationCoords};
    let fallback = defs
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let read = |files: &[&str]| files.iter().find_map(|f| std::fs::read(dir.join(f)).ok());
    let variable = read(&["SegUIVar.ttf"]);
    // What the variable face lacks (the arrow of "Tasks → Download").
    let segoe = read(&["segoeui.ttf"]).map(|bytes| {
        defs.font_data.insert(
            "ink-segoe".into(),
            std::sync::Arc::new(egui::FontData::from_owned(bytes)),
        );
        "ink-segoe".to_owned()
    });
    let instances: [(&str, f32, f32, &str); 4] = [
        (SANS, 400.0, 14.0, "segoeui.ttf"),
        (SEMI, 600.0, 14.0, "seguisb.ttf"),
        (DISPLAY, 300.0, 32.0, "segoeuil.ttf"),
        (NUM, 400.0, 10.5, "segoeui.ttf"),
    ];
    for (family, wght, opsz, own) in instances {
        let data = if family != NUM {
            // Words and big numbers are Inter, unhinted at fractional positions (smooth).
            Some(egui::FontData::from_static(INTER).tweak(FontTweak {
                coords: VariationCoords::new([(b"wght", wght), (b"opsz", opsz)]),
                hinting: Some(false),
                subpixel_binning: Some(true),
                ..Default::default()
            }))
        } else {
            // Figures in columns: Segoe's are all one width.
            match &variable {
                Some(bytes) => Some(egui::FontData::from_owned(bytes.clone()).tweak(FontTweak {
                    coords: VariationCoords::new([(b"wght", wght), (b"opsz", opsz)]),
                    ..Default::default()
                })),
                None => read(&[own]).map(egui::FontData::from_owned),
            }
        };
        let mut list = Vec::new();
        if let Some(data) = data {
            defs.font_data
                .insert(family.into(), std::sync::Arc::new(data));
            list.push(family.to_owned());
        }
        list.extend(segoe.clone());
        list.extend(fallback.iter().cloned());
        defs.families.insert(FontFamily::Name(family.into()), list);
    }
    let mut list = Vec::new();
    if let Some(bytes) = read(&["CascadiaMono.ttf", "consola.ttf"]) {
        defs.font_data.insert(
            MONO.into(),
            std::sync::Arc::new(egui::FontData::from_owned(bytes)),
        );
        list.push(MONO.to_owned());
    }
    list.extend(segoe);
    list.extend(fallback.iter().cloned());
    defs.families.insert(FontFamily::Name(MONO.into()), list);
}

/// The look of egui's own widgets (text boxes, drop-down lists, scroll bars) in this system.
pub fn style(ui: &mut Ui) {
    let v = &mut ui.style_mut().visuals;
    v.dark_mode = crate::theme::dark();
    v.override_text_color = Some(ink());
    v.extreme_bg_color = panel();
    v.faint_bg_color = panel();
    v.panel_fill = bg();
    v.window_fill = bg();
    v.window_stroke = Stroke::new(1.0, edge());
    v.selection.bg_fill = amber_a(90);
    v.selection.stroke = Stroke::new(1.0, amber());
    v.text_cursor.stroke = Stroke::new(1.5, amber());
    v.hyperlink_color = amber();
    v.menu_corner_radius = CornerRadius::ZERO;
    v.window_corner_radius = CornerRadius::ZERO;
    v.popup_shadow = egui::Shadow {
        offset: [0, 12],
        blur: 32,
        spread: 0,
        color: Color32::from_black_alpha(if crate::theme::dark() { 140 } else { 50 }),
    };
    for (w, fill, stroke) in [
        (&mut v.widgets.noninteractive, bg(), edge()),
        (&mut v.widgets.inactive, panel(), edge()),
        (&mut v.widgets.hovered, raise(), mute()),
        (&mut v.widgets.active, raise(), amber()),
        (&mut v.widgets.open, raise(), amber()),
    ] {
        w.bg_fill = fill;
        w.weak_bg_fill = fill;
        w.bg_stroke = Stroke::new(1.0, stroke);
        w.fg_stroke = Stroke::new(1.0, ink());
        w.corner_radius = CornerRadius::ZERO;
    }
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, mute());
    let s = ui.style_mut();
    s.spacing.button_padding = vec2(10.0, 5.0);
    s.spacing.interact_size = vec2(28.0, 26.0);
    s.spacing.item_spacing = vec2(6.0, 5.0);
    s.override_font_id = Some(sans(13.0));
}

/// A small quiet label (a section's or a value's name), in sentence case.
pub fn caps(ui: &mut Ui, text: &str) -> Response {
    ui.label(caps_text(text, mute()))
}

/// [`caps`] as a widget text, in `color`.
pub fn caps_text(text: &str, color: Color32) -> egui::WidgetText {
    let mut job = LayoutJob::default();
    job.append(
        text,
        0.0,
        egui::TextFormat {
            font_id: semi(11.5),
            color,
            ..Default::default()
        },
    );
    job.into()
}

/// How a [`button`] looks.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// A quiet button on the panel colour.
    Plain,
    /// Amber outline and words on a faint amber fill: the window's main action.
    Accent,
    /// Amber fill, dark words: the one action a dialog is for (Save, Download now).
    Solid,
    /// Red outline and words: the second press that deletes.
    Danger,
}

/// A button `h` high, as wide as its words (at least `min_w`).
pub fn button_sized(ui: &mut Ui, text: &str, look: Look, min_w: f32, h: f32) -> Response {
    let font = if look == Look::Solid {
        semi(12.5)
    } else {
        sans(12.5)
    };
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, ink());
    let w = (galley.size().x + 22.0).max(min_w);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    let hover = resp.hovered() && ui.is_enabled();
    // Flat: words only. The main actions are amber, the plain ones ink; the pointer underlines.
    let color = if !ui.is_enabled() {
        dim()
    } else {
        match look {
            Look::Plain => ink(),
            Look::Accent | Look::Solid => amber(),
            Look::Danger => err(),
        }
    };
    let p = ui.painter();
    let at = rect.center() - galley.size() / 2.0;
    if hover || (look == Look::Solid && ui.is_enabled() && resp.is_pointer_button_down_on()) {
        p.hline(
            at.x..=(at.x + galley.size().x),
            at.y + galley.size().y + 1.0,
            Stroke::new(1.0, color),
        );
    }
    p.galley_with_override_text_color(at, galley, color);
    if resp.has_focus() {
        p.rect_stroke(
            rect.expand(2.0),
            CornerRadius::ZERO,
            Stroke::new(2.0, amber()),
            StrokeKind::Outside,
        );
    }
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, text));
    // Enter on a focused button is that button's, not the dialog's default as well: on "No" it
    // answered Yes.
    if resp.has_focus() {
        crate::winui::take_key(ui, egui::Key::Enter);
    }
    resp
}

/// A file's type as its tile says it; a torrent of a folder has no extension of its own.
pub fn file_ext(name: &str, torrent: bool) -> String {
    std::path::Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.chars().take(4).collect::<String>().to_uppercase())
        .unwrap_or_else(|| if torrent { "TOR" } else { "·" }.into())
}

/// The small tile with a file's type, 28 × 20 around `center`: the list's and the cards'.
pub fn file_tile(p: &egui::Painter, center: egui::Pos2, ext: &str) {
    let tile = egui::Rect::from_center_size(center, vec2(28.0, 20.0));
    p.rect(
        tile,
        CornerRadius::ZERO,
        raise(),
        Stroke::new(1.0, edge()),
        StrokeKind::Inside,
    );
    p.text(tile.center(), Align2::CENTER_CENTER, ext, semi(8.5), mute());
}

/// A 28 px high [`button_sized`].
pub fn button(ui: &mut Ui, text: &str, look: Look) -> Response {
    button_sized(ui, text, look, 0.0, 28.0)
}

/// An on/off switch, 32 × 18: filled with the ink when on.
pub fn toggle(ui: &mut Ui, on: &mut bool, name: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(32.0, 18.0), Sense::click());
    let mut resp = crate::winui::enter_is_not_a_click(ui, resp);
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool_with_time(resp.id, *on, 0.12);
    let p = ui.painter();
    // Square: amber filled when on, an outline when off.
    p.rect(
        rect,
        CornerRadius::ZERO,
        if *on { amber() } else { Color32::TRANSPARENT },
        Stroke::new(1.0, if *on { amber() } else { dim() }),
        StrokeKind::Inside,
    );
    let x = egui::lerp(rect.left() + 8.0..=rect.right() - 8.0, t);
    p.rect_filled(
        egui::Rect::from_center_size(pos2(x, rect.center().y), vec2(10.0, 10.0)),
        CornerRadius::ZERO,
        if *on { on_amber() } else { mute() },
    );
    if resp.has_focus() {
        p.rect_stroke(
            rect.expand(2.0),
            CornerRadius::ZERO,
            Stroke::new(2.0, amber()),
            StrokeKind::Outside,
        );
    }
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), *on, name)
    });
    resp
}

/// A text box `w` wide, 28 high; `numbers`: in the monospace face.
pub fn field(ui: &mut Ui, text: &mut String, w: f32, numbers: bool, name: &str) -> Response {
    field_marked(ui, text, w, numbers, name, false)
}

/// [`field`] with a red frame when `bad`.
pub fn field_marked(
    ui: &mut Ui,
    text: &mut String,
    w: f32,
    numbers: bool,
    name: &str,
    bad: bool,
) -> Response {
    let font = if numbers { mono(12.5) } else { sans(13.0) };
    // One line high, whatever room the line it sits on has.
    ui.allocate_ui_with_layout(
        vec2(w, 28.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| field_box(ui, text, w, font, name, bad),
    )
    .inner
}

/// [`field`]'s framed box.
fn field_box(
    ui: &mut Ui,
    text: &mut String,
    w: f32,
    font: FontId,
    name: &str,
    bad: bool,
) -> Response {
    let shown = egui::Frame::new()
        .corner_radius(CornerRadius::ZERO)
        // The text box is already as tall as a control (`interact_size`).
        .inner_margin(egui::Margin::symmetric(2, 0))
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::singleline(text)
                    .frame(egui::Frame::NONE)
                    .font(font)
                    .text_color(ink())
                    .align(egui::Align2::LEFT_CENTER)
                    .desired_width(w - 4.0),
            )
        });
    let resp = shown.inner;
    underline(ui, shown.response.rect, resp.has_focus(), bad);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, name));
    resp
}

/// The line under a flat text box: amber while it has the focus, red when its content is wrong.
fn underline(ui: &Ui, rect: egui::Rect, focused: bool, bad: bool) {
    let color = if bad {
        err()
    } else if focused {
        amber()
    } else {
        edge2()
    };
    ui.painter()
        .hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, color));
}

/// A text box `size` big for several lines (a list typed one a line), scrolling when it is full.
pub fn multiline(
    ui: &mut Ui,
    text: &mut String,
    size: egui::Vec2,
    id: &str,
    name: &str,
) -> Response {
    let inner = size - vec2(22.0, 14.0);
    let shown = egui::Frame::new()
        .corner_radius(CornerRadius::ZERO)
        .inner_margin(egui::Margin::symmetric(2, 6))
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt(id)
                .max_height(inner.y)
                .min_scrolled_height(inner.y)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let w = ui.available_width();
                    ui.add(
                        egui::TextEdit::multiline(text)
                            .frame(egui::Frame::NONE)
                            .font(mono(12.5))
                            .text_color(ink())
                            .min_size(vec2(w, inner.y))
                            .desired_width(w),
                    )
                })
                .inner
        });
    let resp = shown.inner;
    underline(ui, shown.response.rect, resp.has_focus(), false);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::MultilineTextInput, true, name));
    resp
}

/// A drop-down list `w` wide of `options`, `chosen` the one shown; true when it changed.
pub fn select(ui: &mut Ui, id: &str, chosen: &mut usize, options: &[String], w: f32) -> bool {
    let before = *chosen;
    let shown = options.get(*chosen).cloned().unwrap_or_default();
    ui.scope(|ui| {
        flat(ui);
        egui::ComboBox::from_id_salt(id)
            .width(w)
            .height(320.0)
            .selected_text(egui::RichText::new(shown).font(sans(13.0)).color(ink()))
            .show_ui(ui, |ui| {
                style(ui);
                flat(ui);
                for (i, o) in options.iter().enumerate() {
                    ui.selectable_value(chosen, i, egui::RichText::new(o).font(sans(13.0)));
                }
            });
    });
    *chosen != before
}

/// Controls in `ui` drawn flat: no fill, no outline, square corners (a drop-down is its words
/// and an arrow).
pub fn flat(ui: &mut Ui) {
    let v = ui.visuals_mut();
    for w in [
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.bg_fill = Color32::TRANSPARENT;
        w.weak_bg_fill = Color32::TRANSPARENT;
        w.bg_stroke = Stroke::NONE;
        w.corner_radius = CornerRadius::ZERO;
    }
}

/// A line icon: its image's address and SVG ([`glyph`]).
pub type Glyph = (&'static str, &'static str);

/// A [`Glyph`] from Lucide path data (ISC), drawn white to be tinted.
macro_rules! glyph {
    ($name:literal, $body:literal) => {
        (
            concat!("bytes://cdm/glyph/", $name, ".svg"),
            concat!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">"##,
                $body,
                "</svg>"
            ),
        )
    };
}
pub(crate) use glyph;

/// `icon` painted in `rect`, tinted `color`.
pub fn paint_glyph(ui: &Ui, icon: Glyph, rect: egui::Rect, color: Color32) {
    egui::Image::new(egui::ImageSource::Bytes {
        uri: icon.0.into(),
        bytes: egui::load::Bytes::Static(icon.1.as_bytes()),
    })
    .tint(color)
    .paint_at(ui, rect);
}

/// A toolbar button with its corner at `at`: the icon over its words, no frame until the
/// pointer is over it. Amber when it is the main action. Its answer, and its width.
pub fn tool_button(
    ui: &mut Ui,
    at: egui::Pos2,
    icon: Glyph,
    label: &str,
    enabled: bool,
    accent: bool,
) -> (Response, f32) {
    let g = ui
        .painter()
        .layout_no_wrap(label.to_owned(), sans(13.0), ink());
    let w = 14.0 + 16.0 + 7.0 + g.size().x + 14.0;
    let rect = egui::Rect::from_min_size(at, vec2(w, 30.0));
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let resp = ui.interact(rect, egui::Id::unique(("tool", label)), sense);
    let color = if !enabled {
        dim()
    } else if accent {
        amber()
    } else {
        ink()
    };
    let mark = egui::Rect::from_center_size(
        pos2(rect.left() + 14.0 + 8.0, rect.center().y),
        vec2(16.0, 16.0),
    );
    paint_glyph(ui, icon, mark, color);
    let text = pos2(mark.right() + 7.0, rect.center().y - g.size().y / 2.0);
    if enabled && resp.hovered() {
        // Flat: no box, the label is underlined.
        ui.painter().hline(
            text.x..=(text.x + g.size().x),
            text.y + g.size().y + 1.0,
            Stroke::new(1.0, color),
        );
    }
    ui.painter().galley_with_override_text_color(text, g, color);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    (resp, w)
}

/// One setting's card: its icon, its words (`hint` under them, smaller) and its control on the
/// right.
pub fn setting(
    ui: &mut Ui,
    icon: Glyph,
    label: &str,
    hint: Option<&str>,
    control: impl FnOnce(&mut Ui),
) {
    // The icon sits in the card's left margin, so it takes nothing from the row's width.
    let card = egui::Frame::new()
        .corner_radius(CornerRadius::ZERO)
        .inner_margin(egui::Margin {
            left: 36,
            right: 4,
            top: 8,
            bottom: 8,
        });
    let rect = card
        .show(ui, |ui| setting_row(ui, label, hint, control))
        .response
        .rect;
    let at =
        egui::Rect::from_center_size(pos2(rect.left() + 14.0, rect.center().y), vec2(18.0, 18.0));
    ui.painter().hline(
        rect.x_range(),
        rect.bottom() - 0.5,
        Stroke::new(1.0, edge()),
    );
    egui::Image::new(egui::ImageSource::Bytes {
        uri: icon.0.into(),
        bytes: egui::load::Bytes::Static(icon.1.as_bytes()),
    })
    .tint(mute())
    .paint_at(ui, at);
}

fn setting_row(ui: &mut Ui, label: &str, hint: Option<&str>, control: impl FnOnce(&mut Ui)) {
    let w = ui.available_width();
    ui.allocate_ui_with_layout(
        vec2(w, 0.0),
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            ui.set_min_height(32.0);
            control(ui);
            ui.add_space(16.0);
            // The words laid out first, so their block sits centred on the control's line.
            let room = ui.available_width();
            let words = ui
                .painter()
                .layout(label.to_owned(), sans(13.0), ink(), room);
            let under = hint.map(|h| ui.painter().layout(h.to_owned(), sans(11.5), mute(), room));
            let high = words.size().y + under.as_ref().map_or(0.0, |g| g.size().y + 2.0);
            // A control taller than a line (the corner picker) has the words at its middle.
            let pad = ((ui.min_rect().height().max(32.0) - high) / 2.0).max(4.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.set_width(room);
                ui.add_space(pad);
                ui.label(words);
                if let Some(g) = under {
                    ui.add_space(2.0);
                    ui.label(g);
                }
                ui.add_space(pad);
            });
        },
    );
}

/// The unit after a number box ("KB/s").
pub fn unit(ui: &mut Ui, text: &str) -> Response {
    ui.label(egui::RichText::new(text).font(sans(12.5)).color(mute()))
}

/// `text` wrapped to `w` wide with its corner at `at`: its height.
pub fn paragraph(ui: &Ui, at: egui::Pos2, w: f32, text: &str, font: FontId, color: Color32) -> f32 {
    let g = ui.painter().layout(text.to_owned(), font, color, w);
    let h = g.size().y;
    ui.painter().galley(at, g, color);
    h
}

/// `text` on one line at most `max_w` wide, cut with an ellipsis when it is longer.
pub fn elide(
    p: &egui::Painter,
    text: &str,
    font: FontId,
    color: Color32,
    max_w: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(max_w.max(1.0));
    p.layout_job(job)
}

/// A window's heading: a semibold title and a muted line under it, wrapped to the room.
pub fn heading(ui: &mut Ui, title: &str, sub: &str) {
    ui.label(egui::RichText::new(title).font(semi(15.0)).color(ink()));
    ui.add_space(2.0);
    ui.label(egui::RichText::new(sub).font(sans(12.5)).color(mute()));
}

/// A window's or card's ×, 22 px square, centred on `center`.
pub fn close_x(ui: &mut Ui, center: egui::Pos2, id: egui::Id) -> Response {
    let p = ui.painter().clone();
    let x = egui::Rect::from_center_size(center, vec2(22.0, 22.0));
    let close = ui.interact(x, id, Sense::click()).on_hover_text("Close");
    if close.hovered() {
        p.rect_filled(x, CornerRadius::ZERO, raise());
    }
    let k = 4.0;
    let color = if close.hovered() { ink() } else { mute() };
    p.line_segment(
        [x.center() - vec2(k, k), x.center() + vec2(k, k)],
        Stroke::new(1.4, color),
    );
    p.line_segment(
        [x.center() + vec2(-k, k), x.center() + vec2(k, -k)],
        Stroke::new(1.4, color),
    );
    close
}

/// A full-width 1 px line.
pub fn rule(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, edge());
}

/// A filter's chip: its words and a count; chosen, a step up with a stronger hairline.
pub fn chip(ui: &mut Ui, text: &str, count: &str, on: bool) -> Response {
    let p = ui.painter();
    let color = if on { ink() } else { mute() };
    let words = p.layout_no_wrap(
        text.to_owned(),
        if on { semi(12.5) } else { sans(12.5) },
        color,
    );
    let n = p.layout_no_wrap(count.to_owned(), num(11.0), dim());
    // No room between the words and a count that isn't there.
    let gap = if count.is_empty() { 0.0 } else { 5.0 };
    let w = words.size().x + n.size().x + gap + 20.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 28.0), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let p = ui.painter();
    let x = rect.left() + 10.0;
    let after = x + words.size().x + gap;
    let color = if resp.hovered() { ink() } else { color };
    p.galley_with_override_text_color(
        pos2(x, rect.center().y - words.size().y / 2.0),
        words,
        color,
    );
    p.galley(pos2(after, rect.center().y - n.size().y / 2.0), n, dim());
    if on {
        p.hline(
            (rect.left() + 10.0)..=(rect.right() - 10.0),
            rect.bottom() - 1.0,
            Stroke::new(2.0, amber()),
        );
    }
    if resp.has_focus() {
        p.rect_stroke(
            rect.expand(2.0),
            CornerRadius::ZERO,
            Stroke::new(2.0, amber()),
            StrokeKind::Outside,
        );
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, text));
    resp
}

/// A dialog's bottom bar in `r`: a rule along its top, then `buttons` laid out right to left,
/// centred in its height.
pub fn footer<R>(ui: &mut Ui, r: egui::Rect, buttons: impl FnOnce(&mut Ui) -> R) -> R {
    ui.painter()
        .hline(r.x_range(), r.top(), Stroke::new(1.0, edge()));
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(r)
            .layout(egui::Layout::right_to_left(egui::Align::Center)),
        buttons,
    )
    .inner
}

/// A 4 px progress bar in `rc`: a track and the amber filled to `fraction`; while the total is
/// unknown (`None`) a segment runs along it (`time`: seconds, for its place).
pub fn bar(p: &egui::Painter, rc: egui::Rect, fraction: Option<f32>, time: f64) {
    let (from, to) = match fraction {
        Some(f) => (0.0, f.clamp(0.0, 1.0)),
        None => {
            let t = (time * 0.6).fract() as f32;
            ((t * 1.4 - 0.4).max(0.0), (t * 1.4).min(1.0))
        }
    };
    p.rect_filled(rc, CornerRadius::ZERO, raise());
    if to > from {
        let w = rc.width();
        p.rect_filled(
            egui::Rect::from_min_max(
                pos2(rc.left() + from * w, rc.top()),
                pos2(rc.left() + to * w, rc.bottom()),
            ),
            CornerRadius::ZERO,
            amber(),
        );
    }
}

/// A slim scroll bar's width: the list's rows end before it.
pub const SCROLL_W: f32 = 10.0;

/// A slim vertical scroll bar over `track`, in rows: `total` of them, `page` in view, `pos` the
/// first shown. True when dragged or clicked to a new `pos`.
pub fn scroll_bar(
    ui: &mut Ui,
    id: egui::Id,
    track: egui::Rect,
    total: f32,
    page: f32,
    pos: &mut f32,
) -> bool {
    let (max, len) = ((total - page).max(0.0), track.height());
    let thumb = (len * page / total.max(1.0)).clamp(20.0_f32.min(len), len);
    let travel = len - thumb;
    let resp = ui.interact(track, id, Sense::click_and_drag());
    let mut changed = false;
    if (resp.dragged() || resp.clicked())
        && let Some(q) = resp.interact_pointer_pos()
        && travel > 0.0
        && max > 0.0
    {
        let to = ((q.y - track.top() - thumb / 2.0).clamp(0.0, travel) / travel * max).round();
        changed = to != *pos;
        *pos = to;
    }
    let top = track.top() + if max > 0.0 { travel * *pos / max } else { 0.0 };
    let hot = resp.hovered() || resp.dragged();
    ui.painter().rect_filled(
        egui::Rect::from_min_size(pos2(track.center().x - 2.0, top), vec2(4.0, thumb)),
        CornerRadius::ZERO,
        if hot { mute() } else { dim() },
    );
    changed
}

/// A turning amber arc on a faint ring: something is being fetched.
pub fn spinner(ui: &Ui, center: egui::Pos2, radius: f32) {
    let start = ui.input(|i| i.time) as f32 * 5.0;
    let n = 24;
    let arc: Vec<egui::Pos2> = (0..=n)
        .map(|k| {
            let a = start + k as f32 / n as f32 * std::f32::consts::PI * 1.5;
            pos2(center.x + radius * a.cos(), center.y + radius * a.sin())
        })
        .collect();
    let p = ui.painter();
    p.circle_stroke(center, radius, Stroke::new(2.0, edge()));
    p.line(arc, Stroke::new(2.0, amber()));
    ui.ctx().request_repaint();
}

/// How much of a check box is chosen: a folder's is `Mixed` when only some of its files are.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tick {
    Off,
    Mixed,
    On,
}

/// A 14 px check box in `rc`: amber when chosen, a dash when only some are.
fn tick_glyph(p: &egui::Painter, rc: egui::Rect, tick: Tick, hot: bool, enabled: bool) {
    let on = tick != Tick::Off;
    let (fill, stroke) = match (on, enabled) {
        (true, true) => (amber(), amber()),
        (true, false) => (dim(), dim()),
        (false, _) => (Color32::TRANSPARENT, if hot { mute() } else { dim() }),
    };
    p.rect(
        rc,
        CornerRadius::ZERO,
        fill,
        Stroke::new(1.0, stroke),
        StrokeKind::Inside,
    );
    let mark = Stroke::new(1.8, on_amber());
    match tick {
        Tick::On => {
            p.line(
                vec![
                    pos2(rc.left() + 3.5, rc.center().y + 0.5),
                    pos2(rc.left() + 6.0, rc.bottom() - 4.0),
                    pos2(rc.right() - 3.0, rc.top() + 4.0),
                ],
                mark,
            );
        }
        Tick::Mixed => {
            p.hline(rc.left() + 3.5..=rc.right() - 3.5, rc.center().y, mark);
        }
        Tick::Off => {}
    }
}

/// A folder's open/closed arrow, centred on `at`: points right closed, down open.
pub fn tree_arrow(p: &egui::Painter, at: egui::Pos2, open: bool) {
    let pts = if open {
        vec![
            pos2(at.x - 3.5, at.y - 2.0),
            pos2(at.x, at.y + 2.0),
            pos2(at.x + 3.5, at.y - 2.0),
        ]
    } else {
        vec![
            pos2(at.x - 2.0, at.y - 3.5),
            pos2(at.x + 2.0, at.y),
            pos2(at.x - 2.0, at.y + 3.5),
        ]
    };
    p.line(pts, Stroke::new(1.5, mute()));
}

/// A check box in a list's row, its 14 px box at `at`, clicked by the pointer only (the list's
/// own keys tick the selected row). True when clicked.
pub fn row_check(
    ui: &Ui,
    p: &egui::Painter,
    at: egui::Pos2,
    tick: Tick,
    label: &str,
    id: impl std::hash::Hash + std::fmt::Debug,
) -> bool {
    let rc = egui::Rect::from_min_size(at, vec2(14.0, 14.0));
    let resp = ui.interact(
        rc.expand(3.0),
        ui.scope_id().with(("row-check", id)),
        crate::winui::pointer_only(),
    );
    crate::winui::expose(
        &resp,
        egui::Role::CheckBox,
        label,
        true,
        Some(tick == Tick::On),
    );
    tick_glyph(p, rc, tick, resp.hovered(), true);
    resp.clicked()
}

/// A labelled check box; `enabled` false greys it (it still says why on hover, if the caller asks).
pub fn checkbox(ui: &mut Ui, on: &mut bool, text: &str, enabled: bool) -> Response {
    let g = ui.painter().layout_no_wrap(
        text.to_owned(),
        sans(12.5),
        if enabled { ink() } else { dim() },
    );
    let (rect, resp) = ui.allocate_exact_size(vec2(22.0 + g.size().x, 24.0), Sense::click());
    let mut resp = crate::winui::enter_is_not_a_click(ui, resp);
    if enabled && resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let p = ui.painter();
    let box_rc =
        egui::Rect::from_min_size(pos2(rect.left(), rect.center().y - 7.0), vec2(14.0, 14.0));
    let tick = if *on { Tick::On } else { Tick::Off };
    tick_glyph(p, box_rc, tick, enabled && resp.hovered(), enabled);
    p.galley(
        pos2(rect.left() + 22.0, rect.center().y - g.size().y / 2.0),
        g,
        ink(),
    );
    if resp.has_focus() {
        p.rect_stroke(
            rect,
            CornerRadius::ZERO,
            Stroke::new(1.5, amber()),
            StrokeKind::Outside,
        );
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, enabled, *on, text));
    resp
}

/// A labelled radio button, ringed in the ink when chosen.
pub fn radio(ui: &mut Ui, on: bool, text: &str, enabled: bool) -> Response {
    let g = ui.painter().layout_no_wrap(
        text.to_owned(),
        sans(12.5),
        if enabled { ink() } else { dim() },
    );
    let (rect, resp) = ui.allocate_exact_size(vec2(22.0 + g.size().x + 16.0, 24.0), Sense::click());
    let resp = crate::winui::enter_is_not_a_click(ui, resp);
    let p = ui.painter();
    let c = pos2(rect.left() + 7.0, rect.center().y);
    let ring = if !enabled {
        dim()
    } else if resp.hovered() {
        mute()
    } else {
        dim()
    };
    // Square, like the check boxes: an outline, an amber block inside when chosen.
    p.rect_stroke(
        egui::Rect::from_center_size(c, vec2(14.0, 14.0)),
        CornerRadius::ZERO,
        Stroke::new(1.0, if on && enabled { amber() } else { ring }),
        StrokeKind::Inside,
    );
    if on {
        p.rect_filled(
            egui::Rect::from_center_size(c, vec2(8.0, 8.0)),
            CornerRadius::ZERO,
            if enabled { amber() } else { dim() },
        );
    }
    p.galley(
        pos2(rect.left() + 22.0, rect.center().y - g.size().y / 2.0),
        g,
        ink(),
    );
    if resp.has_focus() {
        p.rect_stroke(
            rect,
            CornerRadius::ZERO,
            Stroke::new(1.5, amber()),
            StrokeKind::Outside,
        );
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, enabled, on, text));
    resp
}

/// A line `h` high that centres what is put in it, left to right.
pub fn line<R>(ui: &mut Ui, h: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let w = ui.available_width();
    ui.allocate_ui_with_layout(
        vec2(w, h),
        egui::Layout::left_to_right(egui::Align::Center),
        add,
    )
    .inner
}

/// A [`line`] that starts with `label` in a column `label_w` wide.
pub fn labelled<R>(
    ui: &mut Ui,
    label: &str,
    label_w: f32,
    grey: bool,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    line(ui, 28.0, |ui| {
        let color = if grey { dim() } else { mute() };
        let g = elide(ui.painter(), label, sans(12.5), color, label_w - 6.0);
        let (rect, _) = ui.allocate_exact_size(vec2(label_w, 28.0), Sense::hover());
        ui.painter().galley(
            pos2(rect.left(), rect.center().y - g.size().y / 2.0),
            g,
            color,
        );
        add(ui)
    })
}

/// `control` at the end of the line and `main` in the room left of it (given its width); both
/// centred. Their answers.
pub fn trailing<A, B>(
    ui: &mut Ui,
    control: impl FnOnce(&mut Ui) -> A,
    main: impl FnOnce(&mut Ui, f32) -> B,
) -> (A, B) {
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let a = control(ui);
        let w = ui.available_width();
        let b = ui
            .with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                main(ui, w)
            })
            .inner;
        (a, b)
    })
    .inner
}

/// One line of `text`, cut with an ellipsis at the room there is (the whole of it on hover).
pub fn text_line(ui: &mut Ui, text: &str, font: FontId, color: Color32) -> Response {
    let w = ui.available_width();
    let whole = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font.clone(), color);
    let cut = whole.size().x > w;
    let g = if cut {
        elide(ui.painter(), text, font, color, w)
    } else {
        whole
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(g.size().x.min(w), g.size().y), Sense::hover());
    ui.painter().galley(rect.min, g, color);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
    if cut { resp.on_hover_text(text) } else { resp }
}

/// A spinner and `text` after it: something is being fetched.
pub fn busy(ui: &mut Ui, text: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
    spinner(ui, rect.center(), 6.0);
    text_line(ui, text, sans(13.0), ink());
}

/// A row's text starting at `at` (its left, its middle line), cut with an ellipsis past `max_w`;
/// the whole of it on hover when cut.
#[allow(clippy::too_many_arguments)]
pub fn row_text(
    ui: &Ui,
    p: &egui::Painter,
    at: egui::Pos2,
    max_w: f32,
    text: &str,
    font: FontId,
    color: Color32,
    id: impl std::hash::Hash + std::fmt::Debug,
) {
    let whole = p.layout_no_wrap(text.to_owned(), font.clone(), color);
    let cut = whole.size().x > max_w;
    let g = if cut {
        elide(p, text, font, color, max_w)
    } else {
        whole
    };
    let rect = egui::Rect::from_min_size(pos2(at.x, at.y - g.size().y / 2.0), g.size());
    p.galley(rect.min, g, color);
    if cut {
        ui.interact(rect, ui.scope_id().with(("cut", id)), Sense::hover())
            .on_hover_text(text);
    }
}

#[cfg(test)]
mod enter_tests {
    use super::*;

    /// Enter on a focused switch or box is the dialog's default button, not a tick; on a focused
    /// button it is that button's alone.
    #[test]
    fn enter_presses_one_thing() {
        let ctx = egui::Context::default();
        let key = |key| egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let run = |on: &mut [bool; 2], focus: Option<usize>, events: Vec<egui::Event>| {
            let mut ids = [egui::Id::NULL; 4];
            let mut dialog = false;
            let input = egui::RawInput {
                events,
                focused: true,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                let a = checkbox(ui, &mut on[0], "Box", true);
                let b = toggle(ui, &mut on[1], "Switch");
                let c = radio(ui, false, "One", true);
                let d = button(ui, "No", Look::Plain);
                ids = [a.id, b.id, c.id, d.id];
                if let Some(i) = focus {
                    ui.memory_mut(|m| m.request_focus(ids[i]));
                }
                dialog = crate::winui::enter_pressed(ui);
            });
            out.textures_delta.clear();
            dialog
        };
        let mut on = [false, false];
        for i in 0..4 {
            run(&mut on, Some(i), vec![]);
            let dialog = run(&mut on, None, vec![key(egui::Key::Enter)]);
            assert_eq!(on, [false, false], "Enter ticked control {i}");
            assert_eq!(dialog, i != 3, "control {i}");
        }
        run(&mut on, Some(0), vec![]);
        run(&mut on, None, vec![key(egui::Key::Space)]);
        assert_eq!(on, [true, false], "Space ticks");
    }
}

#[cfg(test)]
mod popup_tests {
    use super::*;

    #[test]
    fn a_popup_lifts_its_surfaces_only_while_it_is_drawn() {
        let main = panel();
        let text = ink();
        in_popup(|| {
            assert_eq!(panel(), lift(main));
            assert_eq!(ink(), text);
            in_popup(|| assert_eq!(panel(), lift(main)));
            assert_eq!(panel(), lift(main));
        });
        assert_eq!(panel(), main);
    }
}

//! The instrument panel look: one warm dark surface, one signal colour (sodium amber), and
//! Bahnschrift (Windows' DIN face) for words and readouts. Every redesigned window draws with these colours,
//! fonts and controls, so they read as one system.

use egui::{
    Align2, Color32, CornerRadius, FontFamily, FontId, Response, Sense, Stroke, StrokeKind, Ui,
    pos2, text::LayoutJob, vec2,
};

/// The palette (OKLCH, hue 70: warm anthracite; the amber at 68).
pub const BG: Color32 = Color32::from_rgb(17, 15, 13);
pub const PANEL: Color32 = Color32::from_rgb(25, 23, 20);
pub const RAISE: Color32 = Color32::from_rgb(36, 33, 30);
pub const LINE: Color32 = Color32::from_rgb(48, 45, 42);
pub const INK: Color32 = Color32::from_rgb(242, 238, 230);
pub const MUTE: Color32 = Color32::from_rgb(175, 170, 163);
pub const DIM: Color32 = Color32::from_rgb(117, 113, 107);
pub const AMBER: Color32 = Color32::from_rgb(254, 168, 59);
pub const ERR: Color32 = Color32::from_rgb(246, 110, 96);
/// The speed trace's band, a step darker than the window.
pub const SCOPE: Color32 = Color32::from_rgb(14, 12, 9);
/// Text on an amber fill.
pub const ON_AMBER: Color32 = BG;

/// Amber at 14 %: a selected row's or an accent button's fill.
pub fn amber_bg() -> Color32 {
    Color32::from_rgba_unmultiplied(254, 168, 59, 36)
}

/// Amber at `a` (0–255), for fills under a line.
pub fn amber_a(a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(254, 168, 59, a)
}

/// Words: Bahnschrift, Windows' DIN face, at its regular weight.
pub fn sans(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SANS.into()))
}

/// Semibold words: titles, labels, the selected row.
pub fn semi(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SEMI.into()))
}

/// The instrument readouts: big numbers in Bahnschrift's light, condensed cut.
pub fn display(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(DISPLAY.into()))
}

/// Numbers in rows and columns: Bahnschrift's tabular figures at a medium weight.
pub fn num(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(NUM.into()))
}

/// Addresses and paths: a monospace face.
pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(MONO.into()))
}

pub const SANS: &str = "ink-sans";
pub const SEMI: &str = "ink-semi";
pub const DISPLAY: &str = "ink-display";
pub const NUM: &str = "ink-num";
pub const MONO: &str = "ink-mono";

/// The families this look adds, each falling back to the interface's own fonts (scripts too).
/// Bahnschrift is a variable font: each family is one of its instances (weight, width); without
/// it (Windows before 10) the words fall back to Segoe UI.
pub fn install_fonts(defs: &mut egui::FontDefinitions, dir: &std::path::Path) {
    use egui::epaint::text::{FontTweak, VariationCoords};
    let fallback = defs
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let read = |files: &[&str]| files.iter().find_map(|f| std::fs::read(dir.join(f)).ok());
    let bahn = read(&["bahnschrift.ttf"]);
    let instances: [(&str, f32, f32); 4] = [
        (SANS, 380.0, 100.0),
        (SEMI, 600.0, 100.0),
        (DISPLAY, 300.0, 75.0),
        (NUM, 450.0, 100.0),
    ];
    for (family, wght, wdth) in instances {
        let mut list = Vec::new();
        if let Some(bytes) = &bahn {
            let tweak = FontTweak {
                coords: VariationCoords::new([(b"wght", wght), (b"wdth", wdth)]),
                ..Default::default()
            };
            defs.font_data.insert(
                family.into(),
                std::sync::Arc::new(egui::FontData::from_owned(bytes.clone()).tweak(tweak)),
            );
            list.push(family.to_owned());
        } else if family == SEMI
            && let Some(bytes) = read(&["seguisb.ttf", "segoeuib.ttf"])
        {
            defs.font_data.insert(
                family.into(),
                std::sync::Arc::new(egui::FontData::from_owned(bytes)),
            );
            list.push(family.to_owned());
        }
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
    list.extend(fallback.iter().cloned());
    defs.families.insert(FontFamily::Name(MONO.into()), list);
}

/// The look of egui's own widgets (text boxes, drop-down lists, scroll bars) in this system.
pub fn style(ui: &mut Ui) {
    let v = &mut ui.style_mut().visuals;
    v.dark_mode = true;
    v.override_text_color = Some(INK);
    v.extreme_bg_color = PANEL;
    v.faint_bg_color = PANEL;
    v.panel_fill = BG;
    v.window_fill = BG;
    v.window_stroke = Stroke::new(1.0, LINE);
    v.selection.bg_fill = amber_a(90);
    v.selection.stroke = Stroke::new(1.0, AMBER);
    v.text_cursor.stroke = Stroke::new(1.5, AMBER);
    v.hyperlink_color = AMBER;
    v.menu_corner_radius = CornerRadius::same(8);
    v.window_corner_radius = CornerRadius::same(8);
    v.popup_shadow = egui::Shadow {
        offset: [0, 12],
        blur: 32,
        spread: 0,
        color: Color32::from_black_alpha(140),
    };
    for (w, fill, stroke) in [
        (&mut v.widgets.noninteractive, BG, LINE),
        (&mut v.widgets.inactive, PANEL, LINE),
        (&mut v.widgets.hovered, RAISE, MUTE),
        (&mut v.widgets.active, RAISE, AMBER),
        (&mut v.widgets.open, RAISE, AMBER),
    ] {
        w.bg_fill = fill;
        w.weak_bg_fill = fill;
        w.bg_stroke = Stroke::new(1.0, stroke);
        w.fg_stroke = Stroke::new(1.0, INK);
        w.corner_radius = CornerRadius::same(6);
    }
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, MUTE);
    let s = ui.style_mut();
    s.spacing.button_padding = vec2(10.0, 5.0);
    s.spacing.interact_size = vec2(28.0, 26.0);
    s.spacing.item_spacing = vec2(6.0, 5.0);
    s.override_font_id = Some(sans(13.0));
}

/// A small upper-case label (a section's or a value's name).
pub fn caps(ui: &mut Ui, text: &str) -> Response {
    ui.label(caps_text(text, MUTE))
}

/// [`caps`] as a widget text, in `color`.
pub fn caps_text(text: &str, color: Color32) -> egui::WidgetText {
    let mut job = LayoutJob::default();
    job.append(
        &text.to_uppercase(),
        0.0,
        egui::TextFormat {
            font_id: semi(10.0),
            color,
            extra_letter_spacing: 1.1,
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
}

/// A button `h` high, as wide as its words (at least `min_w`).
pub fn button_sized(ui: &mut Ui, text: &str, look: Look, min_w: f32, h: f32) -> Response {
    let font = if look == Look::Solid {
        semi(12.5)
    } else {
        sans(12.5)
    };
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, INK);
    let w = (galley.size().x + 22.0).max(min_w);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    let hover = resp.hovered() && ui.is_enabled();
    let (fill, stroke, color) = match look {
        Look::Plain => (if hover { RAISE } else { PANEL }, LINE, INK),
        Look::Accent => (if hover { amber_a(60) } else { amber_bg() }, AMBER, AMBER),
        Look::Solid => (
            if hover {
                Color32::from_rgb(255, 186, 96)
            } else {
                AMBER
            },
            AMBER,
            ON_AMBER,
        ),
    };
    let color = if ui.is_enabled() { color } else { DIM };
    let p = ui.painter();
    p.rect(
        rect,
        CornerRadius::same(6),
        fill,
        Stroke::new(1.0, stroke),
        StrokeKind::Inside,
    );
    p.galley_with_override_text_color(rect.center() - galley.size() / 2.0, galley, color);
    if resp.has_focus() {
        p.rect_stroke(
            rect.expand(2.0),
            CornerRadius::same(8),
            Stroke::new(2.0, AMBER),
            StrokeKind::Outside,
        );
    }
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, text));
    resp
}

/// A 28 px high [`button_sized`].
pub fn button(ui: &mut Ui, text: &str, look: Look) -> Response {
    button_sized(ui, text, look, 0.0, 28.0)
}

/// An on/off switch, 32 × 18: amber when on.
pub fn toggle(ui: &mut Ui, on: &mut bool, name: &str) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(vec2(32.0, 18.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool_with_time(resp.id, *on, 0.12);
    let p = ui.painter();
    let fill = if *on { AMBER } else { RAISE };
    p.rect(
        rect,
        CornerRadius::same(9),
        fill,
        Stroke::new(1.0, if *on { AMBER } else { LINE }),
        StrokeKind::Inside,
    );
    let x = egui::lerp(rect.left() + 9.0..=rect.right() - 9.0, t);
    p.circle_filled(pos2(x, rect.center().y), 6.5, if *on { BG } else { MUTE });
    if resp.has_focus() {
        p.rect_stroke(
            rect.expand(2.0),
            CornerRadius::same(11),
            Stroke::new(2.0, AMBER),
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
    let font = if numbers { mono(12.5) } else { sans(13.0) };
    // One line high, whatever room the line it sits on has.
    ui.allocate_ui_with_layout(
        vec2(w, 28.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| field_box(ui, text, w, font, name),
    )
    .inner
}

/// [`field`]'s framed box.
fn field_box(ui: &mut Ui, text: &mut String, w: f32, font: FontId, name: &str) -> Response {
    let resp = egui::Frame::new()
        .fill(PANEL)
        .stroke(Stroke::new(1.0, LINE))
        .corner_radius(CornerRadius::same(6))
        // The text box is already as tall as a control (`interact_size`): 2 px round it.
        .inner_margin(egui::Margin::symmetric(10, 2))
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::singleline(text)
                    .frame(egui::Frame::NONE)
                    .font(font)
                    .text_color(INK)
                    .desired_width(w - 20.0),
            )
        })
        .inner;
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, name));
    resp
}

/// A drop-down list `w` wide of `options`, `chosen` the one shown; true when it changed.
pub fn select(ui: &mut Ui, id: &str, chosen: &mut usize, options: &[String], w: f32) -> bool {
    let before = *chosen;
    let shown = options.get(*chosen).cloned().unwrap_or_default();
    egui::ComboBox::from_id_salt(id)
        .width(w)
        .height(320.0)
        .selected_text(egui::RichText::new(shown).font(sans(13.0)).color(INK))
        .show_ui(ui, |ui| {
            style(ui);
            for (i, o) in options.iter().enumerate() {
                ui.selectable_value(chosen, i, egui::RichText::new(o).font(sans(13.0)));
            }
        });
    *chosen != before
}

/// One setting's line: its control on the right, its words in the room left of it (`hint`
/// under them, smaller), a rule under it.
pub fn setting(ui: &mut Ui, label: &str, hint: Option<&str>, control: impl FnOnce(&mut Ui)) {
    let w = ui.available_width();
    ui.allocate_ui_with_layout(
        vec2(w, 0.0),
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            ui.set_min_height(32.0);
            control(ui);
            ui.add_space(20.0);
            // The words laid out first, so their block sits centred on the control's line.
            let room = ui.available_width();
            let words = ui.painter().layout(label.to_owned(), sans(13.0), INK, room);
            let under = hint.map(|h| ui.painter().layout(h.to_owned(), sans(11.5), MUTE, room));
            let high = words.size().y + under.as_ref().map_or(0.0, |g| g.size().y + 2.0);
            let pad = ((32.0 - high) / 2.0).max(3.0);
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
    rule(ui);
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

/// A full-width 1 px line.
pub fn rule(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, LINE);
}

/// A navigation row (Options' sections, the main window's views): its words, a count on the
/// right; selected, a raised fill with an amber edge.
pub fn nav(ui: &mut Ui, text: &str, count: Option<&str>, on: bool, w: f32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 28.0), Sense::click());
    let p = ui.painter();
    if on || resp.hovered() {
        p.rect_filled(rect, CornerRadius::same(6), RAISE);
    }
    if on {
        p.rect_filled(
            egui::Rect::from_min_size(rect.min, vec2(2.0, rect.height())),
            CornerRadius::same(1),
            AMBER,
        );
    }
    p.text(
        pos2(rect.left() + 10.0, rect.center().y),
        Align2::LEFT_CENTER,
        text,
        if on { semi(13.0) } else { sans(13.0) },
        if on { INK } else { MUTE },
    );
    if let Some(c) = count {
        p.text(
            pos2(rect.right() - 8.0, rect.center().y),
            Align2::RIGHT_CENTER,
            c,
            mono(11.0),
            MUTE,
        );
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, text));
    resp
}

/// A choice among a few (a radio button row): a ring, its words and a hint under them; chosen,
/// amber with a faint amber fill.
pub fn choice(ui: &mut Ui, text: &str, hint: &str, on: bool) -> Response {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 40.0), Sense::click());
    let p = ui.painter();
    p.rect(
        rect,
        CornerRadius::same(6),
        if on { amber_bg() } else { Color32::TRANSPARENT },
        Stroke::new(1.0, if on { AMBER } else { LINE }),
        StrokeKind::Inside,
    );
    let c = pos2(rect.left() + 20.0, rect.center().y);
    p.circle_stroke(c, 6.0, Stroke::new(1.5, if on { AMBER } else { MUTE }));
    if on {
        p.circle_filled(c, 3.5, AMBER);
    }
    p.text(
        pos2(rect.left() + 40.0, rect.top() + 13.0),
        Align2::LEFT_CENTER,
        text,
        semi(13.0),
        INK,
    );
    p.text(
        pos2(rect.left() + 40.0, rect.top() + 28.0),
        Align2::LEFT_CENTER,
        hint,
        sans(11.5),
        MUTE,
    );
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, text));
    resp
}

/// A dialog's bottom bar in `r`: a rule along its top, then `buttons` laid out right to left,
/// centred in its height.
pub fn footer<R>(ui: &mut Ui, r: egui::Rect, buttons: impl FnOnce(&mut Ui) -> R) -> R {
    ui.painter()
        .hline(r.x_range(), r.top(), Stroke::new(1.0, LINE));
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(r)
            .layout(egui::Layout::right_to_left(egui::Align::Center)),
        buttons,
    )
    .inner
}

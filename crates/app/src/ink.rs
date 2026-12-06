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
    let (fill, stroke, color) = if ui.is_enabled() {
        (fill, stroke, color)
    } else if look == Look::Solid {
        (PANEL, LINE, DIM)
    } else {
        (fill, stroke, DIM)
    };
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
    let resp = egui::Frame::new()
        .fill(PANEL)
        .stroke(Stroke::new(1.0, if bad { ERR } else { LINE }))
        .corner_radius(CornerRadius::same(6))
        // The text box is already as tall as a control (`interact_size`): 2 px round it.
        .inner_margin(egui::Margin::symmetric(10, 0))
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::singleline(text)
                    .frame(egui::Frame::NONE)
                    .font(font)
                    .text_color(INK)
                    .align(egui::Align2::LEFT_CENTER)
                    .desired_width(w - 20.0),
            )
        })
        .inner;
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, name));
    resp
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
    let resp = egui::Frame::new()
        .fill(PANEL)
        .stroke(Stroke::new(1.0, LINE))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(10, 6))
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt(id)
                .max_height(inner.y)
                .min_scrolled_height(inner.y)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(text)
                            .frame(egui::Frame::NONE)
                            .font(mono(12.5))
                            .text_color(INK)
                            .min_size(inner)
                            .desired_width(inner.x),
                    )
                })
                .inner
        })
        .inner;
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::MultilineTextInput, true, name));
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

/// The unit after a number box ("KBytes/sec").
pub fn unit(ui: &mut Ui, text: &str) -> Response {
    ui.label(egui::RichText::new(text).font(sans(12.5)).color(MUTE))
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
        CornerRadius::same(2),
        if hot { MUTE } else { DIM },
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
    p.circle_stroke(center, radius, Stroke::new(2.0, LINE));
    p.line(arc, Stroke::new(2.0, AMBER));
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
        (true, true) => (AMBER, AMBER),
        (true, false) => (DIM, DIM),
        (false, _) => (PANEL, if hot { MUTE } else { LINE }),
    };
    p.rect(
        rc,
        CornerRadius::same(4),
        fill,
        Stroke::new(1.0, stroke),
        StrokeKind::Inside,
    );
    let mark = Stroke::new(1.8, ON_AMBER);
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
    p.line(pts, Stroke::new(1.5, MUTE));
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
    let g =
        ui.painter()
            .layout_no_wrap(text.to_owned(), sans(12.5), if enabled { INK } else { DIM });
    let (rect, mut resp) = ui.allocate_exact_size(vec2(22.0 + g.size().x, 24.0), Sense::click());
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
        INK,
    );
    if resp.has_focus() {
        p.rect_stroke(
            rect,
            CornerRadius::same(4),
            Stroke::new(1.5, AMBER),
            StrokeKind::Outside,
        );
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, enabled, *on, text));
    resp
}

/// A labelled radio button, amber ringed when chosen.
pub fn radio(ui: &mut Ui, on: bool, text: &str, enabled: bool) -> Response {
    let g =
        ui.painter()
            .layout_no_wrap(text.to_owned(), sans(12.5), if enabled { INK } else { DIM });
    let (rect, resp) = ui.allocate_exact_size(vec2(22.0 + g.size().x, 24.0), Sense::click());
    let p = ui.painter();
    let c = pos2(rect.left() + 7.0, rect.center().y);
    let ring = if !enabled {
        DIM
    } else if on {
        AMBER
    } else if resp.hovered() {
        MUTE
    } else {
        LINE
    };
    p.circle_stroke(c, 6.5, Stroke::new(1.5, ring));
    if on {
        p.circle_filled(c, 3.5, if enabled { AMBER } else { DIM });
    }
    p.galley(
        pos2(rect.left() + 22.0, rect.center().y - g.size().y / 2.0),
        g,
        INK,
    );
    if resp.has_focus() {
        p.rect_stroke(
            rect,
            CornerRadius::same(4),
            Stroke::new(1.5, AMBER),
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
        let color = if grey { DIM } else { MUTE };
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
    text_line(ui, text, sans(13.0), INK);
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

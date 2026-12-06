//! Windows dark-dialog controls, painted to IDM 6.42's measured pixels
//! (notes/ui-spec/dialogs.md "Dark dialog control styles"). Coordinates are client pixels;
//! "baseline" is the last pixel row of cap glyphs, as in the spec.

use egui::{
    Color32, FontFamily, FontId, Painter, Pos2, Rect, Response, Sense, Stroke, Ui, pos2, vec2,
};

// Every colour comes from the active theme (crate::palette, #45): these names are its roles.
crate::theme::themed! {
    pub TEXT => text;
    /// Text on the selection.
    pub SELECTION_TEXT => selection_text;
}

/// Tahoma −11 ("MS Shell Dlg 2", 8 pt): every dialog body text.
pub fn tahoma() -> FontId {
    FontId::new(
        crate::theme::metrics().font_dialog,
        FontFamily::Name("tahoma".into()),
    )
}

/// Tahoma (IDM's dialogs), Tahoma Bold and Arial Bold from Windows' fonts folder. A family
/// whose file isn't there (macOS, Linux) is the interface font's, so drawing with it never fails.
pub fn install_fonts(defs: &mut egui::FontDefinitions, font_dir: Option<&std::path::Path>) {
    let ui = defs
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    for (family, file) in [
        ("tahoma", "tahoma.ttf"),
        ("tahoma-bold", "tahomabd.ttf"),
        ("arial-bold", "arialbd.ttf"),
    ] {
        let fonts = match font_dir.and_then(|d| crate::theme::read_font(&d.join(file))) {
            Some(bytes) => {
                defs.font_data.insert(
                    family.into(),
                    std::sync::Arc::new(crate::theme::font_data(bytes)),
                );
                vec![family.to_owned()]
            }
            _ => ui.clone(),
        };
        defs.families.insert(FontFamily::Name(family.into()), fonts);
    }
}

// ---- layout --------------------------------------------------------------------------------
//
// Every window is laid out to IDM's pixels: `r` gives a rect from spec numbers (x, y, w, h)
// relative to the window's origin. Text helpers take the pen x: the start of the text, drawn
// left to right; a text with a right-to-left script in it (a file name) is laid out by its first
// strong letter, and data goes into sentences as isolates (`i18n::ltr`, `i18n::isolate`).
// - The pixel painters (`fill`, `px`, `solid`) paint where they are told.

/// A widget's id: `key` within its window. Ids are made from a widget's label and place, so the
/// viewport is part of them: two windows with the same widget in the same place (two progress
/// windows' Pause buttons) must not share one.
fn widget_id(ui: &Ui, key: impl std::hash::Hash + std::fmt::Debug) -> egui::Id {
    egui::Id::unique((ui.ctx().viewport_id(), key))
}

/// `s` laid out on one line (its direction from its first strong letter, as a file name's).
pub fn galley(p: &Painter, font: FontId, s: &str, color: Color32) -> std::sync::Arc<egui::Galley> {
    p.layout_job(egui::text::LayoutJob::simple(
        s.to_owned(),
        font,
        color,
        f32::INFINITY,
    ))
}

/// Draw `s` with its pen (its start) at English `x` and its baseline (last cap row) at
/// `baseline`. Returns the text's advance rect on screen.
pub fn text(p: &Painter, x: f32, baseline: f32, s: &str, color: Color32) -> Rect {
    let drawn = text_font(p, tahoma(), x, baseline, s, color);
    note_caption(p, s, drawn);
    drawn
}

/// The caption painted last in this window (text, where, which pass): the next text box or
/// drop-down beside or under it takes it as its name for screen readers ([`caption_for`]).
fn caption_key(ctx: &egui::Context) -> egui::Id {
    egui::Id::unique(("last-caption", ctx.viewport_id()))
}

fn note_caption(p: &Painter, s: &str, drawn: Rect) {
    let s = s.trim();
    if s.is_empty() || s.chars().count() > 140 {
        return;
    }
    let ctx = p.ctx();
    // The key first: asking the context inside its lock deadlocks.
    let (key, pass) = (caption_key(ctx), ctx.cumulative_pass_nr());
    ctx.data_mut(|d| d.insert_temp(key, (s.to_owned(), drawn, pass)));
}

/// A control's name for screen readers, when its visible text isn't one ("+", "...", a label
/// another control shares like "Edit..."): a reader says `name` instead.
pub fn name(resp: &Response, name: &str) {
    resp.ctx
        .accesskit_node_builder(resp.id, |node| node.set_label(name.to_owned()));
}

/// A control's place among its siblings ("tab 3 of 12"): AccessKit counts from 0.
pub fn position_in_set(resp: &Response, i: usize, n: usize) {
    resp.ctx.accesskit_node_builder(resp.id, |node| {
        node.set_position_in_set(i);
        node.set_size_of_set(n);
    });
}

/// Segoe UI −12: menu bar, toolbar labels.
pub fn segoe() -> FontId {
    FontId::proportional(crate::theme::metrics().font_ui)
}

/// The computer's own interface font (Segoe UI on Windows), whatever View → Font chose: the
/// "System font" menu item is drawn in it, so it stays readable when a chosen file isn't
/// (#1489).
pub fn system_font() -> FontId {
    FontId::new(
        crate::theme::metrics().font_ui,
        FontFamily::Name("system-ui".into()),
    )
}

/// Like [`text`] in any font.
pub fn text_font(
    p: &Painter,
    font: FontId,
    x: f32,
    baseline: f32,
    s: &str,
    color: Color32,
) -> Rect {
    let g = galley(p, font, s, color);
    paint_galley(p, x.round(), baseline, g, color)
}

/// Paint `g` with its left at screen x `left` and its baseline (last cap row) at `baseline`.
fn paint_galley(
    p: &Painter,
    left: f32,
    baseline: f32,
    g: std::sync::Arc<egui::Galley>,
    color: Color32,
) -> Rect {
    let asc = g
        .rows
        .first()
        .map(|r| r.pos.y + r.row.glyphs.first().map_or(0.0, |g| g.pos.y))
        .unwrap_or(0.0);
    // The baseline line sits under the last cap row.
    let top = (baseline + 1.0 - asc).round();
    let size = g.size();
    let left = left.round();
    let drawn = Rect::from_min_size(pos2(left, top), size);
    p.galley(pos2(left, top), g, color);
    drawn
}

/// The x range of the `n`-th character of `s` drawn in `drawn` (a mnemonic's underline): by the
/// width of what comes before it (as Windows does).
pub fn char_span(p: &Painter, font: &FontId, s: &str, n: usize, drawn: Rect) -> (f32, f32) {
    let before: String = s.chars().take(n).collect();
    let ch: String = s.chars().skip(n).take(1).collect();
    let cw = text_width_font(p, font.clone(), &ch);
    let x0 = drawn.left() + text_width_font(p, font.clone(), &before);
    (x0, x0 + cw - 1.0)
}

pub fn text_width(p: &Painter, s: &str) -> f32 {
    text_width_font(p, tahoma(), s)
}

pub fn text_width_font(p: &Painter, font: FontId, s: &str) -> f32 {
    p.layout_no_wrap(s.to_owned(), font, TEXT()).size().x
}

/// `s` cut with "..." (three periods, as Windows' DT_END_ELLIPSIS) to fit `max` px.
pub fn ellipsize(p: &Painter, font: &FontId, s: &str, max: f32) -> String {
    if text_width_font(p, font.clone(), s) <= max {
        return s.to_owned();
    }
    let chars: Vec<char> = s.chars().collect();
    let cut = |n: usize| chars[..n].iter().collect::<String>() + "...";
    // The longest prefix that fits, by binary search (widths grow with the prefix).
    let (mut lo, mut hi) = (0, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if text_width_font(p, font.clone(), &cut(mid)) <= max {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    cut(lo)
}

/// The x of the window's near and far edges, 6 px in: where a text may start and end.
fn window_edges(p: &Painter) -> (f32, f32) {
    let clip = p.clip_rect();
    (clip.left() + 6.0, clip.right() - 6.0)
}

// ---- row list -------------------------------------------------------------------------------

/// Where a [`row_list`] is: its first row shown and its selected row (kept by the caller).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RowList {
    pub first: usize,
    pub selected: Option<usize>,
    /// What a screen reader calls the list ("Quality", "Files"), translated: set by the window
    /// that owns it. Empty: unnamed (a caption near the list is often a column title).
    pub name: &'static str,
    /// The selection was set from outside (typing, the caller): scrolled into view next draw.
    pending: bool,
    /// Wheel travel not yet a whole row.
    wheel: f32,
}

impl RowList {
    /// Typing selects the row whose `label` starts with what was typed ([`typed_match`]);
    /// call after [`row_list`] while it has the keys (`RowEvents::focused`).
    pub fn type_to(
        &mut self,
        ui: &Ui,
        list: &str,
        n: usize,
        label: impl Fn(usize) -> String,
    ) -> bool {
        let key = widget_id(ui, ("row-list-typed", list));
        match typed_match(ui, key, n, self.selected, label) {
            Some(i) => {
                self.selected = Some(i);
                self.pending = true;
                true
            }
            None => false,
        }
    }

    /// Scroll so row `i` shows (whole), `page` rows being visible.
    pub fn show_row(&mut self, i: usize, page: usize) {
        if i < self.first {
            self.first = i;
        } else if i >= self.first + page {
            self.first = i + 1 - page;
        }
    }
}

/// What happened in a [`row_list`] this frame (row indexes).
#[derive(Default, Debug)]
pub struct RowEvents {
    /// The selection moved to this row (a click, the keys).
    pub picked: Option<usize>,
    /// A left click on this row (even the one already selected).
    pub clicked: Option<usize>,
    pub double_clicked: Option<usize>,
    /// Enter on the selected row (not taken: [`take_key`] it to keep it from the dialog).
    pub entered: Option<usize>,
    /// Space on the selected row (a list of check boxes ticks it).
    pub space: Option<usize>,
    /// Delete on the selected row.
    pub delete: Option<usize>,
    /// Right-click on a row (selected first), at this screen point.
    pub context: Option<(usize, Pos2)>,
    /// The list has the keys (a tree adds Left / Right).
    pub focused: bool,
}

/// How [`row_list`] drew a row's background: the row's text goes in `ink`.
pub struct RowLook {
    pub ink: Color32,
    /// What a screen reader says for the row: the row's painter sets it (its text, e.g. a
    /// file's name and size). Left empty, the row is read without a name.
    pub name: String,
}

/// Rows of a virtual list a screen reader reaches (#111): every row of a list up to
/// `A11Y_ROWS`, else that many around the view (`first`, `page` rows), so a list of thousands
/// costs no more than a short one. Further rows come within reach as the list scrolls (the keys
/// scroll it, as a list view's own).
pub fn reachable_rows(n: usize, first: usize, page: usize) -> std::ops::Range<usize> {
    if n <= A11Y_ROWS {
        return 0..n;
    }
    let before = A11Y_ROWS.saturating_sub(page) / 2;
    let start = first.saturating_sub(before).min(n - A11Y_ROWS);
    start..start + A11Y_ROWS
}

/// How many rows of a list a screen reader reaches at most ([`reachable_rows`]).
pub const A11Y_ROWS: usize = 300;

/// The row of `rows` (widget ids `id_of(i)`) a screen reader asked to scroll into view, to
/// select (AccessKit's click) or to move the focus to, this frame.
pub fn row_asked_for(
    ui: &Ui,
    rows: std::ops::Range<usize>,
    id_of: impl Fn(usize) -> egui::Id,
) -> Option<usize> {
    use egui::accesskit::Action;
    row_asked(
        ui,
        rows,
        id_of,
        &[Action::ScrollIntoView, Action::Click, Action::Focus],
    )
}

/// The row of `rows` (widget ids `id_of(i)`) a screen reader asked for one of `actions` this
/// frame.
pub fn row_asked(
    ui: &Ui,
    rows: std::ops::Range<usize>,
    id_of: impl Fn(usize) -> egui::Id,
    actions: &[egui::accesskit::Action],
) -> Option<usize> {
    let targets: Vec<egui::accesskit::NodeId> = ui.input(|i| {
        i.events
            .iter()
            .filter_map(|e| match e {
                egui::Event::AccessKitActionRequest(r) if actions.contains(&r.action) => {
                    Some(r.target_node)
                }
                _ => None,
            })
            .collect()
    });
    if targets.is_empty() {
        return None;
    }
    rows.into_iter()
        .find(|i| targets.contains(&id_of(*i).accesskit_id()))
}

/// Makes `id`'s node one a screen reader can move the focus to (UI Automation's
/// IsKeyboardFocusable, AT-SPI's focusable) in a part of a window that keeps its keys itself
/// rather than through egui's focus (the main window's toolbar, Categories tree and download
/// list: egui's focus would take Tab and the arrows from them), and says whether one asked to
/// move it there this pass (UI Automation's SetFocus): the caller then gives that part the
/// keys (#1190).
pub fn focus_target(ctx: &egui::Context, id: egui::Id) -> bool {
    use egui::accesskit::Action;
    ctx.accesskit_node_builder(id, |n| n.add_action(Action::Focus));
    ctx.input(|i| i.has_accesskit_action_request(id, Action::Focus))
}

fn keys_with_key(ctx: &egui::Context) -> egui::Id {
    egui::Id::unique(("keys-with", ctx.viewport_id()))
}

/// The item [`keys_with`] named this pass, taken.
pub fn take_keys_with(ctx: &egui::Context) -> Option<egui::Id> {
    let (key, pass) = (keys_with_key(ctx), ctx.cumulative_pass_nr());
    ctx.data_mut(|d| {
        let item = d.get_temp::<(egui::Id, u64)>(key);
        d.remove::<(egui::Id, u64)>(key);
        item
    })
    .filter(|(_, at)| *at == pass)
    .map(|(item, _)| item)
}

/// The one list of whole rows in a box (a dialog's list, a tree drawn as rows): its frame,
/// rows scrolled whole by the wheel (travel kept until it makes a row) and by a scroll bar
/// when they don't all fit, the row under the pointer tinted, the selected row in the
/// selection colour (grey while the list hasn't the keys), and the keys while it has them:
/// Up, Down, Home, End, Page Up, Page Down move the selection; Enter, Space and Delete are
/// reported. `rc` is where the box is on screen ([`r`]); `paint` draws row `i`'s contents in
/// its English rect, after its background, and may put controls in it (they take their own
/// clicks).
pub fn row_list(
    ui: &mut Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    rc: Rect,
    n: usize,
    row_h: f32,
    st: &mut RowList,
    mut paint: impl FnMut(&mut Ui, &Painter, usize, Rect, &mut RowLook),
) -> RowEvents {
    let mut ev = RowEvents::default();
    let id = widget_id(ui, ("row-list", id));
    let p = ui.painter().clone();
    p.rect(
        rc,
        egui::CornerRadius::same(6),
        crate::ink::panel(),
        Stroke::new(1.0, crate::ink::edge()),
        egui::StrokeKind::Inside,
    );
    let inner = rc.shrink(1.0);
    let page = (((inner.height() - 2.0) / row_h).floor() as usize).max(1);
    let max_first = n.saturating_sub(page);
    let bar = n > page;
    let right = inner.right() - if bar { crate::ink::SCROLL_W } else { 0.0 };
    let area = Rect::from_min_max(inner.min, pos2(right, inner.bottom()));
    let resp = ui.interact(inner, id, Sense::click());
    // Named by its owner (#95), not by a caption found near it: that is often a column title
    // ("Size"), and a wrong name is worse than none.
    expose(&resp, egui::Role::ListBox, st.name, true, None);
    // Its arrows (a tree's Left / Right too) stay with it.
    keep_keys(ui, &resp, true, true, false);
    let focused = resp.has_focus();
    // The wheel: whole rows, the rest kept for the next turn of it.
    if ui.rect_contains_pointer(inner) {
        st.wheel += wheel_rows(ui, row_h, page as f32);
        let whole = st.wheel.trunc();
        st.wheel -= whole;
        st.first = (st.first as f32 + whole).max(0.0) as usize;
    }
    if focused && n > 0 {
        let at = st.selected.map_or(-1, |s| s as isize);
        let last = n as isize - 1;
        let step = page as isize;
        let keys = [
            (egui::Key::ArrowDown, at + 1),
            (egui::Key::ArrowUp, (at - 1).max(0)),
            (egui::Key::Home, 0),
            (egui::Key::End, last),
            // As Explorer: first to the last (first) row in view, then a page on.
            (
                egui::Key::PageDown,
                if at < (st.first + page) as isize - 1 {
                    (st.first + page) as isize - 1
                } else {
                    at + step
                },
            ),
            (
                egui::Key::PageUp,
                if at > st.first as isize {
                    st.first as isize
                } else {
                    at - step
                },
            ),
        ];
        for (key, to) in keys {
            if take_key(ui, key) {
                let to = to.clamp(0, last) as usize;
                st.selected = Some(to);
                st.show_row(to, page);
                ev.picked = Some(to);
            }
        }
        if let Some(s) = st.selected {
            // Reported, not taken: a list that ignores it leaves Enter to the dialog's
            // default button (a caller that acts on it takes it).
            if ui.input(|i| i.key_pressed(egui::Key::Enter) && i.modifiers.is_none()) {
                ev.entered = Some(s);
            }
            if take_key(ui, egui::Key::Space) {
                ev.space = Some(s);
            }
            if take_key(ui, egui::Key::Delete) {
                ev.delete = Some(s);
            }
        }
    }
    if std::mem::take(&mut st.pending)
        && let Some(s) = st.selected
    {
        st.show_row(s, page);
    }
    // Rows out of view are there for screen readers too (#111): those `reachable_rows` gives
    // (every row of a list up to a few hundred, else that many around the view) while a
    // screen reader is on. A row brought into view by one (Scroll into view, or Select, which
    // AccessKit sends as a click) shows from this frame on.
    // The number of rows is the list's (UI Automation reads a row's "of M" from its list).
    let a11y = ui
        .ctx()
        .accesskit_node_builder(resp.id, |node| node.set_size_of_set(n))
        .is_some();
    let reach = if a11y {
        reachable_rows(n, st.first, page)
    } else {
        st.first..n.min(st.first + page)
    };
    if a11y && let Some(i) = row_asked_for(ui, reach.clone(), |i| id.with(i)) {
        st.show_row(i, page);
    }
    st.first = st.first.min(max_first);
    ev.focused = focused;
    let clip = p.with_clip_rect(area);
    // The rows (and what their painters put in them: a tree's check boxes) are the list's
    // children in the accessibility tree, not its siblings (#102): a screen reader then says
    // "4 of 12", and UI Automation's Selection finds them under the list.
    let mut rows_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .accessibility_parent(resp.id),
    );
    // Rows out of view lie above or below it, clipped: nothing of them shows or takes a click.
    rows_ui.set_clip_rect(area.intersect(ui.clip_rect()));
    let shown = st.first..n.min(st.first + page);
    // While the list has the keys, its selected row is what a screen reader says has the focus,
    // and follows as the keys move it (#1190: it said only "list").
    if focused
        && let Some(s) = st.selected
        && reach.contains(&s)
    {
        let row = id.with(s).accesskit_id();
        ui.ctx()
            .accesskit_node_builder(resp.id, |node| node.set_active_descendant(row));
    }
    for i in reach {
        let in_view = shown.contains(&i);
        let top = inner.top() + 1.0 + row_h * (i as f32 - st.first as f32);
        let row = Rect::from_min_max(pos2(inner.left(), top), pos2(right, top + row_h));
        let r = rows_ui.interact(row, id.with(i), pointer_only());
        let selected = st.selected == Some(i);
        let fill = if !in_view {
            None
        } else if selected && focused {
            Some(crate::ink::amber_bg())
        } else if selected || r.hovered() {
            Some(crate::ink::raise())
        } else {
            None
        };
        if let Some(f) = fill {
            clip.rect_filled(row, egui::CornerRadius::same(4), f);
        }
        if selected && in_view {
            clip.rect_filled(
                Rect::from_min_size(row.min + vec2(0.0, 3.0), vec2(2.0, row.height() - 6.0)),
                egui::CornerRadius::same(1),
                crate::ink::amber(),
            );
        }
        // A screen reader moving the focus to a row (#1190) selects it, as a click does, and
        // gives the list the keys.
        let focus_asked = focus_target(ui.ctx(), r.id);
        if r.clicked() || r.secondary_clicked() || r.double_clicked() || focus_asked {
            resp.request_focus();
            if st.selected != Some(i) {
                st.selected = Some(i);
                ev.picked = Some(i);
                // Selected out of view (a screen reader's Select): brought into view.
                st.pending |= !in_view;
                // This frame drew the old selection; draw (and expose) the new one now, not on
                // the next mouse move: a screen reader's click moves no mouse.
                ui.ctx().request_repaint();
            }
        }
        if r.clicked() {
            ev.clicked = Some(i);
        }
        if r.double_clicked() {
            ev.double_clicked = Some(i);
        }
        if r.secondary_clicked()
            && let Some(at) = r.interact_pointer_pos()
        {
            ev.context = Some((i, at));
        }
        let mut look = RowLook {
            ink: crate::ink::ink(),
            name: String::new(),
        };
        // What the painter puts in the row (a tree's check box) belongs to the row: the row's
        // node made first (named below, once its painter has said what it shows), so those
        // controls find it as their parent.
        ui.ctx().accesskit_node_builder(r.id, |_| {});
        let mut row_ui = rows_ui.new_child(
            egui::UiBuilder::new()
                .max_rect(row)
                .accessibility_parent(r.id),
        );
        paint(&mut row_ui, &clip, i, row, &mut look);
        // Named by what its painter drew (#95: rows were read as blank items, and alike rows
        // couldn't be told apart by UI Automation).
        expose(&r, egui::Role::ListBoxOption, &look.name, true, None);
        // Selected as a list's item (UI Automation's SelectionItem), as the download list does;
        // expose's `on` would make it "toggled".
        // Its place among all the rows, not only those drawn (only the rows in view exist).
        ui.ctx().accesskit_node_builder(r.id, |node| {
            node.set_selected(selected);
            // AccessKit counts from 0 (UI Automation and AT-SPI say i + 1).
            node.set_position_in_set(i);
            node.set_size_of_set(n);
            node.add_action(egui::accesskit::Action::ScrollIntoView);
        });
    }
    if focused
        && st
            .selected
            .is_none_or(|s| s < st.first || s >= st.first + page)
    {
        p.rect_stroke(
            area,
            egui::CornerRadius::same(5),
            Stroke::new(1.0, crate::ink::amber()),
            egui::StrokeKind::Inside,
        );
    }
    if bar {
        let track = Rect::from_min_max(pos2(right, inner.top()), inner.max);
        let mut pos = st.first as f32;
        if crate::ink::scroll_bar(ui, id.with("bar"), track, n as f32, page as f32, &mut pos) {
            st.first = (pos.round().max(0.0) as usize).min(max_first);
        }
    }
    ev
}

/// A disabled control says why on hover: `reason` (English, translated here) while `disabled`.
pub fn why_disabled(resp: Response, disabled: bool, reason: &str) -> Response {
    if disabled {
        resp.on_hover_text(crate::i18n::t(reason))
    } else {
        resp
    }
}

/// Text already drawn in `rect` that the user may want to copy (an address, a hash, a path, a
/// version): its right-click menu copies it whole ([`copy_menu`]), and it shows whole on hover
/// when `cut`. Taken by the pointer only (labels are no Tab stops).
pub fn copyable(
    ui: &Ui,
    rect: Rect,
    id: impl std::hash::Hash + std::fmt::Debug,
    text: &str,
    cut: bool,
) -> Response {
    let resp = ui.interact(rect, ui.scope_id().with(("copyable", id)), pointer_only());
    copy_menu(&resp, text);
    if cut { resp.on_hover_text(text) } else { resp }
}

/// Right-aligned label whose ink ends at `right`.
pub fn text_right(p: &Painter, right: f32, baseline: f32, s: &str, color: Color32) -> (Rect, bool) {
    // A text longer than the room to the window's near edge (6 px margin) is cut with "...":
    // it never starts outside the window. The caller shows it whole on hover when cut.
    text_right_within(p, right, baseline, s, color, window_edges(p).0)
}

/// [`text_right`] that starts no further out than English x `near` (inside a group box).
pub fn text_right_within(
    p: &Painter,
    right: f32,
    baseline: f32,
    s: &str,
    color: Color32,
    near: f32,
) -> (Rect, bool) {
    let room = right + 1.0 - near;
    let (shown, cut) = if text_width(p, s) <= room {
        (s.to_owned(), false)
    } else {
        (ellipsize(p, &tahoma(), s, room.max(0.0)), true)
    };
    let w = text_width(p, &shown);
    (text(p, right + 1.0 - w, baseline, &shown, color), cut)
}

/// Fill an exact pixel rect with no anti-aliasing (egui feathers `rect_filled` by half a pixel,
/// which erases 1 × 1 rects and softens 1 px lines).
pub fn solid(p: &Painter, rc: Rect, c: Color32) {
    let mut mesh = egui::Mesh::default();
    mesh.add_colored_rect(snap(p.pixels_per_point(), rc), c);
    p.add(egui::Shape::mesh(mesh));
}

/// `rc` on whole screen pixels at `ppp` pixels a point (125 %, 150 % scaling put a 1 pt line
/// across two pixels, blurred or uneven), never thinner than one pixel. At 100 % it is `rc`.
fn snap(ppp: f32, rc: Rect) -> Rect {
    let round = |v: f32| (v * ppp).round() / ppp;
    let (x0, y0) = (round(rc.min.x), round(rc.min.y));
    let one = 1.0 / ppp;
    let x1 = round(rc.max.x).max(x0 + if rc.width() > 0.0 { one } else { 0.0 });
    let y1 = round(rc.max.y).max(y0 + if rc.height() > 0.0 { one } else { 0.0 });
    Rect::from_min_max(pos2(x0, y0), pos2(x1, y1))
}

/// Fill inclusive pixel coordinates `x0..=x1, y0..=y1`.
pub fn fill(p: &Painter, x0: f32, y0: f32, x1: f32, y1: f32, c: Color32) {
    solid(
        p,
        Rect::from_min_max(pos2(x0, y0), pos2(x1 + 1.0, y1 + 1.0)),
        c,
    );
}

pub fn px(p: &Painter, x: f32, y: f32, c: Color32) {
    fill(p, x, y, x, y, c);
}

/// A text box's right-click menu: Cut, Copy, Paste, Delete and Select all, on the box's own
/// selection, as every Windows, macOS and Linux text box has (Cut and Copy not for passwords). A
/// menu window of its own (`chrome::popup`), so short dialogs never cut it off.
/// A right-click (or Shift+F10) menu with Copy for read-only text `text` shown by `resp` (a
/// value, a version, an address): the whole text goes to the clipboard. Ctrl+C does the same
/// while `resp` has the focus.
pub fn copy_menu(resp: &Response, text: &str) {
    use crate::chrome::{MenuEntry, PopupResult};
    let ctx = resp.ctx.clone();
    let key = resp.id.with("copy-menu");
    if resp.has_focus() && ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Copy))) {
        crate::copy_text(&ctx, text.to_owned());
    }
    if resp.secondary_clicked()
        && let Some(p) = resp.interact_pointer_pos()
    {
        ctx.data_mut(|d| d.insert_temp(key, p));
    }
    if resp.has_focus() && ctx.input_mut(|i| i.consume_key(egui::Modifiers::SHIFT, egui::Key::F10))
    {
        ctx.data_mut(|d| d.insert_temp(key, resp.rect.left_bottom()));
    }
    let Some(at) = ctx.data(|d| d.get_temp::<Pos2>(key)) else {
        return;
    };
    let entries = [MenuEntry::Item("&Copy", (), !text.is_empty(), false)];
    match crate::chrome::popup(
        &ctx,
        crate::chrome::MenuKind::Context,
        &format!("copy-{:?}", resp.id),
        at,
        &entries,
        &|_| None,
    ) {
        PopupResult::Open => {}
        PopupResult::Chosen(()) => {
            crate::copy_text(&ctx, text.to_owned());
            ctx.data_mut(|d| d.remove::<Pos2>(key));
        }
        PopupResult::Dismissed => ctx.data_mut(|d| d.remove::<Pos2>(key)),
    }
}

// ---- control states -------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ButtonKind {
    Normal,
    Disabled,
}

// ---- light dialogs (Speed Limiter, Scheduler, Options) ------------------------------------
// notes/ui-spec/scheduler-and-misc.md "Light dialog control styles".

crate::theme::themed! {}

/// The number in a speed box, brought into `min..=max` (empty: `min`).
pub fn number_in(value: &str, min: u64, max: u64) -> u64 {
    value.parse::<u64>().unwrap_or(min).clamp(min, max)
}

/// Enter, without a modifier, that no control took first: a dialog's default button. A control
/// that answers Enter itself (an open list, a multi-line box) takes it with [`take_key`] before
/// the dialog asks.
pub fn enter_pressed(ui: &Ui) -> bool {
    ui.input(|i| i.key_pressed(egui::Key::Enter) && i.modifiers.is_none())
}

/// Escape that no control took first (an open list or picker closes itself): a dialog's Cancel.
pub fn escape_pressed(ui: &Ui) -> bool {
    ui.input(|i| i.key_pressed(egui::Key::Escape))
}

/// Take `key` (without modifiers) for a control that answers it, so the dialog under it doesn't
/// too: Escape closes an open list, not the window; Enter in a multi-line box is a new line.
pub fn take_key(ui: &Ui, key: egui::Key) -> bool {
    ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, key))
}

/// A part clicked by the pointer that never takes the keyboard focus (egui's `click()` is also
/// a Tab stop): spinner arrows, a combo's arrow, scroll bars, toolbar and menu-bar items, rows
/// of a list that handles its own keys. Tab then only reaches real controls.
pub fn pointer_only() -> Sense {
    Sense::CLICK
}

/// [`pointer_only`] that can also be dragged (a scroll bar's thumb).
pub fn pointer_drag() -> Sense {
    Sense::CLICK | Sense::DRAG
}

/// The ring of `resp`'s control around `rc` while it has the keyboard focus.
pub fn show_focus(ui: &Ui, resp: &Response, rc: Rect) {
    if resp.has_focus() {
        focus_ring(ui.painter(), rc);
    }
}

/// Is the keyboard in use in the current window? A navigation key (Tab, the arrows, Space,
/// Enter, Home / End, Page Up / Down) turns it on, a mouse press off: focus rings show only
/// for a user moving with the keys, as Windows shows them.
pub fn keyboard_in_use(ctx: &egui::Context) -> bool {
    use egui::Key as K;
    let key = egui::Id::unique(("keyboard-in-use", ctx.viewport_id()));
    let (keys, press) = ctx.input(|i| {
        let nav = i.events.iter().any(|e| {
            matches!(
                e,
                egui::Event::Key {
                    key: K::Tab
                        | K::ArrowUp
                        | K::ArrowDown
                        | K::ArrowLeft
                        | K::ArrowRight
                        | K::Space
                        | K::Enter
                        | K::Home
                        | K::End
                        | K::PageUp
                        | K::PageDown
                        | K::F6,
                    pressed: true,
                    ..
                }
            )
        });
        (nav, i.pointer.any_pressed())
    });
    let mut on = ctx.data(|d| d.get_temp::<bool>(key)).unwrap_or(false);
    if keys {
        on = true;
    } else if press {
        on = false;
    }
    ctx.data_mut(|d| d.insert_temp(key, on));
    on
}

/// The keyboard focus around `rc`: a dotted rectangle, every other pixel, in the theme's ink.
pub fn focus_ring(p: &Painter, rc: Rect) {
    // Only once the keyboard is in use in this window, as Windows shows focus rectangles. Never
    // on a phone (phone.rs): its on-screen keyboard's Enter and Space turned them on, a desktop
    // mark on a touch screen.
    if !keyboard_in_use(p.ctx()) {
        return;
    }
    let ink = crate::theme::colors().focus_ring;
    let (l, t, r, b) = (rc.left(), rc.top(), rc.right() - 1.0, rc.bottom() - 1.0);
    let mut x = l;
    while x <= r {
        px(p, x, t, ink);
        px(p, x, b, ink);
        x += 2.0;
    }
    let mut y = t;
    while y <= b {
        px(p, l, y, ink);
        px(p, r, y, ink);
        y += 2.0;
    }
}

crate::theme::themed! {}

/// A held button that repeats, as Windows' spinners and scroll-bar arrows do: true when it is
/// pressed, then after 0.4 s every 50 ms while it stays held (redraws are asked for to keep
/// time).
pub fn auto_repeat(ui: &Ui, resp: &Response) -> bool {
    let key = resp.id.with("repeat-at");
    if !resp.is_pointer_button_down_on() {
        ui.data_mut(|d| d.remove::<f64>(key));
        return false;
    }
    // Paused while the pointer is off it (Windows' arrows wait for it to come back).
    if !resp.contains_pointer() {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(50));
        return false;
    }
    let now = ui.input(|i| i.time);
    let due = ui.data(|d| d.get_temp::<f64>(key));
    let (fire, next) = match due {
        None => (true, now + 0.4),
        Some(t) if now >= t => (true, t + 0.05),
        Some(t) => (false, t),
    };
    ui.data_mut(|d| d.insert_temp(key, next));
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_secs_f64((next - now).max(0.01)));
    fire
}

/// A browser's logo before its name (the extension's window, the first start's setup, Options'
/// browser list), in English rect `rc` (mirrored in a right-to-left interface): the browser
/// `name` (as MDM lists it) and, when known, its `program` tell which (browsericons.rs). One MDM
/// has none for gets a neutral globe in `ink`, never another browser's logo.
pub fn browser_icon(
    ui: &Ui,
    p: &Painter,
    name: &str,
    program: Option<&std::path::Path>,
    rc: Rect,
    ink: Color32,
) {
    let browser = crate::browsericons::Browser::of(name, program);
    crate::browsericons::paint(ui, p, browser, rc, ink);
}

/// The side of a [`state_mark`] and a [`status_icon`], in points: a 16-point icon, as a list's
/// file-type icons.
pub const MARK: f32 = 16.0;

/// The icon before a menu item: the same icon the thing has elsewhere in MDM.
#[derive(Clone, PartialEq)]
pub enum ItemIcon {}

/// Draws `icon` in the screen rect `rc` ([`MARK`] points square) on whole pixels; `ink` colours a
/// one-colour icon (a browser MDM has no logo for). Greyed when not `enabled`, as its label is.
pub fn item_icon(_: &Ui, _: &Painter, icon: &ItemIcon, _: Rect, _: Color32, _: bool) {
    match *icon {}
}

/// A download's status icon before its status (#2008: the download list's Status column, the
/// notification area's panel, the Scheduler's files), [`MARK`] points square at English `min`:
/// MDM's own (`crate::icons::StatusIcon`, in the state's colour). `on_selection`: drawn on a
/// selected row's accent fill.
pub fn status_icon(
    ui: &Ui,
    p: &Painter,
    kind: crate::icons::StatusIcon,
    min: Pos2,
    on_selection: bool,
) {
    let rc = Rect::from_min_size(min, vec2(MARK, MARK));
    let ink = if on_selection {
        SELECTION_TEXT()
    } else {
        kind.ink()
    };
    paint_icon(ui, p, kind.source(ink), rc);
}

/// An SVG icon in `rc` (on screen) through `p` (so it keeps to a list's clip), rasterized at the
/// screen's pixel size on whole pixels, so it stays sharp at every scale.
fn paint_icon(ui: &Ui, p: &Painter, src: egui::ImageSource<'static>, rc: Rect) {
    use egui::emath::GuiRounding as _;
    let rc = rc.round_to_pixels(ui.ctx().pixels_per_point());
    let img = egui::Image::new(src)
        .fit_to_exact_size(rc.size())
        .texture_options(egui::TextureOptions::LINEAR);
    if let Ok(egui::load::TexturePoll::Ready { texture }) = img.load_for_size(ui.ctx(), rc.size()) {
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        p.image(texture.id, rc, uv, Color32::WHITE);
    }
}

/// The window's own node in the accessibility tree carries the window's title: egui leaves the
/// root Window node unnamed, so a screen reader met `[frame] ''` where it looks for the window's
/// name (#1407). The title is passed in, not read back from the OS window — on X11 winit's
/// `Window::title()` is a stub that returns `""`. Call once a frame on each window's root ui.
pub fn name_window(ui: &Ui, title: &str) {
    if title.is_empty() {
        return;
    }
    let resp = ui.interact(ui.max_rect(), egui::accesskit_root_id(), Sense::hover());
    let title = title.to_owned();
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Window, true, &title));
}

pub fn expose(resp: &Response, role: egui::Role, label: &str, enabled: bool, on: Option<bool>) {
    let name = label
        .replace("&&", "\u{1}")
        .replace('&', "")
        .replace('\u{1}', "&");
    resp.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(role, enabled, &name);
        info.selected = on;
        info
    });
}

/// Whether a screen reader or UI Automation set this control's value this frame (AccessKit's
/// Set value), focused or not: such a value is meant at once, where a typed one waits for Enter
/// or the focus to leave.
pub fn value_set_by_assistive(resp: &Response) -> bool {
    resp.ctx
        .input(|i| i.has_accesskit_action_request(resp.id, egui::accesskit::Action::SetValue))
}

/// A download's progress as a progress bar of its own (#1190, #1406): UI Automation reads it
/// through the RangeValue pattern, so a reader's own progress reporting — its beeps and
/// percentages — follows it without anyone moving the focus.
///
/// An AccessKit node of its own rather than [`expose`]: egui's `WidgetInfo` carries a value but no
/// range (`Response::widget_info` sets the numeric value alone), and what a reader follows is a
/// value inside a range, 0–100 here. Unnamed on purpose: a name is read in place of the value.
/// `frac` is the download's own fraction, 0..=1.
pub fn expose_progress(ui: &Ui, rc: Rect, id: egui::Id, frac: f64) {
    ui.interact(rc, id, Sense::hover());
    ui.ctx().accesskit_node_builder(id, |n| {
        n.set_role(egui::Role::ProgressIndicator);
        // Its rectangle, as egui gives one to every control it makes a node of (response.rs,
        // fill_accesskit_node_common): without it UI Automation reports the node without any
        // bounds, so a reader's review keys have nowhere on the bar to land — only its value,
        // through the RangeValue pattern, would reach them.
        n.set_bounds(egui::accesskit::Rect {
            x0: f64::from(rc.min.x),
            y0: f64::from(rc.min.y),
            x1: f64::from(rc.max.x),
            y1: f64::from(rc.max.y),
        });
        n.set_min_numeric_value(0.0);
        n.set_max_numeric_value(100.0);
        n.set_numeric_value(progress_value(frac));
    });
}

/// [`expose_progress`]'s value as UI Automation reads it, 0–100: a figure that outran its own
/// size (a rounded-up byte count, a file that grew under it) stays inside the range, since one
/// outside it is dropped by the reader rather than clamped by it.
fn progress_value(frac: f64) -> f64 {
    frac.clamp(0.0, 1.0) * 100.0
}

#[cfg(test)]
mod progress_value_tests {
    use super::progress_value;

    #[test]
    fn a_fraction_becomes_a_percentage() {
        assert_eq!(progress_value(0.0), 0.0);
        assert_eq!(progress_value(0.25), 25.0);
        assert_eq!(progress_value(1.0), 100.0);
        // 41.3 % through, as the "Downloaded" row says it.
        assert!((progress_value(0.413) - 41.3).abs() < 1e-9);
    }

    #[test]
    fn a_figure_outside_the_fraction_stays_in_the_range() {
        assert_eq!(progress_value(-0.03), 0.0);
        assert_eq!(progress_value(1.04), 100.0);
    }
}

/// The wheel's travel this frame in rows of `row_h` points, down positive (the caller checks
/// the pointer is over it): a notch moves the system's "lines per notch" rows, a page setting
/// `page` rows, a trackpad its own travel. A Ctrl wheel (zoom) or a Shift wheel (sideways)
/// isn't counted.
pub fn wheel_rows(ui: &Ui, row_h: f32, page: f32) -> f32 {
    let lines = crate::win32::wheel_lines();
    let notch = lines.unwrap_or(page);
    let rows = ui.input(|i| {
        i.events
            .iter()
            .map(|e| match e {
                egui::Event::MouseWheel {
                    unit,
                    delta,
                    modifiers,
                    ..
                } if !(modifiers.ctrl || modifiers.command || modifiers.shift) => match unit {
                    egui::MouseWheelUnit::Line => -delta.y * notch,
                    egui::MouseWheelUnit::Page => -delta.y * page,
                    egui::MouseWheelUnit::Point => -delta.y / row_h,
                },
                _ => 0.0,
            })
            .sum()
    });
    // Taken: a window scrolled as a whole (scale::pane) leaves this turn to the list under the
    // pointer.
    if rows != 0.0 {
        let pass = ui.ctx().cumulative_pass_nr();
        ui.ctx()
            .data_mut(|d| d.insert_temp(egui::Id::unique("wheel-taken"), pass));
    }
    rows
}

/// Whether a list or a box under the pointer took this frame's wheel ([`wheel_rows`]).
pub fn wheel_taken(ui: &Ui) -> bool {
    let pass = ui.ctx().cumulative_pass_nr();
    ui.ctx()
        .data(|d| d.get_temp::<u64>(egui::Id::unique("wheel-taken")))
        == Some(pass)
}

/// [`wheel_rows`] in whole rows, the rest kept under `id` for the next turn of the wheel (a
/// trackpad's small moves add up).
pub fn wheel_steps(ui: &Ui, id: egui::Id, row_h: f32, page: f32) -> isize {
    let key = id.with("wheel-rest");
    let rest: f32 = ui.ctx().data(|d| d.get_temp(key)).unwrap_or(0.0);
    let total = rest + wheel_rows(ui, row_h, page);
    let whole = total.trunc();
    ui.ctx().data_mut(|d| d.insert_temp(key, total - whole));
    whole as isize
}

/// A system file or folder dialog titled `title`, for [`start_pick`]: the system draws the title,
/// so it goes without isolates (#919).
pub fn file_dialog(title: &str) -> rfd::FileDialog {
    rfd::FileDialog::new().set_title(crate::i18n::os_text(title))
}

/// A system file or folder dialog's answer, from its thread.
type PickSlot = std::sync::Arc<std::sync::Mutex<Option<Option<std::path::PathBuf>>>>;

/// System dialogs asked for and not shown yet ([`start_pick`]), each its thread's work.
type PendingPicks = std::sync::Arc<std::sync::Mutex<Vec<Box<dyn FnOnce() + Send>>>>;

fn pending_picks_key() -> egui::Id {
    egui::Id::unique("pending-system-dialogs")
}

fn menu_frame_key() -> egui::Id {
    egui::Id::unique("menu-drawn-in-frame")
}

/// The main window's frame being drawn: every window of ours is drawn in it (they are all
/// immediate viewports), so it is the app's one clock.
fn root_frame(ctx: &egui::Context) -> u64 {
    ctx.cumulative_frame_nr_for(egui::ViewportId::ROOT)
}

/// A menu's window is drawn in this frame (`chrome::popup_level`): no system dialog starts
/// before it is gone ([`start_pick`]).
pub fn menu_drawn(ctx: &egui::Context) {
    let frame = root_frame(ctx);
    ctx.data_mut(|d| d.insert_temp(menu_frame_key(), frame));
}

/// Whether a system dialog may start as the main window's frame `frame` begins, a menu last
/// drawn in `menu_frame`: none was drawn in the frame before, so the end of that frame closed
/// every menu's window (eframe closes a viewport's window at the end of the first frame that
/// doesn't draw it).
fn menus_gone(menu_frame: Option<u64>, frame: u64) -> bool {
    menu_frame.is_none_or(|m| m + 1 < frame)
}

/// Starts the system dialogs [`start_pick`] asked for, as a frame of the main window begins,
/// once no menu's window is left.
struct PickStarter;

impl egui::Plugin for PickStarter {
    fn debug_name(&self) -> &'static str {
        "mdm-system-dialogs"
    }

    fn on_begin_pass(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx();
        if ctx.viewport_id() != egui::ViewportId::ROOT {
            return;
        }
        let Some(pending) = ctx.data(|d| d.get_temp::<PendingPicks>(pending_picks_key())) else {
            return;
        };
        let mut jobs = pending.lock().unwrap();
        if jobs.is_empty() {
            return;
        }
        let menu = ctx.data(|d| d.get_temp::<u64>(menu_frame_key()));
        if !menus_gone(menu, root_frame(ctx)) {
            // The frame that closes the menu, then this one again.
            ctx.request_repaint();
            return;
        }
        for job in jobs.drain(..) {
            std::thread::spawn(job);
        }
    }
}

/// Show a system Open / Save / folder dialog (`ask` builds and runs it) on a thread of its
/// own: it blocked the app's windows while open (progress windows stood still). One per
/// `key` at a time; [`picked`] gives its answer on a later frame.
///
/// It starts once every menu is closed (#615): a menu item is chosen in a frame that still
/// draws its menu, whose window closes only at the end of the next frame. On macOS the dialog
/// runs in a modal loop on the app's main thread (rfd hands it there), which began before that
/// frame: the menu's window stayed on top of every window until MDM quit. Every system dialog
/// starts here, so every menu item that opens one closes its menus first, on every system. And
/// each is counted open while it runs (`crash::system_dialog`): the freeze watchdog doesn't take
/// the time macOS's window thread spends in it for a frozen window (#1192).
pub fn start_pick(
    ctx: &egui::Context,
    key: &str,
    ask: impl FnOnce() -> Option<std::path::PathBuf> + Send + 'static,
) {
    let id = egui::Id::unique(("pick", key));
    if ctx.data(|d| d.get_temp::<PickSlot>(id)).is_some() {
        return;
    }
    let slot: PickSlot = Default::default();
    ctx.data_mut(|d| d.insert_temp(id, slot.clone()));
    let wake = ctx.clone();
    let job = move || {
        // On macOS the window thread runs the dialog: its time there isn't a freeze (#1192).
        let answer = crate::crash::system_dialog(ask);
        *slot.lock().unwrap() = Some(answer);
        wake.request_repaint();
    };
    let pending = ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<PendingPicks>(pending_picks_key())
            .clone()
    });
    pending.lock().unwrap().push(Box::new(job));
    // Added once: a second plugin of a type is ignored.
    ctx.add_plugin(PickStarter);
    // Started as the main window's next frame begins (PickStarter).
    ctx.request_repaint_of(egui::ViewportId::ROOT);
}

/// The path chosen in [`start_pick`]'s dialog `key`, once (None while it is open, or when it
/// was cancelled).
pub fn picked(ctx: &egui::Context, key: &str) -> Option<std::path::PathBuf> {
    let id = egui::Id::unique(("pick", key));
    let slot = ctx.data(|d| d.get_temp::<PickSlot>(id))?;
    let answer = slot.lock().unwrap().take()?;
    ctx.data_mut(|d| d.remove::<PickSlot>(id));
    answer
}

/// A press gives a control the keys, as in Windows (egui focuses only text boxes on a click):
/// the arrows work in a radio group clicked, Ctrl+C in a field clicked. Its ring shows only
/// once the keyboard is used ([`keyboard_in_use`]).
pub fn focus_on_press(resp: &Response) {
    if resp.is_pointer_button_down_on() && !resp.has_focus() && resp.sense.senses_click() {
        resp.request_focus();
    }
}

/// egui clicks a focused control on Enter as on Space. A check box, radio button or tab answers
/// Space only, as in Windows: Enter is the dialog's default button (it ticked the box and
/// pressed OK). Links do open on Enter.
pub fn enter_is_not_a_click(ui: &Ui, mut resp: Response) -> Response {
    if resp.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
        resp.flags.remove(egui::response::Flags::CLICKED);
    }
    resp
}

/// A focused control that answers arrow keys (or Escape) itself keeps them: egui otherwise also
/// moves the focus to the next control on an arrow and drops it on Escape. Call each frame
/// with the control's response.
pub fn keep_keys(ui: &Ui, resp: &Response, horizontal: bool, vertical: bool, escape: bool) {
    if resp.has_focus() {
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                resp.id,
                egui::EventFilter {
                    horizontal_arrows: horizontal,
                    vertical_arrows: vertical,
                    escape,
                    ..Default::default()
                },
            )
        });
    }
}

/// Type-ahead, as Windows lists and drop-downs have it: letters typed while it has the keys
/// pick the next of its `n` items whose `label` starts with them (typed within a second of
/// each other; one letter again and again goes through the items starting with it). `key`
/// keeps what was typed. Returns the item to choose.
pub fn typed_match(
    ui: &Ui,
    key: egui::Id,
    n: usize,
    current: Option<usize>,
    label: impl Fn(usize) -> String,
) -> Option<usize> {
    let typed: String = ui.input(|i| {
        if i.modifiers.ctrl || i.modifiers.alt || i.modifiers.command {
            return String::new();
        }
        i.events
            .iter()
            .filter_map(|e| match e {
                egui::Event::Text(t) => Some(t.as_str()),
                _ => None,
            })
            .collect::<String>()
    });
    let typed: String = typed.chars().filter(|c| !c.is_control()).collect();
    // Space alone is a key of its own (it ticks a row), not a name's first letter.
    if typed.trim().is_empty() || n == 0 {
        return None;
    }
    let now = ui.input(|i| i.time);
    let (mut buf, at) = ui
        .data(|d| d.get_temp::<(String, f64)>(key))
        .unwrap_or_default();
    if now - at > 1.0 {
        buf.clear();
    }
    buf.push_str(&typed.to_lowercase());
    ui.data_mut(|d| d.insert_temp(key, (buf.clone(), now)));
    let first = buf.chars().next().unwrap_or_default();
    let repeated = buf.chars().all(|c| c == first);
    // The same letter again: the next item with it; else the first from here with the prefix.
    let (needle, start) = if repeated {
        (first.to_string(), current.map_or(0, |c| c + 1))
    } else {
        (buf, current.unwrap_or(0))
    };
    (0..n)
        .map(|k| (start + k) % n)
        .find(|&i| label(i).to_lowercase().starts_with(&needle))
}

/// A radio group's keys, as Windows has them: while one of the group's buttons (`group`, in
/// order) has the focus, Up / Left and Down / Right move the focus to the previous / next
/// enabled one, wrapping, and choose it. Returns the one chosen.
pub fn radio_keys(ui: &Ui, group: &[Response]) -> Option<usize> {
    let at = group.iter().position(Response::has_focus)?;
    keep_keys(ui, &group[at], true, true, false);
    let step: isize = if take_key(ui, egui::Key::ArrowDown) || take_key(ui, egui::Key::ArrowRight) {
        1
    } else if take_key(ui, egui::Key::ArrowUp) || take_key(ui, egui::Key::ArrowLeft) {
        -1
    } else {
        return None;
    };
    let n = group.len() as isize;
    let next = (1..n)
        .map(|k| (at as isize + step * k).rem_euclid(n) as usize)
        .find(|&j| group[j].sense.senses_click())?;
    group[next].request_focus();
    if ui.ctx().current_pass_index() == 0 {
        ui.ctx().request_discard("radio group arrow");
    }
    Some(next)
}

/// [`fill`] in English pixels (inclusive): on screen in a mirrored surface.
pub fn fill_l(p: &Painter, x0: f32, y0: f32, x1: f32, y1: f32, c: Color32) {
    let (a, b) = (x0, x1);
    fill(p, a.min(b), y0, a.max(b), y1, c);
}

/// A strip of tabs the width of the room, 28 high: each its label with room either side, the
/// chosen one in amber with a line under it. Returns the tab chosen this frame.
pub fn tabs(ui: &mut Ui, labels: &[&str], selected: usize) -> Option<usize> {
    let (rc, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
    let p = ui.painter().clone();
    p.hline(
        rc.x_range(),
        rc.bottom() - 0.5,
        Stroke::new(1.0, crate::ink::edge()),
    );
    let mut x = rc.left();
    let mut clicked = None;
    // The strip as a tab list in the accessibility tree, the tabs its children: UI Automation
    // and AT-SPI read a tab's "of n" from its container, never from the tab itself — so the
    // count is the strip's, as the download list carries its rows' (list.rs, #1407).
    let mut strip_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rc)
            .accessibility_role(egui::accesskit::Role::TabList),
    );
    ui.ctx().accesskit_node_builder(strip_ui.unique_id(), |n| {
        n.set_size_of_set(labels.len());
    });
    let ui = &mut strip_ui;
    for (i, label) in labels.iter().enumerate() {
        let sel = i == selected;
        let g = p.layout_no_wrap(
            (*label).to_owned(),
            if sel {
                crate::ink::semi(12.5)
            } else {
                crate::ink::sans(12.5)
            },
            if sel {
                crate::ink::ink()
            } else {
                crate::ink::mute()
            },
        );
        let hit = Rect::from_min_size(pos2(x, rc.top()), vec2(g.size().x + 24.0, rc.height()));
        x = hit.right();
        // Keyed by the control's place and the tab's index, as its place is what it is.
        // One Tab stop, the chosen tab (Windows' tab control); the arrows choose.
        let sense = if sel { Sense::click() } else { pointer_only() };
        let id_of = |ui: &Ui, k: usize| widget_id(ui, ("tab", rc.min.x as i32, rc.min.y as i32, k));
        let resp = ui.interact(hit, id_of(ui, i), sense);
        focus_on_press(&resp);
        expose(&resp, egui::Role::Tab, label, true, Some(sel));
        // "tab i of n", as a Windows tab control says it (#1407).
        position_in_set(&resp, i, labels.len());
        let resp = enter_is_not_a_click(ui, resp);
        if resp.clicked() && !sel {
            clicked = Some(i);
        }
        if sel {
            keep_keys(ui, &resp, true, false, false);
            if resp.has_focus() {
                let last = labels.len().saturating_sub(1) as isize;
                let to = if take_key(ui, egui::Key::ArrowRight) {
                    Some(i as isize + 1)
                } else if take_key(ui, egui::Key::ArrowLeft) {
                    Some(i as isize - 1)
                } else if take_key(ui, egui::Key::Home) {
                    Some(0)
                } else if take_key(ui, egui::Key::End) {
                    Some(last)
                } else {
                    None
                };
                if let Some(to) = to.map(|t| t.clamp(0, last) as usize).filter(|t| *t != i) {
                    clicked = Some(to);
                    let next = id_of(ui, to);
                    ui.memory_mut(|m| m.request_focus(next));
                }
            }
        }
        let color = if sel || resp.hovered() {
            crate::ink::ink()
        } else {
            crate::ink::mute()
        };
        p.galley(
            pos2(hit.left() + 12.0, hit.center().y - g.size().y / 2.0),
            g,
            color,
        );
        if sel {
            p.hline(
                hit.shrink2(vec2(8.0, 0.0)).x_range(),
                rc.bottom() - 1.0,
                Stroke::new(2.0, crate::ink::amber()),
            );
        }
        if resp.has_focus() {
            p.rect_stroke(
                hit.shrink(2.0),
                egui::CornerRadius::same(4),
                Stroke::new(1.0, crate::ink::amber()),
                egui::StrokeKind::Inside,
            );
        }
    }
    clicked
}

#[cfg(test)]
mod tab_list_tests {
    use super::*;
    use egui::accesskit::{Role, TreeUpdate};

    fn pass(count: usize, selected: usize) -> TreeUpdate {
        let ctx = egui::Context::default();
        let mut defs = egui::FontDefinitions::default();
        install_fonts(&mut defs, None);
        ctx.set_fonts(defs);
        ctx.enable_accesskit();
        let labels = ["One", "Two", "Three", "Four"];
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(500.0, 400.0))),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            tabs(ui, &labels[..count], selected);
        });
        out.textures_delta.clear();
        out.platform_output
            .accesskit_update
            .expect("AccessKit is on")
    }

    #[test]
    fn the_strip_is_a_tab_list_holding_its_tabs() {
        // UI Automation and AT-SPI read a tab's "of n" from its container (#1407): the strip
        // says the count, the tabs are its children, each with its place.
        let u = pass(3, 1);
        let strip = u
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::TabList)
            .map(|(_, n)| n)
            .expect("the strip is a tab list");
        assert_eq!(strip.size_of_set(), Some(3));
        let mut tabs: Vec<&egui::accesskit::Node> = u
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == Role::Tab)
            .map(|(_, n)| n)
            .collect();
        assert_eq!(tabs.len(), 3);
        tabs.sort_by_key(|n| n.position_in_set());
        for (i, tab) in tabs.iter().enumerate() {
            assert_eq!(tab.position_in_set(), Some(i));
        }
        for (id, _) in u.nodes.iter().filter(|(_, n)| n.role() == Role::Tab) {
            assert!(
                strip.children().contains(id),
                "every tab is the tab list's child"
            );
        }
    }
}

/// The hide-to-tray symbol, as Minimize's dash with an arrow to the right.
fn to_tray_glyph(p: &Painter, c: Pos2, ink: Stroke) {
    let at = |x: f32, y: f32| c + vec2(x, y);
    // The dash, where Minimize's is (y + 0.5 keeps a 1 px line on the pixel grid).
    p.line_segment([at(-5.0, 0.5), at(1.0, 0.5)], ink);
    // The arrow from the dash's end, down to the right at 45°, and its open head; the head's
    // strokes on half pixels, so they stay one pixel wide at 100 %.
    p.line_segment([at(1.0, 0.5), at(4.5, 4.0)], ink);
    p.add(egui::Shape::line(
        vec![at(4.5, 1.5), at(4.5, 4.5), at(1.5, 4.5)],
        ink,
    ));
}

/// A title bar we draw ourselves, with Windows 11's caption buttons (#63). Used on Windows,
/// where the progress window's frame is ours (win32::progress_frame); Linux and macOS keep the
/// system's decorations, whose title bars take no buttons of ours (and Wayland places them
/// itself), so the hide button sits in the tab row there.
pub mod caption {
    use super::*;

    crate::theme::themed! {
        /// A title bar we draw ourselves (Windows 11's caption, both themes).
        pub CAPTION_BG => caption;
        pub CAPTION_INK => caption_text;
        /// A caption button's hover and pressed tints over the bar: WinUI's caption tokens, as
        /// Windows Terminal ships them (#0FFFFFFF / #09000000, #0AFFFFFF / #06000000).
        pub CAPTION_HOVER => caption_hot;
        pub CAPTION_PRESSED => caption_pressed;
        /// Close's hover red, and its glyph on it.
        CLOSE_HOVER => caption_close;
        CLOSE_INK => caption_close_text;
    }
    /// The title and glyphs while the window isn't the active one, and a greyed button's: the
    /// one disabled ink of every control.
    fn caption_ink_inactive() -> Color32 {
        crate::theme::colors().caption_text_inactive
    }
    /// Close's hover red with a white glyph; pressed, the red at 0.9 and the glyph at 0.7
    /// (WinUI's, both themes).
    fn close_pressed() -> Color32 {
        CLOSE_HOVER().gamma_multiply(0.9)
    }

    /// A drawn title bar's height and one caption button's width, in points (Windows 11's).
    pub const CAPTION_H: f32 = 32.0;
    pub const CAPTION_BUTTON_W: f32 = 46.0;
    /// Where the window's icon ends: the system menu's place in the title bar.
    pub const CAPTION_ICON_W: f32 = 32.0;

    /// A caption button of a title bar we draw ourselves, from the window's end inwards: Close,
    /// Maximize, Minimize, then ours.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum CaptionButton {
        Close,
        Maximize,
        Minimize,
        /// Hide the window in the notification area (#63).
        ToTray,
    }

    impl CaptionButton {
        /// Its accessible name, English (translated where shown).
        fn name(self) -> &'static str {
            match self {
                // i18n: a window's title-bar button: closes the window
                CaptionButton::Close => crate::i18n::mark("Close"),
                // i18n: a window's title-bar button: makes the window fill the screen
                CaptionButton::Maximize => crate::i18n::mark("Maximize"),
                // i18n: a window's title-bar button: minimizes the window
                CaptionButton::Minimize => crate::i18n::mark("Minimize"),
                // i18n: tooltip of a button in a download's progress window: hides the window to the notification area (system tray); the download goes on
                CaptionButton::ToTray => crate::i18n::mark("Hide to the notification area"),
            }
        }

        /// Its glyph: Segoe Fluent's shapes drawn as our own vectors, 10 px across and 1 px
        /// wide (Restore's two squares while maximized).
        fn glyph(self, p: &Painter, c: Pos2, ink: Color32, maximized: bool) {
            let s = Stroke::new(1.0, ink);
            let v = |x: f32, y: f32| c + vec2(x, y);
            if self == CaptionButton::Maximize && maximized {
                p.rect_stroke(
                    Rect::from_center_size(v(-1.0, 1.0), vec2(8.0, 8.0)),
                    1.0,
                    s,
                    egui::StrokeKind::Inside,
                );
                p.line(
                    vec![
                        v(-1.5, -3.5),
                        v(-1.5, -4.5),
                        v(4.5, -4.5),
                        v(4.5, 1.5),
                        v(3.5, 1.5),
                    ],
                    s,
                );
                return;
            }
            match self {
                CaptionButton::Minimize => {
                    p.line_segment([v(-5.0, 0.5), v(5.0, 0.5)], s);
                }
                CaptionButton::Maximize => {
                    p.rect_stroke(
                        Rect::from_center_size(c, vec2(9.0, 9.0)),
                        1.0,
                        s,
                        egui::StrokeKind::Inside,
                    );
                }
                CaptionButton::Close => {
                    p.line_segment([v(-5.0, -5.0), v(5.0, 5.0)], s);
                    p.line_segment([v(-5.0, 5.0), v(5.0, -5.0)], s);
                }
                CaptionButton::ToTray => to_tray_glyph(p, c, s),
            }
        }
    }

    /// Windows keeps the window's own title bar in UI Automation (its "TitleBar", built from the
    /// window's styles, whatever is drawn): its Minimize, Maximize and Close are spoken, and work,
    /// through the system. Ours would say them a second time, so they stay out of the
    /// accessibility tree there; only our own button (Hide) is exposed. Brave and VS Code have no
    /// such TitleBar only because Chromium's own provider replaces the window's; AccessKit's
    /// doesn't, and the system menu, Alt+Space and taskbar minimize need the styles kept.
    const SYSTEM_SPEAKS: bool = true;

    thread_local! {
        /// The next title bar's Maximize as the window's frame sees it (hot, pressed): where the
        /// frame answers for it (Snap Layouts, win32::drawn_frame), egui never sees the pointer
        /// there.
        static FRAME_MAX: std::cell::Cell<(bool, bool)> = const { std::cell::Cell::new((false, false)) };
    }

    /// Tell the next [`title_bar`] how its window's frame sees Maximize: under the pointer,
    /// pressed.
    pub fn frame_maximize(hot: bool, pressed: bool) {
        FRAME_MAX.with(|c| c.set((hot, pressed)));
    }

    /// Keep `resp`'s node out of the accessibility tree (screen readers hear the system's).
    fn unspoken(ui: &Ui, resp: &Response) {
        ui.ctx().accesskit_node_builder(resp.id, |n| n.set_hidden());
    }

    /// One caption button: Windows 11's 46 × 32, a hover and a pressed tint (Close turns red, its
    /// glyph white), greyed when `enabled` is false, its glyph grey while the window is inactive.
    /// Exposed as a button with its name; a tooltip only for ours (the system's have none).
    fn caption_button(
        ui: &mut Ui,
        rc: Rect,
        b: CaptionButton,
        enabled: bool,
        active: bool,
    ) -> bool {
        let sense = if enabled {
            Sense::click()
        } else {
            Sense::hover()
        };
        let resp = ui.interact(rc, widget_id(ui, ("caption-button", b.name())), sense);
        let name = crate::i18n::t(b.name());
        if b == CaptionButton::ToTray || !SYSTEM_SPEAKS {
            expose(&resp, egui::Role::Button, name, enabled, None);
        } else {
            unspoken(ui, &resp);
        }
        let p = ui.painter();
        let (frame_hot, frame_pressed) = if b == CaptionButton::Maximize {
            FRAME_MAX.with(|c| c.get())
        } else {
            (false, false)
        };
        let hover = enabled && (resp.hovered() || frame_hot);
        let pressed = enabled && (resp.is_pointer_button_down_on() || frame_pressed);
        let close = b == CaptionButton::Close;
        let maximized = ui.ctx().input(|i| i.viewport().maximized) == Some(true);
        let fill = match (pressed, hover, close) {
            (true, _, true) => Some(close_pressed()),
            (false, true, true) => Some(CLOSE_HOVER()),
            (true, _, false) => Some(CAPTION_PRESSED()),
            (false, true, false) => Some(CAPTION_HOVER()),
            _ => None,
        };
        if let Some(f) = fill {
            p.rect_filled(rc, 0.0, f);
        }
        let ink = if close && pressed {
            CLOSE_INK().gamma_multiply(0.7)
        } else if close && hover {
            CLOSE_INK()
        } else if !enabled || !active {
            caption_ink_inactive()
        } else {
            CAPTION_INK()
        };
        b.glyph(p, rc.center().round(), ink, maximized);
        show_focus(ui, &resp, rc.shrink(3.0));
        let clicked = resp.clicked();
        if b == CaptionButton::ToTray {
            resp.on_hover_text(name);
        }
        clicked
    }

    /// What a drawn title bar did: the button pressed, and where its buttons and its icon are (in
    /// points), for the window's hit test (win32::set_caption_hits).
    pub struct TitleBar {
        pub pressed: Option<CaptionButton>,
        pub buttons: Vec<Rect>,
        pub icon: Rect,
    }

    /// A title bar we draw ourselves (where the window's frame is ours: win32::thin_frame): the
    /// window's icon and `title`, then `buttons` (each with its enabled state) from the window's end
    /// inwards. The title is exposed as the bar's label. The rest of the bar
    /// is the caption the system drags, snaps and opens the system menu from (win32's hit test):
    /// egui only gets the buttons.
    pub fn title_bar(
        ui: &mut Ui,
        rect: Rect,
        title: &str,
        buttons: &[(CaptionButton, bool)],
    ) -> TitleBar {
        // MDM_TEST_ACTIVE: every bar drawn as the active window's (pictures of windows off the
        // screens, which never have the focus).
        static ALWAYS_ACTIVE: std::sync::LazyLock<bool> =
            std::sync::LazyLock::new(|| std::env::var_os("MDM_TEST_ACTIVE").is_some());
        let active = *ALWAYS_ACTIVE || ui.ctx().input(|i| i.viewport().focused) != Some(false);
        let p = ui.painter().clone();
        p.rect_filled(rect, 0.0, CAPTION_BG());
        let mut pressed = None;
        let mut rects = Vec::with_capacity(buttons.len());
        // From the window's end inwards, each as wide as its kind is.
        let mut from_end = 0.0;
        for (b, enabled) in buttons {
            let bw = CAPTION_BUTTON_W;
            let x0 = rect.right() - from_end - bw;
            from_end += bw;
            let rc = Rect::from_min_size(pos2(x0, rect.top()), vec2(bw, rect.height()));
            if caption_button(ui, rc, *b, *enabled, active) {
                pressed = Some(*b);
            }
            rects.push(rc);
        }
        // The frame's word on Maximize holds for this bar only.
        FRAME_MAX.with(|c| c.set((false, false)));
        let buttons_w = from_end;
        let icon_w = CAPTION_ICON_W;
        let icon_c = pos2(rect.left() + 16.0, rect.center().y);
        egui::Image::new(egui::include_image!("../assets/icons/app/mdm-32.png"))
            .paint_at(ui, Rect::from_center_size(icon_c.round(), vec2(16.0, 16.0)));
        let font = segoe();
        let room = rect.width() - icon_w - buttons_w - 12.0;
        let shown = ellipsize(&p, &font, title, room.max(0.0));
        let ink = if active {
            CAPTION_INK()
        } else {
            caption_ink_inactive()
        };
        let galley = p.layout_no_wrap(shown.clone(), font.clone(), ink);
        let drawn = egui::Align2::LEFT_CENTER
            .anchor_size(pos2(rect.left() + icon_w, rect.center().y), galley.size());
        p.galley(drawn.min, galley, ink);
        let label = ui.interact(drawn, widget_id(ui, "caption-title"), Sense::hover());
        // The window's own name says the title to screen readers (where the system speaks for
        // the title bar); elsewhere the label does.
        if SYSTEM_SPEAKS {
            unspoken(ui, &label);
        } else {
            expose(&label, egui::Role::Label, title, true, None);
        }
        if shown != title {
            label.on_hover_text(title);
        }
        let icon = Rect::from_min_size(rect.min, vec2(CAPTION_ICON_W, rect.height()));
        TitleBar {
            pressed,
            buttons: rects,
            icon,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #1192: every system dialog `start_pick` shows is counted open while it runs (the freeze
    /// watchdog doesn't take macOS's window thread in it for a frozen window), and closed once
    /// answered, or when the code that shows it panics.
    #[test]
    fn a_picker_is_counted_open_while_it_runs() {
        let _turn = crate::crash::DIALOG_TESTS
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let ctx = egui::Context::default();
        let frame = |ctx: &egui::Context| {
            let mut out = ctx.run_ui(egui::RawInput::default(), |_| {});
            out.textures_delta.clear();
        };
        let waited = |what: &str, done: &mut dyn FnMut() -> bool| {
            let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while !done() {
                assert!(std::time::Instant::now() < until, "{what}");
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        // Answered: open while its dialog runs, closed with the answer.
        let (tx, rx) = std::sync::mpsc::channel();
        start_pick(&ctx, "test-1192", move || {
            tx.send(crate::crash::dialogs_open()).unwrap();
            Some(std::path::PathBuf::from("answer"))
        });
        assert_eq!(
            crate::crash::dialogs_open(),
            0,
            "not before a frame starts it"
        );
        frame(&ctx);
        let open = rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
        assert_eq!(open, 1);
        let mut answer = None;
        waited("the answer", &mut || {
            frame(&ctx);
            answer = answer.take().or_else(|| picked(&ctx, "test-1192"));
            answer.is_some()
        });
        assert_eq!(answer, Some(std::path::PathBuf::from("answer")));
        assert_eq!(crate::crash::dialogs_open(), 0);
        // Its code panics (its thread ends without an answer): closed all the same.
        let (tx, rx) = std::sync::mpsc::channel();
        start_pick(&ctx, "test-1192-panic", move || {
            tx.send(()).unwrap();
            panic!("a dialog's code panics");
        });
        frame(&ctx);
        rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
        waited("closed after the panic", &mut || {
            crate::crash::dialogs_open() == 0
        });
    }

    /// A row list drawn headless with AccessKit on: its rows' nodes (role, name, place in the
    /// list) and the list's state after the frame.
    struct Drawn {
        rows: Vec<(egui::accesskit::NodeId, String, usize, usize)>,
        list_children: usize,
        /// Rows a screen reader can move its focus to (#1190).
        focusable_rows: usize,
        /// The list's active descendant: the row a screen reader says has the focus.
        active: Option<egui::accesskit::NodeId>,
        st: RowList,
        events: RowEvents,
        took: std::time::Duration,
    }

    fn draw_list(ctx: &egui::Context, n: usize, st: RowList, events: Vec<egui::Event>) -> Drawn {
        let mut st = st;
        let mut ev = RowEvents::default();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(400.0, 300.0))),
            events,
            ..Default::default()
        };
        let started = std::time::Instant::now();
        let mut out = ctx.run_ui(input, |ui| {
            let rc = Rect::from_min_size(pos2(10.0, 10.0), egui::vec2(200.0, 102.0));
            ev = row_list(ui, "test-rows", rc, n, 20.0, &mut st, |_, _, i, _, look| {
                look.name = format!("Row {i}");
            });
        });
        let took = started.elapsed();
        out.textures_delta.clear();
        let update = out
            .platform_output
            .accesskit_update
            .expect("AccessKit is on");
        let mut rows = Vec::new();
        let by_id: std::collections::HashMap<_, _> =
            update.nodes.iter().map(|(id, n)| (*id, n)).collect();
        // The list's rows as a screen reader sees them: its children, through the containers
        // that AccessKit leaves out.
        fn options(
            by_id: &std::collections::HashMap<egui::accesskit::NodeId, &egui::accesskit::Node>,
            node: &egui::accesskit::Node,
        ) -> usize {
            node.children()
                .iter()
                .filter_map(|c| by_id.get(c))
                .map(|c| match c.role() {
                    egui::accesskit::Role::ListBoxOption => 1,
                    egui::accesskit::Role::GenericContainer => options(by_id, c),
                    _ => 0,
                })
                .sum()
        }
        let mut list_children = 0;
        let mut active = None;
        let mut focusable_rows = 0;
        for (id, node) in &update.nodes {
            match node.role() {
                egui::accesskit::Role::ListBoxOption => {
                    focusable_rows +=
                        usize::from(node.supports_action(egui::accesskit::Action::Focus));
                    rows.push((
                        *id,
                        node.label().unwrap_or_default().to_owned(),
                        node.position_in_set().unwrap_or(0),
                        node.size_of_set().unwrap_or(0),
                    ))
                }
                egui::accesskit::Role::ListBox => {
                    list_children = options(&by_id, node);
                    active = node.active_descendant();
                }
                _ => {}
            }
        }
        rows.sort_by_key(|r| r.2);
        Drawn {
            rows,
            list_children,
            focusable_rows,
            active,
            st,
            events: ev,
            took,
        }
    }

    fn ask(target: egui::accesskit::NodeId, action: egui::accesskit::Action) -> egui::Event {
        egui::Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
            action,
            target_tree: egui::accesskit::TreeId::ROOT,
            target_node: target,
            data: None,
        })
    }

    /// #111: every row of a short list is in the accessibility tree, in view or not, inside the
    /// list, named, with its place; a screen reader can scroll one into view or select it.
    #[test]
    fn every_row_of_a_short_list_is_reachable() {
        use egui::accesskit::Action;
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let st = RowList::default();
        let d = draw_list(&ctx, 40, st, vec![]);
        let d = draw_list(&ctx, 40, d.st, vec![]);
        assert_eq!(d.rows.len(), 40, "every row has a node");
        assert_eq!(d.list_children, 40, "inside the list");
        for (i, (_, name, pos, size)) in d.rows.iter().enumerate() {
            assert_eq!(
                (name.as_str(), *pos, *size),
                (format!("Row {i}").as_str(), i, 40)
            );
        }
        assert_eq!(d.st.first, 0);
        // Scroll into view: row 35 shows (the view is 5 rows).
        let row35 = d.rows[35].0;
        let d = draw_list(&ctx, 40, d.st, vec![ask(row35, Action::ScrollIntoView)]);
        assert!((d.st.first..d.st.first + 5).contains(&35), "{:?}", d.st);
        // Select (AccessKit's click) a row out of view: selected and brought into view.
        let row2 = d.rows[2].0;
        let d = draw_list(&ctx, 40, d.st, vec![ask(row2, Action::Click)]);
        assert_eq!((d.st.selected, d.events.picked), (Some(2), Some(2)));
        let d = draw_list(&ctx, 40, d.st, vec![]);
        assert!((d.st.first..d.st.first + 5).contains(&2), "{:?}", d.st);
    }

    /// #1190: a list's rows take a screen reader's focus (the row selected, the list given the
    /// keys), and while the list has them its selected row is its active descendant: what the
    /// reader says has the focus, followed as the keys move it.
    #[test]
    fn a_row_takes_the_focus_and_the_reader_follows_the_selection() {
        use egui::accesskit::Action;
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let d = draw_list(&ctx, 10, RowList::default(), vec![]);
        let d = draw_list(&ctx, 10, d.st, vec![]);
        assert_eq!(d.focusable_rows, 10);
        assert_eq!(d.active, None, "not focused: nothing followed");
        let row3 = d.rows[3].0;
        let d = draw_list(&ctx, 10, d.st, vec![ask(row3, Action::Focus)]);
        assert_eq!((d.st.selected, d.events.picked), (Some(3), Some(3)));
        let d = draw_list(&ctx, 10, d.st, vec![]);
        assert!(d.events.focused, "the list has the keys");
        assert_eq!(d.active, Some(row3));
        let down = egui::Event::Key {
            key: egui::Key::ArrowDown,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let d = draw_list(&ctx, 10, d.st, vec![down]);
        assert_eq!(d.st.selected, Some(4));
        let d = draw_list(&ctx, 10, d.st, vec![]);
        assert_eq!(d.active, Some(d.rows[4].0));
    }

    /// #111: a list of thousands (a playlist, #69) exposes a bounded window of rows around the
    /// view, each with its place among all of them, so a frame costs what a short list's does.
    #[test]
    fn a_long_list_exposes_a_window_of_rows_around_the_view() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let st = RowList {
            first: 5_000,
            ..RowList::default()
        };
        let d = draw_list(&ctx, 10_000, st, vec![]);
        let d = draw_list(&ctx, 10_000, d.st, vec![]);
        assert_eq!(d.rows.len(), A11Y_ROWS);
        let (lo, hi) = (d.rows[0].2, d.rows[A11Y_ROWS - 1].2);
        assert!(lo < 5_000 && hi >= 5_004, "{lo}..={hi}");
        assert!(d.rows.iter().all(|r| r.3 == 10_000));
        // Timing, for the record (cargo test --release -- --nocapture): AccessKit on vs off.
        let mut on = std::time::Duration::ZERO;
        let mut st = d.st;
        for _ in 0..20 {
            let d = draw_list(&ctx, 10_000, st, vec![]);
            on += d.took;
            st = d.st;
        }
        let off_ctx = egui::Context::default();
        let mut off = std::time::Duration::ZERO;
        for _ in 0..20 {
            let started = std::time::Instant::now();
            let mut out = off_ctx.run_ui(egui::RawInput::default(), |ui| {
                let rc = Rect::from_min_size(pos2(10.0, 10.0), egui::vec2(200.0, 102.0));
                row_list(
                    ui,
                    "test-rows",
                    rc,
                    10_000,
                    20.0,
                    &mut st,
                    |_, _, i, _, look| {
                        look.name = format!("Row {i}");
                    },
                );
            });
            off += started.elapsed();
            out.textures_delta.clear();
        }
        println!(
            "10,000 rows, a frame: {:?} with a screen reader on, {:?} off",
            on / 20,
            off / 20
        );
    }

    #[test]
    /// egui's context locks itself for `data`, `memory`, `input` and their `_mut`s: asking it
    /// again inside one (`ctx.viewport_id()` to build a key) deadlocks the app at once. The
    /// key is worked out first; this keeps it so in every file of the app.
    fn no_context_call_inside_a_context_lock() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let opens = [
            ".data(|",
            ".data_mut(|",
            ".memory(|",
            ".memory_mut(|",
            ".input(|",
            ".input_mut(|",
            ".options(|",
            ".options_mut(|",
            ".fonts(|",
            ".fonts_mut(|",
        ];
        // What asks the context again: its own methods, and a Response's that read its memory
        // (`d.insert_temp(key, resp.has_focus())` froze every editable drop-down as it took the
        // focus: 0.2.2's Add URL).
        let inner = [
            "ctx()",
            ".viewport_id()",
            ".cumulative_pass_nr()",
            "_key(ctx",
            "_key(ui",
            "_key(&",
            ".has_focus()",
            ".gained_focus()",
            ".lost_focus()",
            ".request_focus()",
            ".surrender_focus()",
            "ui.data(",
            "ui.data_mut(",
            "ui.memory(",
            "ui.memory_mut(",
            "ui.input(",
            "ui.input_mut(",
            "keyboard_in_use(",
            "widget_id(",
        ];
        let mut found = Vec::new();
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_none_or(|e| e != "rs") {
                continue;
            }
            let mut src = std::fs::read_to_string(&path).unwrap();
            // Not this test's own patterns.
            if let Some(me) = src.find("fn no_context_call_inside_a_context_lock") {
                src.truncate(me);
            }
            for open in opens {
                let mut from = 0;
                while let Some(at) = src[from..].find(open) {
                    let start = from + at + open.len() - 2; // the "(" of the call
                    let mut depth = 0;
                    let mut end = start;
                    for (k, c) in src[start..].char_indices() {
                        match c {
                            '(' => depth += 1,
                            ')' => depth -= 1,
                            _ => {}
                        }
                        if depth == 0 {
                            end = start + k;
                            break;
                        }
                    }
                    let body = &src[start..end];
                    if inner.iter().any(|i| body.contains(i)) {
                        let line = src[..start].lines().count();
                        found.push(format!("{}:{line}", path.display()));
                    }
                    from = end.max(start + 1);
                }
            }
        }
        assert!(
            found.is_empty(),
            "context asked inside its own lock: {found:?}"
        );
    }

    #[test]
    fn no_let_in_an_if_binds_a_condition() {
        // `if a && let x = b && c` binds `b` alone and makes `c` a condition of the `if`: 0.2.3's
        // toolbar bound `on_arrow = dropdown && <pointer past the button>`, and only its arrows
        // ever clicked. Such a value is computed before the `if`.
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut found = Vec::new();
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_none_or(|e| e != "rs") {
                continue;
            }
            let src = std::fs::read_to_string(&path).unwrap();
            for (n, line) in src.lines().enumerate() {
                let code = line.trim_start();
                if code.starts_with("//") || code.contains("fn no_let_in_an_if") {
                    continue;
                }
                // `let <name> = <expr> &&…` / `||…` after an `if` or `&&` on the same line.
                for lead in ["if let ", "&& let "] {
                    if let Some(at) = code.find(lead) {
                        let rest = &code[at + lead.len()..];
                        if let Some(eq) = rest.find(" = ")
                            && rest[..eq].chars().all(|c| c.is_alphanumeric() || c == '_')
                            && (rest[eq..].contains(" && ") || rest[eq..].contains(" || "))
                        {
                            found.push(format!("{}:{}", path.display(), n + 1));
                        }
                    }
                }
            }
        }
        assert!(
            found.is_empty(),
            "a let in an if binds only up to its &&: {found:?}"
        );
    }

    #[test]
    fn lines_land_on_whole_pixels_at_any_scaling() {
        let r = Rect::from_min_max(pos2(10.0, 3.0), pos2(11.0, 4.0));
        assert_eq!(snap(1.0, r), r);
        // 125 %: a 1 pt line at x 10 → pixels 12.5..13.75: one whole pixel, on the grid.
        let s = snap(1.25, r);
        assert_eq!(
            ((s.min.x * 1.25).fract(), (s.max.x * 1.25).fract()),
            (0.0, 0.0)
        );
        assert!(s.width() * 1.25 >= 1.0);
    }

    #[test]
    fn a_menu_letter_of_another_script_runs_its_item() {
        use crate::chrome::{MenuEntry, PopupResult};
        // Labels through names, so tools/i18n/extract.py doesn't take them for texts to translate.
        let [first, second] = ["\u{644}\u{635}&\u{642}", "&\u{644}\u{635}\u{642}"];
        let entries: Vec<MenuEntry<u8>> = vec![
            MenuEntry::Item(first, 0, true, false),
            MenuEntry::Item(second, 1, true, false),
        ];
        let ctx = egui::Context::default();
        let mut t = 0.0;
        let mut pass = |events: Vec<egui::Event>| {
            t += 0.05;
            let raw = egui::RawInput {
                time: Some(t),
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(600.0, 400.0))),
                events,
                ..Default::default()
            };
            let mut chosen = None;
            let mut out = ctx.run_ui(raw, |ui| {
                if let PopupResult::Chosen(c) = crate::chrome::popup(
                    ui.ctx(),
                    crate::chrome::MenuKind::Context,
                    "t-script",
                    pos2(100.0, 100.0),
                    &entries,
                    &|_| None,
                ) {
                    chosen = Some(c);
                }
            });
            out.textures_delta.clear();
            chosen
        };
        assert_eq!(pass(Vec::new()), None);
        assert_eq!(pass(Vec::new()), None);
        // On an Arabic keyboard "ل" (U+0644) is on G's key.
        let chosen = pass(vec![
            egui::Event::Key {
                key: egui::Key::G,
                physical_key: Some(egui::Key::G),
                pressed: true,
                repeat: false,
                modifiers: Default::default(),
            },
            egui::Event::Text("\u{644}".into()),
        ]);
        assert_eq!(chosen, Some(1));
    }
}

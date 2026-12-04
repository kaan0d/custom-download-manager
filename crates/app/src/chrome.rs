//! The main window's chrome painted to IDM 6.42's pixels (notes/ui-spec/main-window.md,
//! notes/ui-spec/menus.md): menu bar, popup menus, toolbar, Categories tree, shell icons.
//!
//! Our client area also holds the menu bar (IDM's is non-client), so every main-window
//! spec y is shifted by `MENU_H` = 20. Main-window spec "baseline" is origin + ascent (the row
//! under the glyphs); `winui::text_font` takes the last ink row, i.e. spec baseline − 1.

use egui::{Color32, Pos2, Rect, Stroke, Ui, pos2, vec2};

use crate::winui::{self, text_font, text_width_font};

use crate::theme::themed;
// The active theme's colours (crate::palette, #45).
themed! {
    POPUP_BG => menu;
    // The native menu window's frame (Windows draws menus in their own window), and every
    // in-window popup's (popup_surface).
    POPUP_BORDER => menu_border;
    POPUP_SEP => menu_sep;
    /// Light: #f0f0f0, rounded, captured 2026-10-30.
    POPUP_HOVER => menu_hot;
    POPUP_ITEM => menu_item;
    TEXT => menu_text;
    /// Bullets and submenu arrows (light: dark cores #1a1a1a / #282828).
    GLYPH => menu_glyph;
    TEXT_DISABLED_MENU => menu_text_disabled;
}

use crate::winui::{fill, px};

// ---- shell icons ---------------------------------------------------------------------------

/// What a 16 × 16 icon shows: a file type (by extension) or a folder.
#[derive(Clone, PartialEq, Eq, Hash)]
pub enum IconKey {
    /// 32 × 32 (Download File Info).
    ExtLarge(String),
}

/// The small icons drawn by key: Silk's (the Categories tree, the Scheduler's queues) and the
/// file types', which fileicons.rs draws (the system's own).
#[derive(Default)]
pub struct ShellIcons;

impl ShellIcons {
    /// Paint the icon for `key` with its top-left at English point `min` (16 × 16, the large ones
    /// 32): placed where that is on screen, not mirrored. A generic page if unavailable.
    pub fn paint(&mut self, ui: &Ui, key: IconKey, min: Pos2) {
        self.paint_in(ui, ui.painter(), key, min);
    }

    /// `paint` through `painter`, so the icon keeps to its clip (a list scrolled sideways must
    /// not draw its icons over the pane beside it).
    pub fn paint_in(&mut self, ui: &Ui, painter: &egui::Painter, key: IconKey, min: Pos2) {
        let side = if matches!(key, IconKey::ExtLarge(_)) {
            32.0
        } else {
            16.0
        };
        let rc = winui::rect(Rect::from_min_size(min, vec2(side, side)));
        Self::paint_rect(ui, painter, &key, rc);
    }

    /// `paint_in` filling the screen rect `rc` (a combo's face, a drop list's row: places laid
    /// out on screen already).
    pub fn paint_rect(ui: &Ui, painter: &egui::Painter, key: &IconKey, rc: Rect) {
        match key {
            IconKey::ExtLarge(e) => {
                // The key holds the extension alone (empty when there is none).
                let name = if e.is_empty() {
                    "file".to_string()
                } else {
                    format!("x.{e}")
                };
                crate::fileicons::paint(ui, painter, crate::fileicons::Kind::File(&name), rc);
            }
        }
    }
}

// ---- menu bar --------------------------------------------------------------------------------

/// Top-level menus: label, item rect x and width, text x (measured, "Ta" kerned by the font):
/// the standard Win32 bar (text at item.x + 7, width = text + 14; light-main.md), in both modes
/// (user decision 2026-11-01: dark mode only changes colours, never sizes or places; IDM's dark
/// bar was wider).
const MENUS: [(&str, f32, f32, f32); 4] = [
    ("&Tasks", 0.0, 42.0, 7.0),
    ("&File", 42.0, 32.0, 49.0),
    ("&Downloads", 74.0, 73.0, 81.0),
    ("&View", 147.0, 39.0, 154.0),
];

// ---- popup menus ---------------------------------------------------------------------------

#[derive(Clone)]
pub enum MenuEntry<C> {
    /// Label (with `&` before the mnemonic letter), command, enabled, checked.
    Item(&'static str, C, bool, bool),
    /// Like `Item`, but checked shows a bullet (Win32 radio-check items).
    Radio(&'static str, C, bool, bool),
    /// Label, enabled, children.
    Sub(&'static str, bool, Vec<MenuEntry<C>>),
    Sep,
}

/// A menu label made at run time (a queue's name): each distinct text is kept once for the
/// life of the app, so menus rebuilt every frame don't allocate or leak more than that.
pub fn label(text: &str) -> &'static str {
    use std::collections::HashSet;
    use std::sync::{Mutex, OnceLock};
    static LABELS: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
    let mut set = LABELS.get_or_init(Default::default).lock().unwrap();
    if let Some(l) = set.get(text) {
        return l;
    }
    let l: &'static str = Box::leak(text.to_owned().into_boxed_str());
    set.insert(l);
    l
}

const SLOT: f32 = 22.0;
const SEP: f32 = 9.0;

pub(crate) fn plain(label: &str) -> (String, Option<usize>) {
    let mut out = String::new();
    let mut mnemonic = None;
    let mut chars = label.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '&' && chars.peek() == Some(&'&') {
            // "&&": an "&" in the text (a queue named "Tom & Jerry"), no access key.
            out.push(chars.next().unwrap());
        } else if c == '&' && chars.peek().is_some() {
            mnemonic = Some(out.chars().count());
            out.push(chars.next().unwrap());
        } else {
            out.push(c);
        }
    }
    (out, mnemonic)
}

/// The access key of `label`: the letter after its `&`, in lower case (None without one). An
/// open menu runs its first enabled item with the key pressed.
pub fn access_key(label: &str) -> Option<String> {
    let (text, at) = plain(label);
    at.and_then(|at| text.chars().nth(at))
        .map(|c| c.to_lowercase().to_string())
}

pub enum PopupResult<C> {
    Open,
    Chosen(C),
    Dismissed,
}

/// A key or key combination as written in the shortcuts list ("Ctrl+N", "Shift+Delete"), as
/// this system shows it: macOS's symbols (⌘N, ⇧⌦), elsewhere the translated key names.
pub fn key_label(spec: &'static str) -> String {
    crate::i18n::tc("key", spec).to_owned()
}

/// A menu label without the shortcut IDM writes into some labels ("Find (Ctrl-F)"), when the
/// menu shows the shortcut in its own column, or on a phone (phone.rs), which has no keys for it.
pub(crate) fn without_shortcut(text: &str) -> &str {
    let t = text.trim_end();
    if let Some(open) = t.rfind(" (")
        && t.ends_with(')')
    {
        let inner = &t[open + 2..t.len() - 1];
        let keyish = inner.len() <= 12
            && !inner.contains(' ')
            && (inner.contains('-') || inner.contains('+') || inner.starts_with('F'));
        if keyish {
            return &t[..open];
        }
    }
    t
}

/// Where the menu opened from the keyboard that a screen reader is to follow is, in its window:
/// its lit item's node, kept for [`tell_screen_readers`] at the end of that window's pass.
fn lit_menu_item_key(ctx: &egui::Context) -> egui::Id {
    egui::Id::unique(("menu-lit-item", ctx.viewport_id()))
}

/// The open menu, told in the window it was opened from, for screen readers (#328). They follow
/// the keyboard focus, and a menu's windows never take it (the main window keeps the keys, as
/// with Win32's menus), so a menu opened with Alt, F10, Shift+F10 or a drop-down's keys showed
/// and moved without a word. Here its levels are menus of this window too (at their places on
/// the screen, in this window's points) with the item the keyboard lit as the focus's active
/// descendant ([`tell_screen_readers`]): NVDA and Narrator say the item as it lights, and the
/// control that had the focus again once the menu closes. A menu opened with the pointer is left
/// to its own windows' nodes (a screen reader's pointer reads those).
#[allow(clippy::too_many_arguments)]
fn mirror_for_screen_readers<C>(
    ctx: &egui::Context,
    id: &str,
    origin: Pos2,
    at: Pos2,
    entries: &[MenuEntry<C>],
    sub_key: egui::Id,
    hint: &dyn Fn(&C) -> Option<&'static str>,
    icon: &dyn Fn(&C) -> Option<winui::ItemIcon>,
) {
    let Some((Some(hl0), hl1)) =
        ctx.data(|d| d.get_temp::<(Option<usize>, Option<usize>)>(sub_key.with("kb")))
    else {
        return;
    };
    if hl0 == usize::MAX {
        return;
    }
    let size = menu_size(ctx, entries, hint, &|_| None, icon);
    let screen = Rect::from_min_size(place_menu(ctx, at, size, None), size);
    let open_sub = ctx.data(|d| d.get_temp::<usize>(sub_key));
    let sub_screen = ctx.data(|d| d.get_temp::<Rect>(sub_key.with("sub-rect")));
    let mut ui = egui::Ui::new(
        ctx.clone(),
        egui::Id::unique(("menu-mirror", id)),
        egui::UiBuilder::new().max_rect(screen.translate(-origin.to_vec2())),
    );
    // One level: its menu node at `rect` (this window's points) under `parent`, its items under
    // it; the node of item `lit`, when it is one.
    let mut level = |parent: Option<egui::Id>,
                     depth: usize,
                     rect: Rect,
                     here: &[MenuEntry<C>],
                     lit: Option<usize>,
                     open: Option<usize>| {
        let mut b = egui::UiBuilder::new().max_rect(rect);
        if let Some(p) = parent {
            b = b.accessibility_parent(p);
        }
        let mut level_ui = ui.new_child(b);
        let menu = level_ui.interact(
            rect,
            egui::Id::unique(("menu-mirror-node", id, depth)),
            egui::Sense::hover(),
        );
        winui::expose(&menu, egui::Role::Menu, "", true, None);
        let items = level_ui.new_child(egui::UiBuilder::new().accessibility_parent(menu.id));
        let (mut y, mut found, mut sub_node) = (rect.min.y + 3.0, None, None);
        for (i, e) in here.iter().enumerate() {
            if matches!(e, MenuEntry::Sep) {
                y += SEP;
                continue;
            }
            let slot =
                Rect::from_min_max(pos2(rect.min.x + 6.0, y), pos2(rect.max.x - 6.0, y + SLOT));
            y += SLOT;
            let (label, enabled, checked) = match e {
                MenuEntry::Item(l, _, en, ch) | MenuEntry::Radio(l, _, en, ch) => (*l, *en, *ch),
                MenuEntry::Sub(l, en, _) => (*l, *en, false),
                MenuEntry::Sep => continue,
            };
            let (t, _) = plain(crate::i18n::tc("menu", label));
            // Its shortcut is said with its name ("Add new download Ctrl+N"), spelled as the
            // menu draws it in its own column, where a reader cannot reach it (#1190).
            let t = match e {
                MenuEntry::Item(_, c, ..) | MenuEntry::Radio(_, c, ..) => match hint(c) {
                    Some(keys) => format!("{} {}", without_shortcut(&t), key_label(keys)),
                    None => t,
                },
                _ => t,
            };
            let item = items.interact(
                slot,
                egui::Id::unique(("menu-mirror-item", id, depth, i)),
                egui::Sense::hover(),
            );
            let (role, on) = match e {
                MenuEntry::Radio(..) => (egui::Role::MenuItemRadio, Some(checked)),
                MenuEntry::Item(..) if checked => (egui::Role::MenuItemCheckBox, Some(true)),
                _ => (egui::Role::MenuItem, None),
            };
            winui::expose(&item, role, &t, enabled, on);
            if let MenuEntry::Sub(..) = e {
                ctx.accesskit_node_builder(item.id, |n| {
                    n.set_has_popup(egui::accesskit::HasPopup::Menu);
                    n.set_expanded(open == Some(i));
                });
                if open == Some(i) {
                    sub_node = Some(item.id);
                }
            }
            if lit == Some(i) {
                found = Some(item.id);
            }
        }
        (found, sub_node)
    };
    let (mut lit, sub_parent) = level(
        None,
        0,
        screen.translate(-origin.to_vec2()),
        entries,
        Some(hl0),
        open_sub,
    );
    if let (Some(i), Some(r)) = (open_sub, sub_screen)
        && let Some(MenuEntry::Sub(_, _, children)) = entries.get(i)
    {
        let (in_sub, _) = level(
            sub_parent,
            1,
            r.translate(-origin.to_vec2()),
            children,
            hl1,
            None,
        );
        if hl1.is_some() {
            lit = in_sub;
        }
    }
    if let Some(item) = lit {
        // The key first: asking the context inside its data lock deadlocks.
        let key = lit_menu_item_key(ctx);
        ctx.data_mut(|d| d.insert_temp(key, item));
    }
}

/// At the end of a window's pass: the menu item a screen reader is to follow ([`mirror_for_screen_readers`]),
/// made the active descendant of what has the accessibility focus there (the focused control's
/// node, else the window's own), so the screen reader says it as if it had the focus (#328).
/// Without one, what has the keys in a part that keeps them itself (the main window's toolbar,
/// Categories tree and download list, [`winui::keys_with`], #1190).
pub fn tell_screen_readers(ctx: &egui::Context) {
    let key = lit_menu_item_key(ctx);
    let lit = ctx.data_mut(|d| {
        let item = d.get_temp::<egui::Id>(key);
        d.remove::<egui::Id>(key);
        item
    });
    let keys = winui::take_keys_with(ctx).filter(|item| ctx.has_accesskit_node(*item));
    let Some(item) = lit.or(keys) else {
        return;
    };
    // As egui names the focus in its tree update: the focused widget, if it has a node.
    let focus = ctx
        .memory(|m| m.focused())
        .filter(|f| ctx.has_accesskit_node(*f))
        .unwrap_or_else(egui::accesskit_root_id);
    ctx.accesskit_node_builder(focus, |n| n.set_active_descendant(item.accesskit_id()));
}

/// Keyboard cues on: the user reached for the keyboard (Alt, F10, a menu opened by keys), so
/// light mode underlines access letters from now on, the Windows rule (dark mode always does).
pub fn show_cues(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(cues_key(), true));
}

fn cues_key() -> egui::Id {
    egui::Id::unique("keyboard-cues")
}

/// Whether [`show_cues`] turned the keyboard cues on, whatever the look.
pub fn cues_shown(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(cues_key()).unwrap_or(false))
}

/// Whether access letters are underlined: always in dark mode, after [`show_cues`] in light.
/// Never on a phone (phone.rs): it has no Alt key, and the keys that turn them on elsewhere
/// (a menu opened from the keyboard, Tab) come from its keyboard's Enter and Back too. Alt+letter
/// still works with a keyboard.
pub fn cues(ctx: &egui::Context) -> bool {
    crate::theme::colors().access_keys_always || cues_shown(ctx)
}

/// The next item of `level` from `from` in direction `dir`, skipping separators (wraps).
fn step<C>(level: &[MenuEntry<C>], from: Option<usize>, dir: i32) -> Option<usize> {
    let n = level.len() as i32;
    if n == 0 {
        return None;
    }
    let mut i = match from {
        Some(f) if f < level.len() => f as i32,
        _ if dir > 0 => -1,
        _ => n,
    };
    for _ in 0..n {
        i = (i + dir).rem_euclid(n);
        if !matches!(level[i as usize], MenuEntry::Sep) {
            return Some(i as usize);
        }
    }
    None
}

fn entry_label<C>(e: &MenuEntry<C>) -> Option<(&'static str, bool)> {
    match e {
        MenuEntry::Item(l, _, en, _) | MenuEntry::Radio(l, _, en, _) | MenuEntry::Sub(l, en, _) => {
            Some((l, *en))
        }
        MenuEntry::Sep => None,
    }
}

/// The keys an open menu takes from `i` (without Ctrl or Command: those are shortcuts).
fn menu_keys(i: &egui::InputState) -> Vec<egui::Key> {
    i.events
        .iter()
        .filter_map(|e| match e {
            egui::Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } if !modifiers.command && !modifiers.ctrl => Some(*key),
            _ => None,
        })
        .collect()
}

/// Whether an open menu takes `e`: a key pressed without Ctrl or Command (those are shortcuts),
/// or the text a key types. egui-winit sends a typed letter as both, its key and its text: the
/// menu took the key, and the focused text box under it the text ("p" for Paste pasted and
/// typed "p").
fn menu_event(e: &egui::Event) -> bool {
    match e {
        egui::Event::Key {
            pressed: true,
            modifiers,
            ..
        } => !modifiers.command && !modifiers.ctrl,
        egui::Event::Text(_) => true,
        _ => false,
    }
}

/// Set by [`popup`] in each pass of `viewport` (the window it is drawn from) that ends with a
/// menu open: the next pass's keys are the menu's ([`MenuKeys`]).
fn menu_open_key(viewport: egui::ViewportId) -> egui::Id {
    egui::Id::unique(("menu-open", viewport))
}

/// The keys [`MenuKeys`] took for the open menu of `viewport` in this pass, for [`keyboard`].
fn menu_input_key(viewport: egui::ViewportId) -> egui::Id {
    egui::Id::unique(("menu-input", viewport))
}

/// While a menu is open the keyboard is the menu's, as in Windows: each pass's keys and typed
/// text are taken from the window's input as it comes in, before any control of the window
/// sees them, and handed to the menu ([`keyboard`]). The menu is drawn after the controls under
/// it (a text box's menu after the box): a focused box typed the letter that chose the item,
/// and its caret moved with the arrows that moved in the menu.
struct MenuKeys;

impl egui::Plugin for MenuKeys {
    fn debug_name(&self) -> &'static str {
        "mdm-menu-keys"
    }

    fn input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        let viewport = input.viewport_id;
        let open = ctx
            .data_mut(|d| d.remove_temp::<bool>(menu_open_key(viewport)))
            .unwrap_or(false);
        let taken: Vec<egui::Event> = if open {
            let (menu, rest) = std::mem::take(&mut input.events)
                .into_iter()
                .partition(menu_event);
            input.events = rest;
            menu
        } else {
            Vec::new()
        };
        ctx.data_mut(|d| {
            if taken.is_empty() {
                d.remove::<Vec<egui::Event>>(menu_input_key(viewport));
            } else {
                d.insert_temp(menu_input_key(viewport), taken);
            }
        });
    }
}

/// Whether a popup of `kind` has the whole keyboard while it is open, as Windows' menus do (the
/// menu bar's, a right-click menu): not an editable combo's drop list, whose box takes the typing
/// meanwhile, as in Windows ([`MenuKind::List`]).
fn takes_keyboard(kind: MenuKind) -> bool {
    kind != MenuKind::List
}

/// A key or a typed text, as an open menu reads them.
enum Press {
    Key(egui::Key),
    Text(String),
}

/// Keys for an open menu (pressed in the main window or in the menu's own windows): Up and Down
/// move the highlight (Home / End to the first / last), Right opens a submenu or the next menu, Left closes a submenu or opens
/// the previous menu, Enter or an item's underlined letter runs it, Escape closes a submenu.
/// `whole`: the menu has the whole keyboard (a menu: [`takes_keyboard`]); else it takes its keys
/// as the controls drawn before it leave them, the typed text left (an editable combo's list).
fn keyboard<C: Clone>(
    ctx: &egui::Context,
    entries: &[MenuEntry<C>],
    sub_key: egui::Id,
    whole: bool,
) -> Option<PopupResult<C>> {
    let kb_key = sub_key.with("kb");
    let mut keys: Vec<Press> = if whole {
        // Taken from this pass's input as it came in (MenuKeys), then any left in it (the pass
        // the menu opened in): no control under the menu sees them.
        let viewport = ctx.viewport_id();
        let mut events = ctx
            .data_mut(|d| d.remove_temp::<Vec<egui::Event>>(menu_input_key(viewport)))
            .unwrap_or_default();
        events.extend(ctx.input_mut(|i| {
            let (menu, rest) = std::mem::take(&mut i.events)
                .into_iter()
                .partition(menu_event);
            i.events = rest;
            menu
        }));
        events
            .into_iter()
            .filter_map(|e| match e {
                egui::Event::Key { key, .. } => Some(Press::Key(key)),
                egui::Event::Text(t) => Some(Press::Text(t)),
                _ => None,
            })
            .collect()
    } else {
        let keys = ctx.input(menu_keys);
        // The keys are the list's: the controls drawn after it don't take them too.
        ctx.input_mut(|i| {
            for k in &keys {
                i.consume_key(egui::Modifiers::NONE, *k);
            }
        });
        keys.into_iter().map(Press::Key).collect()
    };
    // The letter that opened this menu (this pass) is the menu's own: it must not also pick an
    // item of it — Alt+T opened Tareas and ran "Abrir archivo torrent...", Alt+A opened Archivo
    // and ran the Delete item's (#1190). The pass's keys are taken before the window's own code
    // runs (MenuKeys), so the app marks that letter where it opens the menu.
    if let Some(letter) = ctx
        .data_mut(|d| d.remove_temp::<(String, u64)>(egui::Id::unique("menu-opened-by-letter")))
        .filter(|(_, at)| *at == ctx.cumulative_pass_nr())
        .map(|(letter, _)| letter)
    {
        // egui-winit sends a typed letter as both, its key and its text, so both go.
        keys.retain(|press| !match press {
            Press::Key(k) => k.name().to_lowercase() == letter,
            Press::Text(t) => t.to_lowercase() == letter,
        });
    }
    // Pressed in the menu's own windows: popup_level noted them as those windows drew.
    keys.extend(
        ctx.data_mut(|d| d.remove_temp::<Vec<egui::Key>>(sub_key.with("window-keys")))
            .unwrap_or_default()
            .into_iter()
            .map(Press::Key),
    );
    let (mut hl0, mut hl1): (Option<usize>, Option<usize>) =
        ctx.data(|d| d.get_temp(kb_key)).unwrap_or_default();
    if hl0 == Some(usize::MAX) {
        hl0 = step(entries, None, 1);
        ctx.data_mut(|d| d.insert_temp(kb_key, (hl0, hl1)));
    }
    if keys.is_empty() {
        return None;
    }
    let mut open_sub = ctx.data(|d| d.get_temp::<usize>(sub_key));
    let mut out = None;
    // A letter's key ran an item (or opened a submenu): the text it typed, next, is the same
    // press, not another.
    let mut typed_by_key = false;
    for press in keys {
        let children: Option<&[MenuEntry<C>]> = open_sub.and_then(|i| match entries.get(i) {
            Some(MenuEntry::Sub(_, _, c)) => Some(c.as_slice()),
            _ => None,
        });
        let in_sub = children.is_some() && hl1.is_some();
        let level = if in_sub {
            children.unwrap_or(&[])
        } else {
            entries
        };
        let hl = if in_sub { hl1 } else { hl0 };
        // An item's letter: the key's name, or the text it typed, for a letter of another script
        // (Arabic's "&لصق", Russian's "&Вставить"): egui names that key by the Latin letter in
        // its place, which no item has.
        let letter_target = |letter: &str| {
            level.iter().position(|e| {
                entry_label(e).is_some_and(|(l, en)| {
                    en && access_key(crate::i18n::tc("menu", l)).is_some_and(|k| k == letter)
                })
            })
        };
        let key = match press {
            Press::Key(key) => key,
            Press::Text(t) => {
                if !std::mem::take(&mut typed_by_key)
                    && let Some(t) = letter_target(&t.to_lowercase())
                {
                    if in_sub {
                        hl1 = Some(t)
                    } else {
                        hl0 = Some(t)
                    }
                    out = run_target(level, t, in_sub, &mut open_sub, &mut hl1);
                    if out.is_some() {
                        break;
                    }
                }
                continue;
            }
        };
        typed_by_key = false;
        let mut target = None;
        match key {
            egui::Key::ArrowDown | egui::Key::ArrowUp => {
                let n = step(level, hl, if key == egui::Key::ArrowDown { 1 } else { -1 });
                if in_sub { hl1 = n } else { hl0 = n }
            }
            // Home / End: the first / last item, as Windows' menus have them.
            egui::Key::Home | egui::Key::End => {
                let n = step(level, None, if key == egui::Key::Home { 1 } else { -1 });
                if in_sub { hl1 = n } else { hl0 = n }
            }
            egui::Key::Escape if in_sub => {
                open_sub = None;
                hl1 = None;
            }
            egui::Key::Escape => out = Some(PopupResult::Dismissed),
            egui::Key::ArrowLeft if in_sub => {
                open_sub = None;
                hl1 = None;
            }
            egui::Key::ArrowRight => match hl.and_then(|h| level.get(h)) {
                Some(MenuEntry::Sub(_, true, c)) if !in_sub => {
                    open_sub = hl;
                    hl1 = step(c, None, 1);
                }
                _ => {}
            },
            egui::Key::Enter | egui::Key::Space => target = hl,
            other => {
                let name = other.name().to_lowercase();
                if name.chars().count() == 1 {
                    target = letter_target(&name);
                    typed_by_key = target.is_some();
                }
            }
        }
        if let Some(t) = target {
            if in_sub {
                hl1 = Some(t)
            } else {
                hl0 = Some(t)
            }
            out = run_target(level, t, in_sub, &mut open_sub, &mut hl1);
        }
        if out.is_some() {
            break;
        }
    }
    ctx.data_mut(|d| {
        d.insert_temp(kb_key, (hl0, hl1));
        match open_sub {
            Some(i) => {
                d.insert_temp(sub_key, i);
            }
            None => {
                d.remove::<usize>(sub_key);
            }
        }
    });
    out
}

/// Enter or an item's letter on item `t` of `level`: an item runs, a submenu opens (its first
/// item highlighted).
fn run_target<C: Clone>(
    level: &[MenuEntry<C>],
    t: usize,
    in_sub: bool,
    open_sub: &mut Option<usize>,
    hl1: &mut Option<usize>,
) -> Option<PopupResult<C>> {
    match level.get(t) {
        Some(MenuEntry::Item(_, c, true, _) | MenuEntry::Radio(_, c, true, _)) => {
            Some(PopupResult::Chosen(c.clone()))
        }
        Some(MenuEntry::Sub(_, true, c)) if !in_sub => {
            *open_sub = Some(t);
            *hl1 = step(c, None, 1);
            None
        }
        _ => None,
    }
}

/// What a popup menu is: how its window says so to the window system (X11's window types) and,
/// on X11, whether it shares its window with others ([`menu_viewport`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MenuKind {
    /// A menu of the menu bar, and its submenus.
    Bar,
    /// A context menu: a right click, the Menu key, a toolbar button's drop-down.
    Context,
    /// A drop-down list's choices: a combo box's, a text box's history.
    List,
}

/// Show a popup menu with its top-left at `pos` (main-window client coordinates, on screen) —
/// its top-right in a right-to-left interface, where menus open to the left.
///
/// Like a Win32 menu, each level is its own borderless top-level window (an immediate egui
/// viewport): it can extend past the main window, flips to stay on the monitor, never takes
/// activation (so Escape still reaches the main window), and clicks on it never reach the
/// widgets underneath. Call every frame while open, from the main window's `ui`.
pub fn popup<C: Clone>(
    ctx: &egui::Context,
    kind: MenuKind,
    id: &str,
    pos: Pos2,
    entries: &[MenuEntry<C>],
    hint: &dyn Fn(&C) -> Option<&'static str>,
) -> PopupResult<C> {
    popup_with(ctx, kind, id, pos, entries, hint, &|_| None)
}

/// Like [`popup`] for a drop-down list whose choices start with a 16-point icon (#2008:
/// categories, queues, browsers): `icon` gives an entry's, `None` for one without. The icons go
/// in a column of their own after the check column (the chosen item's bullet stays), the labels
/// after them.
pub fn popup_icons<C: Clone>(
    ctx: &egui::Context,
    kind: MenuKind,
    id: &str,
    pos: Pos2,
    entries: &[MenuEntry<C>],
    icon: &dyn Fn(&C) -> Option<winui::ItemIcon>,
) -> PopupResult<C> {
    popup_all(ctx, kind, id, pos, entries, &|_| None, &|_| None, icon)
}

/// Like [`popup`], with `font` choosing the font an entry's label is drawn and measured in
/// (`None`: the menu's own font). View → Font's "System font" is drawn in the computer's own
/// font even while another one is chosen, so it can always be read and clicked (#1489).
pub fn popup_with<C: Clone>(
    ctx: &egui::Context,
    kind: MenuKind,
    id: &str,
    pos: Pos2,
    entries: &[MenuEntry<C>],
    hint: &dyn Fn(&C) -> Option<&'static str>,
    font: &dyn Fn(&C) -> Option<egui::FontId>,
) -> PopupResult<C> {
    popup_all(ctx, kind, id, pos, entries, hint, font, &|_| None)
}

/// [`popup_with`] and [`popup_icons`] in one: a shortcut hint, a font and an icon per entry.
#[allow(clippy::too_many_arguments)]
fn popup_all<C: Clone>(
    ctx: &egui::Context,
    kind: MenuKind,
    id: &str,
    pos: Pos2,
    entries: &[MenuEntry<C>],
    hint: &dyn Fn(&C) -> Option<&'static str>,
    font: &dyn Fn(&C) -> Option<egui::FontId>,
    icon: &dyn Fn(&C) -> Option<winui::ItemIcon>,
) -> PopupResult<C> {
    let sub_key = egui::Id::unique(("popup-sub", id));
    // The menu windows drawn this pass, kept fresh each pass for [`hide_menu_windows`]: only
    // windows that are still there are ever hidden by it.
    ctx.data_mut(|d| d.remove::<Vec<egui::ViewportId>>(menu_windows_key()));
    // The control that has the keys while the menu is open (a drop-down list, a text box): the
    // menu's windows never take them, so Escape reached its window, and egui let them go there
    // (Escape drops the focus). Escape closing the menu gives them back.
    let opener = sub_key.with("opener");
    let focused_now = ctx.memory(|m| m.focused());
    if let Some(f) = focused_now {
        ctx.data_mut(|d| d.insert_temp(opener, f));
    }
    let give_back = |ctx: &egui::Context| {
        let had = ctx.data_mut(|d| {
            let had = d.get_temp::<egui::Id>(opener);
            d.remove::<egui::Id>(opener);
            had
        });
        if let Some(had) = had
            && focused_now.is_none()
            && ctx.input(|i| i.key_pressed(egui::Key::Escape))
        {
            ctx.memory_mut(|m| m.request_focus(had));
        }
    };
    if let Some(r) = keyboard(ctx, entries, sub_key, takes_keyboard(kind)) {
        ctx.data_mut(|d| {
            d.remove::<usize>(sub_key);
            d.remove::<(Option<usize>, Option<usize>)>(sub_key.with("kb"));
        });
        give_back(ctx);
        return r;
    }
    let origin = ctx
        .input(|i| i.viewport().inner_rect)
        .map_or(Pos2::ZERO, |r| r.min);
    let mut result = None;
    // Set by the menu's windows as they draw (popup_level) when one of them has the focus.
    let window_focus = sub_key.with("window-focus");
    ctx.data_mut(|d| d.insert_temp(window_focus, false));
    popup_level(
        ctx,
        kind,
        id,
        origin + pos.to_vec2(),
        None,
        entries,
        sub_key,
        &mut result,
        0,
        hint,
        font,
        icon,
    );
    mirror_for_screen_readers(
        ctx,
        id,
        origin,
        origin + pos.to_vec2(),
        entries,
        sub_key,
        hint,
        icon,
    );
    if let Some(c) = result {
        ctx.data_mut(|d| {
            d.remove::<usize>(sub_key);
            d.remove::<(Option<usize>, Option<usize>)>(sub_key.with("kb"));
        });
        give_back(ctx);
        return PopupResult::Chosen(c);
    }
    // The menus are other windows: any press that reaches the main window, Escape, or the
    // app losing focus closes them (as Win32 menus do) — except on the frame the menu opened,
    // whose press may be the very click that opened it.
    let pass = ctx.cumulative_pass_nr();
    let shown = sub_key.with("shown");
    // Focus in the menu's own windows is still ours: on macOS and Linux a click in a menu window
    // gives that window the focus, and must not count as clicking away.
    let focused = ctx.input(|i| i.viewport().focused) == Some(true)
        || ctx.data(|d| d.get_temp::<bool>(window_focus).unwrap_or(false));
    let elsewhere = !focused && another_program_in_front();
    // (first pass, last pass, the focus): focus is only *lost* if it was had, and then at once
    // when another program has it, else when no window of ours gets it back within FOCUS_GRACE
    // (#250).
    let now = ctx.input(|i| i.time);
    let (first, verdict) = ctx.data_mut(|d| {
        let (first, last, seen) = d.get_temp::<(u64, u64, MenuFocus)>(shown).unwrap_or((
            pass,
            pass,
            MenuFocus::default(),
        ));
        let (first, mut seen) = if last + 1 < pass {
            (pass, MenuFocus::default())
        } else {
            (first, seen)
        };
        let verdict = seen.pass(focused, elsewhere, now);
        d.insert_temp(shown, (first, pass, seen));
        (first == pass, verdict)
    });
    if let FocusVerdict::Away { wait } = verdict {
        // No event may come to look again (the pointer resting on the menu).
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait));
    }
    let lost_focus = verdict == FocusVerdict::Left;
    let pressed_away = ctx.input(|i| i.pointer.any_pressed());
    if !first && (lost_focus || ctx.input(|i| i.key_pressed(egui::Key::Escape)) || pressed_away) {
        // Closed by a press: where it was, so the control that opened it doesn't take that
        // press's click (on release) as opening it again (winui::opener_click). Read before
        // the data lock (asking the context inside it deadlocks).
        let press = ctx.input(|i| i.pointer.press_origin().filter(|_| i.pointer.any_pressed()));
        let dismissed = dismissed_at_key(ctx);
        ctx.data_mut(|d| {
            d.remove::<usize>(sub_key);
            d.remove::<(Option<usize>, Option<usize>)>(sub_key.with("kb"));
            if let Some(at) = press {
                d.insert_temp(dismissed, at);
            }
        });
        give_back(ctx);
        return PopupResult::Dismissed;
    }
    if takes_keyboard(kind) {
        // Still open: the next pass's keys are the menu's (MenuKeys; added once, a second
        // plugin of a type is ignored).
        let viewport = ctx.viewport_id();
        ctx.data_mut(|d| d.insert_temp(menu_open_key(viewport), true));
        ctx.add_plugin(MenuKeys);
    }
    PopupResult::Open
}

/// How long the focus may be away from every window of ours before an open menu counts as left,
/// when the system doesn't say that another program has it ([`another_program_in_front`]).
/// On Linux a window manager may give a menu's window the focus (KWin, sway, and GNOME under
/// Wayland give it to a submenu's as it opens). When that submenu closes (the pointer back on
/// another item of its parent), its window passes the focus on, and for a frame or more no
/// window of ours has it: counted as the app losing the focus, it closed the whole menu (#250).
const FOCUS_GRACE: f64 = 0.4;

/// Whether the system says another program's window is in front now: the click that took the
/// focus away landed outside MDM (the desktop, the taskbar, another program's window), and an
/// open menu closes on this pass, as Win32's own menus do. Waiting FOCUS_GRACE for it kept a
/// menu on the screen 0.4 s after such a click (#859): a menu's window never takes the focus on
/// Windows (WS_EX_NOACTIVATE), so there the grace only ever delayed the close. On Linux the
/// window manager's active window is asked in popup() itself, whether or not the focus still
/// says ours (XWayland can leave it with MDM); on macOS nothing knows whose window has it, so
/// FOCUS_GRACE decides there, as before. On Windows: the foreground window.
fn another_program_in_front() -> bool {
    crate::win32::foreground_is_another_program()
}

/// Whether an open menu still has the focus: the main window's or one of the menu's windows'.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct MenuFocus {
    /// One of ours has had the focus since the menu opened.
    had: bool,
    /// Since when none of ours has had it (the app's clock, in seconds).
    away_since: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum FocusVerdict {
    /// Ours, or never had (a menu opened while another app was in front).
    Here,
    /// Gone for less than FOCUS_GRACE: look again in `wait` seconds.
    Away { wait: f64 },
    /// Gone for FOCUS_GRACE: another app has it, the menu closes.
    Left,
}

impl MenuFocus {
    /// After a pass at `now`: `focused` is whether one of our windows had the focus in it, and
    /// `elsewhere` whether the system said another program has it.
    fn pass(&mut self, focused: bool, elsewhere: bool, now: f64) -> FocusVerdict {
        // Another program's window is in front: no window of ours is about to take the focus
        // back (#859). Asked before `focused`, which an X11 window can keep saying while the
        // user is in another program (XWayland leaves the input focus with it); a menu opened
        // while another program was in front is left alone.
        if elsewhere && self.had {
            return FocusVerdict::Left;
        }
        if focused {
            self.had = true;
            self.away_since = None;
            return FocusVerdict::Here;
        }
        if !self.had {
            return FocusVerdict::Here;
        }
        let since = *self.away_since.get_or_insert(now);
        let away = now - since;
        if away >= FOCUS_GRACE {
            FocusVerdict::Left
        } else {
            FocusVerdict::Away {
                wait: FOCUS_GRACE - away,
            }
        }
    }
}

/// Where the last press that closed a popup went down, in this window.
pub fn dismissed_at_key(ctx: &egui::Context) -> egui::Id {
    egui::Id::unique(("popup-dismissed-at", ctx.viewport_id()))
}

/// Open a menu from the keyboard with item `i` highlighted (a drop-down list on its choice).
pub fn start_at(ctx: &egui::Context, id: &str, i: usize) {
    show_cues(ctx);
    let kb = egui::Id::unique(("popup-sub", id)).with("kb");
    ctx.data_mut(|d| d.insert_temp::<(Option<usize>, Option<usize>)>(kb, (Some(i), None)));
}

/// Open a menu with its entry `i`'s submenu open and the submenu's first entry highlighted, as
/// the keyboard leaves it (`/show menu:torrent`, for screenshots).
pub fn open_sub_at(ctx: &egui::Context, id: &str, i: usize) {
    show_cues(ctx);
    let sub_key = egui::Id::unique(("popup-sub", id));
    ctx.data_mut(|d| {
        d.insert_temp(sub_key, i);
        d.insert_temp::<(Option<usize>, Option<usize>)>(sub_key.with("kb"), (Some(i), Some(0)));
    });
}

/// A menu label's width as Win32 sizes menus: GDI's whole-pixel width (egui's advances differ
/// by up to a pixel either way: IDM's menus are 236, 291 wide where egui gives 237, 290), or the
/// width it is drawn at when that is wider by more (a script drawn in a fallback font, such as
/// Japanese).
fn menu_width(p: &egui::Painter, label: &str, font: Option<egui::FontId>) -> f32 {
    let drawn = text_width_font(p, font.unwrap_or_else(winui::segoe), label).ceil();
    {
        let gdi = crate::win32::menu_text_width(label) as f32;
        if drawn > gdi + 1.0 { drawn } else { gdi }
    }
}

/// Size of a menu window: the check column (38), the widest label, then 30 to the edge (48 when an
/// item opens a submenu: its arrow), slots of 22 (separators 9), 3 px top and bottom. Fitted to
/// its texts, so they don't float in a wide window.
fn menu_size<C>(
    ctx: &egui::Context,
    entries: &[MenuEntry<C>],
    hint: &dyn Fn(&C) -> Option<&'static str>,
    font: &dyn Fn(&C) -> Option<egui::FontId>,
    icon: &dyn Fn(&C) -> Option<winui::ItemIcon>,
) -> egui::Vec2 {
    let painter = ctx.layer_painter(egui::LayerId::background());
    let widest = entries
        .iter()
        .filter_map(|e| match e {
            MenuEntry::Item(l, c, ..) | MenuEntry::Radio(l, c, ..) => Some(match hint(c) {
                Some(k) => {
                    menu_width(
                        &painter,
                        without_shortcut(&plain(crate::i18n::tc("menu", l)).0),
                        font(c),
                    ) + 28.0
                        + text_width_font(&painter, winui::segoe(), &key_label(k)).ceil()
                }
                None => menu_width(&painter, &plain(crate::i18n::tc("menu", l)).0, font(c)),
            }),
            // View → Font's own entry is drawn in the system font (#1489), so measure it in that
            // font too: a narrow chosen font would otherwise leave View a little too narrow for
            // "Schriftart" on Linux and macOS.
            MenuEntry::Sub(l, ..) => {
                let font = if *l == "&Font" {
                    Some(winui::system_font())
                } else {
                    None
                };
                Some(menu_width(
                    &painter,
                    &plain(crate::i18n::tc("menu", l)).0,
                    font,
                ))
            }
            MenuEntry::Sep => None,
        })
        .fold(0.0, f32::max);
    let h: f32 = entries
        .iter()
        .map(|e| {
            if matches!(e, MenuEntry::Sep) {
                SEP
            } else {
                SLOT
            }
        })
        .sum();
    let has_sub = entries.iter().any(|e| matches!(e, MenuEntry::Sub(..)));
    let icons = if has_icons(entries, icon) {
        ICON_COLUMN
    } else {
        0.0
    };
    vec2(
        38.0 + icons + widest + if has_sub { 48.0 } else { 30.0 },
        h + 6.0,
    )
}

/// The room a drop-down list's icons take before its labels (#2008): the 16-point icon and a gap
/// of 6, as a list row's file-type icon has before its name.
const ICON_COLUMN: f32 = 22.0;

/// Whether any of `entries` (one level) has an icon.
fn has_icons<C>(entries: &[MenuEntry<C>], icon: &dyn Fn(&C) -> Option<winui::ItemIcon>) -> bool {
    entries.iter().any(|e| match e {
        MenuEntry::Item(_, c, ..) | MenuEntry::Radio(_, c, ..) => icon(c).is_some(),
        _ => false,
    })
}

/// How a borderless window of ours looks and takes the pointer ([`style_popup`]).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum PopupLook {
    /// A menu: never activated (the main window keeps the focus), small rounded corners and
    /// the menu's border, no open animation.
    Menu,
    /// A small floating window (the drop target): activated as any window, rounded corners.
    Floating,
}

/// The builder of every borderless window of ours (a menu, the drop target): no title bar, not
/// resizable, no taskbar button, always on top. On Windows it is created hidden: its first pass
/// makes it a plain popup ([`style_popup`]) and [`show_popup`] shows it then.
pub fn popup_viewport(title: &str) -> egui::ViewportBuilder {
    crate::window_builder()
        .with_title(crate::i18n::os_text(title))
        .with_decorations(false)
        .with_resizable(false)
        .with_taskbar(false)
        .with_always_on_top()
        // Hidden until styled, then shown (show_popup).
        .with_visible(!true)
}

/// Call first in the pass of a borderless window titled `title` (made with [`popup_viewport`]),
/// before anything is drawn in it. On Windows it becomes a plain popup window, its client the
/// whole window (win32::popup_window): winit's borderless windows keep a caption style, which
/// on a Windows 11 Insider build (22635) put a black band a title bar tall across the top of
/// every menu and of the drop target, their picture moved down by as much (#208). Styled in
/// the window's own pass: its frame changes, and a picture drawn before that was lost with the
/// old frame (black until something made it draw again). True on the pass that styled it: show
/// it then ([`show_popup`]). Elsewhere nothing to do (false).
pub fn style_popup(title: &str, look: PopupLook) -> bool {
    {
        use crate::win32::Popup;
        let kind = match look {
            PopupLook::Menu => Popup::Menu {
                border: u32::from_le_bytes([
                    POPUP_BORDER().r(),
                    POPUP_BORDER().g(),
                    POPUP_BORDER().b(),
                    0,
                ]),
            },
            PopupLook::Floating => Popup::Floating,
        };
        crate::win32::popup_window(title, kind)
    }
}

/// The frame of a small floating window of ours ([`PopupLook::Floating`]: the drop target, the
/// tray icon's panel, #1365), filling `rect`: the window's fill and the floating windows' edge
/// (the palette's `drop_edge`, named for the first of them), one look for all of them; `over`,
/// something dragged over it (the drop target), the shared highlight and the accent instead.
pub fn floating_frame(p: &egui::Painter, rect: Rect, over: bool) {
    let (fill, edge) = if over {
        (
            winui::highlight_fill(winui::State::Hot, crate::theme::colors()).unwrap_or(winui::BG()),
            winui::accent(),
        )
    } else {
        (winui::BG(), crate::theme::colors().drop_edge)
    };
    p.rect_filled(rect, 0.0, fill);
    p.rect_stroke(
        rect,
        0.0,
        egui::Stroke::new(1.0, edge),
        egui::StrokeKind::Inside,
    );
}

/// Show the borderless window `vid` [`style_popup`] just styled (from its parent's pass).
pub fn show_popup(ctx: &egui::Context, vid: egui::ViewportId) {
    ctx.send_viewport_cmd_to(vid, egui::ViewportCommand::Visible(true));
    // The command is carried out on the window's next frame: a menu opened from the keyboard
    // (Shift+F10, the Menu key) or a screen reader moves no pointer to bring one, and stayed
    // hidden (#113).
    ctx.request_repaint_of(vid);
    ctx.request_repaint();
}

/// The menu windows drawn in the last pass ([`popup_level`]), for [`hide_menu_windows`].
fn menu_windows_key() -> egui::Id {
    egui::Id::unique("menu-windows-drawn")
}

/// Hide every open menu's window now, without a pass: the main window hid or minimized (app.rs),
/// so no pass will draw a menu again and its windows would stay on the screen (always on top,
/// windows of their own). The caller clears the menus' state; the windows are closed for good by
/// the first frame that no longer draws them. Shown again by [`show_popup`] when a menu opens.
pub fn hide_menu_windows(ctx: &egui::Context) {
    let windows = ctx
        .data_mut(|d| d.remove_temp::<Vec<egui::ViewportId>>(menu_windows_key()))
        .unwrap_or_default();
    for vid in windows {
        ctx.send_viewport_cmd_to(vid, egui::ViewportCommand::Visible(false));
    }
}

/// Place a menu of `size` at screen point `at`, flipped to stay inside the monitor's work area:
/// up (or left) of the point, or for a submenu (`parent`: the parent menu's screen rect) to the
/// parent's left side. In a right-to-left interface `at` is the menu's top-right: it opens to
/// the left, and flips to the right (a submenu to the parent's right side). All in points: the
/// work area too (it was taken in pixels, which differ at a display or interface scale other
/// than 100 %, #262).
fn place_menu(ctx: &egui::Context, at: Pos2, size: egui::Vec2, parent: Option<Rect>) -> Pos2 {
    // An off-screen test copy (MDM_OFFSCREEN) keeps its menus beside its window, off the
    // screens too (scale::work_area has none there): the nearest monitor's work area brought
    // them onto the screen, over the user's work.
    if let Some(area) = crate::scale::work_area(ctx, at) {
        let (l, t, r, b) = (area.min.x, area.min.y, area.max.x, area.max.y);
        let mut p = at;
        if crate::i18n::rtl() {
            p.x = at.x - size.x;
            if p.x < l {
                p.x = match parent {
                    Some(pr) => pr.right() - 4.0,
                    None => at.x,
                };
            }
        } else if p.x + size.x > r {
            p.x = match parent {
                Some(pr) => pr.left() - size.x + 4.0,
                None => at.x - size.x,
            };
        }
        if p.y + size.y > b {
            p.y = match parent {
                Some(_) => b - size.y,
                None => at.y - size.y,
            };
        }
        if crate::i18n::rtl() {
            p.x = p.x.min(r - size.x);
        }
        return pos2(p.x.max(l), p.y.max(t));
    }
    let _ = parent;
    if crate::i18n::rtl() {
        return pos2(at.x - size.x, at.y);
    }
    at
}

/// Whether the menu bar's menus share one window per level ([`menu_viewport`]): on X11 and
/// XWayland, where MDM places its menus itself.
fn bar_shares_window() -> bool {
    // Windows and macOS: one window per menu, as before. Native Wayland (MDM_WAYLAND=1) too: a
    // program can't move its windows there (winit 0.30 has no popup windows on Wayland), so a
    // shared window would stay where the first menu opened.
    false
}

/// The window menu `id`'s level `depth` is drawn in. With `bar_shared` (X11: [`bar_shares_window`])
/// every menu of the bar is drawn in one window per level, moved and resized as the pointer or
/// the arrow keys go from title to title, as a submenu's window already is from item to item.
/// A window of its own for each menu was mapped and unmapped at every switch, and a compositor
/// that animates new windows (Hyprland, picom with fading) faded each one in, and the last one
/// out, every time (#277). Other menus: a window of their own, as before.
fn menu_viewport(kind: MenuKind, id: &str, depth: usize, bar_shared: bool) -> egui::ViewportId {
    let key = if bar_shared && kind == MenuKind::Bar {
        "menu-bar"
    } else {
        id
    };
    egui::ViewportId::from_hash_of(("menu", key, depth))
}

/// The entry under `p` in a menu drawn at `o`, `w` wide: its index, none on a separator or the
/// padding (the slots as `popup_level` lays them out).
fn item_at<C>(entries: &[MenuEntry<C>], o: Pos2, w: f32, p: Pos2) -> Option<usize> {
    let mut y = o.y + 3.0;
    for (i, e) in entries.iter().enumerate() {
        if matches!(e, MenuEntry::Sep) {
            y += SEP;
            continue;
        }
        let slot = Rect::from_min_max(pos2(o.x + 6.0, y), pos2(o.x + w - 6.0, y + SLOT));
        if slot.contains(p) {
            return Some(i);
        }
        y += SLOT;
    }
    None
}

/// Whether the pointer at `p`, having left an open submenu's entry at `from`, is on its way into
/// the submenu at `sub` (#579): inside the triangle from `from` to the submenu's near edge, with
/// a pixel's slack. A pointer going up or down the menu instead is not.
fn heading_into(from: Pos2, p: Pos2, sub: Rect) -> bool {
    let near = if sub.center().x >= from.x {
        sub.left()
    } else {
        sub.right()
    };
    let (a, b, c) = (from, pos2(near, sub.top()), pos2(near, sub.bottom()));
    let side = |p1: Pos2, p2: Pos2| (p2.x - p1.x) * (p.y - p1.y) - (p2.y - p1.y) * (p.x - p1.x);
    let (d1, d2, d3) = (side(a, b), side(b, c), side(c, a));
    let slack = 1.0 * (b - a).length().max(1.0);
    let neg = d1 < -slack || d2 < -slack || d3 < -slack;
    let pos = d1 > slack || d2 > slack || d3 > slack;
    !(neg && pos)
}

/// The name a menu's window announces for a screen reader (#1407): a bar menu's own title
/// ("Tasks"); a context menu or a drop-down's list has none, like a native menu's window.
/// `id` is the caller's ("menu-{i}" for the bar's menus, from `open_menu`).
fn menu_frame_name(kind: MenuKind, id: &str) -> Option<String> {
    if kind != MenuKind::Bar {
        return None;
    }
    let i: usize = id.strip_prefix("menu-")?.parse().ok()?;
    let title = crate::i18n::tc("menubar", MENUS.get(i)?.0);
    Some(plain(title).0)
}

#[allow(clippy::too_many_arguments)]
fn popup_level<C: Clone>(
    ctx: &egui::Context,
    kind: MenuKind,
    id: &str,
    at: Pos2,
    parent: Option<Rect>,
    entries: &[MenuEntry<C>],
    sub_key: egui::Id,
    result: &mut Option<C>,
    depth: usize,
    hint: &dyn Fn(&C) -> Option<&'static str>,
    font: &dyn Fn(&C) -> Option<egui::FontId>,
    icon: &dyn Fn(&C) -> Option<winui::ItemIcon>,
) {
    // A system dialog waits for this window to close (winui::start_pick, #615).
    winui::menu_drawn(ctx);
    // A list whose choices have icons: a column for them after the check column (#2008).
    let label_x = if has_icons(entries, icon) {
        38.0 + ICON_COLUMN
    } else {
        38.0
    };
    let size = menu_size(ctx, entries, hint, font, icon);
    let kb_key = sub_key.with("kb");
    let kb: Option<usize> = ctx
        .data(|d| d.get_temp::<(Option<usize>, Option<usize>)>(kb_key))
        .and_then(|(a, b)| if depth == 0 { a } else { b });
    let screen = Rect::from_min_size(place_menu(ctx, at, size, parent), size);
    // Where this level is, this pass: on a phone the menus are in the window, and a press on
    // them isn't one away from them (`popup`).
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| d.insert_temp(sub_key.with(("level-rect", depth)), (screen, pass)));
    if depth == 1 {
        // Where the submenu is, for its menu's next pass (`heading_into`, #579).
        ctx.data_mut(|d| d.insert_temp(sub_key.with("sub-rect"), screen));
    }
    let title = format!("misterdownloadmanager menu {depth}"); // not translated: an id
    let builder = popup_viewport(&title)
        .with_active(false)
        .with_position(screen.min)
        .with_inner_size(size);
    let open_sub = if depth == 0 {
        ctx.data(|d| d.get_temp::<usize>(sub_key))
    } else {
        None
    };
    // (index, slot top) of the submenu to show beside this menu.
    let mut sub_at: Option<(usize, f32)> = None;
    let vid = menu_viewport(kind, id, depth, bar_shares_window());
    let parent_vid = ctx.viewport_id();
    // Remembered for hide_menu_windows: the window this level is drawn in, this pass.
    ctx.data_mut(|d| {
        let list = d.get_temp_mut_or_default::<Vec<egui::ViewportId>>(menu_windows_key());
        if !list.contains(&vid) {
            list.push(vid);
        }
    });
    // Set when this pass made the new (hidden) window a menu window: shown below. (Elsewhere a
    // menu's window is created visible.)
    let mut styled = false;
    // A phone (phone.rs): the menu in the window, over everything, where it was placed (egui
    // places a window of its own itself, and frames it); not a window of the system's.
    let mut draw = |ui: &mut Ui| {
        // Made a menu window in its own pass, before anything is drawn in it (style_popup).
        styled = style_popup(&title, PopupLook::Menu);
        // The window's name is the menu's, not the window's internal id (#1407).
        if let Some(name) = menu_frame_name(kind, id) {
            crate::winui::name_window(ui, &name);
        }
        // What happens in this window, for popup() and keyboard(), which run in the parent's
        // pass: they must not ask egui about a menu window by its id, which creates one when it
        // isn't open (a submenu, mostly): an untitled copy of the main window, opened and closed
        // every frame (issues #4 and #5: fading windows; on a full-screen Mac, a new space).
        let (focused, keys) = ui.input(|i| (i.viewport().focused == Some(true), menu_keys(i)));
        ui.ctx().data_mut(|d| {
            if focused {
                d.insert_temp(sub_key.with("window-focus"), true);
            }
            if !keys.is_empty() {
                d.get_temp_mut_or_default::<Vec<egui::Key>>(sub_key.with("window-keys"))
                    .extend(keys.iter().copied());
            }
        });
        if !keys.is_empty() {
            // keyboard() takes them on the parent's next pass.
            ui.ctx().request_repaint_of(parent_vid);
        }
        let w = size.x;
        let painter = ui.painter().clone();
        let o = ui.max_rect().min;
        // Where the items are, for the tests that point at them.
        #[cfg(test)]
        ui.ctx()
            .data_mut(|d| d.insert_temp(sub_key.with(("origin", depth)), o));
        // Right to left: text right-aligned, check marks and bullets on the right, the submenu
        // arrow on the left pointing left.
        let _surface = winui::Surface::enter(o.x, o.x + w);
        let rtl = winui::rtl();
        // Body; Windows 11 rounds the window and draws the border and shadow (style_popup).
        fill(
            &painter,
            o.x,
            o.y,
            o.x + w - 1.0,
            o.y + size.y - 1.0,
            POPUP_BG(),
        );
        // Where the pointer is, or was on this pass: a tap on a touch screen ends with the pointer
        // gone (egui-winit lets go of it as the finger lifts, so nothing stays lit), in the very
        // pass that releases it, where the hover position is none and no item was chosen (#733).
        let pointer = ui.input(|i| i.pointer.hover_pos().or(i.pointer.interact_pos()));
        // The item under the pointer (none on a separator or the padding): one item is lit at a
        // time, so an open submenu's entry gives up its light to it (#579).
        let under = pointer.and_then(|p| item_at(entries, o, w, p));
        // An open submenu stays open while the pointer is on another item only as long as it
        // heads into the submenu (#579): from where it left the submenu's entry, inside the
        // triangle to the submenu's near edge. Its screen rect, from the pass that drew it, in
        // this window's points.
        let anchor_key = sub_key.with("anchor");
        let sub_rect = (depth == 0)
            .then(|| {
                ui.ctx()
                    .data(|d| d.get_temp::<Rect>(sub_key.with("sub-rect")))
            })
            .flatten()
            .map(|r| r.translate(o.to_vec2() - screen.min.to_vec2()));
        let clicked = ui.input(|i| i.pointer.primary_released());
        // The pointer moving over an item takes the highlight from the keyboard.
        let moving = ui.input(|i| i.pointer.is_moving());
        // For screen readers and UI Automation (#113): the window is a menu, its entries its
        // items (made in a child whose accessibility parent is the menu); invoking one chooses
        // it, as a click does.
        let menu_node = ui.interact(
            Rect::from_min_size(o, size),
            egui::Id::unique(("menu-node", id, depth)),
            egui::Sense::hover(),
        );
        winui::expose(&menu_node, egui::Role::Menu, "", true, None);
        let items_ui = ui.new_child(egui::UiBuilder::new().accessibility_parent(menu_node.id));
        let mut y = o.y + 3.0;
        for (i, e) in entries.iter().enumerate() {
            if matches!(e, MenuEntry::Sep) {
                winui::fill_l(
                    &painter,
                    o.x + 9.0,
                    y + 4.0,
                    o.x + w - 10.0,
                    y + 4.0,
                    POPUP_SEP(),
                );
                y += SEP;
                continue;
            }
            let (label, enabled, checked) = match e {
                MenuEntry::Item(l, _, en, ch) | MenuEntry::Radio(l, _, en, ch) => (*l, *en, *ch),
                MenuEntry::Sub(l, en, _) => (*l, *en, false),
                MenuEntry::Sep => unreachable!(),
            };
            let slot = Rect::from_min_max(pos2(o.x + 6.0, y), pos2(o.x + w - 6.0, y + SLOT));
            let hovered = pointer.is_some_and(|p| slot.contains(p));
            if hovered && moving && kb.is_some() && kb != Some(i) {
                ui.ctx().data_mut(|d| {
                    let (a, b) = d
                        .get_temp::<(Option<usize>, Option<usize>)>(kb_key)
                        .unwrap_or_default();
                    d.insert_temp(
                        kb_key,
                        if depth == 0 {
                            (Some(i), b)
                        } else {
                            (a, Some(i))
                        },
                    );
                });
            }
            let lit = match kb {
                Some(k) => k == i,
                None => hovered,
            };
            // An open submenu's entry stays lit while the pointer is on it, in the submenu or
            // off this menu; not while it is on another item, which is the lit one then (#579).
            let opened = open_sub == Some(i) && under.is_none_or(|u| u == i);
            if lit || opened {
                painter.rect_filled(
                    slot,
                    crate::theme::metrics().menu_item_radius,
                    POPUP_HOVER(),
                );
            } else {
                // Spec: an item's normal background is one level lighter than the padding.
                fill(
                    &painter,
                    slot.left(),
                    y,
                    slot.right() - 1.0,
                    y + SLOT - 1.0,
                    POPUP_ITEM(),
                );
            }
            let color = if enabled {
                TEXT()
            } else {
                TEXT_DISABLED_MENU()
            };
            // Bullets, check marks and arrows (light mode: dark cores, not pure black).
            let glyph = if enabled {
                GLYPH()
            } else {
                TEXT_DISABLED_MENU()
            };
            let (t, mn) = plain(crate::i18n::tc("menu", label));
            let keys = match e {
                MenuEntry::Item(_, c, ..) | MenuEntry::Radio(_, c, ..) => hint(c),
                _ => None,
            };
            // Its shortcut is said with its name ("Add new download Ctrl+N"), spelled as the menu
            // draws it in its own column (#1190). Only an item that has a shortcut drops it from
            // the text drawn: a translation without one may end in its own access letter
            // ("Tell a friend (&F)"), which cutting would take away with the underline it needs.
            let t_visual: &str = if keys.is_some() {
                without_shortcut(&t)
            } else {
                &t
            };
            let t_accessibility = match keys {
                Some(keys) => format!("{} {}", t_visual, key_label(keys)),
                None => t.clone(),
            };
            // The entry's node: a menu item (a check or radio item when it is one), its name,
            // whether it can be used, and for a submenu that it opens one.
            let item = items_ui.interact(
                slot,
                egui::Id::unique(("menu-item", id, depth, i)),
                winui::pointer_only(),
            );
            let (role, on) = match e {
                MenuEntry::Radio(..) => (egui::Role::MenuItemRadio, Some(checked)),
                MenuEntry::Item(..) if checked => (egui::Role::MenuItemCheckBox, Some(true)),
                _ => (egui::Role::MenuItem, None),
            };
            winui::expose(&item, role, &t_accessibility, enabled, on);
            if let MenuEntry::Sub(..) = e {
                let open = open_sub == Some(i);
                ui.ctx().accesskit_node_builder(item.id, |n| {
                    n.set_has_popup(egui::accesskit::HasPopup::Menu);
                    n.set_expanded(open);
                });
            }
            // Invoked by a screen reader or UI Automation (a real click is the pointer's,
            // below): an item is chosen, a submenu opens.
            // (A submenu's entry is opened with Expand too, its pattern being Expand / Collapse.)
            let expand_sub = matches!(e, MenuEntry::Sub(..))
                && ui.input(|x| {
                    x.has_accesskit_action_request(item.id, egui::accesskit::Action::Expand)
                });
            let invoked = (item.clicked() && !item.clicked_by(egui::PointerButton::Primary)
                || expand_sub)
                && enabled;
            match e {
                MenuEntry::Item(_, c, ..) | MenuEntry::Radio(_, c, ..) if invoked => {
                    *result = Some(c.clone());
                    ui.ctx().request_repaint_of(parent_vid);
                }
                MenuEntry::Sub(..) if invoked && depth == 0 => {
                    ui.ctx().data_mut(|d| d.insert_temp(sub_key, i));
                    sub_at = Some((i, y - o.y));
                    ui.ctx().request_repaint_of(parent_vid);
                }
                _ => {}
            }
            let label_font = match e {
                MenuEntry::Item(_, c, ..) | MenuEntry::Radio(_, c, ..) => font(c),
                // View → Font's own entry stays in the computer's own font, whatever file it
                // chose: a damaged file must not make the way back unreadable (#1489). The key
                // is English in every language (`i18n::tc`).
                MenuEntry::Sub(l, ..) if *l == "&Font" => Some(winui::system_font()),
                _ => None,
            }
            .unwrap_or_else(winui::segoe);
            // Its icon, when the list has them: 16 points at the icon column, centred in the
            // slot (#2008); greyed with its label.
            if let MenuEntry::Item(_, c, ..) | MenuEntry::Radio(_, c, ..) = e
                && let Some(ic) = icon(c)
            {
                let rc = winui::rect(Rect::from_min_size(
                    pos2(o.x + 38.0, y + 3.0),
                    vec2(winui::MARK, winui::MARK),
                ));
                winui::item_icon(ui, &painter, &ic, rc, color, enabled);
            }
            let drawn = text_font(
                &painter,
                label_font.clone(),
                o.x + label_x,
                y + 14.0,
                t_visual,
                color,
            );
            // The shortcut at the trailing edge, in the menu's quieter ink.
            if let Some(k) = keys {
                winui::text_right(
                    &painter,
                    o.x + w - 24.0,
                    y + 14.0,
                    &key_label(k),
                    TEXT_DISABLED_MENU(),
                );
            }
            // Underlined mnemonics: always in dark mode, once the keyboard is in use in light.
            if let Some(m) = mn
                && cues(ctx)
            {
                let (x0, x1) = winui::char_span(&painter, &label_font, t_visual, m, drawn);
                fill(&painter, x0, y + 16.0, x1, y + 16.0, color);
            }
            // The check box column: x 12..21 from the leading edge (the glyphs keep their
            // shape).
            let gx = |x: f32| if rtl { x + w - 33.0 } else { x };
            if checked && matches!(e, MenuEntry::Radio(..)) {
                // Measured 4×4 bullet at rel x 15..18, slot rows 9..12 (ink over #2c).
                const BULLET: [[u8; 4]; 4] = [
                    [0x54, 0xca, 0xd7, 0x54],
                    [0xd7, 0xff, 0xff, 0xca],
                    [0xca, 0xff, 0xff, 0xd7],
                    [0x54, 0xd7, 0xca, 0x54],
                ];
                for (dy, row) in BULLET.iter().enumerate() {
                    for (dx, v) in row.iter().enumerate() {
                        let a = ((*v as f32 - 44.0) / (255.0 - 44.0) * 255.0).round() as u8;
                        let c = Color32::from_rgba_unmultiplied(glyph.r(), glyph.g(), glyph.b(), a);
                        px(&painter, gx(o.x + 15.0 + dx as f32), y + 9.0 + dy as f32, c);
                    }
                }
            } else if checked {
                painter.line(
                    vec![
                        pos2(gx(o.x + 12.5), y + 11.5),
                        pos2(gx(o.x + 15.5), y + 14.5),
                        pos2(gx(o.x + 20.5), y + 8.5),
                    ],
                    Stroke::new(1.3, glyph),
                );
            }
            match e {
                MenuEntry::Sub(..) => {
                    // At the trailing edge, pointing where the submenu opens.
                    painter.line(
                        vec![
                            pos2(winui::mx(o.x + w - 20.5), y + 7.5),
                            pos2(winui::mx(o.x + w - 16.5), y + 11.5),
                            pos2(winui::mx(o.x + w - 20.5), y + 15.5),
                        ],
                        Stroke::new(1.2, glyph),
                    );
                    if depth == 0 && enabled && hovered && (kb.is_none() || moving) {
                        ui.ctx().data_mut(|d| d.insert_temp(sub_key, i));
                    }
                    if depth == 0
                        && hovered
                        && let Some(p) = pointer
                    {
                        ui.ctx().data_mut(|d| d.insert_temp(anchor_key, p));
                    }
                    if depth == 0 && (open_sub == Some(i) || (enabled && hovered && kb.is_none())) {
                        sub_at = Some((i, y - o.y));
                    }
                }
                MenuEntry::Item(_, c, ..) | MenuEntry::Radio(_, c, ..) => {
                    // The pointer on another item of the root closes an open submenu at once
                    // (#579), unless it is crossing the item on its way into the submenu
                    // (diagonally): then after Windows' menu delay, if it rests there.
                    let since_key = sub_key.with(("leave-since", i));
                    if depth == 0 && hovered && open_sub.is_some() {
                        let now = ui.input(|inp| inp.time);
                        let since = ui
                            .ctx()
                            .data_mut(|d| *d.get_temp_mut_or_insert_with(since_key, || now));
                        let anchor = ui.ctx().data(|d| d.get_temp::<Pos2>(anchor_key));
                        let heading = match (anchor, pointer, sub_rect) {
                            (Some(a), Some(p), Some(r)) => heading_into(a, p, r),
                            _ => false,
                        };
                        if !heading || now - since >= 0.35 {
                            ui.ctx().data_mut(|d| {
                                d.remove::<usize>(sub_key);
                                d.remove::<f64>(since_key);
                                d.remove::<Pos2>(anchor_key);
                                d.remove::<Rect>(sub_key.with("sub-rect"));
                            });
                            sub_at = None;
                        } else {
                            // The window that draws the menus (this one is drawn in its pass):
                            // a pointer resting on the item brings no event to close it by.
                            ui.ctx().request_repaint_after_for(
                                std::time::Duration::from_millis(60),
                                parent_vid,
                            );
                        }
                    } else if depth == 0 {
                        ui.ctx().data_mut(|d| d.remove::<f64>(since_key));
                    }
                    if hovered && clicked && enabled {
                        *result = Some(c.clone());
                    }
                }
                MenuEntry::Sep => {}
            }
            y += SLOT;
        }
        if !crate::win32::windows_11() {
            // Before Windows 11 the system draws no border around this popup (DWMWA_BORDER_COLOR
            // is Windows 11's, which keeps its own with its rounding and shadow).
            painter.rect_stroke(
                Rect::from_min_size(o, size),
                0.0,
                Stroke::new(1.0, POPUP_BORDER()),
                egui::StrokeKind::Inside,
            );
        }
    };
    ctx.show_viewport_immediate(vid, builder, |ui, _| draw(ui));
    if styled {
        show_popup(ctx, vid);
    }
    if let Some((i, slot_y)) = sub_at
        && let MenuEntry::Sub(_, _, children) = &entries[i]
    {
        // The submenu's top-left: parent right − 6, slot top − 3 (as measured); in RTL its
        // top-right at parent left + 6.
        let x = if crate::i18n::rtl() {
            screen.min.x + 6.0
        } else {
            screen.max.x - 6.0
        };
        let at = pos2(x, screen.min.y + slot_y - 3.0);
        popup_level(
            ctx,
            kind,
            id,
            at,
            Some(screen),
            children,
            sub_key,
            result,
            depth + 1,
            hint,
            font,
            icon,
        );
    }
}

// ---- toolbar -------------------------------------------------------------------------------

// ---- Categories pane -----------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::{
        FOCUS_GRACE, FocusVerdict, MenuEntry, MenuFocus, MenuKind, heading_into, item_at,
        menu_viewport, menu_windows_key,
    };
    use egui::{Rect, pos2};

    /// #277: on X11 the menu bar's menus share one window per level, so going from title to
    /// title moves it (a compositor has no new window to fade in); elsewhere, and for every
    /// other menu, a window of their own as before.
    #[test]
    fn the_bar_menus_share_one_window_on_x11() {
        let bar = |i: usize, depth, shared| {
            menu_viewport(MenuKind::Bar, &format!("menu-{i}"), depth, shared)
        };
        // Tasks, File, Downloads, View, Help: one window (and one for their submenus).
        for i in 1..5 {
            assert_eq!(bar(0, 0, true), bar(i, 0, true));
            assert_eq!(bar(0, 1, true), bar(i, 1, true));
        }
        assert_ne!(bar(0, 0, true), bar(0, 1, true));
        // Without sharing (Windows, macOS, native Wayland): one per menu, as before.
        assert_ne!(bar(0, 0, false), bar(1, 0, false));
        assert_eq!(
            bar(2, 0, false),
            egui::ViewportId::from_hash_of(("menu", "menu-2", 0usize))
        );
        // A context menu and a drop-down list keep their own window, shared or not.
        for shared in [true, false] {
            let ctx = menu_viewport(MenuKind::Context, "popup-1", 0, shared);
            let list = menu_viewport(MenuKind::List, "drop-x", 0, shared);
            assert_ne!(ctx, bar(0, 0, shared));
            assert_ne!(list, bar(0, 0, shared));
            assert_ne!(ctx, list);
            assert_eq!(
                ctx,
                egui::ViewportId::from_hash_of(("menu", "popup-1", 0usize))
            );
        }
    }

    /// The windows a pass drew the menus in are known and [`hide_menu_windows`] hides and
    /// forgets them: with the main window hidden or minimized, the menus must not stay on the
    /// screen (windows of their own, always on top). From #2016.
    #[test]
    fn the_drawn_menu_windows_are_known_and_hidden() {
        let ctx = egui::Context::default();
        // Not texts to translate: bound first, so tools/i18n/extract.py sees no literal label.
        let [one, two, sub] = ["one", "two", "sub"];
        let entries: Vec<MenuEntry<u8>> = vec![
            MenuEntry::Item(one, 0, true, false),
            MenuEntry::Sub(sub, true, vec![MenuEntry::Item(two, 1, true, false)]),
        ];
        super::open_sub_at(&ctx, "t-hide", 1); // the submenu open: both windows drawn
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            super::popup(
                ui.ctx(),
                MenuKind::Bar,
                "t-hide",
                pos2(10.0, 10.0),
                &entries,
                &|_| None,
            );
        });
        out.textures_delta.clear();
        let drawn = ctx
            .data(|d| d.get_temp::<Vec<egui::ViewportId>>(menu_windows_key()))
            .expect("the pass recorded the menu's windows");
        assert_eq!(drawn.len(), 2, "the menu and its submenu");
        super::hide_menu_windows(&ctx);
        assert!(
            ctx.data(|d| d.get_temp::<Vec<egui::ViewportId>>(menu_windows_key()))
                .is_none(),
            "hidden windows are forgotten"
        );
        // The next pass draws no menu: nothing is recorded, so nothing is hidden by mistake.
        let mut out = ctx.run_ui(egui::RawInput::default(), |_| {});
        out.textures_delta.clear();
        assert!(
            ctx.data(|d| d.get_temp::<Vec<egui::ViewportId>>(menu_windows_key()))
                .is_none()
        );
    }

    /// The focus over a menu's passes (`(focused, time)` each), as `MenuFocus` judges it, the
    /// system saying nothing of who has it (Linux, macOS).
    fn focus_run(passes: &[(bool, f64)]) -> Vec<FocusVerdict> {
        let mut f = MenuFocus::default();
        passes.iter().map(|&(on, t)| f.pass(on, false, t)).collect()
    }

    /// #859: a click on the desktop (Windows 10's video), the taskbar or another program's window
    /// while a menu is open. The system says another program is in front: the menu closes on
    /// the very pass that learns the focus left, not FOCUS_GRACE later.
    #[test]
    fn a_click_in_another_program_closes_the_menu_at_once() {
        let mut f = MenuFocus::default();
        assert_eq!(f.pass(true, false, 0.0), FocusVerdict::Here);
        assert_eq!(f.pass(true, false, 0.5), FocusVerdict::Here);
        assert_eq!(f.pass(false, true, 1.0), FocusVerdict::Left);
        // XWayland can leave the input focus with MDM's window while the window manager's active
        // window is another program's: asked before the focus, so the menu still closes.
        let mut f = MenuFocus::default();
        assert_eq!(f.pass(true, false, 0.0), FocusVerdict::Here);
        assert_eq!(f.pass(true, true, 0.5), FocusVerdict::Left);
        // Away from our windows without another program in front (focus passing between our
        // own windows): the grace, as on Linux.
        let mut f = MenuFocus::default();
        f.pass(true, false, 0.0);
        assert_eq!(
            f.pass(false, false, 1.0),
            FocusVerdict::Away { wait: FOCUS_GRACE }
        );
        assert_eq!(f.pass(false, true, 1.01), FocusVerdict::Left);
        // A menu opened while another program was in front (a tray menu): nothing to lose.
        let mut f = MenuFocus::default();
        assert_eq!(f.pass(false, true, 0.0), FocusVerdict::Here);
        assert_eq!(f.pass(false, true, 5.0), FocusVerdict::Here);
    }

    /// #250: Tasks open, Import's submenu open with the focus (KWin, sway), the pointer back
    /// onto another item: the submenu's window closes and hands the focus on, and for a few
    /// frames no window of ours has it. The menu stays.
    #[test]
    fn a_submenu_closing_with_the_focus_leaves_its_menu_open() {
        let v = focus_run(&[
            (true, 0.0),   // the main window, then the menu's window
            (true, 0.5),   // the submenu's window took it
            (false, 1.0),  // the submenu closed: nobody has it
            (false, 1.02), // the next frame
            (true, 1.05),  // the main window (or the menu's) got it back
            (true, 1.6),
        ]);
        assert!(v.iter().all(|x| *x != FocusVerdict::Left), "{v:?}");
        assert_eq!(v[2], FocusVerdict::Away { wait: FOCUS_GRACE });
        // Gone again later: counted afresh.
        let v = focus_run(&[
            (true, 0.0),
            (false, 1.0),
            (true, 1.3),
            (false, 5.0),
            (false, 5.3),
        ]);
        assert!(v.iter().all(|x| *x != FocusVerdict::Left), "{v:?}");
    }

    /// Another app takes the focus (a click on its window, Alt+Tab): the menu closes once the
    /// focus has stayed away, and asks to be looked at again until then.
    #[test]
    fn the_focus_gone_to_another_app_closes_the_menu() {
        let v = focus_run(&[(true, 0.0), (false, 2.0), (false, 2.1), (false, 2.5)]);
        assert_eq!(v[0], FocusVerdict::Here);
        assert!(matches!(v[1], FocusVerdict::Away { wait } if (wait - FOCUS_GRACE).abs() < 1e-9));
        assert!(
            matches!(v[2], FocusVerdict::Away { wait } if (wait - (FOCUS_GRACE - 0.1)).abs() < 1e-9)
        );
        assert_eq!(v[3], FocusVerdict::Left);
        // A menu opened while another app was in front (a tray menu): no focus to lose.
        let v = focus_run(&[(false, 0.0), (false, 1.0), (false, 9.0)]);
        assert!(v.iter().all(|x| *x == FocusVerdict::Here), "{v:?}");
    }

    /// #579: Tasks with Export's submenu open to the right (menu 200 wide, Export's slot at
    /// y 190..212). The pointer going on down or up the menu is not heading into the submenu, so
    /// the next item closes it at once; crossing the item below diagonally towards the submenu
    /// keeps it, as does going there on the left side of a right-to-left menu.
    #[test]
    fn a_submenu_stays_open_only_while_the_pointer_heads_into_it() {
        let sub = Rect::from_min_max(pos2(194.0, 187.0), pos2(330.0, 236.0));
        let left_export = pos2(120.0, 205.0);
        // Down to Import, up to Show drop target: straight, not towards the submenu.
        assert!(!heading_into(left_export, pos2(118.0, 216.0), sub));
        assert!(!heading_into(left_export, pos2(121.0, 170.0), sub));
        assert!(!heading_into(left_export, pos2(60.0, 225.0), sub));
        // Diagonally across Import, towards the submenu.
        assert!(heading_into(left_export, pos2(150.0, 214.0), sub));
        assert!(heading_into(left_export, pos2(185.0, 230.0), sub));
        // Right to left: the submenu on the left.
        let rtl = Rect::from_min_max(pos2(-130.0, 187.0), pos2(6.0, 236.0));
        assert!(heading_into(pos2(80.0, 205.0), pos2(50.0, 214.0), rtl));
        assert!(!heading_into(pos2(80.0, 205.0), pos2(82.0, 216.0), rtl));
    }

    /// #579, the menu itself (egui without a window system: each level drawn in the main
    /// window): Tasks-like, Import's submenu open, the pointer going on up the menu closes it at
    /// once and lights only the item it is on, where before the submenu stayed open (and its
    /// entry lit) until the pointer had rested 0.35 s on one item, so never while it moved on.
    /// Crossing an item on the way into the submenu keeps it.
    #[test]
    fn the_pointer_on_another_item_closes_the_submenu_at_once() {
        // Labels through names, so tools/i18n/extract.py doesn't take them for texts to translate.
        let [rss, show_drop, import, file, exit] = [
            "RSS feeds...",
            "Show drop target",
            "Import",
            "From a file",
            "Exit",
        ];
        let entries: Vec<MenuEntry<u8>> = vec![
            MenuEntry::Item(rss, 0, true, false),
            MenuEntry::Item(show_drop, 1, true, false),
            MenuEntry::Sep,
            MenuEntry::Sub(import, true, vec![MenuEntry::Item(file, 2, true, false)]),
            MenuEntry::Item(exit, 3, true, false),
        ];
        let ctx = egui::Context::default();
        let sub_key = egui::Id::unique(("popup-sub", "t579"));
        let mut t = 0.0;
        let mut frame = |pointer: Option<egui::Pos2>| {
            t += 0.016;
            let mut raw = egui::RawInput {
                time: Some(t),
                screen_rect: Some(Rect::from_min_size(
                    pos2(0.0, 0.0),
                    egui::vec2(1200.0, 800.0),
                )),
                ..Default::default()
            };
            if let Some(p) = pointer {
                raw.events.push(egui::Event::PointerMoved(p));
            }
            let mut out = ctx.run_ui(raw, |ui| {
                let mut result = None;
                super::popup_level(
                    ui.ctx(),
                    MenuKind::Bar,
                    "t579",
                    pos2(100.0, 100.0),
                    None,
                    &entries,
                    sub_key,
                    &mut result,
                    0,
                    &|_| None,
                    &|_| None,
                    &|_| None,
                );
            });
            out.textures_delta.clear();
        };
        frame(None);
        let o = ctx
            .data(|d| d.get_temp::<egui::Pos2>(sub_key.with(("origin", 0usize))))
            .expect("drawn");
        // Slots: 3..25, 25..47, separator, Import 56..78, Exit 78..100.
        let at = |x: f32, y: f32| Some(o + egui::vec2(x, y));
        let open = |ctx: &egui::Context| ctx.data(|d| d.get_temp::<usize>(sub_key));
        for _ in 0..3 {
            frame(at(60.0, 67.0));
        }
        assert_eq!(open(&ctx), Some(3), "Import's submenu opens");
        // Straight up to Show drop target: closed in that pass.
        frame(at(60.0, 40.0));
        frame(at(60.0, 38.0));
        assert_eq!(open(&ctx), None, "closed at once");

        // Again, then diagonally across Exit towards the submenu: kept.
        for _ in 0..3 {
            frame(at(60.0, 67.0));
        }
        assert_eq!(open(&ctx), Some(3));
        let right = ctx
            .data(|d| d.get_temp::<egui::Pos2>(sub_key.with(("origin", 1usize))))
            .expect("submenu drawn")
            .x;
        // Most of the way to the submenu, a little lower: over Exit.
        let x = o.x + (right - o.x) * 0.9 - o.x;
        frame(at(x, 80.0));
        assert_eq!(open(&ctx), Some(3), "kept on the way into it");
    }

    /// #733: a tap on a touch screen chooses the item under the finger. egui-winit makes the
    /// tap a press and a release of the pointer, then lets go of it (PointerGone) as the finger
    /// lifts, in the same pass as the release (in one pass with the press too, for a quick tap):
    /// the item was looked for under a pointer that was gone, and none was chosen.
    #[test]
    fn a_tap_chooses_the_item_under_the_finger() {
        let [a, b, c] = ["a", "b", "c"]; // not texts to translate (tools/i18n/extract.py)
        let entries: Vec<MenuEntry<u8>> = vec![
            MenuEntry::Item(a, 0, true, false),
            MenuEntry::Sep,
            MenuEntry::Item(b, 1, true, false),
            MenuEntry::Item(c, 2, true, false),
        ];
        // Each pass's events; what the menu chose.
        let run = |passes: &[&dyn Fn(egui::Pos2) -> Vec<egui::Event>]| {
            let ctx = egui::Context::default();
            let sub_key = egui::Id::unique(("popup-sub", "t733"));
            let mut t = 0.0;
            let mut chosen = None;
            let mut pass = |events: Vec<egui::Event>| {
                t += 0.016;
                let raw = egui::RawInput {
                    time: Some(t),
                    screen_rect: Some(Rect::from_min_size(
                        pos2(0.0, 0.0),
                        egui::vec2(1200.0, 800.0),
                    )),
                    events,
                    ..Default::default()
                };
                let mut out = ctx.run_ui(raw, |ui| {
                    let mut result = None;
                    super::popup_level(
                        ui.ctx(),
                        MenuKind::Context,
                        "t733",
                        pos2(100.0, 100.0),
                        None,
                        &entries,
                        sub_key,
                        &mut result,
                        0,
                        &|_| None,
                        &|_| None,
                        &|_| None,
                    );
                    if result.is_some() {
                        chosen = result;
                    }
                });
                out.textures_delta.clear();
            };
            pass(Vec::new());
            let o = ctx
                .data(|d| d.get_temp::<egui::Pos2>(sub_key.with(("origin", 0usize))))
                .expect("drawn");
            // "b": below "a" (3..25) and the separator (25..34), at 34..56.
            let on_b = o + egui::vec2(60.0, 45.0);
            for p in passes {
                pass(p(on_b));
            }
            chosen
        };
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let down = |p: egui::Pos2| vec![egui::Event::PointerMoved(p), button(p, true)];
        let up_gone = |p: egui::Pos2| vec![button(p, false), egui::Event::PointerGone];
        let tap = |p: egui::Pos2| {
            vec![
                egui::Event::PointerMoved(p),
                button(p, true),
                button(p, false),
                egui::Event::PointerGone,
            ]
        };
        let up = |p: egui::Pos2| vec![button(p, false)];
        // A tap: the finger down in one pass, up (and the pointer gone) in the next.
        assert_eq!(run(&[&down, &up_gone]), Some(1));
        // A quick tap, all in one pass.
        assert_eq!(run(&[&tap]), Some(1));
        // The mouse, as before.
        assert_eq!(run(&[&down, &up]), Some(1));
    }

    /// #615: a menu item that opens a system dialog (View → Theme → Add a theme file) is chosen
    /// in a frame that still draws its menu; the dialog starts only once a frame has gone by
    /// without the menu (whose end closed its window): on macOS, started earlier, the menu's
    /// window stayed on top of every window until MDM quit.
    #[test]
    fn a_system_dialog_waits_for_the_menu_to_close() {
        let [a, b] = ["a", "b"]; // not texts to translate (tools/i18n/extract.py)
        let entries: Vec<MenuEntry<u8>> = vec![
            MenuEntry::Item(a, 0, true, false),
            MenuEntry::Item(b, 1, true, false),
        ];
        let ctx = egui::Context::default();
        let sub_key = egui::Id::unique(("popup-sub", "t615"));
        let (started, rx) = std::sync::mpsc::channel::<()>();
        let mut t = 0.0;
        // One frame: the menu drawn or not, then the dialog asked for or not (as the app runs a
        // menu's choice after drawing it).
        let mut frame = |menu: bool, ask: Option<&str>| {
            t += 0.016;
            let raw = egui::RawInput {
                time: Some(t),
                screen_rect: Some(Rect::from_min_size(
                    pos2(0.0, 0.0),
                    egui::vec2(1200.0, 800.0),
                )),
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
                if menu {
                    let mut result = None;
                    super::popup_level(
                        ui.ctx(),
                        MenuKind::Bar,
                        "t615",
                        pos2(100.0, 100.0),
                        None,
                        &entries,
                        sub_key,
                        &mut result,
                        0,
                        &|_| None,
                        &|_| None,
                        &|_| None,
                    );
                }
                if let Some(key) = ask {
                    let started = started.clone();
                    crate::winui::start_pick(ui.ctx(), key, move || {
                        started.send(()).unwrap();
                        None
                    });
                }
            });
            out.textures_delta.clear();
        };
        let quiet = std::time::Duration::from_millis(300);
        frame(true, None);
        // Chosen: the frame still draws the menu.
        frame(true, Some("t615"));
        assert!(rx.recv_timeout(quiet).is_err(), "not with the menu drawn");
        // The frame without the menu: its window closes at its end.
        frame(false, None);
        assert!(
            rx.recv_timeout(quiet).is_err(),
            "not before the menu's window closed"
        );
        frame(false, None);
        rx.recv_timeout(std::time::Duration::from_secs(10))
            .expect("started once the menu is gone");
        // Without a menu (a button, a shortcut): as the next frame begins.
        frame(false, Some("t615-b"));
        frame(false, None);
        rx.recv_timeout(std::time::Duration::from_secs(10))
            .expect("started on the next frame");
    }

    /// #579: the entry under the pointer, separators and padding none.
    #[test]
    fn the_item_under_the_pointer() {
        let [a, b, c] = ["a", "b", "c"]; // not texts to translate (tools/i18n/extract.py)
        let entries: Vec<MenuEntry<u8>> = vec![
            MenuEntry::Item(a, 0, true, false),
            MenuEntry::Sep,
            MenuEntry::Sub(b, true, vec![]),
            MenuEntry::Item(c, 1, true, false),
        ];
        let o = pos2(0.0, 0.0);
        assert_eq!(item_at(&entries, o, 200.0, pos2(50.0, 10.0)), Some(0));
        // The separator: 25..34.
        assert_eq!(item_at(&entries, o, 200.0, pos2(50.0, 29.0)), None);
        assert_eq!(item_at(&entries, o, 200.0, pos2(50.0, 40.0)), Some(2));
        assert_eq!(item_at(&entries, o, 200.0, pos2(50.0, 60.0)), Some(3));
        // The padding at the sides.
        assert_eq!(item_at(&entries, o, 200.0, pos2(3.0, 40.0)), None);
    }
}

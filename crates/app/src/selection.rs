//! The download list's selection, as a Windows list view keeps it: a set of selected rows, the
//! focused row (the caret: the dotted outline, where the keyboard moves from) and the anchor
//! (where a Shift range starts). Kept by download id so it survives sorting and new rows.

use std::collections::HashSet;

/// What a click or key asked for, by row index in the list as shown.
#[derive(Clone, Debug, PartialEq)]
pub enum Pick {
    /// Click / arrow keys: only this row.
    Only(usize),
    /// Ctrl+click, Ctrl+Space: this row in or out; the anchor moves to it.
    Toggle(usize),
    /// Shift+click / Shift+arrows: anchor to this row (`add`: Ctrl too, the rest stays).
    Range { to: usize, add: bool },
    /// Ctrl+A.
    All,
}

#[derive(Default)]
pub struct Selection {
    /// Selected downloads, in the order they were selected.
    ids: Vec<u64>,
    focus: Option<u64>,
    anchor: Option<u64>,
    /// While a selection box is dragged: the selection it adds to.
    boxing: Option<Vec<u64>>,
}

impl Selection {
    /// `rows`: the ids of the list's rows as shown.
    pub fn apply(&mut self, pick: Pick, rows: &[u64]) {
        let at = |i: usize| rows.get(i).copied();
        match pick {
            Pick::Only(i) => {
                if let Some(id) = at(i) {
                    self.ids = vec![id];
                    self.focus = Some(id);
                    self.anchor = Some(id);
                }
            }
            Pick::Toggle(i) => {
                if let Some(id) = at(i) {
                    if self.contains(id) {
                        self.ids.retain(|s| *s != id);
                    } else {
                        self.ids.push(id);
                    }
                    self.focus = Some(id);
                    self.anchor = Some(id);
                }
            }
            Pick::Range { to, add } => {
                let Some(id) = at(to) else { return };
                let from = self
                    .anchor
                    .and_then(|a| rows.iter().position(|r| *r == a))
                    .unwrap_or(to);
                let (lo, hi) = (from.min(to), from.max(to));
                if !add {
                    self.ids.clear();
                }
                let mut chosen: HashSet<u64> = self.ids.iter().copied().collect();
                for r in &rows[lo..=hi] {
                    if chosen.insert(*r) {
                        self.ids.push(*r);
                    }
                }
                self.focus = Some(id);
                self.anchor.get_or_insert(id);
            }
            Pick::All => {
                self.ids = rows.to_vec();
                if self.focus.is_none_or(|f| !rows.contains(&f)) {
                    self.focus = rows.first().copied();
                }
            }
        }
    }

    /// Just this download (a new download, a search match, a right-click outside the selection).
    pub fn set(&mut self, id: u64) {
        self.ids = vec![id];
        self.focus = Some(id);
        self.anchor = Some(id);
    }

    /// Just these downloads, the first focused (a group's summary's Show in list, #766).
    pub fn set_many(&mut self, ids: &[u64]) {
        self.ids = ids.to_vec();
        self.focus = ids.first().copied();
        self.anchor = self.focus;
    }

    /// The list as shown now (another view, a filter, a sort): what isn't shown stops being
    /// selected, as when Explorer changes folder, so no command acts on a download out of sight;
    /// the rest is kept in list order.
    pub fn retain(&mut self, rows: &[u64]) {
        if self.boxing.is_some() {
            return;
        }
        let chosen: HashSet<u64> = self.ids.iter().copied().collect();
        self.ids = rows
            .iter()
            .copied()
            .filter(|r| chosen.contains(r))
            .collect();
        let shown = |id: &u64| rows.contains(id);
        if !self.focus.as_ref().is_some_and(shown) {
            self.focus = None;
        }
        if !self.anchor.as_ref().is_some_and(shown) {
            self.anchor = None;
        }
    }

    /// A download left the list (deleted).
    pub fn forget(&mut self, id: u64) {
        self.ids.retain(|s| *s != id);
        if self.focus == Some(id) {
            self.focus = None;
        }
        if self.anchor == Some(id) {
            self.anchor = None;
        }
    }

    /// Rows were taken off the list (`before` → `after`, as shown): if nothing selected is
    /// left, the row after the first one gone is selected (the one before it at the end).
    pub fn after_removal(&mut self, before: &[u64], after: &[u64]) {
        if !self.ids.is_empty() {
            return;
        }
        let Some(gone) = before.iter().position(|id| !after.contains(id)) else {
            return;
        };
        let left = |id: &&u64| after.contains(id);
        let next = before[gone..]
            .iter()
            .find(left)
            .or_else(|| before[..gone].iter().rev().find(left));
        if let Some(id) = next {
            self.set(*id);
        }
    }

    pub fn contains(&self, id: u64) -> bool {
        self.ids.contains(&id)
    }

    /// The download single-download commands act on (Properties, Open…): the selected one when
    /// there is exactly one.
    pub fn one(&self) -> Option<u64> {
        match self.ids.as_slice() {
            [id] => Some(*id),
            _ => None,
        }
    }

    #[cfg(test)]
    pub fn focus(&self) -> Option<u64> {
        self.focus
    }

    /// Every selected download, in list order (`rows`); ids not shown come last.
    #[cfg(test)]
    fn ids_in(&self, rows: &[u64]) -> Vec<u64> {
        let chosen: HashSet<u64> = self.ids.iter().copied().collect();
        let shown: HashSet<u64> = rows.iter().copied().collect();
        let mut out: Vec<u64> = rows
            .iter()
            .copied()
            .filter(|r| chosen.contains(r))
            .collect();
        out.extend(self.ids.iter().filter(|s| !shown.contains(s)));
        out
    }

    pub fn ids(&self) -> &[u64] {
        &self.ids
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deleting_selects_the_row_after() {
        let mut s = Selection::default();
        s.set(3);
        s.apply(Pick::Range { to: 3, add: false }, &[1, 2, 3, 4, 5, 6]);
        // Rows 3 and 4 deleted: 5 is selected.
        for id in s.ids().to_vec() {
            s.forget(id);
        }
        s.after_removal(&[1, 2, 3, 4, 5, 6], &[1, 2, 5, 6]);
        assert_eq!(s.ids(), &[5]);
        // The last row deleted: the one before it.
        s.forget(6);
        s.set(6);
        s.forget(6);
        s.after_removal(&[1, 2, 5, 6], &[1, 2, 5]);
        assert_eq!((s.ids(), s.focus()), (&[5][..], Some(5)));
        // Something still selected: left alone.
        s.after_removal(&[1, 2, 5], &[1, 5]);
        assert_eq!(s.ids(), &[5]);
    }

    const ROWS: [u64; 6] = [10, 11, 12, 13, 14, 15];

    #[test]
    fn click_ctrl_click_and_shift_click_select_like_windows() {
        let mut s = Selection::default();
        s.apply(Pick::Only(1), &ROWS);
        assert_eq!(s.ids(), [11]);
        s.apply(Pick::Toggle(3), &ROWS);
        assert_eq!(s.ids_in(&ROWS), [11, 13]);
        // Shift from the anchor (13, the last Ctrl+click) replaces the selection.
        s.apply(Pick::Range { to: 5, add: false }, &ROWS);
        assert_eq!(s.ids_in(&ROWS), [13, 14, 15]);
        // The anchor stays: Shift again goes the other way from it.
        s.apply(Pick::Range { to: 2, add: false }, &ROWS);
        assert_eq!(s.ids_in(&ROWS), [12, 13]);
        assert_eq!(s.focus(), Some(12));
        // Ctrl+Shift adds the range.
        s.apply(Pick::Only(0), &ROWS);
        s.apply(Pick::Toggle(4), &ROWS);
        s.apply(Pick::Range { to: 5, add: true }, &ROWS);
        assert_eq!(s.ids_in(&ROWS), [10, 14, 15]);
        // Ctrl+click on a selected row takes it out.
        s.apply(Pick::Toggle(0), &ROWS);
        assert_eq!(s.ids_in(&ROWS), [14, 15]);
    }
}

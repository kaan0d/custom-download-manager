//! The download list, painted to IDM 6.42's pixels (notes/ui-spec/main-window.md "List view"),
//! with IDM's header behaviour: drag a header to reorder columns, drag a border to resize, click
//! to sort, right-click to choose columns.

use crate::theme::themed;
// The list is laid out in English pixels; `fill` makes each one where it is on screen (the
// first column at the right in a right-to-left interface).

// The active theme's colours (crate::palette, #45).
themed! {}

/// Columns, by their fixed data slot in [`Row::cells`]: IDM's eight, then the user's additions:
/// "Added" (2026-10-30: when the download was added; sorts in order of addition), "Source"
/// (D-014: a Web or Torrent chip, first by default), and a torrent's "Peers" and "Share ratio"
/// (#357: how many peers it has connected and what it has given back). "Upload speed" (#357: what
/// it sends), "Save To" (#1827: the folder it's saved in), and "Download duration" (#2116: active
/// downloading time) are the last slots: a saved layout is indexed by slot, so a new column must
/// not take a slot an older build already meant something else by.
pub const COLS: usize = 15;
pub const TITLES: [&str; COLS] = [
    "File Name",
    // i18n: column title: one letter for Queue (the column is narrow)
    "Q",
    // i18n: noun: the file's size
    "Size",
    // i18n: noun: the download's state or progress
    "Status",
    "Time left",
    "Transfer rate",
    "Last Try Date",
    // i18n: noun: the download's description
    "Description",
    // i18n: past participle: when the download was added
    "Added",
    // i18n: noun: where the download comes from (Web or Torrent)
    "Source",
    // i18n: column title: how many peers a torrent is connected to now (seeders and leechers)
    "Peers",
    // i18n: column title: what a torrent has sent to peers against what it took
    "Share ratio",
    // i18n: column title: what a torrent sends to peers, bytes per second
    "Upload speed",
    // i18n: column title: the folder the download is saved in
    "Save To",
    // i18n: column title: how long the download was active from start to finish
    "Download duration",
];
/// The "Status" column's data slot.
pub const STATUS: usize = 3;
/// Status's default width before #736 (IDM's), as saved lists have it.
const OLD_STATUS_WIDTH: f32 = 65.0;

/// The "Added" column's data slot.
pub const ADDED: usize = 8;
/// The "Source" column's data slot: its cell is "Web" or "Torrent", painted as a chip.
pub const SOURCE: usize = 9;
/// The "Peers" column's data slot (a torrent's connected peers; blank for anything else).
pub const PEERS: usize = 10;
/// The "Share ratio" column's data slot (a torrent's sent over taken; blank otherwise).
pub const RATIO: usize = 11;
/// The "Upload speed" column's data slot (what a torrent sends; blank for anything else). The
/// last slot, so a layout saved before it existed still means what it meant.
pub const UPLOAD: usize = 12;
/// The "Save To" column's data slot: the folder the download is saved in. Shown by default after
/// Description.
pub const SAVE_TO: usize = 13;
/// The "Download duration" column's data slot (#2116): active time spent downloading (`MM:SS` or
/// `HH:MM:SS`). Last slot, hidden by default after Time left.
pub const DURATION: usize = 14;

/// IDM's default column widths (and ours for Added, room for a 12-hour clock's
/// `Oct 28 9:05:01 AM 2026`, Source, Peers, Share ratio and Upload speed). Status is wider than
/// IDM's 65 px (#736): one word and a percentage while a file is checked or a video joined
/// ("Checking 45%", German's "Zusammenführen 100 %") after its status icon (#2008). 148 px is
/// the least it has (132 before the icon): while nobody
/// resized it, it grows to what the list's font needs in the interface language
/// ([`status_width`]). Linux draws with fontconfig's interface font, often DejaVu Sans, wider
/// than Windows' Segoe UI.
pub const DEFAULT_WIDTHS: [f32; COLS] = [
    150.0, 20.0, 75.0, 148.0, 75.0, 95.0, 65.0, 200.0, 145.0, 62.0, 64.0, 92.0, 100.0, 220.0, 150.0,
];
/// Default display order: Source first, then IDM's (Download duration after Time left), a
/// torrent's three columns after its rate, and Added after Last Try Date.
const DEFAULT_ORDER: [usize; COLS] = [
    SOURCE, 0, 1, 2, 3, 4, DURATION, 5, UPLOAD, PEERS, RATIO, 6, ADDED, 7, SAVE_TO,
];
/// Default visibility by data slot: every column shown except Download duration (#2116).
const DEFAULT_VISIBLE: [bool; COLS] = [
    true, true, true, true, true, true, true, true, true, true, true, true, true, true, false,
];

const MIN_WIDTH: f32 = 16.0;

pub struct ListState {
    /// Display order: data slots, left to right.
    pub order: Vec<usize>,
    pub widths: [f32; COLS],
    pub visible: [bool; COLS],
    /// Sorted column (data slot) and ascending?
    pub sort: Option<(usize, bool)>,
    /// Horizontal scroll in px.
    pub hscroll: f32,
    /// Bring this row into view on the next frame (Find).
    pub scroll_to: Option<usize>,
    /// Status keeps its default width, fitted to the list's font and the interface language on
    /// every frame ([`status_width`]), until someone resizes it.
    status_fits: bool,
}

impl Default for ListState {
    fn default() -> Self {
        ListState {
            order: DEFAULT_ORDER.to_vec(),
            widths: DEFAULT_WIDTHS,
            visible: DEFAULT_VISIBLE,
            sort: None,
            hscroll: 0.0,
            // The list has the keys from the start (as Explorer's does), not after a click.
            scroll_to: None,
            status_fits: true,
        }
    }
}

/// The part of the column state that is saved with the download list.
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Layout {
    pub order: Vec<usize>,
    /// Lists (not fixed arrays), so layouts saved before a column was added still load.
    pub widths: Vec<f32>,
    pub visible: Vec<bool>,
    pub sort: Option<(usize, bool)>,
    /// Status keeps its default width (fitted to the font and language where it runs); `None`
    /// in a layout saved before #736, where a Status at IDM's 65 px means it was never resized.
    #[serde(default)]
    pub status_fits: Option<bool>,
}

impl ListState {
    /// Columns as they first were: default order, widths and visibility.
    pub fn reset_columns(&mut self) {
        let fresh = ListState::default();
        self.order = fresh.order;
        self.widths = fresh.widths;
        self.visible = fresh.visible;
        self.status_fits = fresh.status_fits;
        self.hscroll = 0.0;
    }

    pub fn layout(&self) -> Layout {
        Layout {
            order: self.order.clone(),
            widths: self.widths.to_vec(),
            visible: self.visible.to_vec(),
            sort: self.sort,
            status_fits: Some(self.status_fits),
        }
    }

    /// Restore a saved layout. One saved before "Added" existed gets it after Last Try Date,
    /// one saved before "Source" gets it first, one saved before the torrent's columns gets them
    /// after Transfer rate, in this order: Upload speed, Peers, Share ratio. A layout that
    /// doesn't name every column exactly once is ignored.
    pub fn apply(&mut self, mut l: Layout) {
        if !l.order.contains(&SOURCE) {
            l.order.insert(0, SOURCE);
        }
        if !l.order.contains(&ADDED) {
            let at = l
                .order
                .iter()
                .position(|c| *c == 6)
                .map_or(l.order.len(), |p| p + 1);
            l.order.insert(at, ADDED);
        }
        if !l.order.contains(&PEERS) {
            let at = l
                .order
                .iter()
                .position(|c| *c == 5)
                .map_or(l.order.len(), |p| p + 1);
            l.order.insert(at, PEERS);
        }
        if !l.order.contains(&RATIO) {
            let at = l
                .order
                .iter()
                .position(|c| *c == PEERS)
                .map_or(l.order.len(), |p| p + 1);
            l.order.insert(at, RATIO);
        }
        // Last, and so before the two already there: a layout from before #357's second half
        // keeps Transfer rate, then Upload speed, Peers, Share ratio.
        if !l.order.contains(&UPLOAD) {
            let at = l
                .order
                .iter()
                .position(|c| *c == 5)
                .map_or(l.order.len(), |p| p + 1);
            l.order.insert(at, UPLOAD);
        }
        // A layout from before "Save To" gets it last, shown, at its default width.
        if !l.order.contains(&SAVE_TO) {
            l.order.push(SAVE_TO);
        }
        // A layout from before "Download duration" (#2116) gets it after Time left, hidden by
        // default, at its default width without altering any saved column.
        if !l.order.contains(&DURATION) {
            let at = l
                .order
                .iter()
                .position(|c| *c == 4)
                .map_or(l.order.len(), |p| p + 1);
            l.order.insert(at, DURATION);
        }
        let mut seen = l.order.clone();
        seen.sort_unstable();
        if seen != (0..COLS).collect::<Vec<_>>() {
            return;
        }
        self.order = l.order;
        for (c, default) in DEFAULT_WIDTHS.iter().enumerate() {
            self.widths[c] = l.widths.get(c).copied().unwrap_or(*default).max(MIN_WIDTH);
            self.visible[c] = l.visible.get(c).copied().unwrap_or(DEFAULT_VISIBLE[c]);
        }
        // Status at IDM's 65 px, as every list was saved before it widened (#736), was never
        // made wider or narrower: the new default, fitted to the font when the list is drawn. A
        // width someone chose stays.
        self.status_fits = l
            .status_fits
            .unwrap_or(self.widths[STATUS] == OLD_STATUS_WIDTH);
        if self.status_fits {
            self.widths[STATUS] = DEFAULT_WIDTHS[STATUS].max(self.widths[STATUS]);
        }
        self.visible[0] = true;
        self.sort = l.sort.filter(|(c, _)| *c < COLS);
    }

    /// Set the order and which columns show (the Columns dialog). An order that doesn't name
    /// every column exactly once is ignored; File Name always shows. Widths stay.
    pub fn set_columns(&mut self, order: Vec<usize>, visible: [bool; COLS]) {
        let mut seen = order.clone();
        seen.sort_unstable();
        if seen != (0..COLS).collect::<Vec<_>>() {
            return;
        }
        self.order = order;
        self.visible = visible;
        self.visible[0] = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The slots are fixed, so a title inserted in the middle of [`TITLES`] would name the wrong
    /// column — the screenshots caught exactly that.
    #[test]
    fn each_titles_slot_names_its_own_column() {
        assert_eq!(TITLES[0], "File Name");
        assert_eq!(TITLES[6], "Last Try Date");
        assert_eq!(TITLES[7], "Description");
        assert_eq!(TITLES[ADDED], "Added");
        assert_eq!(TITLES[SOURCE], "Source");
        assert_eq!(TITLES[UPLOAD], "Upload speed");
        assert_eq!(TITLES[SAVE_TO], "Save To");
        assert_eq!(TITLES[DURATION], "Download duration");
        assert_eq!(TITLES[PEERS], "Peers");
        assert_eq!(TITLES[RATIO], "Share ratio");
    }

    #[test]
    fn set_columns_rejects_a_bad_order_and_keeps_file_name() {
        let mut st = ListState::default();
        let before = st.order.clone();
        st.set_columns(vec![0, 0, 1], [true; COLS]);
        assert_eq!(st.order, before, "bad order ignored");
        let mut order = before.clone();
        order.reverse();
        let mut vis = [true; COLS];
        vis[0] = false;
        st.set_columns(order.clone(), vis);
        assert_eq!(st.order, order);
        assert!(st.visible[0], "File Name stays");
    }

    #[test]
    fn a_layout_saved_before_save_to_gets_it_last_and_shown() {
        let mut st = ListState::default();
        st.apply(Layout {
            order: vec![SOURCE, 0, 1, 2, 3, 4, 5, UPLOAD, PEERS, RATIO, 6, ADDED, 7],
            widths: DEFAULT_WIDTHS[..SAVE_TO].to_vec(),
            visible: vec![true; SAVE_TO],
            sort: None,
            status_fits: None,
        });
        assert_eq!(st.order.last(), Some(&SAVE_TO));
        assert!(st.visible[SAVE_TO]);
        assert_eq!(st.widths[SAVE_TO], DEFAULT_WIDTHS[SAVE_TO]);
        assert!(!st.visible[DURATION], "Download duration starts hidden");
    }

    #[test]
    fn a_layout_saved_before_duration_preserves_user_config_and_hides_duration() {
        let mut vis = vec![true; DURATION];
        vis[PEERS] = false;
        vis[SAVE_TO] = false;
        let mut widths = DEFAULT_WIDTHS[..DURATION].to_vec();
        widths[0] = 240.0;
        widths[4] = 88.0;
        let custom_order = vec![
            0, SOURCE, 2, 1, 3, 5, 4, UPLOAD, PEERS, RATIO, 6, ADDED, 7, SAVE_TO,
        ];
        let mut st = ListState::default();
        st.apply(Layout {
            order: custom_order,
            widths,
            visible: vis,
            sort: Some((2, false)),
            status_fits: Some(false),
        });
        assert_eq!(
            st.order,
            [
                0, SOURCE, 2, 1, 3, 5, 4, DURATION, UPLOAD, PEERS, RATIO, 6, ADDED, 7, SAVE_TO
            ]
        );
        assert_eq!(st.widths[0], 240.0);
        assert_eq!(st.widths[4], 88.0);
        assert_eq!(st.widths[DURATION], DEFAULT_WIDTHS[DURATION]);
        assert!(!st.visible[PEERS], "user's hidden columns stay hidden");
        assert!(!st.visible[SAVE_TO], "user's hidden columns stay hidden");
        assert!(
            !st.visible[DURATION],
            "Download duration is hidden by default"
        );
        assert_eq!(st.sort, Some((2, false)), "user's sort stays");

        // Once the user turns Download duration on, saving and reloading keeps it shown.
        st.visible[DURATION] = true;
        let saved = st.layout();
        let mut reloaded = ListState::default();
        reloaded.apply(saved);
        assert!(reloaded.visible[DURATION]);
        reloaded.reset_columns();
        assert!(!reloaded.visible[DURATION]);
    }

    #[test]
    fn a_layout_saved_before_the_added_columns_still_loads() {
        let old = Layout {
            order: vec![0, 2, 1, 3, 4, 5, 6, 7],
            widths: vec![200.0, 20.0, 75.0, 65.0, 75.0, 95.0, 65.0, 300.0],
            visible: vec![true; 8],
            sort: Some((2, false)),
            status_fits: None,
        };
        let mut st = ListState::default();
        st.apply(old);
        // Source first, Download duration after Time left, the three torrent columns after
        // Transfer rate, Added after Last Try Date.
        assert_eq!(
            st.order,
            [
                SOURCE, 0, 2, 1, 3, 4, DURATION, 5, UPLOAD, PEERS, RATIO, 6, ADDED, 7, SAVE_TO
            ]
        );
        assert_eq!(st.widths[0], 200.0, "the saved widths stay");
        assert_eq!(st.widths[ADDED], DEFAULT_WIDTHS[ADDED]);
        assert!(st.visible[ADDED]);
        assert!(st.visible[SOURCE]);
        assert!(!st.visible[DURATION]);
        // A layout saved before they existed gets their defaults, shown.
        assert_eq!(st.widths[UPLOAD], DEFAULT_WIDTHS[UPLOAD]);
        assert_eq!(st.widths[PEERS], DEFAULT_WIDTHS[PEERS]);
        assert_eq!(st.widths[RATIO], DEFAULT_WIDTHS[RATIO]);
        assert!(st.visible[UPLOAD] && st.visible[PEERS] && st.visible[RATIO]);
        assert_eq!(st.sort, Some((2, false)));
    }

    /// #736: a list saved with Status at IDM's 65 px (never resized) gets the wider default;
    /// a width someone chose stays.
    #[test]
    fn status_at_the_old_default_widens() {
        let saved = |status: f32| Layout {
            order: DEFAULT_ORDER.to_vec(),
            widths: vec![
                150.0, 20.0, 75.0, status, 75.0, 95.0, 65.0, 200.0, 145.0, 62.0, 64.0, 92.0, 100.0,
            ],
            visible: vec![true; COLS],
            sort: None,
            status_fits: None,
        };
        let mut st = ListState::default();
        st.apply(saved(65.0));
        assert_eq!(st.widths[STATUS], DEFAULT_WIDTHS[STATUS]);
        assert!(st.status_fits, "and it follows the font from now on");
        assert_eq!(st.layout().status_fits, Some(true));
        // Last Try Date's 65 px is its own default, not Status's.
        assert_eq!(st.widths[6], 65.0);
        for chosen in [80.0, 64.0, 200.0] {
            let mut st = ListState::default();
            st.apply(saved(chosen));
            assert_eq!(st.widths[STATUS], chosen);
            assert!(!st.status_fits);
        }
        // Saved since: the layout says whether Status keeps its default, whatever its width.
        let mut st = ListState::default();
        st.apply(Layout {
            status_fits: Some(false),
            ..saved(65.0)
        });
        assert_eq!(st.widths[STATUS], 65.0, "chosen, if at IDM's width");
        let mut st = ListState::default();
        st.apply(Layout {
            status_fits: Some(true),
            ..saved(163.0)
        });
        assert!(st.status_fits);
        assert_eq!(st.widths[STATUS], 163.0, "as fitted where it was saved");
        // A layout saved before #736 has no such field.
        let old: Layout = serde_json::from_str(
            r#"{"order":[0,1,2,3,4,5,6,7],"widths":[200,20,75,65,75,95,65,300],
                "visible":[true,true,true,true,true,true,true,true],"sort":null}"#,
        )
        .unwrap();
        assert_eq!(old.status_fits, None);
        // Columns as they first were: Status fits again.
        let mut st = ListState::default();
        st.apply(saved(80.0));
        st.reset_columns();
        assert!(st.status_fits);
    }

    /// #357: a layout saved between "Source" and the torrent columns gets them in the same
    /// place, and a layout that names a column twice is still ignored.
    #[test]
    fn a_layout_saved_before_the_torrent_columns_gets_them() {
        let old = Layout {
            order: vec![SOURCE, 0, 1, 2, 3, 4, 5, 6, ADDED, 7],
            widths: vec![
                62.0, 150.0, 20.0, 75.0, 65.0, 75.0, 95.0, 65.0, 125.0, 300.0,
            ],
            visible: vec![true; 10],
            sort: None,
            status_fits: None,
        };
        let mut st = ListState::default();
        st.apply(old);
        assert_eq!(
            st.order,
            [
                SOURCE, 0, 1, 2, 3, 4, DURATION, 5, UPLOAD, PEERS, RATIO, 6, ADDED, 7, SAVE_TO
            ]
        );
        assert!(st.widths[UPLOAD] > 0.0 && st.widths[PEERS] > 0.0 && st.widths[RATIO] > 0.0);
        // None of the torrent columns were in that layout, so all three get their defaults.
        assert_eq!(st.widths[UPLOAD], DEFAULT_WIDTHS[UPLOAD]);
        assert!(!st.visible[DURATION]);
        // A layout that names one column twice (and so misses another) is ignored whole.
        let bad = Layout {
            order: vec![SOURCE, 0, 1, 2, 3, 4, 5, 6, ADDED, 7, PEERS, PEERS],
            widths: vec![62.0; 12],
            visible: vec![true; 12],
            sort: None,
            status_fits: None,
        };
        let mut st = ListState::default();
        st.apply(bad);
        assert_eq!(st.order, DEFAULT_ORDER.to_vec(), "the default stands");
    }

    /// A layout saved by 0.5.2 (12 slots: Peers at 10, Share ratio at 11, sorted by Peers) must
    /// keep meaning what it meant: Peers is still Peers, with its own width and its sort. Upload
    /// speed takes the new, free slot and gets its default.
    #[test]
    fn a_layout_saved_by_052_keeps_peers_as_peers() {
        let old = Layout {
            order: vec![SOURCE, 0, 1, 2, 3, 4, 5, PEERS, RATIO, 6, ADDED, 7],
            widths: vec![
                150.0, 20.0, 75.0, 65.0, 75.0, 95.0, 65.0, 300.0, 145.0, 62.0, 64.0, 92.0,
            ],
            visible: vec![true; 12],
            sort: Some((PEERS, true)),
            status_fits: None,
        };
        let mut st = ListState::default();
        st.apply(old);
        assert_eq!(
            st.order,
            [
                SOURCE, 0, 1, 2, 3, 4, DURATION, 5, UPLOAD, PEERS, RATIO, 6, ADDED, 7, SAVE_TO
            ]
        );
        assert_eq!(
            st.widths[PEERS], 64.0,
            "Peers keeps the width 0.5.2 saved for it"
        );
        assert_eq!(st.widths[RATIO], 92.0, "Share ratio keeps its own");
        assert_eq!(
            st.widths[UPLOAD], DEFAULT_WIDTHS[UPLOAD],
            "the new slot gets its default"
        );
        assert_eq!(
            st.sort,
            Some((PEERS, true)),
            "a list sorted by Peers is still sorted by Peers"
        );
        assert_eq!(st.widths[SOURCE], 62.0, "the saved widths stay");
        assert_eq!(st.widths[ADDED], 145.0);
    }
}

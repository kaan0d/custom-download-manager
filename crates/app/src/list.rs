//! The download list's order: what it is sorted by (Arrange files), saved with the list.

/// Sort keys, by the slot each had as a column, so a saved sort still means what it meant:
/// File Name, Size, Status, Time left, Transfer rate, Last Try Date and Description are 0 and
/// 2 to 7.
pub const ADDED: usize = 8;
pub const SAVE_TO: usize = 13;
pub const FINISHED: usize = 14;
const SORTABLE: [usize; 10] = [0, 2, 3, 4, 5, 6, 7, ADDED, SAVE_TO, FINISHED];

#[derive(Default)]
pub struct ListState {
    /// Sort key and ascending?
    pub sort: Option<(usize, bool)>,
}

/// The part of the list state that is saved with the download list. Lists saved with columns
/// still load: their other fields are ignored.
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Layout {
    pub sort: Option<(usize, bool)>,
}

impl ListState {
    pub fn layout(&self) -> Layout {
        Layout { sort: self.sort }
    }

    /// Restore a saved sort; one by a column that is gone sorts by order of addition.
    pub fn apply(&mut self, l: Layout) {
        self.sort = l.sort.filter(|(c, _)| SORTABLE.contains(c));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_layout_with_columns_keeps_its_sort_and_drops_a_gone_one() {
        let old = r#"{"order":[9,0,1],"widths":[150.0],"visible":[true],"sort":[2,false],"status_fits":true}"#;
        let mut st = ListState::default();
        st.apply(serde_json::from_str(old).unwrap());
        assert_eq!(st.sort, Some((2, false)));
        st.apply(serde_json::from_str(r#"{"sort":[10,true]}"#).unwrap());
        assert_eq!(st.sort, None);
    }
}

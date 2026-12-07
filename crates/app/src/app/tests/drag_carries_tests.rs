use super::{Item, Status, drag_carries};
use std::path::PathBuf;

fn item(id: u64, status: Status, moved_away: bool) -> Item {
    let url = format!("http://127.0.0.1/{id}.bin").parse().unwrap();
    let mut i = Item::new(id, url, PathBuf::from(format!("D:/dl/{id}.bin")));
    i.status = status;
    i.moved_away = moved_away;
    i
}

/// #1210: a drag of the list's selection carries the finished downloads' files, in the
/// list's order; rows not finished, rows not selected and a file moved where CDM couldn't
/// follow stay out; a selection of unfinished rows only carries nothing.
#[test]
fn a_drag_carries_the_selected_finished_files_in_list_order() {
    let items = [
        item(1, Status::Complete, false),
        item(2, Status::Downloading, false),
        item(3, Status::Complete, false),
        item(4, Status::Complete, true),
        item(5, Status::Stopped, false),
        item(6, Status::Complete, false),
        item(7, Status::Error, false),
        item(8, Status::Queued, false),
    ];
    // The list shows them sorted otherwise than they were added.
    let rows = [6, 5, 4, 3, 2, 1, 7, 8];
    let all = |_: u64| true;
    let carried = drag_carries(&items, &rows, all);
    assert_eq!(
        carried,
        [6, 3, 1]
            .map(|id| (id, PathBuf::from(format!("D:/dl/{id}.bin"))))
            .to_vec()
    );
    let some = |id: u64| [1, 2, 5].contains(&id);
    assert_eq!(
        drag_carries(&items, &rows, some),
        vec![(1, PathBuf::from("D:/dl/1.bin"))]
    );
    let unfinished = |id: u64| [2, 5, 7, 8].contains(&id);
    assert!(drag_carries(&items, &rows, unfinished).is_empty());
    // Rows of another view (not in `rows`) aren't carried, even selected.
    assert_eq!(drag_carries(&items, &[3], all).len(), 1);
}

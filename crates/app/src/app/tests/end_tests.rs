use super::{EXIT_STOP_WAIT, saves_by};
use std::time::{Duration, Instant};

/// An Exit waits 10 s for the downloads' last saves; the session's end (4 s on Windows and
/// Linux) gives them its budget less the list's 1.2 s, and a deadline shorter than the list's
/// share leaves them none past it.
#[test]
fn the_session_end_splits_its_budget_between_the_downloads_and_the_list() {
    let began = Instant::now();
    assert_eq!(saves_by(began, None), began + EXIT_STOP_WAIT);
    assert_eq!(EXIT_STOP_WAIT, Duration::from_secs(10));
    {
        let deadline = began + super::SESSION_END;
        assert_eq!(
            saves_by(began, Some(deadline)),
            began + Duration::from_millis(2800)
        );
        assert_eq!(
            deadline - saves_by(began, Some(deadline)),
            super::SESSION_END_LIST
        );
    }
    let soon = began + Duration::from_millis(500);
    assert!(saves_by(began, Some(soon)) <= soon);
}

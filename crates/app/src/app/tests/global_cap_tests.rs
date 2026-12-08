use super::{helper_rate, share};

/// #708: a video's limit as it starts: the lower of its own and an even share of the limit with
/// the other helpers running.
#[test]
fn a_helper_starts_under_its_share_of_the_limit() {
    const K: u64 = 1024;
    assert_eq!(helper_rate(None, None, 0), None);
    assert_eq!(helper_rate(None, Some(500 * K), 0), Some(500 * K));
    assert_eq!(
        helper_rate(None, Some(500 * K), 1),
        Some(250 * K),
        "shared by two"
    );
    assert_eq!(
        helper_rate(None, Some(2 * K), 9),
        Some(K),
        "never under 1 KB/s"
    );
    // Its own limit: alone, or the lower of the two.
    assert_eq!(helper_rate(Some(100 * K), None, 3), Some(100 * K));
    assert_eq!(helper_rate(Some(100 * K), Some(500 * K), 1), Some(100 * K));
    assert_eq!(helper_rate(Some(400 * K), Some(500 * K), 1), Some(250 * K));
}

#[test]
fn each_side_gets_half_and_what_the_other_leaves() {
    let cap = 800 * 1024;
    assert_eq!(share(cap, 0.0), cap, "the other idle: all of it");
    assert_eq!(share(cap, 100.0 * 1024.0), 700 * 1024, "a slow other side");
    assert_eq!(share(cap, 300.0 * 1024.0), 500 * 1024);
    assert_eq!(share(cap, 400.0 * 1024.0), 400 * 1024);
    assert_eq!(
        share(cap, 350.0 * 1024.0),
        400 * 1024,
        "a wobble under its half"
    );
    assert_eq!(share(cap, 800.0 * 1024.0), 400 * 1024, "half at least");
    assert_eq!(
        share(cap, 5e9),
        400 * 1024,
        "the other measured over the cap"
    );
    assert_eq!(share(1024, 0.0), 1024);
    assert_eq!(share(1500, 1500.0), 1024, "at least 1 KB/s");
}

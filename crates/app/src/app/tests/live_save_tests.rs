//! A live stream stopped and saved by hand: CDM's own stops never fight its saving nor end its
//! recording for a speed limit, and a queue never starts again one whose saving failed.

use super::*;
use cdm_tools::video::LiveState;

/// A recording being saved is left alone by every stop of CDM's own (none would stop it, and
/// a start after would record over it); a recording is left alone by a new speed limit only
/// (it applies from its next start), while the download limit still stops it; every other
/// download is stopped as before.
#[test]
fn mdms_own_stops_spare_a_saving_and_a_speed_limit_spares_a_recording() {
    let why = AutoStop::SpeedLimit;
    assert!(auto_stop_spares(why, Some(LiveState::Saving)));
    assert!(!auto_stop_spares(why, None));
    assert!(auto_stop_spares(why, Some(LiveState::Recording)));
}

/// A stop of a live stream being recorded saves it and remembers that it did; a stop of
/// anything else (a live stream not recording yet, one already over, any other download)
/// stops it only.
#[test]
fn a_stop_of_a_recording_marks_it_saved() {
    let (rec, saving) = (Some(LiveState::Recording), Some(LiveState::Saving));
    assert!(halt_saved(rec, saving));
    // Its run ended just then: the save was a Stop, which leaves nothing to hold.
    assert!(halt_saved(rec, None));
    // Its recording began between the look and the stop.
    assert!(halt_saved(None, saving));
    // Saved already (a second Stop): still saved by hand.
    assert!(halt_saved(saving, saving));
    assert!(!halt_saved(None, None));
}

/// A site whose bot check refused one download rests (`crate::sitewait`): a running queue
/// starts none of that site's other files meanwhile, nor retries the refused one, and isn't
/// finished while they wait; another site's file starts as usual. When the rest is over, or
/// a file of that site finishes, the site's files start again.
#[test]
fn a_refused_site_rests_and_its_files_wait_in_the_queue() {
    let address = |n: &str| url::Url::parse(&format!("https://www.host.test/f/{n}")).unwrap();
    let mut items: Vec<Item> = (1..=3)
        .map(|id| {
            let name = format!("part{id}.rar");
            Item::new(id, address(&name), PathBuf::from(&name))
        })
        .collect();
    items[0].status = Status::Error;
    items[1].status = Status::Queued;
    items[2].status = Status::Queued;
    let mut other = Item::new(
        4,
        url::Url::parse("https://other.test/file.bin").unwrap(),
        PathBuf::from("file.bin"),
    );
    other.status = Status::Queued;
    items.push(other);
    let mut app = super::start_disk_tests::app_with(items);
    let now = Instant::now();
    app.failures.insert(1, now);
    assert_eq!(
        app.site_waits.refused("host.test", now),
        crate::sitewait::RESTS[0]
    );
    let q = Queue {
        items: vec![1, 2, 3, 4],
        running: true,
        files_at_once: 4,
        ..Queue::new("Main download queue")
    };
    let later = now + queue::RETRY_DELAY;
    let members = app.members(later);
    assert_eq!(
        queue::to_start(&q, |id| member_in(&members, id), later),
        [4]
    );
    assert!(!queue::finished(&q, |id| member_in(&members, id)));
    // The rest is over: the site's files start again, the refused one with them.
    let after = now + crate::sitewait::RESTS[0];
    let members = app.members(after);
    assert_eq!(
        queue::to_start(&q, |id| member_in(&members, id), after),
        [1, 2, 3, 4]
    );
    // A file of that site came through: no rest left.
    app.site_waits.refused("host.test", after);
    app.site_waits.worked("host.test");
    let members = app.members(after);
    assert_eq!(
        queue::to_start(&q, |id| member_in(&members, id), after),
        [1, 2, 3, 4]
    );
}

/// A live stream a stop began to save, whose saving failed (its recording left as it was), is
/// held in a running queue, and in one started anew, never retried; one that failed by itself
/// is retried as before; the user's own start of it is a start like any other.
#[test]
fn a_running_queue_never_retries_a_download_that_failed_after_its_stop() {
    let address = |n: &str| url::Url::parse(&format!("http://127.0.0.1:9/{n}")).unwrap();
    let mut saved = Item::new(1, address("live.mp4"), PathBuf::from("live.mp4"));
    saved.status = Status::Error;
    let mut failed = Item::new(2, address("file.bin"), PathBuf::from("file.bin"));
    failed.status = Status::Error;
    let mut app = super::start_disk_tests::app_with(vec![saved, failed]);
    // A queue's stop: not stopped by hand, saved all the same.
    app.saved_by_hand.insert(1);
    let now = Instant::now();
    assert_eq!(app.member_of(&app.items[0], now), Member::Held);
    assert!(matches!(
        app.member_of(&app.items[1], now),
        Member::Failed { .. }
    ));
    let q = Queue {
        items: vec![1, 2],
        running: true,
        ..Queue::new("Main download queue")
    };
    let members = app.members(now + queue::RETRY_DELAY);
    assert_eq!(
        queue::to_start(&q, |id| member_in(&members, id), now + queue::RETRY_DELAY),
        [2]
    );
    // The queue started anew (by hand, its start time, at login): still held.
    for q in &mut app.queues {
        q.items.retain(|id| *id == 1);
        q.running = false;
    }
    app.queues[0].items = vec![1];
    app.start_queue(0);
    assert!(app.queues[0].running);
    assert!(app.items[0].live.is_none());
    assert_eq!(app.member_of(&app.items[0], now), Member::Held);
    // The user's own start of it.
    app.start(1, false);
    assert!(!app.saved_by_hand.contains(&1));
    app.stop(1);
}

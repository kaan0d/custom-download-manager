use super::*;

fn queue(name: &str, items: &[u64], running: bool) -> Queue {
    Queue {
        items: items.to_vec(),
        running,
        ..Queue::new(name)
    }
}

/// #1164: Stop All turns off every running queue, so none starts its next download; their downloads stop with them, not by hand
/// (the queue goes on with them when started again); the rest stop by hand, once each.
#[test]
fn stop_all_stops_every_running_queue_too() {
    let queues = [
        queue("Main download queue", &[1, 2, 3], true),
        queue("Night queue", &[4], true),
        queue("Queue # 3", &[5, 6], false),
        queue("Queue # 4", &[7], true),
    ];
    // 1 and 4 run in their queues, 5 was started by hand in a queue that is off, 8 is in no
    // queue; 9 waits to start again by itself (a new speed limit), 8 too (listed twice).
    let (stop, by_hand) = stop_all_plan(&queues, [1, 4, 5, 8], [9, 8, 2]);
    assert_eq!(stop, [0, 1, 3]);
    assert_eq!(by_hand, [5, 8, 9]);
}

#[test]
fn nothing_running_stops_nothing() {
    let queues = [queue("Main download queue", &[1], false)];
    let (stop, by_hand) = stop_all_plan(&queues, [], []);
    assert!(stop.is_empty() && by_hand.is_empty());
}

/// "When all downloads finish" waits for what will start by itself: a restart for a new limit,
/// a queue member held only while its site rests, a delayed start. Stop All drops the delays.
#[test]
fn what_will_start_by_itself_counts_as_waiting() {
    let dir = tempfile::tempdir().unwrap();
    let (mut items, _) = super::delete_tests::three(dir.path());
    items[2].url = url::Url::parse("http://rest.test/c.bin").unwrap();
    let mut app = super::delete_tests::app_from_052(items, true);
    app.queues[0].items = vec![3];
    assert!(!app.something_to_start(), "a stopped queue's member");
    app.limit_restarts.push(1);
    assert!(app.something_to_start(), "a restart for a new limit");
    app.limit_restarts.clear();
    app.queues[0].running = true;
    let site = crate::sitewait::site_of(&app.items[2].url).unwrap();
    app.site_waits.refused(&site, Instant::now());
    assert!(app.something_to_start(), "held while its site rests");
    app.stopped_by_hand.insert(3);
    assert!(!app.something_to_start(), "held by hand");
    app.queues[0].running = false;
    app.delays.insert(3, i64::MAX);
    app.queue_delay = Some(i64::MAX);
    assert!(app.something_to_start() && app.can_stop_all());
    app.stop_all();
    assert!(app.queue_delay.is_none() && app.delays.is_empty());
    assert!(!app.something_to_start());
}

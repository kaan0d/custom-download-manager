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

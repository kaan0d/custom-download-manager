//! Starting MDM again (a graphics card lost, renderer.rs): the new copy starts with `/updated`
//! and waits for the old one to be gone before it takes the single-instance lock.

use std::time::{Duration, Instant};

/// The switch the new copy starts with.
pub const UPDATED: &str = "/updated";

/// The single-instance lock for a copy started again (`/updated`): the old copy may still be
/// saving and closing, so it is waited for (up to 20 s).
pub fn lock_after_update() -> Option<std::fs::File> {
    let start = Instant::now();
    loop {
        if let Some(lock) = mdm_ipc::instance_lock() {
            return Some(lock);
        }
        if start.elapsed() > Duration::from_secs(20) {
            return None;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

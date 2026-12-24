//! Shared Mutex helpers (poison recovery) + poll waits.

use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub fn lock_recover<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Poll `ready` every 50ms until true or `budget_ms` expires.
pub fn wait_until(budget_ms: u32, mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_millis(budget_ms as u64);
    loop {
        if ready() {
            return;
        }
        if Instant::now() >= deadline {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

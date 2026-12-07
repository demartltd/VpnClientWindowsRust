//! Shared Mutex helpers (poison recovery).

use std::sync::{Mutex, MutexGuard};

pub fn lock_recover<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

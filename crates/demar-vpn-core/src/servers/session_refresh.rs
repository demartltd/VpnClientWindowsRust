//! Session data TTL — parity C# `SessionRefreshPolicy` (600s).

use std::time::{Duration, Instant};

pub const TTL: Duration = Duration::from_secs(600);

pub fn is_stale(last: Option<Instant>, now: Instant) -> bool {
    match last {
        None => true,
        Some(t) => now.duration_since(t) >= TTL,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nil_is_stale() {
        let now = Instant::now();
        assert!(is_stale(None, now));
    }

    #[test]
    fn under_ttl_is_fresh() {
        let now = Instant::now();
        assert!(!is_stale(Some(now - Duration::from_secs(599)), now));
    }

    #[test]
    fn at_ttl_is_stale() {
        let now = Instant::now();
        assert!(is_stale(Some(now - Duration::from_secs(600)), now));
        assert!(is_stale(Some(now - Duration::from_secs(900)), now));
    }
}

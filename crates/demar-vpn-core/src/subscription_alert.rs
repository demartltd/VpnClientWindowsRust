//! Subscription upsell sheets — parity C# `SubscriptionAlertStore` + highlight.

use std::time::{SystemTime, UNIX_EPOCH};

use crate::auth_session;
use crate::i18n;
use crate::locale;
use crate::paths;
use crate::vpn_account;

pub const TRAFFIC_THRESHOLD_BYTES: i64 = 200 * 1024 * 1024;
pub const EXPIRY_EARLY_MAX_MS: i64 = 72 * 60 * 60 * 1000;
pub const EXPIRY_EARLY_MIN_MS: i64 = 24 * 60 * 60 * 1000;
pub const EXPIRY_FINAL_MAX_MS: i64 = 18 * 60 * 60 * 1000;
pub const EXPIRY_COOLDOWN_MS: i64 = 3 * 60 * 60 * 1000;
pub const TRAFFIC_COOLDOWN_MS: i64 = 6 * 60 * 60 * 1000;

const FALLBACK_EXPIRY_MS: i64 = 2 * 60 * 60 * 1000;
const FALLBACK_TRAFFIC_BYTES: i64 = 500 * 1024 * 1024;

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn expiry_path() -> std::path::PathBuf {
    paths::data_dir().join("sub_alert_expiry_at")
}

fn traffic_path() -> std::path::PathBuf {
    paths::data_dir().join("sub_alert_traffic_at")
}

fn read_at(path: &std::path::Path) -> i64 {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0)
}

fn can_show(path: &std::path::Path, cooldown_ms: i64, now: Option<i64>) -> bool {
    let last = read_at(path);
    last <= 0 || now.unwrap_or_else(now_ms) - last >= cooldown_ms
}

fn mark_shown(path: &std::path::Path, now: Option<i64>) {
    let _ = std::fs::create_dir_all(paths::data_dir());
    let _ = std::fs::write(path, now.unwrap_or_else(now_ms).to_string());
}

pub fn can_show_expiry() -> bool {
    can_show(&expiry_path(), EXPIRY_COOLDOWN_MS, None)
}

pub fn mark_expiry_shown() {
    mark_shown(&expiry_path(), None);
}

pub fn can_show_traffic() -> bool {
    can_show(&traffic_path(), TRAFFIC_COOLDOWN_MS, None)
}

pub fn mark_traffic_shown() {
    mark_shown(&traffic_path(), None);
}

pub fn millis_until_expiry(expires_at_iso: &str, now_ms: Option<i64>) -> Option<i64> {
    let exp = chrono::DateTime::parse_from_rfc3339(expires_at_iso.trim()).ok()?;
    let now = now_ms
        .and_then(|ms| chrono::DateTime::from_timestamp_millis(ms))
        .unwrap_or_else(chrono::Utc::now);
    Some(exp.with_timezone(&chrono::Utc).timestamp_millis() - now.timestamp_millis())
}

pub fn should_show_expiry(expires_at_iso: &str, now_ms: Option<i64>) -> bool {
    let Some(ms) = millis_until_expiry(expires_at_iso, now_ms) else {
        return false;
    };
    if ms <= 0 {
        return false;
    }
    // (24h, 72h] early · (18h, 24h] silent · (0, 18h] final
    (ms > EXPIRY_EARLY_MIN_MS && ms <= EXPIRY_EARLY_MAX_MS)
        || (ms >= 1 && ms <= EXPIRY_FINAL_MAX_MS)
}

pub fn should_show_traffic(used_bytes: i64) -> bool {
    used_bytes >= TRAFFIC_THRESHOLD_BYTES
}

/// Hours if ≥1h, otherwise minutes (at least 1).
pub fn remaining_time(ms: i64) -> (bool, i32) {
    let safe = ms.max(1);
    if safe >= 3_600_000 {
        (true, (safe / 3_600_000).max(1) as i32)
    } else {
        (false, (safe / 60_000).max(1) as i32)
    }
}

fn pick_plural(n: i32, one: &'static str, few: &'static str, many: &'static str) -> &'static str {
    if !locale::uses_slavic_plurals() {
        return if n == 1 { one } else { many };
    }
    let m100 = n.unsigned_abs() % 100;
    let m10 = m100 % 10;
    if (11..=14).contains(&m100) {
        many
    } else if m10 == 1 {
        one
    } else if (2..=4).contains(&m10) {
        few
    } else {
        many
    }
}

pub fn format_remaining(ms: i64) -> String {
    let (hours, amount) = remaining_time(ms);
    let key = if hours {
        pick_plural(amount, "{0} hour", "{0} hours_few", "{0} hours")
    } else {
        pick_plural(amount, "{0} minute", "{0} minutes_few", "{0} minutes")
    };
    i18n::t(key).replace("{0}", &amount.to_string())
}

fn expires_iso() -> Option<String> {
    vpn_account::account()
        .and_then(|a| a.vpn_expires_at)
        .or_else(|| auth_session::current().and_then(|s| s.vpn_expires_at))
}

fn is_free_subscription() -> bool {
    let sub = vpn_account::account()
        .and_then(|a| a.vpn_subscription)
        .or_else(|| auth_session::current().and_then(|s| s.vpn_subscription));
    sub.as_deref()
        .map(|v| v.eq_ignore_ascii_case("free"))
        .unwrap_or(true)
}

/// `0` = expiry, `1` = free traffic — parity C# `SubscriptionAlertHighlight`.
pub fn highlight(kind: u8) -> String {
    if kind == 0 {
        if let Some(iso) = expires_iso() {
            if let Some(ms) = millis_until_expiry(&iso, None) {
                if ms > 0 {
                    return format_remaining(ms);
                }
            }
        }
        format_remaining(FALLBACK_EXPIRY_MS)
    } else if let Some(t) = vpn_account::traffic() {
        vpn_account::format_bytes((t.limit_bytes - t.total).max(0))
    } else {
        vpn_account::format_bytes(FALLBACK_TRAFFIC_BYTES)
    }
}

/// Which alert to open now, if any (`0` expiry / `1` free). Marks cooldown on success.
pub fn evaluate() -> Option<u8> {
    if auth_session::current().is_none() {
        return None;
    }
    if !is_free_subscription() {
        let exp = expires_iso()?;
        if !should_show_expiry(&exp, None) || !can_show_expiry() {
            return None;
        }
        mark_expiry_shown();
        return Some(0);
    }
    let t = vpn_account::traffic()?;
    if !should_show_traffic(t.total) || !can_show_traffic() {
        return None;
    }
    mark_traffic_shown();
    Some(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_show_expiry_windows() {
        let now = chrono::DateTime::parse_from_rfc3339("2026-10-08T12:00:00Z")
            .unwrap()
            .timestamp_millis();
        assert!(should_show_expiry("2026-10-10T12:00:00Z", Some(now))); // 48h
        assert!(should_show_expiry("2026-10-11T12:00:00Z", Some(now))); // 72h
        assert!(!should_show_expiry("2026-10-11T13:00:00Z", Some(now))); // 73h
        assert!(should_show_expiry("2026-10-09T13:00:00Z", Some(now))); // 25h
        assert!(!should_show_expiry("2026-10-09T12:00:00Z", Some(now))); // 24h silent
        assert!(!should_show_expiry("2026-10-09T08:00:00Z", Some(now))); // 20h silent
        assert!(should_show_expiry("2026-10-09T06:00:00Z", Some(now))); // 18h
        assert!(should_show_expiry("2026-10-09T00:00:00Z", Some(now))); // 12h
        assert!(!should_show_expiry("2026-10-08T11:00:00Z", Some(now))); // expired
    }

    #[test]
    fn should_show_traffic_threshold() {
        assert!(!should_show_traffic(TRAFFIC_THRESHOLD_BYTES - 1));
        assert!(should_show_traffic(TRAFFIC_THRESHOLD_BYTES));
        assert!(should_show_traffic(TRAFFIC_THRESHOLD_BYTES + 1));
    }

    #[test]
    fn remaining_time_hours_or_minutes() {
        assert_eq!(remaining_time(5 * 60 * 60 * 1000), (true, 5));
        assert_eq!(remaining_time(45 * 60 * 1000), (false, 45));
        assert_eq!(remaining_time(59 * 60 * 1000), (false, 59));
    }
}

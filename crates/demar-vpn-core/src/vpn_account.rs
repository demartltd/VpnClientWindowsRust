//! VPN account / traffic / notify — parity C# `VpnAccountApi` + `AccountStore`.

use std::sync::Mutex;

use chrono::{Datelike, Local, TimeZone, Timelike};
use serde_json::{Map, Value};

use crate::app_log;
use crate::auth_repo;
use crate::auth_session;
use crate::http::{self, ApiError};

#[derive(Debug, Clone, PartialEq)]
pub struct VpnAccount {
    pub notify_news: bool,
    pub notify_important: bool,
    pub vpn_subscription: Option<String>,
    pub vpn_expires_at: Option<String>,
}

/// Subscription + expiry: AccountStore wins, else auth session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VpnProfile {
    pub subscription: Option<String>,
    pub expires_at: Option<String>,
}

impl VpnProfile {
    pub fn is_free(&self) -> bool {
        crate::domain::vpn::tun::is_free_subscription(self.subscription.as_deref(), None)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct VpnTrafficServer {
    pub name: String,
    pub bytes: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct VpnTraffic {
    pub y: i32,
    pub m: i32,
    pub servers: Vec<VpnTrafficServer>,
    pub total: i64,
    pub limit_bytes: i64,
}

struct Store {
    account: Option<VpnAccount>,
    traffic: Option<VpnTraffic>,
    loading: bool,
    gen: u64,
}

static STORE: Mutex<Store> = Mutex::new(Store {
    account: None,
    traffic: None,
    loading: false,
    gen: 0,
});

fn gate() -> std::sync::MutexGuard<'static, Store> {
    STORE.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn account() -> Option<VpnAccount> {
    gate().account.clone()
}

pub fn traffic() -> Option<VpnTraffic> {
    gate().traffic.clone()
}

pub fn loading() -> bool {
    gate().loading
}

pub fn clear() {
    let mut g = gate();
    g.gen += 1;
    g.account = None;
    g.traffic = None;
    g.loading = false;
}

pub fn apply_account(account: VpnAccount) {
    gate().account = Some(account);
}

pub fn apply_traffic(traffic: VpnTraffic) {
    gate().traffic = Some(traffic);
}

/// Account fields win over session — same rule as C# AccountPage / `is_free_subscription`.
pub fn profile_snapshot() -> VpnProfile {
    let account = account();
    let session = auth_session::current();
    VpnProfile {
        subscription: account
            .as_ref()
            .and_then(|a| a.vpn_subscription.clone())
            .or_else(|| session.as_ref().and_then(|s| s.vpn_subscription.clone())),
        expires_at: account
            .as_ref()
            .and_then(|a| a.vpn_expires_at.clone())
            .or_else(|| session.as_ref().and_then(|s| s.vpn_expires_at.clone())),
    }
}

pub fn profile_changed(before: &VpnProfile) -> bool {
    &profile_snapshot() != before
}

/// Merge non-empty API fields into store + session (never clears with None).
pub fn merge_vpn_profile(subscription: Option<String>, expires_at: Option<String>) -> bool {
    let sub = subscription
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let exp = expires_at
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    if sub.is_none() && exp.is_none() {
        return false;
    }
    let mut g = gate();
    let mut acc = g.account.clone().unwrap_or(VpnAccount {
        notify_news: true,
        notify_important: true,
        vpn_subscription: None,
        vpn_expires_at: None,
    });
    let mut changed = false;
    if let Some(s) = sub.filter(|s| acc.vpn_subscription.as_ref() != Some(s)) {
        acc.vpn_subscription = Some(s);
        changed = true;
    }
    if let Some(e) = exp.filter(|e| acc.vpn_expires_at.as_ref() != Some(e)) {
        acc.vpn_expires_at = Some(e);
        changed = true;
    }
    if !changed {
        return false;
    }
    g.account = Some(acc.clone());
    drop(g);
    auth_repo::update_vpn_profile(acc.vpn_subscription.clone(), acc.vpn_expires_at.clone());
    persist_snapshot(Some(&acc), None);
    true
}

fn persist_snapshot(account: Option<&VpnAccount>, traffic: Option<&VpnTraffic>) {
    let Some(uid) = auth_session::current().map(|s| s.user_id) else {
        return;
    };
    if let Some(a) = account {
        crate::servers::session_cache::save_account(a, &uid);
    }
    if let Some(t) = traffic {
        crate::servers::session_cache::save_traffic(t, &uid);
    }
}

fn post(path: &str, body: Value) -> Result<Map<String, Value>, ApiError> {
    http::post_json(&http::url(http::vpn_base(), path), &body)
}

pub fn fetch_account(user_id: &str, login_at: &str) -> Result<VpnAccount, ApiError> {
    Ok(parse_account(&post(
        "/vpn/account",
        http::session_body(user_id, login_at),
    )?))
}

pub fn fetch_traffic(user_id: &str, login_at: &str) -> Result<VpnTraffic, ApiError> {
    Ok(parse_traffic(&post(
        "/vpn/traffic",
        http::session_body(user_id, login_at),
    )?))
}

pub fn update_notify(
    user_id: &str,
    login_at: &str,
    notify_news: Option<bool>,
    notify_important: Option<bool>,
) -> Result<(bool, bool), ApiError> {
    let mut body = http::session_body(user_id, login_at);
    if let Some(obj) = body.as_object_mut() {
        if let Some(v) = notify_news {
            obj.insert("notifyNews".into(), Value::Bool(v));
        }
        if let Some(v) = notify_important {
            obj.insert("notifyImportant".into(), Value::Bool(v));
        }
    }
    let json = post("/vpn/notify", body)?;
    Ok((
        http::opt_bool(&json, "notifyNews", true),
        http::opt_bool(&json, "notifyImportant", true),
    ))
}

#[derive(Debug, Clone, PartialEq)]
pub struct PromoResult {
    pub result: String,
    pub message: String,
    pub subscription: Option<String>,
    pub expires_at: Option<String>,
    pub discount_percent: Option<i32>,
}

impl PromoResult {
    pub fn is_activated(&self) -> bool {
        self.result == "activated"
    }

    pub fn is_applied(&self) -> bool {
        self.result == "applied"
    }

    pub fn localized_message(&self) -> String {
        match self.result.as_str() {
            "activated" => crate::i18n::t("Promo code activated! Subscription has been applied."),
            "applied" => crate::i18n::t("Promo code applied."),
            "not_found" => crate::i18n::t("Promo code not found."),
            "already_used" => crate::i18n::t("This promo code has already been used."),
            "blocked_by_other" => crate::i18n::t("You cannot activate this promo code."),
            "expired" => crate::i18n::t("This promo code has expired."),
            _ => {
                let m = self.message.trim();
                if m.is_empty() {
                    crate::i18n::t("Promo code not found.")
                } else {
                    m.into()
                }
            }
        }
    }
}

/// Normalize promo input — parity C# `FilterPromoInput` / `ToUpperInvariant`.
pub fn normalize_promo_code(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .flat_map(|c| c.to_uppercase())
        .collect()
}

pub fn activate_promo(user_id: &str, login_at: &str, code: &str) -> Result<PromoResult, ApiError> {
    post_promo("/vpn/promo/activate", user_id, login_at, code)
}

/// Discount preview for checkout (does not consume the code).
pub fn apply_promo(user_id: &str, login_at: &str, code: &str) -> Result<PromoResult, ApiError> {
    post_promo("/vpn/promo/apply", user_id, login_at, code)
}

fn post_promo(
    path: &str,
    user_id: &str,
    login_at: &str,
    code: &str,
) -> Result<PromoResult, ApiError> {
    let mut body = http::session_body(user_id, login_at);
    if let Some(obj) = body.as_object_mut() {
        obj.insert("code".into(), Value::String(normalize_promo_code(code)));
    }
    Ok(parse_promo(&post(path, body)?))
}

pub fn parse_promo(json: &Map<String, Value>) -> PromoResult {
    let blank = |s: Option<String>| s.filter(|v| !v.trim().is_empty());
    let discount = http::opt_i32(json, "discountPercent").filter(|&d| d >= 0);
    PromoResult {
        result: http::opt_str(json, "result").unwrap_or_else(|| "not_found".into()),
        message: http::opt_str(json, "message").unwrap_or_default(),
        subscription: blank(http::opt_str(json, "subscription")),
        expires_at: blank(http::opt_str(json, "expiresAt")),
        discount_percent: discount,
    }
}

pub fn parse_account(json: &Map<String, Value>) -> VpnAccount {
    VpnAccount {
        notify_news: http::opt_bool(json, "notifyNews", true),
        notify_important: http::opt_bool(json, "notifyImportant", true),
        vpn_subscription: http::opt_str(json, "vpnSubscription"),
        vpn_expires_at: http::opt_str(json, "vpnExpiresAt"),
    }
}

pub fn parse_traffic(json: &Map<String, Value>) -> VpnTraffic {
    let mut servers = Vec::new();
    if let Some(Value::Array(arr)) = json.get("servers") {
        for item in arr {
            let Some(obj) = item.as_object() else {
                continue;
            };
            let Some(name) = http::opt_str(obj, "name") else {
                continue;
            };
            servers.push(VpnTrafficServer {
                name,
                bytes: http::opt_i64(obj, "bytes"),
            });
        }
    }
    VpnTraffic {
        y: http::opt_i32(json, "y").unwrap_or(0).max(0),
        m: http::opt_i32(json, "m").unwrap_or(0).max(0),
        servers,
        total: http::opt_i64(json, "total"),
        limit_bytes: http::opt_i64(json, "limitBytes"),
    }
}

pub fn format_bytes(bytes: i64) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let exp = ((bytes as f64).ln() / 1024f64.ln()).floor().clamp(1.0, 4.0) as i32;
    let value = bytes as f64 / 1024f64.powi(exp);
    let unit = match exp {
        1 => "KB",
        2 => "MB",
        3 => "GB",
        _ => "TB",
    };
    if value >= 100.0 {
        format!("{value:.0} {unit}")
    } else {
        format!("{value:.1} {unit}")
    }
}

pub fn capitalize_plan(raw: Option<&str>) -> String {
    let s = raw.map(str::trim).filter(|s| !s.is_empty()).unwrap_or("—");
    let mut chars = s.chars();
    match chars.next() {
        Some(c) => format!("{}{}", c.to_uppercase(), chars.as_str()),
        None => "—".into(),
    }
}

/// Expires line — API `vpnExpiresAt` (UTC ISO) → device local date+time.
/// Near: `Завтра, 3 Марта 2026, 15:04`; else `3 Марта 2026, 15:04 (5 дней)`.
pub fn format_expires(iso: Option<&str>, is_free: bool) -> Option<String> {
    if is_free {
        return None;
    }
    let iso = iso?.trim();
    if iso.is_empty() {
        return None;
    }
    let local = parse_expires_local(iso)?;
    let day = local.date_naive();
    let days = (day - Local::now().date_naive()).num_days();
    let month = capitalize_first(&month_name(day.month()));
    let formatted = format!(
        "{} {} {}, {:02}:{:02}",
        day.day(),
        month,
        day.year(),
        local.hour(),
        local.minute()
    );
    Some(match days {
        ..=0 => format!(
            "{}, {formatted}",
            capitalize_first(&crate::i18n::t("today"))
        ),
        1 => format!(
            "{}, {formatted}",
            capitalize_first(&crate::i18n::t("tomorrow"))
        ),
        2 => format!(
            "{}, {formatted}",
            capitalize_first(&crate::i18n::t("day after tomorrow"))
        ),
        n => format!("{formatted} ({})", in_days(n as i32)),
    })
}

fn parse_expires_local(iso: &str) -> Option<chrono::DateTime<Local>> {
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(iso) {
        return Some(dt.with_timezone(&Local));
    }
    // Date-only / truncated → local midnight
    let date = chrono::NaiveDate::parse_from_str(&iso[..iso.len().min(10)], "%Y-%m-%d").ok()?;
    Local
        .from_local_datetime(&date.and_hms_opt(0, 0, 0)?)
        .single()
}

fn capitalize_first(s: &str) -> String {
    let mut chars = s.trim().chars();
    match chars.next() {
        Some(c) => format!("{}{}", c.to_uppercase(), chars.as_str()),
        None => String::new(),
    }
}

fn month_name(month: u32) -> String {
    crate::i18n::t(match month {
        1 => "January",
        2 => "February",
        3 => "March",
        4 => "April",
        5 => "May",
        6 => "June",
        7 => "July",
        8 => "August",
        9 => "September",
        10 => "October",
        11 => "November",
        12 => "December",
        _ => "January",
    })
}

fn in_days(days: i32) -> String {
    let key = crate::locale::plural_key(days, "{0} day", "{0} days_few", "{0} days");
    crate::i18n::t(key).replace("{0}", &days.to_string())
}

/// Collapse to ≤6 slices: all if ≤6, else top-5 + Other — parity C# `PieSlices`.
pub fn pie_slices(servers: &[VpnTrafficServer], other_label: &str) -> Vec<(String, i64)> {
    if servers.len() <= 6 {
        return servers.iter().map(|s| (s.name.clone(), s.bytes)).collect();
    }
    let mut top: Vec<_> = servers
        .iter()
        .take(5)
        .map(|s| (s.name.clone(), s.bytes))
        .collect();
    let rest: i64 = servers.iter().skip(5).map(|s| s.bytes).sum();
    if rest > 0 {
        top.push((other_label.to_string(), rest));
    }
    top
}

/// Parity C# `AccountTrafficPreview`: `{total} / {limit} · {pct}%`.
pub fn traffic_subtitle(traffic: Option<&VpnTraffic>) -> String {
    let Some(t) = traffic else {
        return crate::i18n::t("Traffic unavailable");
    };
    if t.limit_bytes > 0 {
        let pct = ((t.total as f64 / t.limit_bytes as f64) * 100.0).clamp(0.0, 100.0) as i32;
        format!(
            "{} / {} · {pct}%",
            format_bytes(t.total),
            format_bytes(t.limit_bytes)
        )
    } else {
        format_bytes(t.total)
    }
}

/// Refresh account+traffic. Returns true if anything updated.
pub fn refresh(verbose: bool) -> bool {
    let Some(session) = auth_session::current() else {
        clear();
        return false;
    };

    let gen = {
        let mut g = gate();
        g.gen += 1;
        g.loading = true;
        g.gen
    };

    let account = fetch_account(&session.user_id, &session.login_at);
    let traffic = fetch_traffic(&session.user_id, &session.login_at);

    let mut err: Option<ApiError> = None;
    let account_ok = match account {
        Ok(a) => Some(a),
        Err(e) => {
            err = Some(e);
            None
        }
    };
    let traffic_ok = match traffic {
        Ok(t) => Some(t),
        Err(e) => {
            if err.is_none() {
                err = Some(e);
            }
            None
        }
    };

    {
        let mut g = gate();
        if gen != g.gen {
            return false;
        }
        if let Some(a) = account_ok.clone() {
            g.account = Some(a);
        }
        if let Some(t) = traffic_ok.clone() {
            g.traffic = Some(t);
        }
        g.loading = false;
    }

    if let Some(a) = &account_ok {
        auth_repo::update_vpn_profile(a.vpn_subscription.clone(), a.vpn_expires_at.clone());
    }
    persist_snapshot(account_ok.as_ref(), traffic_ok.as_ref());

    if let Some(e) = err {
        if e.is_session_invalid() {
            auth_repo::clear_local();
            clear();
            app_log::append("account: session revoked");
            return false;
        }
        app_log::append(&format!("account: refresh failed — {e}"));
    } else {
        app_log::append_ok(verbose, "account: refreshed");
    }

    account_ok.is_some() || traffic_ok.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::parse_object;

    #[test]
    fn parse_account_traffic() {
        let a = parse_account(&parse_object(
            r#"{"notifyNews":false,"notifyImportant":true,"vpnSubscription":"plus","vpnExpiresAt":"2026-12-01T00:00:00Z"}"#,
        ));
        assert!(!a.notify_news);
        assert_eq!(a.vpn_subscription.as_deref(), Some("plus"));

        let t = parse_traffic(&parse_object(
            r#"{"y":2026,"m":3,"total":1500,"limitBytes":10000,"servers":[{"name":"NL","bytes":900}]}"#,
        ));
        assert_eq!(t.total, 1500);
        assert_eq!(t.servers[0].name, "NL");
        assert_eq!(format_bytes(1536), "1.5 KB");
    }

    #[test]
    fn parse_promo_activated_and_applied() {
        let a = parse_promo(&parse_object(
            r#"{"result":"activated","message":"ok","subscription":"plus","expiresAt":"2027-01-01T00:00:00Z"}"#,
        ));
        assert!(a.is_activated());
        assert_eq!(a.subscription.as_deref(), Some("plus"));

        let d = parse_promo(&parse_object(
            r#"{"result":"applied","message":"","discountPercent":10}"#,
        ));
        assert!(d.is_applied());
        assert_eq!(d.discount_percent, Some(10));

        let miss = parse_promo(&parse_object(r#"{}"#));
        assert_eq!(miss.result, "not_found");
        assert_eq!(normalize_promo_code(" demar-10 "), "DEMAR10");
    }

    #[test]
    fn merge_vpn_profile_updates_and_skips_blank() {
        clear();
        assert!(!merge_vpn_profile(None, None));
        assert!(!merge_vpn_profile(Some("  ".into()), Some("".into())));
        assert!(merge_vpn_profile(
            Some("plus".into()),
            Some("2027-01-01T00:00:00Z".into())
        ));
        let a = account().expect("merged");
        assert_eq!(a.vpn_subscription.as_deref(), Some("plus"));
        assert_eq!(a.vpn_expires_at.as_deref(), Some("2027-01-01T00:00:00Z"));
        assert!(!merge_vpn_profile(
            Some("plus".into()),
            Some("2027-01-01T00:00:00Z".into())
        ));
        let before = profile_snapshot();
        assert!(merge_vpn_profile(None, Some("2028-06-01T00:00:00Z".into())));
        assert!(profile_changed(&before));
        clear();
    }
}

//! VPN account / traffic / notify — parity C# `VpnAccountApi` + `AccountStore`.

use std::sync::Mutex;

use serde_json::{json, Map, Value};

use crate::app_log;
use crate::auth_repo;
use crate::auth_session;
use crate::http::{self, AuthError};

#[derive(Debug, Clone, PartialEq)]
pub struct VpnAccount {
    pub notify_news: bool,
    pub notify_important: bool,
    pub vpn_subscription: Option<String>,
    pub vpn_expires_at: Option<String>,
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

fn session_body(user_id: &str, login_at: &str) -> Value {
    json!({ "userId": user_id, "loginAt": login_at })
}

fn post(path: &str, body: Value) -> Result<Map<String, Value>, AuthError> {
    http::post_json(
        &format!("{}{path}", http::vpn_base().trim_end_matches('/')),
        &body,
    )
}

pub fn fetch_account(user_id: &str, login_at: &str) -> Result<VpnAccount, AuthError> {
    Ok(parse_account(&post("/vpn/account", session_body(user_id, login_at))?))
}

pub fn fetch_traffic(user_id: &str, login_at: &str) -> Result<VpnTraffic, AuthError> {
    Ok(parse_traffic(&post("/vpn/traffic", session_body(user_id, login_at))?))
}

pub fn update_notify(
    user_id: &str,
    login_at: &str,
    notify_news: Option<bool>,
    notify_important: Option<bool>,
) -> Result<(bool, bool), AuthError> {
    let mut body = session_body(user_id, login_at);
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
            let Some(obj) = item.as_object() else { continue };
            let Some(name) = http::opt_str(obj, "name") else { continue };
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

/// Local long date + relative days — parity C# `FormatExpires` (`{date} ({relative})`).
pub fn format_expires(iso: Option<&str>, is_free: bool) -> Option<String> {
    if is_free {
        return None;
    }
    let iso = iso?.trim();
    if iso.is_empty() {
        return None;
    }
    let date = if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(iso) {
        dt.date_naive()
    } else {
        chrono::NaiveDate::parse_from_str(&iso[..iso.len().min(10)], "%Y-%m-%d").ok()?
    };
    let days = (date - chrono::Utc::now().date_naive()).num_days();
    let relative = if days > 0 {
        in_days(days as i32)
    } else {
        crate::i18n::t("today")
    };
    // Long-ish date (C# `D`); English month names without chrono-locale.
    let formatted = date.format("%d %B %Y").to_string();
    Some(format!("{formatted} ({relative})"))
}

fn in_days(days: i32) -> String {
    let key = if !crate::locale::uses_slavic_plurals() {
        if days == 1 {
            "{0} day"
        } else {
            "{0} days"
        }
    } else {
        let n = days.unsigned_abs() % 100;
        let n1 = n % 10;
        if (11..=14).contains(&n) {
            "{0} days"
        } else if n1 == 1 {
            "{0} day"
        } else if (2..=4).contains(&n1) {
            "{0} days_few"
        } else {
            "{0} days"
        }
    };
    crate::i18n::t(key).replace("{0}", &days.to_string())
}

/// Collapse to ≤6 slices: all if ≤6, else top-5 + Other — parity C# `PieSlices`.
pub fn pie_slices(servers: &[VpnTrafficServer], other_label: &str) -> Vec<(String, i64)> {
    if servers.len() <= 6 {
        return servers
            .iter()
            .map(|s| (s.name.clone(), s.bytes))
            .collect();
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
pub fn refresh() -> bool {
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

    let mut err: Option<AuthError> = None;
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

    if let Some(e) = err {
        if e.is_session_invalid() {
            auth_repo::clear_local();
            clear();
            app_log::append("account: session revoked");
            return false;
        }
        app_log::append(&format!("account: refresh failed — {e}"));
    } else {
        app_log::append("account: refreshed");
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
}

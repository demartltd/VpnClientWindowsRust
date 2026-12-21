//! Shared Demar API HTTP — parity C# `DemarHttp`.

use std::sync::OnceLock;
use std::time::Duration;

use serde_json::{Map, Value};
use ureq::Agent;

use crate::app_log;
use crate::env::DemarEnv;
use crate::version;

pub const CLIENT_ID: &str = "demar-vpn";
const HTTP_CONNECT_MS: u64 = 15_000;
const HTTP_READ_MS: u64 = 25_000;

static ENV: OnceLock<DemarEnv> = OnceLock::new();
static AGENT: OnceLock<Agent> = OnceLock::new();

#[derive(Debug, Clone)]
pub struct ApiError {
    pub message: String,
    pub status: u16,
    pub hint: Option<String>,
    pub retry_after: Option<i32>,
}

impl ApiError {
    pub fn is_session_invalid(&self) -> bool {
        self.status == 401
    }

    pub fn missing(field: &str) -> Self {
        Self {
            message: format!("Missing {field}"),
            status: 0,
            hint: None,
            retry_after: None,
        }
    }

    pub fn network() -> Self {
        Self {
            message: "No connection to the server. Check the internet and try again".into(),
            status: 0,
            hint: None,
            retry_after: None,
        }
    }

    pub fn generic() -> Self {
        Self {
            message: "Could not sign in. Try again".into(),
            status: 0,
            hint: None,
            retry_after: None,
        }
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ApiError {}

pub fn init(env: DemarEnv) {
    let _ = ENV.set(env);
    let _ = AGENT.set(
        Agent::config_builder()
            .timeout_global(Some(Duration::from_millis(HTTP_CONNECT_MS + HTTP_READ_MS)))
            .http_status_as_error(false)
            .build()
            .new_agent(),
    );
}

pub fn env() -> &'static DemarEnv {
    ENV.get().expect("DemarHttp::init")
}

pub fn try_vpn_base() -> Option<&'static str> {
    ENV.get().map(|e| e.vpn_api_base.as_str())
}

pub fn auth_base() -> &'static str {
    &env().auth_api_base
}

pub fn vpn_base() -> &'static str {
    &env().vpn_api_base
}

pub fn account_base() -> &'static str {
    &env().account_api_base
}

pub fn oauth_return() -> String {
    url(account_base(), "/auth/app/complete")
}

/// Join API base + path (`/foo` or `foo`) without double slashes.
pub fn url(base: &str, path: &str) -> String {
    let base = base.trim_end_matches('/');
    if path.is_empty() {
        return base.to_string();
    }
    if path.starts_with('/') {
        format!("{base}{path}")
    } else {
        format!("{base}/{path}")
    }
}

/// Shared session body for Demar VPN POST endpoints.
pub fn session_body(user_id: &str, login_at: &str) -> Value {
    serde_json::json!({ "userId": user_id, "loginAt": login_at })
}

pub fn user_agent() -> String {
    let pc = sanitize_token(std::env::var("COMPUTERNAME").ok().as_deref(), "PC");
    let user = sanitize_token(std::env::var("USERNAME").ok().as_deref(), "user");
    let s = format!("{pc} ({user}) - DemarVPN ({}) (Windows)", version::name());
    if s.len() <= 120 {
        s
    } else {
        s.chars().take(120).collect()
    }
}

fn sanitize_token(raw: Option<&str>, fallback: &str) -> String {
    let Some(raw) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return fallback.into();
    };
    let s: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        .collect();
    if s.is_empty() {
        fallback.into()
    } else {
        s
    }
}

fn agent() -> &'static Agent {
    AGENT.get().expect("DemarHttp::init")
}

pub fn post_json(url: &str, body: &Value) -> Result<Map<String, Value>, ApiError> {
    let req = agent()
        .post(url)
        .header("Accept", "application/json")
        .header("X-Demar-Client", CLIENT_ID)
        .header("User-Agent", &user_agent());
    finish(req.send_json(body))
}

pub fn get_json(url: &str, bearer: Option<&str>) -> Result<Map<String, Value>, ApiError> {
    let mut req = agent()
        .get(url)
        .header("Accept", "application/json")
        .header("X-Demar-Client", CLIENT_ID)
        .header("User-Agent", &user_agent());
    if let Some(tok) = bearer {
        req = req.header("Authorization", &format!("Bearer {tok}"));
    }
    finish(req.call())
}

/// Raw GET body (e.g. `GET /tun`) — parity C# `DemarHttp.GetStringAsync`.
pub fn get_text(url: &str) -> Result<String, ApiError> {
    let req = agent()
        .get(url)
        .header("Accept", "application/json")
        .header("X-Demar-Client", CLIENT_ID)
        .header("User-Agent", &user_agent());
    let (status, raw) = read_status_body(req.call())?;
    if !(200..300).contains(&status) {
        app_log::append(&format!("auth http: {status} get_text"));
        return Err(ApiError {
            message: format!("HTTP {status}"),
            status,
            hint: None,
            retry_after: None,
        });
    }
    Ok(raw)
}

fn read_status_body(
    result: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
) -> Result<(u16, String), ApiError> {
    let mut resp = match result {
        Ok(r) => r,
        Err(ureq::Error::Timeout(_)) => {
            app_log::append("auth http: timeout");
            return Err(ApiError::network());
        }
        Err(e) => {
            app_log::append(&format!("auth http: network — {e}"));
            return Err(ApiError::network());
        }
    };
    let status = resp.status().as_u16();
    let raw = resp
        .body_mut()
        .read_to_string()
        .map_err(|_| ApiError::generic())?;
    Ok((status, raw))
}

fn finish(
    result: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
) -> Result<Map<String, Value>, ApiError> {
    let (status, raw) = read_status_body(result)?;
    let json = parse_object(&raw);
    if !(200..300).contains(&status) {
        let message = opt_str(&json, "error").unwrap_or_else(|| format!("HTTP {status}"));
        let retry = opt_i32(&json, "retryAfterSeconds").filter(|&n| n > 0);
        let hint = opt_str(&json, "hint");
        app_log::append(&format!(
            "auth http: {status} {message} hint={}",
            hint.as_deref().unwrap_or("-")
        ));
        return Err(ApiError {
            message,
            status,
            hint,
            retry_after: retry,
        });
    }
    Ok(json)
}

pub fn parse_object(raw: &str) -> Map<String, Value> {
    match serde_json::from_str::<Value>(if raw.trim().is_empty() { "{}" } else { raw }) {
        Ok(Value::Object(m)) => m,
        _ => Map::new(),
    }
}

pub fn opt_str(json: &Map<String, Value>, key: &str) -> Option<String> {
    match json.get(key)? {
        Value::Null => None,
        Value::String(s) => {
            let t = s.trim();
            if t.is_empty() || t == "null" {
                None
            } else {
                Some(t.to_string())
            }
        }
        other => {
            let s = other.to_string();
            let t = s.trim().trim_matches('"');
            if t.is_empty() || t == "null" {
                None
            } else {
                Some(t.to_string())
            }
        }
    }
}

pub fn opt_i32(json: &Map<String, Value>, key: &str) -> Option<i32> {
    match json.get(key)? {
        Value::Number(n) => n.as_i64().map(|v| v as i32),
        Value::String(s) => s.parse().ok(),
        _ => None,
    }
}

pub fn opt_i64(json: &Map<String, Value>, key: &str) -> i64 {
    match json.get(key) {
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0).max(0),
        Some(Value::String(s)) => s.parse::<i64>().unwrap_or(0).max(0),
        _ => 0,
    }
}

pub fn opt_bool(json: &Map<String, Value>, key: &str, default: bool) -> bool {
    match json.get(key) {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_i64().map(|v| v != 0).unwrap_or(default),
        Some(Value::String(s)) => match s.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" => true,
            "0" | "false" | "no" => false,
            _ => default,
        },
        None | Some(Value::Null) => default,
        _ => default,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_error_fields() {
        let json = parse_object(r#"{"error":"nope","hint":"register","retryAfterSeconds":3}"#);
        assert_eq!(opt_str(&json, "error").as_deref(), Some("nope"));
        assert_eq!(opt_str(&json, "hint").as_deref(), Some("register"));
        assert_eq!(opt_i32(&json, "retryAfterSeconds"), Some(3));
    }
}

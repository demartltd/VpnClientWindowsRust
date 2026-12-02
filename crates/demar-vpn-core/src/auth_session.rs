//! Auth session persistence — parity C# `AuthSessionStore` (PascalCase JSON).

use std::fs;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::auth_api::SessionExchange;
use crate::paths;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct AuthSessionData {
    pub user_id: String,
    pub login_at: String,
    pub username: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vpn_subscription: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vpn_expires_at: Option<String>,
}

static SESSION: Mutex<Option<AuthSessionData>> = Mutex::new(None);

fn gate() -> std::sync::MutexGuard<'static, Option<AuthSessionData>> {
    SESSION.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn current() -> Option<AuthSessionData> {
    gate().clone()
}

pub fn load() {
    let mut g = gate();
    *g = match fs::read_to_string(paths::auth_session_path()) {
        Ok(raw) => match serde_json::from_str::<AuthSessionData>(&raw) {
            Ok(data)
                if !data.user_id.trim().is_empty() && !data.login_at.trim().is_empty() =>
            {
                let username = if data.username.trim().is_empty() {
                    data.user_id.clone()
                } else {
                    data.username
                };
                Some(AuthSessionData { username, ..data })
            }
            _ => None,
        },
        Err(_) => None,
    };
}

pub fn save(exchange: &SessionExchange) {
    let session = AuthSessionData {
        user_id: exchange.user_id.clone(),
        login_at: exchange.login_at.clone(),
        username: exchange
            .username
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(exchange.user_id.as_str())
            .to_string(),
        vpn_subscription: exchange.vpn_subscription.clone(),
        vpn_expires_at: exchange.vpn_expires_at.clone(),
    };
    let path = paths::auth_session_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(raw) = serde_json::to_string(&session) {
        let _ = fs::write(&path, raw);
    }
    *gate() = Some(session);
}

pub fn update_vpn_profile(vpn_subscription: Option<String>, vpn_expires_at: Option<String>) {
    let mut g = gate();
    let Some(cur) = g.as_mut() else { return };
    cur.vpn_subscription = vpn_subscription;
    cur.vpn_expires_at = vpn_expires_at;
    let path = paths::auth_session_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(raw) = serde_json::to_string(cur) {
        let _ = fs::write(path, raw);
    }
}

pub fn clear() {
    *gate() = None;
    let _ = fs::remove_file(paths::auth_session_path());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pascal_case_roundtrip() {
        let raw = r#"{"UserId":"u","LoginAt":"t","Username":"n","VpnSubscription":"free"}"#;
        let data: AuthSessionData = serde_json::from_str(raw).unwrap();
        assert_eq!(data.user_id, "u");
        assert_eq!(data.vpn_subscription.as_deref(), Some("free"));
        let out = serde_json::to_string(&data).unwrap();
        assert!(out.contains("\"UserId\""));
        assert!(out.contains("\"LoginAt\""));
    }
}

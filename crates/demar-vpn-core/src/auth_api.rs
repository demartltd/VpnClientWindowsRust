//! Auth API — parity C# `AuthApi`.

use serde_json::{json, Map, Value};

use crate::http::{self, AuthError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionExchange {
    pub user_id: String,
    pub login_at: String,
    pub username: Option<String>,
    pub vpn_subscription: Option<String>,
    pub vpn_expires_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EmailConfirmResult {
    NeedsTotp { challenge_token: String },
    Ready { exchange_code: String },
}

pub fn telegram_oauth_start_url() -> String {
    let return_to = urlencoding(&http::oauth_return());
    let ua = urlencoding(&http::user_agent());
    format!(
        "{}/auth/oauth/telegram/start?return_to={return_to}&client={}&ua={ua}",
        http::auth_base().trim_end_matches('/'),
        http::CLIENT_ID
    )
}

pub fn send_email(email: &str, purpose: &str) -> Result<(), AuthError> {
    http::post_json(
        &format!(
            "{}/auth/mobile/email/send",
            http::auth_base().trim_end_matches('/')
        ),
        &json!({ "email": email, "purpose": purpose }),
    )?;
    Ok(())
}

pub fn confirm_email(email: &str, code: &str) -> Result<EmailConfirmResult, AuthError> {
    let json = http::post_json(
        &format!(
            "{}/auth/mobile/email/confirm",
            http::auth_base().trim_end_matches('/')
        ),
        &json!({ "email": email, "code": code }),
    )?;
    if http::opt_bool(&json, "requiresTotp", false) {
        let challenge_token = http::opt_str(&json, "challengeToken")
            .ok_or_else(|| AuthError {
                message: "Missing challengeToken".into(),
                status: 0,
                hint: None,
                retry_after: None,
            })?;
        return Ok(EmailConfirmResult::NeedsTotp { challenge_token });
    }
    let exchange_code = http::opt_str(&json, "exchangeCode").ok_or_else(|| AuthError {
        message: "Missing exchangeCode".into(),
        status: 0,
        hint: None,
        retry_after: None,
    })?;
    Ok(EmailConfirmResult::Ready { exchange_code })
}

pub fn verify_totp(challenge_token: &str, code: &str) -> Result<String, AuthError> {
    let json = http::post_json(
        &format!(
            "{}/auth/mobile/totp/verify",
            http::auth_base().trim_end_matches('/')
        ),
        &json!({ "challengeToken": challenge_token, "code": code }),
    )?;
    http::opt_str(&json, "exchangeCode").ok_or_else(|| AuthError {
        message: "Missing exchangeCode".into(),
        status: 0,
        hint: None,
        retry_after: None,
    })
}

pub fn exchange_session(code: &str) -> Result<SessionExchange, AuthError> {
    let json = http::post_json(
        &format!(
            "{}/auth/mobile/session/exchange",
            http::auth_base().trim_end_matches('/')
        ),
        &json!({ "code": code }),
    )?;
    parse_session(&json)
}

pub fn check_session(user_id: &str, login_at: &str) -> Result<SessionExchange, AuthError> {
    let json = http::post_json(
        &format!(
            "{}/auth/mobile/session/check",
            http::auth_base().trim_end_matches('/')
        ),
        &json!({ "userId": user_id, "loginAt": login_at }),
    )?;
    parse_session(&json)
}

pub fn logout_session(user_id: &str, login_at: &str) -> Result<(), AuthError> {
    http::post_json(
        &format!(
            "{}/auth/mobile/session/logout",
            http::auth_base().trim_end_matches('/')
        ),
        &json!({ "userId": user_id, "loginAt": login_at }),
    )?;
    Ok(())
}

pub fn session_from_client_token(token: &str) -> Result<SessionExchange, AuthError> {
    let json = http::get_json(
        &format!(
            "{}/api/auth/client/me",
            http::account_base().trim_end_matches('/')
        ),
        Some(token),
    )?;
    let login_at = http::opt_str(&json, "loginAt").ok_or_else(|| AuthError {
        message: "Missing loginAt".into(),
        status: 0,
        hint: None,
        retry_after: None,
    })?;
    let profile = json.get("profile").and_then(Value::as_object).ok_or_else(|| AuthError {
        message: "Missing profile".into(),
        status: 0,
        hint: None,
        retry_after: None,
    })?;
    let user_id = http::opt_str(profile, "id").ok_or_else(|| AuthError {
        message: "Missing userId".into(),
        status: 0,
        hint: None,
        retry_after: None,
    })?;
    let username = http::opt_str(profile, "username");
    let (vpn_subscription, vpn_expires_at) = match profile.get("vpn").and_then(Value::as_object) {
        Some(vpn) => (
            http::opt_str(vpn, "subscription"),
            http::opt_str(vpn, "expiresAt"),
        ),
        None => (None, None),
    };
    Ok(SessionExchange {
        user_id,
        login_at,
        username,
        vpn_subscription,
        vpn_expires_at,
    })
}

pub fn parse_session(json: &Map<String, Value>) -> Result<SessionExchange, AuthError> {
    let user_id = http::opt_str(json, "userId").ok_or_else(|| AuthError {
        message: "Missing userId".into(),
        status: 0,
        hint: None,
        retry_after: None,
    })?;
    let login_at = http::opt_str(json, "loginAt").ok_or_else(|| AuthError {
        message: "Missing loginAt".into(),
        status: 0,
        hint: None,
        retry_after: None,
    })?;
    Ok(SessionExchange {
        user_id,
        login_at,
        username: http::opt_str(json, "username"),
        vpn_subscription: http::opt_str(json, "vpnSubscription"),
        vpn_expires_at: http::opt_str(json, "vpnExpiresAt"),
    })
}

fn urlencoding(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::parse_object;

    #[test]
    fn parse_session_fields() {
        let json = parse_object(
            r#"{"userId":"u1","loginAt":"t1","username":"bob","vpnSubscription":"plus","vpnExpiresAt":"2026-01-01"}"#,
        );
        let s = parse_session(&json).unwrap();
        assert_eq!(s.user_id, "u1");
        assert_eq!(s.username.as_deref(), Some("bob"));
        assert_eq!(s.vpn_subscription.as_deref(), Some("plus"));
    }

    #[test]
    fn confirm_needs_totp_shape() {
        let json = parse_object(r#"{"requiresTotp":true,"challengeToken":"ch"}"#);
        assert!(http::opt_bool(&json, "requiresTotp", false));
        assert_eq!(http::opt_str(&json, "challengeToken").as_deref(), Some("ch"));
    }
}

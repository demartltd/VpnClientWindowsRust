//! Auth orchestration — parity C# `AuthRepository`.

use crate::app_log;
use crate::auth_api::{self, EmailConfirmResult, SessionExchange};
use crate::auth_session::{self, AuthSessionData};
use crate::http::AuthError;

pub fn session() -> Option<AuthSessionData> {
    auth_session::current()
}

pub fn is_signed_in() -> bool {
    session().is_some()
}

/// Returns true if local session should stay (valid or network fail). False = signed out.
pub fn refresh_session() -> bool {
    let Some(current) = auth_session::current() else {
        return false;
    };
    match auth_api::check_session(&current.user_id, &current.login_at) {
        Ok(checked) => {
            auth_session::save(&checked);
            true
        }
        Err(e) if e.is_session_invalid() => {
            clear_local();
            app_log::append("auth: session inactive — signed out");
            false
        }
        Err(e) => {
            app_log::append(&format!("auth: session check failed — {e}"));
            true
        }
    }
}

pub fn send_email(email: &str, purpose: &str) -> Result<(), AuthError> {
    auth_api::send_email(&email.trim().to_ascii_lowercase(), purpose)?;
    app_log::append(&format!("auth: email OTP sent ({purpose})"));
    Ok(())
}

pub fn confirm_email(email: &str, code: &str) -> Result<EmailConfirmResult, AuthError> {
    let result =
        auth_api::confirm_email(&email.trim().to_ascii_lowercase(), code.trim())?;
    if let EmailConfirmResult::Ready { exchange_code } = &result {
        complete_exchange(exchange_code)?;
    }
    Ok(result)
}

pub fn verify_totp(challenge_token: &str, code: &str) -> Result<(), AuthError> {
    let exchange_code = auth_api::verify_totp(challenge_token, code.trim())?;
    complete_exchange(&exchange_code)
}

pub fn complete_exchange(code: &str) -> Result<(), AuthError> {
    let exchange = auth_api::exchange_session(code.trim())?;
    auth_session::save(&exchange);
    app_log::append(&format!("auth: signed in as {}", exchange.user_id));
    Ok(())
}

pub fn complete_client_token(token: &str) -> Result<(), AuthError> {
    let exchange = auth_api::session_from_client_token(token.trim())?;
    auth_session::save(&exchange);
    app_log::append(&format!(
        "auth: signed in as {} (oauth token)",
        exchange.user_id
    ));
    Ok(())
}

pub fn sign_out() {
    if let Some(current) = auth_session::current() {
        if let Err(e) = auth_api::logout_session(&current.user_id, &current.login_at) {
            app_log::append(&format!("auth: logout API failed — {e}"));
        }
    }
    clear_local();
}

pub fn update_vpn_profile(vpn_subscription: Option<String>, vpn_expires_at: Option<String>) {
    auth_session::update_vpn_profile(vpn_subscription, vpn_expires_at);
}

pub fn clear_local() {
    auth_session::clear();
    app_log::append("auth: signed out");
}

pub fn save_exchange(exchange: &SessionExchange) {
    auth_session::save(exchange);
}

//! Email OTP / TOTP / register login flow.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::thread;

use demar_vpn_core::http::ApiError;
use demar_vpn_core::{auth_repo, i18n};
use slint::{ComponentHandle, SharedString, Weak};

use crate::snackbar::{self, Kind as SnackKind};
use crate::AppWindow;

use super::account::{apply_account_ui, refresh_account_async, suppress_notify};

pub(super) static REGISTERING: AtomicBool = AtomicBool::new(false);
pub(super) static CHALLENGE: Mutex<Option<String>> = Mutex::new(None);

pub fn looks_like_email(email: &str) -> bool {
    email.contains('@') && email.contains('.') && email.len() >= 5
}

pub fn reset_login(ui: &AppWindow) {
    REGISTERING.store(false, Ordering::SeqCst);
    *CHALLENGE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    ui.set_login_step(0);
    ui.set_login_email(SharedString::default());
    ui.set_login_otp(SharedString::default());
    ui.set_login_totp(SharedString::default());
    ui.set_login_error(SharedString::default());
    ui.set_login_register_body(SharedString::default());
    ui.set_login_busy(false);
}

pub fn open_login(ui: &AppWindow) {
    reset_login(ui);
    ui.set_login_open(true);
}

pub(super) fn finish_signed_in(ui: &AppWindow) {
    ui.set_login_open(false);
    reset_login(ui);
    suppress_notify(true);
    apply_account_ui(ui);
    crate::servers_bridge::apply_ui(ui);
    suppress_notify(false);
    snackbar::show(SnackKind::Success, i18n::t("Signed in"));
    refresh_account_async(ui.as_weak());
    crate::servers_bridge::refresh_async(ui.as_weak(), true);
    crate::tun_bridge::bootstrap_refresh(ui.as_weak());
}

pub enum AuthBg {
    OtpSent { email: String, registering: bool },
    NeedsRegister { email: String },
    NeedsTotp { token: String },
    SignedIn,
}

pub fn run_auth_bg(
    ui_weak: Weak<AppWindow>,
    work: impl FnOnce() -> Result<AuthBg, ApiError> + Send + 'static,
) {
    if let Some(ui) = ui_weak.upgrade() {
        ui.set_login_busy(true);
        ui.set_login_error(SharedString::default());
    }
    thread::spawn(move || {
        let result = work();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            ui.set_login_busy(false);
            match result {
                Ok(AuthBg::OtpSent {
                    email,
                    registering,
                }) => {
                    REGISTERING.store(registering, Ordering::SeqCst);
                    ui.set_login_email(email.into());
                    ui.set_login_step(2);
                    ui.set_login_otp(SharedString::default());
                }
                Ok(AuthBg::NeedsRegister { email }) => {
                    let body = i18n::t("Create a new account for {0}?").replace("{0}", &email);
                    ui.set_login_email(email.into());
                    ui.set_login_register_body(body.into());
                    ui.set_login_step(1);
                }
                Ok(AuthBg::NeedsTotp { token }) => {
                    *CHALLENGE.lock().unwrap_or_else(|e| e.into_inner()) = Some(token);
                    ui.set_login_step(3);
                    ui.set_login_totp(SharedString::default());
                }
                Ok(AuthBg::SignedIn) => finish_signed_in(&ui),
                Err(e) => {
                    let msg = if e.message.trim().is_empty() {
                        i18n::t("Could not sign in. Try again")
                    } else {
                        e.message
                    };
                    ui.set_login_error(msg.into());
                    ui.set_login_otp(SharedString::default());
                    ui.set_login_totp(SharedString::default());
                }
            }
        });
    });
}

pub fn send_otp(ui_weak: Weak<AppWindow>, email: String, purpose: String) {
    run_auth_bg(ui_weak, move || match auth_repo::send_email(&email, &purpose) {
        Ok(()) => Ok(AuthBg::OtpSent {
            email,
            registering: purpose == "register",
        }),
        Err(e)
            if purpose == "login" && e.status == 404 && e.hint.as_deref() == Some("register") =>
        {
            Ok(AuthBg::NeedsRegister { email })
        }
        Err(e) => Err(e),
    });
}

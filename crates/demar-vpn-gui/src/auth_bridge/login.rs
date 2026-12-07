//! Email OTP / TOTP / register login flow.

use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::Mutex;
use std::thread;

use demar_vpn_core::http::ApiError;
use demar_vpn_core::{auth_repo, i18n};
use slint::{ComponentHandle, SharedString, Weak};

use crate::snackbar::{self, Kind as SnackKind};
use crate::AppWindow;

use super::account::{apply_account_ui, suppress_notify};
use super::promo::clear_alert;
use crate::ui_spawn;

pub(super) static REGISTERING: AtomicBool = AtomicBool::new(false);
pub(super) static CHALLENGE: Mutex<Option<String>> = Mutex::new(None);
static LOGIN_RETURN: AtomicI32 = AtomicI32::new(3);

/// ConfirmAlert kind — account-not-found / create register.
pub const ALERT_REGISTER: i32 = 5;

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
    ui.set_login_busy(false);
}

pub fn open_login(ui: &AppWindow, return_tab: i32) {
    LOGIN_RETURN.store(return_tab, Ordering::SeqCst);
    reset_login(ui);
    ui.set_login_open(true);
}

fn post_login_tab() -> i32 {
    let r = LOGIN_RETURN.load(Ordering::SeqCst);
    if r == 1 || r == 3 {
        r
    } else {
        3
    }
}

pub(super) fn show_register_alert(ui: &AppWindow, email: &str) {
    let body = i18n::t("Create a new account for {0}?").replace("{0}", email);
    ui.set_alert_with_input(false);
    ui.set_alert_input_text(SharedString::default());
    ui.set_alert_kind(ALERT_REGISTER);
    ui.set_alert_title(i18n::t("Account not found").into());
    ui.set_alert_body(body.into());
    ui.set_alert_primary(i18n::t("Create account").into());
    ui.set_alert_secondary(i18n::t("Fix email").into());
    ui.set_alert_confirm(true);
}

pub(super) fn finish_signed_in(ui: &AppWindow) {
    ui.set_login_open(false);
    reset_login(ui);
    clear_alert(ui);
    ui.set_tab(post_login_tab());
    suppress_notify(true);
    apply_account_ui(ui);
    crate::servers_bridge::apply_ui(ui);
    suppress_notify(false);
    snackbar::show(SnackKind::Success, i18n::t("Signed in"));
    crate::pay_bridge::maybe_open_pending(ui);
    let ui_weak = ui.as_weak();
    ui_spawn::spawn_bg(
        ui_weak,
        || demar_vpn_core::servers::vpn::refresh_session_data(true),
        |ui, result| {
            suppress_notify(true);
            apply_account_ui(ui);
            crate::servers_bridge::apply_ui(ui);
            suppress_notify(false);
            if let Err(e) = result {
                if e.is_session_invalid() {
                    demar_vpn_core::auth_repo::clear_local();
                    demar_vpn_core::servers::vpn::on_signed_out();
                    apply_account_ui(ui);
                    crate::servers_bridge::apply_ui(ui);
                }
            }
            crate::pay_bridge::warm_plans_bg();
        },
    );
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
                    ui.set_login_email(email.clone().into());
                    ui.set_login_step(0);
                    show_register_alert(&ui, &email);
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

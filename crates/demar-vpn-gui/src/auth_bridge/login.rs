//! Email OTP / TOTP / register login flow.

use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::Mutex;

use demar_vpn_core::http::ApiError;
use demar_vpn_core::{auth_repo, i18n};
use slint::{ComponentHandle, SharedString, Weak};

use crate::session_ux;
use crate::snackbar::{self, Kind as SnackKind};
use crate::ui_alert::{self, AlertSpec};
use crate::ui_spawn;
use crate::AppWindow;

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
    ui_alert::present(
        ui,
        AlertSpec::confirm(
            ALERT_REGISTER,
            i18n::t("Account not found"),
            body,
            i18n::t("Create account"),
            i18n::t("Fix email"),
        ),
    );
}

pub(super) fn finish_signed_in(ui: &AppWindow) {
    ui.set_login_open(false);
    reset_login(ui);
    ui_alert::clear(ui);
    ui.set_tab(post_login_tab());
    session_ux::refresh_signed_in_ui(ui);
    snackbar::show(SnackKind::Success, i18n::t("Signed in"));
    crate::pay_bridge::maybe_open_pending(ui);
    let ui_weak = ui.as_weak();
    ui_spawn::spawn_bg(
        ui_weak,
        || demar_vpn_core::servers::vpn::refresh_session_data(true),
        |ui, result| {
            session_ux::refresh_signed_in_ui(ui);
            if let Err(e) = result {
                if e.is_session_invalid() {
                    session_ux::invalidate_session(ui);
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
    ui_spawn::spawn_bg(ui_weak, work, |ui, result| {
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
                show_register_alert(ui, &email);
            }
            Ok(AuthBg::NeedsTotp { token }) => {
                *CHALLENGE.lock().unwrap_or_else(|e| e.into_inner()) = Some(token);
                ui.set_login_step(3);
                ui.set_login_totp(SharedString::default());
            }
            Ok(AuthBg::SignedIn) => finish_signed_in(ui),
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

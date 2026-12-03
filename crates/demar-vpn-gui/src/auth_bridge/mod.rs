//! Account / login / version UI bridge (Slint ↔ demar-vpn-core).

mod account;
mod handoff;
mod login;
mod promo;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::thread;

use demar_vpn_core::auth_api::EmailConfirmResult;
use demar_vpn_core::{auth_repo, auth_session, i18n, protocol, vpn_account};
use slint::{ComponentHandle, SharedString};

use crate::snackbar::{self, Kind as SnackKind, Snackbar};
use crate::traffic_bridge;
use crate::win32;
use crate::AppWindow;

#[allow(unused_imports)] // public bridge surface for other modules / future callers
pub use account::{
    apply_account_ui, bootstrap_async, check_version_async, evaluate_subscription_alerts,
    open_subscription_alert, refresh_account_async,
};
pub use handoff::{handle_handoff, poll_pending_handoff, start_handoff_poll};
#[allow(unused_imports)]
pub use login::{looks_like_email, open_login, reset_login, run_auth_bg, send_otp, AuthBg};

use account::{notify_suppressed, set_notify, suppress_notify};
use login::{looks_like_email as email_ok, CHALLENGE, REGISTERING};
use promo::{clear_alert, submit_promo};

pub fn wire(ui: &AppWindow, snacks: Rc<RefCell<Snackbar>>) {
    snackbar::install(snacks.clone());
    {
        let ui_weak = ui.as_weak();
        ui.on_account_sign_in(move || {
            if let Some(ui) = ui_weak.upgrade() {
                open_login(&ui);
            }
        });
    }
    {
        let snacks = snacks.clone();
        ui.on_account_copy_id(move || {
            let Some(id) = auth_session::current().map(|s| s.user_id) else {
                return;
            };
            win32::set_clipboard_text(&id);
            snacks.borrow_mut().show_success(i18n::t("ID copied"));
        });
    }
    {
        let snacks = snacks.clone();
        ui.on_account_purchase(move || snacks.borrow_mut().show_soon());
    }
    traffic_bridge::wire(ui, snacks.clone());
    {
        let snacks = snacks.clone();
        ui.on_account_family(move || snacks.borrow_mut().show_soon());
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_account_notify(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            suppress_notify(true);
            apply_account_ui(&ui);
            suppress_notify(false);
            ui.set_notify_open(true);
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_account_sign_out(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            ui.set_alert_with_input(false);
            ui.set_alert_input_text(SharedString::default());
            ui.set_alert_kind(1);
            ui.set_alert_title(i18n::t("Sign out?").into());
            ui.set_alert_body(i18n::t("End the session on this device.").into());
            ui.set_alert_primary(i18n::t("Sign out").into());
            ui.set_alert_secondary(i18n::t("Cancel").into());
            ui.set_alert_confirm(true);
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_alert_primary_clicked(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            let kind = ui.get_alert_kind();
            if kind == 3 {
                submit_promo(&ui, ui_weak.clone());
                return;
            }
            clear_alert(&ui);
            match kind {
                1 => {
                    demar_vpn_core::app_log::append("account: sign-out confirmed");
                    let ui_weak = ui_weak.clone();
                    thread::spawn(move || {
                        auth_repo::sign_out();
                        demar_vpn_core::servers::vpn::on_signed_out();
                        let _ = slint::invoke_from_event_loop(move || {
                            let Some(ui) = ui_weak.upgrade() else { return };
                            suppress_notify(true);
                            apply_account_ui(&ui);
                            crate::servers_bridge::on_signed_out(&ui);
                            suppress_notify(false);
                            snackbar::show(SnackKind::Info, i18n::t("Signed out"));
                        });
                    });
                }
                2 => {
                    demar_vpn_core::windows_release::set_prefer_beta(false);
                    ui.set_prefer_beta(false);
                    check_version_async(ui_weak.clone());
                }
                _ => {}
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_alert_secondary_clicked(move || {
            if let Some(ui) = ui_weak.upgrade() {
                clear_alert(&ui);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_alert_dismissed(move || {
            if let Some(ui) = ui_weak.upgrade() {
                clear_alert(&ui);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_alert_input_edited(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            let filtered = vpn_account::normalize_promo_code(ui.get_alert_input_text().as_str());
            if filtered != ui.get_alert_input_text().as_str() {
                ui.set_alert_input_text(filtered.into());
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_alert_input_accepted(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            if ui.get_alert_kind() == 3 {
                submit_promo(&ui, ui_weak.clone());
            }
        });
    }

    {
        let ui_weak = ui.as_weak();
        ui.on_login_dismissed(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_login_open(false);
                reset_login(&ui);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_login_email_continue(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            let email = ui.get_login_email().trim().to_string();
            if !email_ok(&email) {
                ui.set_login_error(i18n::t("Invalid email").into());
                return;
            }
            let purpose = if REGISTERING.load(Ordering::SeqCst) {
                "register"
            } else {
                "login"
            };
            send_otp(ui_weak.clone(), email, purpose.into());
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_login_register_confirm(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            let email = ui.get_login_email().to_string();
            REGISTERING.store(true, Ordering::SeqCst);
            send_otp(ui_weak.clone(), email, "register".into());
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_login_register_fix(move || {
            if let Some(ui) = ui_weak.upgrade() {
                REGISTERING.store(false, Ordering::SeqCst);
                ui.set_login_step(0);
                ui.set_login_error(SharedString::default());
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_login_otp_submit(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            let email = ui.get_login_email().to_string();
            let code = ui.get_login_otp().trim().to_string();
            if code.len() < 6 {
                return;
            }
            run_auth_bg(ui_weak.clone(), move || {
                match auth_repo::confirm_email(&email, &code)? {
                    EmailConfirmResult::NeedsTotp { challenge_token } => Ok(AuthBg::NeedsTotp {
                        token: challenge_token,
                    }),
                    EmailConfirmResult::Ready { .. } => Ok(AuthBg::SignedIn),
                }
            });
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_login_totp_submit(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            let code = ui.get_login_totp().trim().to_string();
            let token = CHALLENGE
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            let Some(token) = token else { return };
            if code.len() < 6 {
                return;
            }
            run_auth_bg(ui_weak.clone(), move || {
                auth_repo::verify_totp(&token, &code)?;
                Ok(AuthBg::SignedIn)
            });
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_login_resend(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            let email = ui.get_login_email().to_string();
            let purpose = if REGISTERING.load(Ordering::SeqCst) {
                "register"
            } else {
                "login"
            };
            send_otp(ui_weak.clone(), email, purpose.into());
        });
    }
    {
        ui.on_login_telegram(move || {
            protocol::ensure_registered(
                std::env::current_exe()
                    .ok()
                    .and_then(|p| p.into_os_string().into_string().ok())
                    .unwrap_or_default()
                    .as_str(),
            );
            win32::open_url(&demar_vpn_core::auth_api::telegram_oauth_start_url());
        });
    }

    {
        let ui_weak = ui.as_weak();
        ui.on_notify_dismissed(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_notify_open(false);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_notify_news_toggled(move |v| {
            if notify_suppressed() {
                return;
            }
            set_notify(ui_weak.clone(), Some(v), None);
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_notify_important_toggled(move |v| {
            if notify_suppressed() {
                return;
            }
            set_notify(ui_weak.clone(), None, Some(v));
        });
    }
}

//! Account / login / version UI bridge (Slint ↔ demar-vpn-core).

mod account;
mod handoff;
mod login;
mod promo;

use std::sync::atomic::Ordering;

use demar_vpn_core::auth_api::EmailConfirmResult;
use demar_vpn_core::{auth_repo, auth_session, i18n, protocol, vpn_account};
use slint::{ComponentHandle, Weak};

use crate::session_ux;
use crate::snackbar::{self, Kind as SnackKind};
use crate::ui_alert::{
    self, AlertSpec, ALERT_CHECKOUT_PROMO, ALERT_LEAVE_BETA, ALERT_REGISTER, ALERT_SETTINGS_PROMO,
    ALERT_SIGN_OUT, ALERT_UPDATE,
};
use crate::ui_spawn;
use crate::win32;
use crate::AppWindow;

#[allow(unused_imports)] // public bridge surface for other modules / future callers
pub use account::{
    apply_account_ui, bootstrap_async, check_version_async, evaluate_subscription_alerts,
    open_subscription_alert, refresh_account_async, start_background_refresh,
};
pub use handoff::{handle_auth_uri, poll_pending_handoff, start_handoff_poll};
#[allow(unused_imports)]
pub use login::{looks_like_email, open_login, reset_login, run_auth_bg, send_otp, AuthBg};
pub use account::suppress_notify;
pub use crate::ui_alert::clear as clear_alert;

use account::{notify_suppressed, set_notify};
use login::{looks_like_email as email_ok, CHALLENGE, REGISTERING};
use promo::submit_promo;

fn submit_promo_for_kind(kind: i32, ui: &AppWindow, weak: Weak<AppWindow>) -> bool {
    match kind {
        ALERT_SETTINGS_PROMO => {
            submit_promo(ui, weak);
            true
        }
        ALERT_CHECKOUT_PROMO => {
            crate::pay_bridge::submit_checkout_promo(ui, weak);
            true
        }
        _ => false,
    }
}

pub fn wire(ui: &AppWindow) {
    {
        ui.on_account_copy_id(move || {
            let Some(id) = auth_session::current().map(|s| s.user_id) else {
                return;
            };
            win32::set_clipboard_text(&id);
            snackbar::show(SnackKind::Success, i18n::t("ID copied"));
        });
    }
    {
        ui.on_account_family(move || snackbar::show_soon());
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
            ui_alert::present(
                &ui,
                AlertSpec::confirm(
                    ALERT_SIGN_OUT,
                    i18n::t("Sign out?"),
                    i18n::t("End the session on this device."),
                    i18n::t("Sign out"),
                    i18n::t("Cancel"),
                ),
            );
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_alert_primary_clicked(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            let kind = ui.get_alert_kind();
            if submit_promo_for_kind(kind, &ui, ui_weak.clone()) {
                return;
            }
            if kind == ALERT_REGISTER {
                let email = ui.get_login_email().to_string();
                clear_alert(&ui);
                REGISTERING.store(true, Ordering::SeqCst);
                send_otp(ui_weak.clone(), email, "register".into());
                return;
            }
            if kind == ALERT_UPDATE {
                crate::update_bridge::on_primary(&ui);
                return;
            }
            clear_alert(&ui);
            match kind {
                ALERT_SIGN_OUT => {
                    demar_vpn_core::app_log::append("account: sign-out confirmed");
                    ui_spawn::spawn_bg(
                        ui_weak.clone(),
                        || {
                            auth_repo::sign_out();
                        },
                        |ui, ()| {
                            session_ux::invalidate_session(ui);
                            ui.set_tab(0); // parity C# GoToTab(0) after sign-out
                            snackbar::show(SnackKind::Info, i18n::t("Signed out"));
                        },
                    );
                }
                ALERT_LEAVE_BETA => {
                    demar_vpn_core::windows_release::set_prefer_beta(false);
                    ui.set_prefer_beta(false);
                    crate::update_bridge::recheck_async(ui_weak.clone());
                }
                _ => {}
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_alert_secondary_clicked(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            if ui.get_alert_kind() == ALERT_UPDATE {
                crate::update_bridge::on_secondary(&ui);
                return;
            }
            clear_alert(&ui);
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
            let _ = submit_promo_for_kind(ui.get_alert_kind(), &ui, ui_weak.clone());
        });
    }

    {
        let ui_weak = ui.as_weak();
        ui.on_login_dismissed(move || {
            if let Some(ui) = ui_weak.upgrade() {
                if ui.get_alert_kind() == ALERT_REGISTER {
                    clear_alert(&ui);
                }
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
        ui.on_login_email_edited(move || {
            REGISTERING.store(false, Ordering::SeqCst);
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

//! Promo-code alert sheet.

use demar_vpn_core::http::ApiError;
use demar_vpn_core::{auth_session, i18n, vpn_account};
use slint::{SharedString, Weak};

use crate::session_ux;
use crate::ui_alert::{self, AlertSpec};
use crate::ui_spawn;
use crate::AppWindow;

use super::login::open_login;

/// Message-only promo result — parity C# `DemarDialog.ShowMessageAsync` (title = Promo code).
fn show_promo_result(ui: &AppWindow, body: impl Into<SharedString>) {
    ui_alert::present(
        ui,
        AlertSpec::message(4, i18n::t("Promo code"), body),
    );
}

pub(super) fn submit_promo(ui: &AppWindow, ui_weak: Weak<AppWindow>) {
    let code = vpn_account::normalize_promo_code(ui.get_alert_input_text().as_str());
    if code.is_empty() {
        return;
    }
    let Some(session) = auth_session::current() else {
        ui_alert::clear(ui);
        open_login(ui, 2);
        return;
    };
    ui_alert::clear(ui);
    let user_id = session.user_id.clone();
    let login_at = session.login_at.clone();
    ui_spawn::spawn_bg(
        ui_weak,
        move || {
            let promo = vpn_account::activate_promo(&user_id, &login_at, &code)?;
            if promo.is_activated() {
                let _ = demar_vpn_core::servers::vpn::refresh_session_data(false);
            }
            Ok::<_, ApiError>(promo)
        },
        move |ui, result| match result {
            Ok(promo) => {
                if promo.is_activated() {
                    session_ux::refresh_signed_in_ui(ui);
                }
                show_promo_result(ui, promo.localized_message());
            }
            Err(e) => {
                if e.is_session_invalid() {
                    session_ux::invalidate_session(ui);
                } else {
                    show_promo_result(ui, e.to_string());
                }
            }
        },
    );
}

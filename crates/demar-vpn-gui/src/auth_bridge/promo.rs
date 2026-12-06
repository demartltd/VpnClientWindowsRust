//! Promo-code alert sheet.

use demar_vpn_core::http::ApiError;
use demar_vpn_core::{auth_repo, auth_session, i18n, vpn_account};
use slint::{SharedString, Weak};

use crate::ui_spawn;
use crate::win32;
use crate::AppWindow;

use super::account::{apply_account_ui, suppress_notify};
use super::login::open_login;

pub(super) fn clear_alert(ui: &AppWindow) {
    win32::keyboard_restore();
    ui.set_alert_kind(0);
    ui.set_alert_with_input(false);
    ui.set_alert_input_text(SharedString::default());
}

/// Message-only promo result — parity C# `DemarDialog.ShowMessageAsync` (title = Promo code).
fn show_promo_result(ui: &AppWindow, body: impl Into<SharedString>) {
    win32::keyboard_restore();
    ui.set_alert_with_input(false);
    ui.set_alert_input_text(SharedString::default());
    ui.set_alert_kind(4);
    ui.set_alert_title(i18n::t("Promo code").into());
    ui.set_alert_body(body.into());
    ui.set_alert_primary("OK".into());
    ui.set_alert_confirm(false);
}

pub(super) fn submit_promo(ui: &AppWindow, ui_weak: Weak<AppWindow>) {
    let code = vpn_account::normalize_promo_code(ui.get_alert_input_text().as_str());
    if code.is_empty() {
        return;
    }
    let Some(session) = auth_session::current() else {
        clear_alert(ui);
        open_login(ui, 2);
        return;
    };
    clear_alert(ui);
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
                    suppress_notify(true);
                    apply_account_ui(ui);
                    crate::servers_bridge::apply_ui(ui);
                    suppress_notify(false);
                }
                show_promo_result(ui, promo.localized_message());
            }
            Err(e) => {
                if e.is_session_invalid() {
                    auth_repo::clear_local();
                    demar_vpn_core::servers::vpn::on_signed_out();
                    suppress_notify(true);
                    apply_account_ui(ui);
                    crate::servers_bridge::on_signed_out(ui);
                    suppress_notify(false);
                } else {
                    show_promo_result(ui, e.to_string());
                }
            }
        },
    );
}

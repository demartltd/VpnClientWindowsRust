//! Shared session invalidation + signed-in UI refresh across bridges.

use demar_vpn_core::auth_repo;
use demar_vpn_core::auth_session;
use demar_vpn_core::http::ApiError;
use slint::Weak;

use crate::auth_bridge;
use crate::servers_bridge;
use crate::ui_spawn;
use crate::AppWindow;

/// Clear local session, stop VPN / servers state, refresh account + list UI.
pub fn invalidate_session(ui: &AppWindow) {
    auth_repo::clear_local();
    servers_bridge::on_signed_out(ui);
    refresh_signed_in_ui(ui);
}

/// Re-apply account + servers UI with notify toggles suppressed.
pub fn refresh_signed_in_ui(ui: &AppWindow) {
    auth_bridge::suppress_notify(true);
    auth_bridge::apply_account_ui(ui);
    servers_bridge::apply_ui(ui);
    auth_bridge::suppress_notify(false);
}

/// Background session refresh → always re-apply account + servers UI.
pub fn spawn_session_refresh<F>(ui_weak: Weak<AppWindow>, work: F)
where
    F: FnOnce() -> Result<(), ApiError> + Send + 'static,
{
    ui_spawn::spawn_bg(ui_weak, work, |ui, result| {
        refresh_signed_in_ui(ui);
        if let Err(e) = result {
            if e.is_session_invalid() {
                invalidate_session(ui);
            }
        }
    });
}

/// Open login when unsigned; otherwise run `then`.
pub fn require_sign_in(ui: &AppWindow, return_tab: i32, then: impl FnOnce(&AppWindow)) {
    if auth_session::current().is_none() {
        auth_bridge::open_login(ui, return_tab);
        return;
    }
    then(ui);
}

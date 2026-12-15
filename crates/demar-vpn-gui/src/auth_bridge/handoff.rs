//! `demarvpn://` OAuth + deep-link polling.

use std::time::Duration;

use demar_vpn_core::protocol::AuthHandoff;
use demar_vpn_core::{auth_repo, protocol};
use slint::{ComponentHandle, Timer, TimerMode, Weak};

use crate::AppWindow;

use super::login::{run_auth_bg, AuthBg};

/// Auth-only handoff (token/code exchange).
pub fn handle_auth_uri(ui_weak: Weak<AppWindow>, uri: &str) {
    let Some(hand) = protocol::parse_auth_handoff(uri) else {
        return;
    };
    run_auth_bg(ui_weak, move || {
        match hand {
            AuthHandoff::Token(t) => auth_repo::complete_client_token(&t)?,
            AuthHandoff::Code(c) => auth_repo::complete_exchange(&c)?,
        }
        Ok(AuthBg::SignedIn)
    });
}

/// Apply deep link UI and bring the app window to the foreground.
pub fn apply_uri(ui: &AppWindow, uri: &str) -> bool {
    if !crate::pay_bridge::dispatch_uri(ui, uri) {
        return false;
    }
    let _ = ui.show();
    crate::win32::activate_window(ui.window());
    true
}

pub fn poll_pending_handoff(ui_weak: Weak<AppWindow>) {
    let Some(uri) = protocol::peek_pending_uri() else {
        return;
    };
    let Some(ui) = ui_weak.upgrade() else {
        return;
    };
    if apply_uri(&ui, &uri) {
        protocol::clear_pending_uri();
    }
}

pub fn start_handoff_poll(ui_weak: Weak<AppWindow>) -> Timer {
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, Duration::from_secs(1), move || {
        poll_pending_handoff(ui_weak.clone());
    });
    timer
}

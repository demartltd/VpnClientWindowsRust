//! `demarvpn://` OAuth handoff polling.

use std::time::Duration;

use demar_vpn_core::protocol::AuthHandoff;
use demar_vpn_core::{auth_repo, protocol};
use slint::{Timer, TimerMode, Weak};

use crate::AppWindow;

use super::login::{run_auth_bg, AuthBg};

pub fn handle_handoff(ui_weak: Weak<AppWindow>, uri: &str) {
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

pub fn poll_pending_handoff(ui_weak: Weak<AppWindow>) {
    if let Some(uri) = protocol::consume_pending_uri() {
        handle_handoff(ui_weak, &uri);
    }
}

pub fn start_handoff_poll(ui_weak: Weak<AppWindow>) -> Timer {
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, Duration::from_secs(1), move || {
        poll_pending_handoff(ui_weak.clone());
    });
    timer
}

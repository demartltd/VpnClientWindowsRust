//! ConfirmAlert property wiring — one present/clear path for all bridges.

use demar_vpn_core::i18n;
use slint::SharedString;

use crate::win32;
use crate::AppWindow;

/// ConfirmAlert `alert_kind` registry — keep unique across bridges.
pub const ALERT_SIGN_OUT: i32 = 1;
pub const ALERT_LEAVE_BETA: i32 = 2;
pub const ALERT_SETTINGS_PROMO: i32 = 3;
pub const ALERT_PROMO_RESULT: i32 = 4;
pub const ALERT_REGISTER: i32 = 5;
pub const ALERT_CHECKOUT_PROMO: i32 = 6;
pub const ALERT_UPDATE: i32 = 7;

#[derive(Clone)]
pub struct AlertSpec {
    pub kind: i32,
    pub title: SharedString,
    pub body: SharedString,
    pub primary: SharedString,
    pub secondary: SharedString,
    pub confirm: bool,
    pub with_input: bool,
    pub input_placeholder: SharedString,
    pub prefer_us_keyboard: bool,
}

impl AlertSpec {
    pub fn message(
        kind: i32,
        title: impl Into<SharedString>,
        body: impl Into<SharedString>,
    ) -> Self {
        Self {
            kind,
            title: title.into(),
            body: body.into(),
            primary: "OK".into(),
            secondary: SharedString::default(),
            confirm: false,
            with_input: false,
            input_placeholder: SharedString::default(),
            prefer_us_keyboard: false,
        }
    }

    pub fn primary(mut self, primary: impl Into<SharedString>) -> Self {
        self.primary = primary.into();
        self
    }

    pub fn confirm(
        kind: i32,
        title: impl Into<SharedString>,
        body: impl Into<SharedString>,
        primary: impl Into<SharedString>,
        secondary: impl Into<SharedString>,
    ) -> Self {
        Self {
            kind,
            title: title.into(),
            body: body.into(),
            primary: primary.into(),
            secondary: secondary.into(),
            confirm: true,
            with_input: false,
            input_placeholder: SharedString::default(),
            prefer_us_keyboard: false,
        }
    }

    pub fn input(
        kind: i32,
        title: impl Into<SharedString>,
        primary: impl Into<SharedString>,
        secondary: impl Into<SharedString>,
        placeholder: impl Into<SharedString>,
    ) -> Self {
        Self {
            kind,
            title: title.into(),
            body: SharedString::default(),
            primary: primary.into(),
            secondary: secondary.into(),
            confirm: true,
            with_input: true,
            input_placeholder: placeholder.into(),
            prefer_us_keyboard: true,
        }
    }
}

pub fn clear(ui: &AppWindow) {
    win32::keyboard_restore();
    ui.set_alert_kind(0);
    ui.set_alert_with_input(false);
    ui.set_alert_input_text(SharedString::default());
}

pub fn present(ui: &AppWindow, spec: AlertSpec) {
    if spec.prefer_us_keyboard {
        win32::keyboard_prefer_us_english();
    } else if !spec.with_input {
        win32::keyboard_restore();
    }
    ui.set_alert_with_input(spec.with_input);
    ui.set_alert_input_text(SharedString::default());
    if spec.with_input {
        ui.set_alert_input_placeholder(spec.input_placeholder);
    }
    ui.set_alert_kind(spec.kind);
    ui.set_alert_title(spec.title);
    ui.set_alert_body(spec.body);
    ui.set_alert_primary(spec.primary);
    ui.set_alert_secondary(spec.secondary);
    ui.set_alert_confirm(spec.confirm);
}

/// Message-only promo result — parity C# `DemarDialog.ShowMessageAsync`.
pub fn present_promo_result(ui: &AppWindow, body: impl Into<SharedString>) {
    present(
        ui,
        AlertSpec::message(ALERT_PROMO_RESULT, i18n::t("Promo code"), body),
    );
}

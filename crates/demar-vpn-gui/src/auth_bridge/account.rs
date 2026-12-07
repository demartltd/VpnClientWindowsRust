//! Account UI, traffic badges, notify toggles, bootstrap / version.

use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use demar_vpn_core::{auth_repo, auth_session, i18n, subscription_alert, vpn_account, windows_release};
use slint::{SharedString, Weak};

use crate::snackbar::{self, Kind as SnackKind};
use crate::ui_spawn;
use crate::AppWindow;

use super::login::open_login;

static NOTIFY_SUPPRESS: AtomicBool = AtomicBool::new(false);

pub(super) fn suppress_notify(on: bool) {
    NOTIFY_SUPPRESS.store(on, Ordering::SeqCst);
}

pub(super) fn notify_suppressed() -> bool {
    NOTIFY_SUPPRESS.load(Ordering::SeqCst)
}

/// Open subscription info sheet with real highlight — parity C# `OpenSubscriptionAlert`.
pub fn open_subscription_alert(ui: &AppWindow, kind: i32) {
    if auth_session::current().is_none() {
        open_login(ui, 3);
        return;
    }
    crate::pay_bridge::dismiss_account_sheets(ui, false, true, false, false);
    ui.set_sheet_highlight(subscription_alert::highlight(kind as u8).into());
    ui.set_sheet_kind(kind);
}

/// Cached account/traffic only — parity C# `EvaluateSubscriptionAlerts`.
pub fn evaluate_subscription_alerts(ui: &AppWindow) {
    if auth_session::current().is_none() {
        return;
    }
    if ui.get_sheet_kind() >= 0
        || ui.get_traffic_open()
        || ui.get_checkout_open()
        || ui.get_compare_open()
        || ui.get_login_open()
        || ui.get_notify_open()
    {
        return;
    }
    if let Some(kind) = subscription_alert::evaluate() {
        open_subscription_alert(ui, kind as i32);
    }
}

pub fn apply_account_ui(ui: &AppWindow) {
    let session = auth_session::current();
    ui.set_signed_in(session.is_some());
    if let Some(s) = session {
        let account = vpn_account::account();
        let sub = account
            .as_ref()
            .and_then(|a| a.vpn_subscription.clone())
            .or(s.vpn_subscription.clone());
        let exp = account
            .as_ref()
            .and_then(|a| a.vpn_expires_at.clone())
            .or(s.vpn_expires_at.clone());
        let is_free = sub
            .as_deref()
            .map(|v| v.eq_ignore_ascii_case("free"))
            .unwrap_or(true);
        ui.set_account_username(s.username.clone().into());
        ui.set_account_user_id(format!("ID: {}", s.user_id).into());
        ui.set_account_plan(vpn_account::capitalize_plan(sub.as_deref()).into());
        match vpn_account::format_expires(exp.as_deref(), is_free) {
            Some(label) => {
                ui.set_account_show_expires(true);
                ui.set_account_expires(label.into());
            }
            None => {
                ui.set_account_show_expires(false);
                ui.set_account_expires(SharedString::default());
            }
        }
        ui.set_account_purchase_label(
            if is_free {
                i18n::t("Buy subscription")
            } else {
                i18n::t("Renew subscription")
            }
            .into(),
        );
        let loading = vpn_account::loading();
        ui.set_account_busy(loading && account.is_none() && sub.is_none());

        let traffic = vpn_account::traffic();
        let (traffic_sub, progress, danger) = match (&traffic, loading) {
            (None, true) => (i18n::t("Loading…"), -1.0, false),
            (None, false) => (i18n::t("Traffic unavailable"), -1.0, false),
            (Some(t), _) => {
                let pct = if t.limit_bytes <= 0 {
                    0.0
                } else {
                    (t.total as f64 / t.limit_bytes as f64).clamp(0.0, 1.0)
                };
                (
                    vpn_account::traffic_subtitle(Some(t)),
                    pct as f32,
                    pct >= 1.0,
                )
            }
        };
        ui.set_account_traffic_sub(traffic_sub.into());
        ui.set_account_traffic_progress(progress);
        ui.set_account_traffic_danger(danger);
        if let Some(a) = account {
            ui.set_notify_news(a.notify_news);
            ui.set_notify_important(a.notify_important);
        }
        ui.set_notify_loading(loading && vpn_account::account().is_none());
    } else {
        ui.set_account_username(SharedString::default());
        ui.set_account_user_id(SharedString::default());
        ui.set_account_plan(SharedString::default());
        ui.set_account_expires(SharedString::default());
        ui.set_account_show_expires(false);
        ui.set_account_purchase_label(i18n::t("Buy subscription").into());
        ui.set_account_traffic_sub(SharedString::default());
        ui.set_account_traffic_progress(-1.0);
        ui.set_account_traffic_danger(false);
        ui.set_account_busy(false);
    }
    evaluate_subscription_alerts(ui);
}

#[allow(dead_code)] // bridge surface — silent account+session refresh without probe snack
pub fn refresh_account_async(ui_weak: Weak<AppWindow>) {
    ui_spawn::spawn_bg(
        ui_weak,
        || {
            let _ = demar_vpn_core::servers::vpn::refresh_session_data(false);
            !auth_repo::is_signed_in()
        },
        |ui, signed_out| {
            suppress_notify(true);
            apply_account_ui(ui);
            crate::servers_bridge::apply_ui(ui);
            suppress_notify(false);
            if signed_out {
                snackbar::show(SnackKind::Info, i18n::t("Signed out"));
            }
        },
    );
}

pub fn bootstrap_async(ui_weak: Weak<AppWindow>) {
    ui_spawn::spawn_bg(
        ui_weak,
        || {
            let ok = if auth_session::current().is_some() {
                auth_repo::refresh_session()
            } else {
                false
            };
            if ok {
                let _ = demar_vpn_core::servers::vpn::refresh_session_data(true);
                demar_vpn_core::pay::warm_plans();
            } else if auth_session::current().is_none() {
                vpn_account::clear();
                demar_vpn_core::servers::vpn::clear_session_local();
            }
            windows_release::fetch_latest_label()
        },
        |ui, latest| {
            suppress_notify(true);
            apply_account_ui(ui);
            crate::servers_bridge::apply_ui(ui);
            if ui.get_tun_settings_open() {
                crate::tun_bridge::apply_ui(ui);
            }
            ui.set_latest_version(latest.into());
            suppress_notify(false);
        },
    );
}

/// 10‑min loop: version label + silent session refresh — parity C# `StartBackgroundRefresh`.
pub fn start_background_refresh(ui_weak: Weak<AppWindow>) {
    thread::spawn(move || {
        loop {
            let latest = windows_release::fetch_latest_label();
            let did = demar_vpn_core::servers::vpn::refresh_session_data_if_stale();
            let ui_weak = ui_weak.clone();
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = ui_weak.upgrade() else { return };
                ui.set_latest_version(latest.into());
                if did {
                    suppress_notify(true);
                    apply_account_ui(&ui);
                    crate::servers_bridge::apply_ui(&ui);
                    suppress_notify(false);
                } else {
                    evaluate_subscription_alerts(&ui);
                }
            });
            thread::sleep(demar_vpn_core::servers::SESSION_DATA_TTL);
        }
    });
}

pub fn check_version_async(ui_weak: Weak<AppWindow>) {
    ui_spawn::spawn_bg(
        ui_weak,
        windows_release::fetch_latest_label,
        |ui, latest| ui.set_latest_version(latest.into()),
    );
}

pub(super) fn set_notify(ui_weak: Weak<AppWindow>, news: Option<bool>, important: Option<bool>) {
    let Some(session) = auth_session::current() else {
        return;
    };
    let Some(cur) = vpn_account::account() else {
        return;
    };
    let optimistic = vpn_account::VpnAccount {
        notify_news: news.unwrap_or(cur.notify_news),
        notify_important: important.unwrap_or(cur.notify_important),
        vpn_subscription: cur.vpn_subscription.clone(),
        vpn_expires_at: cur.vpn_expires_at.clone(),
    };
    vpn_account::apply_account(optimistic.clone());
    if let Some(ui) = ui_weak.upgrade() {
        ui.set_notify_busy(true);
    }
    thread::spawn(move || {
        let result =
            vpn_account::update_notify(&session.user_id, &session.login_at, news, important);
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            ui.set_notify_busy(false);
            match result {
                Ok((n, i)) => {
                    vpn_account::apply_account(vpn_account::VpnAccount {
                        notify_news: n,
                        notify_important: i,
                        ..optimistic
                    });
                    suppress_notify(true);
                    ui.set_notify_news(n);
                    ui.set_notify_important(i);
                    suppress_notify(false);
                }
                Err(e) if e.is_session_invalid() => {
                    auth_repo::clear_local();
                    vpn_account::clear();
                    apply_account_ui(&ui);
                    ui.set_notify_open(false);
                    snackbar::show(SnackKind::Error, i18n::t("Could not update notifications"));
                }
                Err(_) => {
                    let news_v = cur.notify_news;
                    let imp_v = cur.notify_important;
                    vpn_account::apply_account(cur);
                    suppress_notify(true);
                    ui.set_notify_news(news_v);
                    ui.set_notify_important(imp_v);
                    suppress_notify(false);
                    snackbar::show(SnackKind::Error, i18n::t("Could not update notifications"));
                }
            }
        });
    });
}

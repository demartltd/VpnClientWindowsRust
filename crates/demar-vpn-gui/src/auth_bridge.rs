//! Account / login / version UI bridge (Slint ↔ demar-vpn-core).

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

use demar_vpn_core::auth_api::EmailConfirmResult;
use demar_vpn_core::http::ApiError;
use demar_vpn_core::protocol::AuthHandoff;
use demar_vpn_core::{
    auth_repo, auth_session, i18n, protocol, subscription_alert, vpn_account, windows_release,
};
use slint::{ComponentHandle, SharedString, Timer, TimerMode, Weak};

use crate::snackbar::{Kind as SnackKind, Snackbar};
use crate::traffic_bridge;
use crate::ui_spawn;
use crate::win32;
use crate::AppWindow;

thread_local! {
    static SNACKS: RefCell<Option<Rc<RefCell<Snackbar>>>> = const { RefCell::new(None) };
}

static REGISTERING: AtomicBool = AtomicBool::new(false);
static CHALLENGE: Mutex<Option<String>> = Mutex::new(None);
static NOTIFY_SUPPRESS: AtomicBool = AtomicBool::new(false);

fn suppress_notify(on: bool) {
    NOTIFY_SUPPRESS.store(on, Ordering::SeqCst);
}

fn show_snack(kind: SnackKind, text: impl Into<String>) {
    SNACKS.with(|slot| {
        if let Some(s) = slot.borrow().as_ref() {
            let mut s = s.borrow_mut();
            match kind {
                SnackKind::Info => s.show_info(text),
                SnackKind::Success => s.show_success(text),
                SnackKind::Warning => s.show_warning(text),
                SnackKind::Error => s.show_error(text),
            }
        }
    });
}

pub fn looks_like_email(email: &str) -> bool {
    email.contains('@') && email.contains('.') && email.len() >= 5
}

/// Open subscription info sheet with real highlight — parity C# `OpenSubscriptionAlert`.
pub fn open_subscription_alert(ui: &AppWindow, kind: i32) {
    if auth_session::current().is_none() {
        open_login(ui);
        return;
    }
    ui.set_traffic_open(false);
    ui.set_sheet_highlight(subscription_alert::highlight(kind as u8).into());
    ui.set_sheet_kind(kind);
}

/// Cached account/traffic only — parity C# `EvaluateSubscriptionAlerts`.
pub fn evaluate_subscription_alerts(ui: &AppWindow) {
    if auth_session::current().is_none() {
        return;
    }
    if ui.get_sheet_kind() >= 0 || ui.get_traffic_open() || ui.get_login_open() {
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
        let traffic = vpn_account::traffic();
        let (sub, progress, danger) = match (&traffic, loading) {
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
        ui.set_account_traffic_sub(sub.into());
        ui.set_account_traffic_progress(progress);
        ui.set_account_traffic_danger(danger);
        ui.set_account_busy(loading);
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

pub fn refresh_account_async(ui_weak: Weak<AppWindow>) {
    ui_spawn::spawn_bg(
        ui_weak,
        || {
            let _ = vpn_account::refresh();
            !auth_repo::is_signed_in()
        },
        |ui, signed_out| {
            suppress_notify(true);
            apply_account_ui(ui);
            suppress_notify(false);
            if signed_out {
                show_snack(SnackKind::Info, i18n::t("Signed out"));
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
                let _ = vpn_account::refresh();
                let _ = demar_vpn_core::servers::vpn::refresh_servers(false);
                let _ = demar_vpn_core::tun_settings::refresh_groups();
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
            if auth_session::current().is_some() {
                crate::servers_bridge::refresh_async(ui.as_weak(), true);
            }
        },
    );
}

pub fn check_version_async(ui_weak: Weak<AppWindow>) {
    ui_spawn::spawn_bg(
        ui_weak,
        windows_release::fetch_latest_label,
        |ui, latest| ui.set_latest_version(latest.into()),
    );
}

pub fn reset_login(ui: &AppWindow) {
    REGISTERING.store(false, Ordering::SeqCst);
    *CHALLENGE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    ui.set_login_step(0);
    ui.set_login_email(SharedString::default());
    ui.set_login_otp(SharedString::default());
    ui.set_login_totp(SharedString::default());
    ui.set_login_error(SharedString::default());
    ui.set_login_register_body(SharedString::default());
    ui.set_login_busy(false);
}

pub fn open_login(ui: &AppWindow) {
    reset_login(ui);
    ui.set_login_open(true);
}

fn clear_alert(ui: &AppWindow) {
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

fn submit_promo(ui: &AppWindow, ui_weak: Weak<AppWindow>) {
    let code = vpn_account::normalize_promo_code(ui.get_alert_input_text().as_str());
    if code.is_empty() {
        return;
    }
    let Some(session) = auth_session::current() else {
        clear_alert(ui);
        open_login(ui);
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
                let _ = demar_vpn_core::servers::vpn::refresh_servers(false);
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

fn finish_signed_in(ui: &AppWindow) {
    ui.set_login_open(false);
    reset_login(ui);
    suppress_notify(true);
    apply_account_ui(ui);
    crate::servers_bridge::apply_ui(ui);
    suppress_notify(false);
    show_snack(SnackKind::Success, i18n::t("Signed in"));
    refresh_account_async(ui.as_weak());
    crate::servers_bridge::refresh_async(ui.as_weak(), true);
    crate::tun_bridge::bootstrap_refresh(ui.as_weak());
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
    thread::spawn(move || {
        let result = work();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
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
                    let body = i18n::t("Create a new account for {0}?").replace("{0}", &email);
                    ui.set_login_email(email.into());
                    ui.set_login_register_body(body.into());
                    ui.set_login_step(1);
                }
                Ok(AuthBg::NeedsTotp { token }) => {
                    *CHALLENGE.lock().unwrap_or_else(|e| e.into_inner()) = Some(token);
                    ui.set_login_step(3);
                    ui.set_login_totp(SharedString::default());
                }
                Ok(AuthBg::SignedIn) => finish_signed_in(&ui),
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

pub fn wire(ui: &AppWindow, snacks: Rc<RefCell<Snackbar>>) {
    SNACKS.with(|slot| *slot.borrow_mut() = Some(snacks.clone()));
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
                            show_snack(SnackKind::Info, i18n::t("Signed out"));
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
            if !looks_like_email(&email) {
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
            if NOTIFY_SUPPRESS.load(Ordering::SeqCst) {
                return;
            }
            set_notify(ui_weak.clone(), Some(v), None);
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_notify_important_toggled(move |v| {
            if NOTIFY_SUPPRESS.load(Ordering::SeqCst) {
                return;
            }
            set_notify(ui_weak.clone(), None, Some(v));
        });
    }

}

fn set_notify(ui_weak: Weak<AppWindow>, news: Option<bool>, important: Option<bool>) {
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
                    show_snack(SnackKind::Error, i18n::t("Could not update notifications"));
                }
                Err(_) => {
                    let news_v = cur.notify_news;
                    let imp_v = cur.notify_important;
                    vpn_account::apply_account(cur);
                    suppress_notify(true);
                    ui.set_notify_news(news_v);
                    ui.set_notify_important(imp_v);
                    suppress_notify(false);
                    show_snack(SnackKind::Error, i18n::t("Could not update notifications"));
                }
            }
        });
    });
}

pub fn start_handoff_poll(ui_weak: Weak<AppWindow>) -> Timer {
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, Duration::from_secs(1), move || {
        poll_pending_handoff(ui_weak.clone());
    });
    timer
}

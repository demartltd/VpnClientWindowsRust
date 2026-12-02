//! Account / login / version UI bridge (Slint ↔ demar-vpn-core).

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

use demar_vpn_core::auth_api::EmailConfirmResult;
use demar_vpn_core::http::AuthError;
use demar_vpn_core::protocol::AuthHandoff;
use demar_vpn_core::{
    auth_repo, auth_session, i18n, protocol, subscription_alert, vpn_account, windows_release,
};
use slint::{ComponentHandle, ModelRc, SharedString, Timer, TimerMode, VecModel, Weak};

use crate::snackbar::Snackbar;
use crate::win32;
use crate::{AppWindow, TrafficSlice};

static REGISTERING: AtomicBool = AtomicBool::new(false);
static CHALLENGE: Mutex<Option<String>> = Mutex::new(None);
static NOTIFY_SUPPRESS: AtomicBool = AtomicBool::new(false);

fn suppress_notify(on: bool) {
    NOTIFY_SUPPRESS.store(on, Ordering::SeqCst);
}

fn flash_snack(ui: &AppWindow, kind: i32, text: impl Into<SharedString>) {
    ui.set_snack_kind(kind);
    ui.set_snack_text(text.into());
    ui.set_snack_open(true);
    let secs = if kind == 3 { 6 } else { 3 };
    let ui_weak = ui.as_weak();
    let t = Timer::default();
    t.start(
        TimerMode::SingleShot,
        Duration::from_secs(secs),
        move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_snack_open(false);
            }
        },
    );
    std::mem::forget(t);
}

pub fn looks_like_email(email: &str) -> bool {
    email.contains('@') && email.contains('.') && email.len() >= 5
}

/// Filled annular sector — avoids stroked-arc join artifacts in Slint Path.
/// Desktop 192px, ring thickness ≈18% (parity mobile stroke ratio).
fn donut_sector(start_deg: f64, sweep_deg: f64) -> String {
    const SIZE: f64 = 192.0;
    const STROKE: f64 = 34.0;
    const CX: f64 = SIZE / 2.0;
    const CY: f64 = SIZE / 2.0;
    let r_out = SIZE / 2.0 - 1.0;
    let r_in = r_out - STROKE;
    // Tiny overlap so neighboring fills share a seam without hairlines.
    let sweep = (sweep_deg + 0.35).clamp(0.5, 359.99);
    let polar = |r: f64, deg: f64| {
        let rad = deg.to_radians();
        (CX + r * rad.cos(), CY + r * rad.sin())
    };
    let (ox0, oy0) = polar(r_out, start_deg);
    let (ox1, oy1) = polar(r_out, start_deg + sweep);
    let (ix1, iy1) = polar(r_in, start_deg + sweep);
    let (ix0, iy0) = polar(r_in, start_deg);
    let large = if sweep > 180.0 { 1 } else { 0 };
    format!(
        "M {ox0:.3},{oy0:.3} A {r_out},{r_out} 0 {large} 1 {ox1:.3},{oy1:.3} \
         L {ix1:.3},{iy1:.3} A {r_in},{r_in} 0 {large} 0 {ix0:.3},{iy0:.3} Z"
    )
}

fn bind_traffic_sheet(ui: &AppWindow) {
    let loading = vpn_account::loading();
    let Some(traffic) = vpn_account::traffic() else {
        ui.set_traffic_has_data(false);
        ui.set_traffic_loading(loading);
        ui.set_traffic_status(
            if loading {
                i18n::t("Loading…")
            } else {
                i18n::t("Traffic unavailable")
            }
            .into(),
        );
        ui.set_traffic_slices(ModelRc::new(VecModel::<TrafficSlice>::default()));
        return;
    };

    let remaining = (traffic.limit_bytes - traffic.total).max(0);
    let title = i18n::t("Traffic remaining: {0}")
        .replace("{0}", &vpn_account::format_bytes(remaining));
    let other = i18n::t("Other");
    let slices_src = vpn_account::pie_slices(&traffic.servers, &other);
    let sum: i64 = slices_src.iter().map(|(_, b)| *b).sum::<i64>().max(1);
    let mut start = -90.0_f64;
    let mut items = Vec::new();
    for (i, (name, bytes)) in slices_src.into_iter().enumerate() {
        let sweep = bytes as f64 / sum as f64 * 360.0;
        // Legend shows every PieSlices entry (parity C#); arc only when drawable.
        let arc = if bytes > 0 && sweep > 0.01 {
            donut_sector(start, sweep)
        } else {
            String::new()
        };
        items.push(TrafficSlice {
            name: name.into(),
            bytes: vpn_account::format_bytes(bytes).into(),
            share: bytes as f32 / sum as f32,
            color: (i % 6) as i32,
            arc: arc.into(),
        });
        start += sweep;
    }

    ui.set_traffic_has_data(true);
    ui.set_traffic_loading(false);
    ui.set_traffic_title(title.into());
    ui.set_traffic_account(
        auth_session::current()
            .map(|s| s.username)
            .unwrap_or_default()
            .into(),
    );
    ui.set_traffic_total(vpn_account::format_bytes(traffic.total).into());
    ui.set_traffic_status(SharedString::default());
    ui.set_traffic_slices(ModelRc::new(VecModel::from(items)));
}

/// Open traffic bottom sheet (Account + Service menu).
pub fn open_traffic_sheet(ui: &AppWindow) {
    bind_traffic_sheet(ui);
    ui.set_traffic_open(true);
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
    thread::spawn(move || {
        let _ = vpn_account::refresh();
        let signed_out = !auth_repo::is_signed_in();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            suppress_notify(true);
            apply_account_ui(&ui);
            suppress_notify(false);
            if signed_out {
                flash_snack(&ui, 0, i18n::t("Signed out"));
            }
        });
    });
}

pub fn bootstrap_async(ui_weak: Weak<AppWindow>) {
    thread::spawn(move || {
        let ok = if auth_session::current().is_some() {
            auth_repo::refresh_session()
        } else {
            false
        };
        if ok {
            let _ = vpn_account::refresh();
        } else if auth_session::current().is_none() {
            vpn_account::clear();
        }
        let latest = windows_release::fetch_latest_label();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            suppress_notify(true);
            apply_account_ui(&ui);
            ui.set_latest_version(latest.into());
            suppress_notify(false);
        });
    });
}

pub fn check_version_async(ui_weak: Weak<AppWindow>) {
    thread::spawn(move || {
        let latest = windows_release::fetch_latest_label();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_latest_version(latest.into());
            }
        });
    });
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

fn finish_signed_in(ui: &AppWindow) {
    ui.set_login_open(false);
    reset_login(ui);
    suppress_notify(true);
    apply_account_ui(ui);
    suppress_notify(false);
    flash_snack(ui, 1, i18n::t("Signed in"));
    refresh_account_async(ui.as_weak());
}

pub enum AuthBg {
    OtpSent { email: String, registering: bool },
    NeedsRegister { email: String },
    NeedsTotp { token: String },
    SignedIn,
}

pub fn run_auth_bg(
    ui_weak: Weak<AppWindow>,
    work: impl FnOnce() -> Result<AuthBg, AuthError> + Send + 'static,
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
    {
        let ui_weak = ui.as_weak();
        ui.on_account_traffic(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            open_traffic_sheet(&ui);
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_traffic_dismissed(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_traffic_open(false);
            }
        });
    }
    {
        let snacks = snacks.clone();
        let ui_weak = ui.as_weak();
        ui.on_traffic_increase(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_traffic_open(false);
            }
            snacks.borrow_mut().show_soon();
        });
    }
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
            ui.set_alert_kind(0);
            if kind != 1 {
                return;
            }
            demar_vpn_core::app_log::append("account: sign-out confirmed");
            let ui_weak = ui_weak.clone();
            thread::spawn(move || {
                auth_repo::sign_out();
                vpn_account::clear();
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = ui_weak.upgrade() else { return };
                    suppress_notify(true);
                    apply_account_ui(&ui);
                    suppress_notify(false);
                    flash_snack(&ui, 0, i18n::t("Signed out"));
                });
            });
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_alert_secondary_clicked(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_alert_kind(0);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_alert_dismissed(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_alert_kind(0);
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

    {
        let ui_weak = ui.as_weak();
        ui.on_prefer_beta_toggled(move |v| {
            windows_release::set_prefer_beta(v);
            check_version_async(ui_weak.clone());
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
                    flash_snack(&ui, 3, i18n::t("Could not update notifications"));
                }
                Err(_) => {
                    let news_v = cur.notify_news;
                    let imp_v = cur.notify_important;
                    vpn_account::apply_account(cur);
                    suppress_notify(true);
                    ui.set_notify_news(news_v);
                    ui.set_notify_important(imp_v);
                    suppress_notify(false);
                    flash_snack(&ui, 3, i18n::t("Could not update notifications"));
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

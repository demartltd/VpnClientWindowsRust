//! Checkout / plan compare / pay return — parity C# ShellPage pay sheets.

mod wire;

use std::sync::atomic::{AtomicI64, AtomicU8, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use demar_vpn_core::domain::vpn::tun::is_free_subscription;
use demar_vpn_core::pay::{self, CheckoutIntent, PayCatalog};
use demar_vpn_core::protocol::{AccountSheet, DemarLink};
use demar_vpn_core::{auth_repo, auth_session, i18n, locale, vpn_account};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel, Weak};

use crate::auth_bridge;
use crate::snackbar::{self, Kind as SnackKind};
use crate::traffic_bridge;
use crate::ui_spawn;
use crate::win32;
use crate::{AppWindow, CheckoutPeriodRow, CheckoutPlanCard};

pub use wire::wire;

const PERIODS: &[&str] = &["week", "month", "quarter", "year"];
const ALERT_CHECKOUT_PROMO: i32 = 6;

static PENDING_INTENT: Mutex<Option<CheckoutIntent>> = Mutex::new(None);
static PENDING_SHEET: Mutex<Option<AccountSheet>> = Mutex::new(None);
static TIER: Mutex<String> = Mutex::new(String::new());
static PERIOD: Mutex<String> = Mutex::new(String::new());
static CURRENCY: Mutex<String> = Mutex::new(String::new());
static APPLIED_CODE: Mutex<Option<String>> = Mutex::new(None);
static DISCOUNT: AtomicU8 = AtomicU8::new(0);
static LAST_PAY_REFRESH_MS: AtomicI64 = AtomicI64::new(0);

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn current_plan() -> Option<String> {
    vpn_account::account()
        .and_then(|a| a.vpn_subscription)
        .or_else(|| auth_session::current().and_then(|s| s.vpn_subscription))
}

fn is_free() -> bool {
    let account = vpn_account::account().and_then(|a| a.vpn_subscription);
    let session = auth_session::current().and_then(|s| s.vpn_subscription);
    is_free_subscription(account.as_deref(), session.as_deref())
}

fn lock_str(m: &Mutex<String>) -> String {
    m.lock().map(|g| g.clone()).unwrap_or_default()
}

fn set_str(m: &Mutex<String>, v: impl Into<String>) {
    if let Ok(mut g) = m.lock() {
        *g = v.into();
    }
}

fn period_title(id: &str) -> String {
    match id {
        "week" => i18n::t("Week"),
        "quarter" => i18n::t("3 months"),
        "year" => i18n::t("Year"),
        _ => i18n::t("Month"),
    }
}

fn period_sub(id: &str) -> String {
    match id {
        "week" => i18n::t("per week"),
        "quarter" => i18n::t("per 3 months"),
        "year" => i18n::t("per year"),
        _ => i18n::t("per month"),
    }
}

fn period_badge(id: &str) -> SharedString {
    match id {
        "quarter" => "−20%".into(),
        "year" => "−33%".into(),
        _ => SharedString::default(),
    }
}

fn display_price(
    catalog: Option<&PayCatalog>,
    tier: &str,
    period: &str,
    currency: &str,
) -> (String, String) {
    let Some(major) = catalog.and_then(|c| c.price(tier, period, currency).map(str::to_string))
    else {
        return (String::new(), String::new());
    };
    let discount = DISCOUNT.load(Ordering::SeqCst) as i32;
    if discount > 0 {
        (
            pay::discounted_display(&major, discount, currency),
            pay::format_price(&major, currency),
        )
    } else {
        (pay::format_price(&major, currency), String::new())
    }
}

fn refresh_checkout_ui(ui: &AppWindow) {
    let catalog = pay::cached_plans();
    let loading = catalog.is_none();
    let tier = lock_str(&TIER);
    let period = lock_str(&PERIOD);
    let currency = lock_str(&CURRENCY);
    ui.set_checkout_tier_vip(tier.eq_ignore_ascii_case("vip"));
    ui.set_checkout_currency_eur(currency.eq_ignore_ascii_case("EUR"));

    let (main, strike) = display_price(catalog.as_ref(), &tier, &period, &currency);
    ui.set_checkout_price_main(
        if loading && main.is_empty() {
            i18n::t("Loading…")
        } else {
            main
        }
        .into(),
    );
    ui.set_checkout_price_strike(strike.into());

    let periods: Vec<CheckoutPeriodRow> = PERIODS
        .iter()
        .map(|id| {
            let price = catalog
                .as_ref()
                .and_then(|c| c.price(&tier, id, &currency))
                .map(|a| pay::format_price(a, &currency))
                .unwrap_or_default();
            CheckoutPeriodRow {
                id: (*id).into(),
                title: period_title(id).into(),
                price: price.into(),
                badge: period_badge(id),
                selected: period.eq_ignore_ascii_case(id),
            }
        })
        .collect();
    ui.set_checkout_periods(ModelRc::new(VecModel::from(periods)));

    let cards: Vec<CheckoutPlanCard> = ["plus", "vip"]
        .into_iter()
        .map(|id| {
            let (price, strike) = display_price(catalog.as_ref(), id, &period, &currency);
            let price = if loading && price.is_empty() {
                i18n::t("Loading…")
            } else if price.is_empty() {
                "—".into()
            } else {
                price
            };
            // Parity C#: Premium/Dedicated + speed + traffic GB
            let (title, tagline, perk_a, perk_b, perk_c, popular) = if id == "vip" {
                (
                    "VIP",
                    i18n::t("Maximum capabilities"),
                    i18n::t("Dedicated servers"),
                    "300 Mbps",
                    i18n::t("3000 GB traffic"),
                    false,
                )
            } else {
                (
                    "Plus",
                    i18n::t("For everyday use"),
                    i18n::t("Premium servers"),
                    "100 Mbps",
                    i18n::t("500 GB traffic"),
                    true,
                )
            };
            CheckoutPlanCard {
                id: id.into(),
                title: title.into(),
                tagline: tagline.into(),
                price: price.into(),
                strike: strike.into(),
                period_sub: period_sub(&period).into(),
                perk_a: perk_a.into(),
                perk_b: perk_b.into(),
                perk_c: perk_c.into(),
                selected: tier.eq_ignore_ascii_case(id),
                popular,
            }
        })
        .collect();
    ui.set_checkout_cards(ModelRc::new(VecModel::from(cards)));

    let code = APPLIED_CODE.lock().ok().and_then(|g| g.clone());
    ui.set_checkout_promo_label(match code {
        Some(c) => format!("{c} (−{}%)", DISCOUNT.load(Ordering::SeqCst)).into(),
        None => i18n::t("Promo code").into(),
    });
    ui.set_checkout_pay_enabled(catalog.is_some() && !ui.get_checkout_paying());
}

pub fn dismiss_account_sheets(
    ui: &AppWindow,
    keep_traffic: bool,
    keep_info: bool,
    keep_checkout: bool,
    keep_compare: bool,
) {
    if !keep_traffic {
        ui.set_traffic_open(false);
    }
    if !keep_info {
        ui.set_sheet_kind(-1);
    }
    if !keep_checkout {
        ui.set_checkout_open(false);
    }
    if !keep_compare {
        ui.set_compare_open(false);
    }
}

pub fn open_checkout(ui: &AppWindow, intent: CheckoutIntent) {
    if auth_session::current().is_none() {
        if let Ok(mut g) = PENDING_INTENT.lock() {
            *g = Some(intent);
        }
        auth_bridge::open_login(ui, 3);
        return;
    }
    dismiss_account_sheets(ui, false, false, true, false);
    set_str(&TIER, intent.default_tier(current_plan().as_deref()));
    set_str(&PERIOD, "month");
    set_str(&CURRENCY, locale::default_currency());
    if let Ok(mut g) = APPLIED_CODE.lock() {
        *g = None;
    }
    DISCOUNT.store(0, Ordering::SeqCst);
    ui.set_checkout_paying(false);
    ui.set_checkout_plans_error(SharedString::default());
    ui.set_checkout_promo_label(i18n::t("Promo code").into());
    refresh_checkout_ui(ui);
    ui.set_checkout_open(true);
    if pay::cached_plans().is_none() {
        load_plans(ui.as_weak());
    }
}

pub fn open_compare(ui: &AppWindow) {
    if auth_session::current().is_none() {
        if let Ok(mut g) = PENDING_SHEET.lock() {
            *g = Some(AccountSheet::Plans);
        }
        auth_bridge::open_login(ui, 3);
        return;
    }
    dismiss_account_sheets(ui, false, false, false, true);
    ui.set_compare_open(true);
}

pub fn open_traffic(ui: &AppWindow) {
    if auth_session::current().is_none() {
        if let Ok(mut g) = PENDING_SHEET.lock() {
            *g = Some(AccountSheet::Traffic);
        }
        auth_bridge::open_login(ui, 3);
        return;
    }
    ui.set_tab(3);
    dismiss_account_sheets(ui, true, false, false, false);
    traffic_bridge::open_traffic_sheet(ui);
}

pub fn present_account_sheet(ui: &AppWindow, sheet: AccountSheet) {
    ui.set_tab(3);
    match sheet {
        AccountSheet::Buy => open_checkout(ui, CheckoutIntent::Buy),
        AccountSheet::Plans => open_compare(ui),
        AccountSheet::Traffic => open_traffic(ui),
    }
}

pub fn handle_pay_return(ui: &AppWindow, success: bool) {
    ui.set_tab(3);
    dismiss_account_sheets(ui, false, true, false, false);
    ui.set_sheet_kind(if success { 3 } else { 4 });
    if !success {
        return;
    }
    let now = now_ms();
    let last = LAST_PAY_REFRESH_MS.load(Ordering::SeqCst);
    if now - last < 5_000 {
        return;
    }
    LAST_PAY_REFRESH_MS.store(now, Ordering::SeqCst);
    let ui_weak = ui.as_weak();
    ui_spawn::spawn_bg(
        ui_weak,
        || demar_vpn_core::servers::vpn::refresh_session_data(true),
        |ui, result| {
            auth_bridge::apply_account_ui(ui);
            crate::servers_bridge::apply_ui(ui);
            if let Err(e) = result {
                if e.is_session_invalid() {
                    auth_repo::clear_local();
                    demar_vpn_core::servers::vpn::on_signed_out();
                    auth_bridge::apply_account_ui(ui);
                    crate::servers_bridge::on_signed_out(ui);
                }
            }
        },
    );
}

pub fn present_pay_result(ui: &AppWindow, success: bool) {
    dismiss_account_sheets(ui, false, true, false, false);
    ui.set_sheet_kind(if success { 3 } else { 4 });
}

pub fn dispatch_uri(ui: &AppWindow, uri: &str) -> bool {
    let Some(link) = demar_vpn_core::protocol::parse_link(uri) else {
        return false;
    };
    match link {
        DemarLink::Auth(_) => auth_bridge::handle_auth_uri(ui.as_weak(), uri),
        DemarLink::PayReturn { success } => handle_pay_return(ui, success),
        DemarLink::Account(sheet) => present_account_sheet(ui, sheet),
    }
    true
}

pub fn maybe_open_pending(ui: &AppWindow) {
    if let Ok(mut g) = PENDING_INTENT.lock() {
        if let Some(intent) = g.take() {
            open_checkout(ui, intent);
            return;
        }
    }
    if let Ok(mut g) = PENDING_SHEET.lock() {
        if let Some(sheet) = g.take() {
            present_account_sheet(ui, sheet);
        }
    }
}

fn load_plans(ui_weak: Weak<AppWindow>) {
    ui_spawn::spawn_bg(
        ui_weak,
        pay::fetch_plans,
        |ui, result| match result {
            Ok(_) => {
                ui.set_checkout_plans_error(SharedString::default());
                if ui.get_checkout_open() {
                    refresh_checkout_ui(ui);
                }
            }
            Err(e) => {
                ui.set_checkout_plans_error(i18n::t("Couldn’t load plans").into());
                ui.set_checkout_pay_enabled(false);
                snackbar::show(SnackKind::Error, e.to_string());
            }
        },
    );
}

fn show_checkout_promo_alert(ui: &AppWindow) {
    // Parity Android CheckoutPromoDialog: title + hint body + DEMAR10 placeholder.
    win32::keyboard_prefer_us_english();
    ui.set_alert_with_input(true);
    ui.set_alert_input_text(SharedString::default());
    ui.set_alert_input_placeholder("DEMAR10".into());
    ui.set_alert_kind(ALERT_CHECKOUT_PROMO);
    ui.set_alert_title(i18n::t("Enter promo code").into());
    ui.set_alert_body(SharedString::default());
    ui.set_alert_primary(i18n::t("Apply").into());
    ui.set_alert_secondary(i18n::t("Cancel").into());
    ui.set_alert_confirm(true);
}

fn show_promo_message(ui: &AppWindow, body: impl Into<SharedString>) {
    win32::keyboard_restore();
    ui.set_alert_with_input(false);
    ui.set_alert_input_text(SharedString::default());
    ui.set_alert_kind(4);
    ui.set_alert_title(i18n::t("Promo code").into());
    ui.set_alert_body(body.into());
    ui.set_alert_primary("OK".into());
    ui.set_alert_confirm(false);
}

pub fn submit_checkout_promo(ui: &AppWindow, ui_weak: Weak<AppWindow>) {
    let code = vpn_account::normalize_promo_code(ui.get_alert_input_text().as_str());
    if code.is_empty() {
        return;
    }
    let Some(session) = auth_session::current() else {
        auth_bridge::clear_alert(ui);
        return;
    };
    auth_bridge::clear_alert(ui);
    let user_id = session.user_id.clone();
    let login_at = session.login_at.clone();
    let code_bg = code.clone();
    ui_spawn::spawn_bg(
        ui_weak,
        move || vpn_account::apply_promo(&user_id, &login_at, &code_bg),
        move |ui, result| match result {
            Ok(promo) => {
                if promo.is_applied() {
                    if let Ok(mut g) = APPLIED_CODE.lock() {
                        *g = Some(code.to_ascii_uppercase());
                    }
                    DISCOUNT.store(
                        promo.discount_percent.unwrap_or(0).clamp(0, 100) as u8,
                        Ordering::SeqCst,
                    );
                    if ui.get_checkout_open() {
                        refresh_checkout_ui(ui);
                    }
                }
                show_promo_message(ui, promo.localized_message());
            }
            Err(e) if e.status == 429 => {
                show_promo_message(ui, i18n::t("Please try again in 3 seconds"));
            }
            Err(e) => {
                if e.is_session_invalid() {
                    auth_repo::clear_local();
                    demar_vpn_core::servers::vpn::on_signed_out();
                    auth_bridge::apply_account_ui(ui);
                    crate::servers_bridge::on_signed_out(ui);
                }
                show_promo_message(ui, e.to_string());
            }
        },
    );
}

pub fn is_checkout_promo_alert(kind: i32) -> bool {
    kind == ALERT_CHECKOUT_PROMO
}

fn do_pay(ui: &AppWindow, ui_weak: Weak<AppWindow>) {
    if ui.get_checkout_paying() {
        return;
    }
    let Some(session) = auth_session::current() else {
        return;
    };
    let tier = lock_str(&TIER);
    let period = lock_str(&PERIOD);
    let currency = lock_str(&CURRENCY);
    let code = APPLIED_CODE.lock().ok().and_then(|g| g.clone());
    ui.set_checkout_paying(true);
    ui.set_checkout_pay_enabled(false);
    let user_id = session.user_id.clone();
    let login_at = session.login_at.clone();
    ui_spawn::spawn_bg(
        ui_weak,
        move || {
            pay::create(
                &user_id,
                &login_at,
                &tier,
                &period,
                &currency,
                code.as_deref(),
            )
        },
        |ui, result| {
            ui.set_checkout_paying(false);
            match result {
                Ok(checkout) => {
                    ui.set_checkout_open(false);
                    win32::open_url(&checkout.pay_url);
                }
                Err(e) if e.is_session_invalid() => {
                    auth_repo::clear_local();
                    demar_vpn_core::servers::vpn::on_signed_out();
                    auth_bridge::apply_account_ui(ui);
                    crate::servers_bridge::on_signed_out(ui);
                }
                Err(e) if e.status == 429 => {
                    refresh_checkout_ui(ui);
                    snackbar::show(SnackKind::Info, i18n::t("Please try again in 3 seconds"));
                }
                Err(e) => {
                    refresh_checkout_ui(ui);
                    snackbar::show(SnackKind::Error, e.to_string());
                }
            }
        },
    );
}

pub fn purchase_intent_for_account() -> CheckoutIntent {
    if is_free() {
        CheckoutIntent::Buy
    } else {
        CheckoutIntent::Renew
    }
}

pub fn warm_plans_bg() {
    std::thread::spawn(|| {
        pay::warm_plans();
    });
}

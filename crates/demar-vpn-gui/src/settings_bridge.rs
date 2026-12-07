//! App settings, language, service menu, window chrome stubs.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use crate::auth_bridge;
use crate::servers_bridge;
use crate::snackbar::{self, Snackbar};
use crate::traffic_bridge;
use crate::ui_spawn;
use crate::win32;
use crate::{AppWindow, DeviceKv, LangItem};

static EGRESS_GEN: AtomicU64 = AtomicU64::new(0);

fn kv_model(rows: Vec<(String, String)>) -> ModelRc<DeviceKv> {
    let items: Vec<DeviceKv> = rows
        .into_iter()
        .map(|(key, value)| DeviceKv {
            key: key.into(),
            value: value.into(),
        })
        .collect();
    ModelRc::new(VecModel::from(items))
}

fn device_model(rows: Vec<(String, String)>) -> ModelRc<DeviceKv> {
    kv_model(rows)
}

fn placeholder_hosts() -> ModelRc<DeviceKv> {
    kv_model(
        demar_vpn_core::network::PROBE_HOSTS
            .iter()
            .map(|h| ((*h).to_string(), "…".into()))
            .collect(),
    )
}

fn language_model(selected: &str) -> ModelRc<LangItem> {
    let items: Vec<LangItem> = demar_vpn_core::locale::languages()
        .into_iter()
        .map(|(tag, name, flag_code)| LangItem {
            selected: tag.eq_ignore_ascii_case(selected),
            tag: tag.into(),
            name: name.into(),
            flag: servers_bridge::country_flag(Some(&flag_code)),
        })
        .collect();
    ModelRc::new(VecModel::from(items))
}

pub fn apply_locale_ui(ui: &AppWindow) {
    let lang = demar_vpn_core::locale::slint_lang();
    match slint::select_bundled_translation(&lang) {
        Ok(()) => demar_vpn_core::app_log::append(&format!(
            "[i18n] bundled lang={}",
            if lang.is_empty() { "en" } else { &lang }
        )),
        Err(e) => demar_vpn_core::app_log::append(&format!(
            "[i18n] select_bundled_translation({lang:?}) failed: {e:?}"
        )),
    }
    ui.set_language_display(demar_vpn_core::locale::display_name().into());
    ui.set_language_items(language_model(&demar_vpn_core::locale::tag()));
    if !ui.get_vpn_connected() {
        ui.set_vpn_status(demar_vpn_core::i18n::t("Disconnected").into());
    }
    crate::servers_bridge::apply_ui(ui);
}

fn load_device_async(ui_weak: slint::Weak<AppWindow>) {
    if let Some(ui) = ui_weak.upgrade() {
        ui.set_device_busy(true);
        ui.set_device_rows(ModelRc::new(VecModel::<DeviceKv>::default()));
    }
    ui_spawn::spawn_bg(
        ui_weak,
        || demar_vpn_core::device::load(false),
        |ui, rows| {
            ui.set_device_rows(device_model(rows));
            ui.set_device_busy(false);
        },
    );
}

fn load_egress_async(ui_weak: slint::Weak<AppWindow>) {
    let gen = EGRESS_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    if let Some(ui) = ui_weak.upgrade() {
        ui.set_egress_busy(true);
        ui.set_egress_route("…".into());
        ui.set_egress_ip("…".into());
        ui.set_egress_country("…".into());
        ui.set_egress_asn("…".into());
        ui.set_egress_hosts(placeholder_hosts());
    }
    let ui_geo = ui_weak.clone();
    std::thread::spawn(move || {
        use demar_vpn_core::network::{
            censor_public_ipv4, fetch_geo, probe_all_hosts, probe_label, resolve_route, route_label,
            should_use_tunnel, PROBE_HOSTS,
        };
        use demar_vpn_core::vpn::{self as vpn, VpnStateKind};

        // Core state — not Slint prop (can lag behind Connected).
        let demar_connected = vpn::state().kind == VpnStateKind::Connected;
        let route = resolve_route(demar_connected);
        if EGRESS_GEN.load(Ordering::SeqCst) != gen {
            return;
        }
        let use_tunnel = should_use_tunnel(route);
        demar_vpn_core::app_log::append(&format!(
            "egress: route={} tunnel={}",
            route_label(route),
            use_tunnel
        ));
        let geo = fetch_geo(use_tunnel);
        if EGRESS_GEN.load(Ordering::SeqCst) != gen {
            return;
        }
        let route_s = route_label(route).to_string();
        let ip_s = censor_public_ipv4(&geo.ip);
        let country_s = geo.country.clone();
        let asn_s = geo.asn.clone();
        let _ = ui_geo.upgrade_in_event_loop(move |ui| {
            if EGRESS_GEN.load(Ordering::SeqCst) != gen {
                return;
            }
            ui.set_egress_route(route_s.into());
            ui.set_egress_ip(ip_s.into());
            ui.set_egress_country(country_s.into());
            ui.set_egress_asn(asn_s.into());
        });

        let ui_hosts = ui_weak.clone();
        probe_all_hosts(move |i, probe| {
            if EGRESS_GEN.load(Ordering::SeqCst) != gen {
                return;
            }
            let label = probe_label(probe);
            let host = PROBE_HOSTS.get(i).copied().unwrap_or("").to_string();
            let _ = ui_hosts.upgrade_in_event_loop(move |ui| {
                if EGRESS_GEN.load(Ordering::SeqCst) != gen {
                    return;
                }
                let model = ui.get_egress_hosts();
                if let Some(vec) = model
                    .as_any()
                    .downcast_ref::<VecModel<DeviceKv>>()
                {
                    if let Some(mut row) = vec.row_data(i) {
                        row.value = label.into();
                        if row.key.is_empty() {
                            row.key = host.into();
                        }
                        vec.set_row_data(i, row);
                    }
                }
            });
        });

        let _ = ui_weak.upgrade_in_event_loop(move |ui| {
            if EGRESS_GEN.load(Ordering::SeqCst) == gen {
                ui.set_egress_busy(false);
            }
        });
    });
}

fn open_promo_prompt(ui: &AppWindow) {
    win32::keyboard_prefer_us_english();
    ui.set_alert_kind(3);
    ui.set_alert_title(demar_vpn_core::i18n::t("Enter promo code").into());
    ui.set_alert_body(SharedString::default());
    ui.set_alert_primary(demar_vpn_core::i18n::t("Activate").into());
    ui.set_alert_secondary(demar_vpn_core::i18n::t("Cancel").into());
    ui.set_alert_confirm(true);
    ui.set_alert_with_input(true);
    ui.set_alert_input_text(SharedString::default());
    ui.set_alert_input_placeholder("DEMARFREE".into());
}

pub fn wire(ui: &AppWindow, snacks: Rc<RefCell<Snackbar>>) {
    {
        let snacks = snacks.clone();
        ui.on_menu_soon(move || snacks.borrow_mut().show_soon());
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_promo_clicked(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            if !ui.get_signed_in() {
                auth_bridge::open_login(&ui, 2);
                return;
            }
            open_promo_prompt(&ui);
        });
    }
    {
        ui.on_social_clicked(move |i| {
            let idx = i as usize;
            if let Some(link) = demar_vpn_core::social::ALL.get(idx) {
                win32::open_url(link.url);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_app_settings_clicked(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_app_settings_open(true);
                ui.set_journal_count(demar_vpn_core::app_log::snapshot().len() as i32);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_app_settings_back(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_language_open(false);
                ui.set_tun_settings_open(false);
                ui.set_app_settings_open(false);
                ui.set_journal_expanded(false);
                ui.set_journal_text(SharedString::default());
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_language_clicked(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_language_items(language_model(&demar_vpn_core::locale::tag()));
                ui.set_language_open(true);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_language_dismissed(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_language_open(false);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_language_picked(move |tag| {
            let tag = tag.as_str();
            if !demar_vpn_core::locale::set(tag) {
                if let Some(ui) = ui_weak.upgrade() {
                    ui.set_language_open(false);
                }
                return;
            }
            if let Some(ui) = ui_weak.upgrade() {
                apply_locale_ui(&ui);
                ui.set_language_open(false);
            }
        });
    }

    let tap_count = Cell::new(0u8);
    let tap_window = Cell::new(Instant::now());
    {
        let ui_weak = ui.as_weak();
        ui.on_version_tapped(move || {
            let now = Instant::now();
            if now.duration_since(tap_window.get()) > Duration::from_secs(2) {
                tap_count.set(0);
            }
            tap_window.set(now);
            let n = tap_count.get() + 1;
            tap_count.set(n);
            if n >= 3 {
                tap_count.set(0);
                if let Some(ui) = ui_weak.upgrade() {
                    ui.set_language_open(false);
                    ui.set_tun_settings_open(false);
                    ui.set_app_settings_open(false);
                    ui.set_service_menu_open(true);
                    demar_vpn_core::app_log::append("[ui] service menu open");
                    load_device_async(ui.as_weak());
                    load_egress_async(ui.as_weak());
                    auth_bridge::check_version_async(ui.as_weak());
                }
            }
        });
    }

    {
        let ui_weak = ui.as_weak();
        ui.on_service_menu_back(move || {
            EGRESS_GEN.fetch_add(1, Ordering::SeqCst);
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_sheet_kind(-1);
                ui.set_service_menu_open(false);
                ui.set_egress_busy(false);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_service_refresh_egress(move || {
            if let Some(ui) = ui_weak.upgrade() {
                load_egress_async(ui.as_weak());
            }
        });
    }
    {
        let snacks = snacks.clone();
        ui.on_service_snack_demo(move |k| {
            let kind = match k {
                1 => snackbar::Kind::Success,
                2 => snackbar::Kind::Warning,
                3 => snackbar::Kind::Error,
                _ => snackbar::Kind::Info,
            };
            snacks
                .borrow_mut()
                .show(kind, format!("Demo: {}", kind.label()));
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_service_info_sheet(move |i| {
            if let Some(ui) = ui_weak.upgrade() {
                match i {
                    2 => traffic_bridge::open_traffic_sheet(&ui),
                    0 | 1 => auth_bridge::open_subscription_alert(&ui, i),
                    3 => crate::pay_bridge::present_pay_result(&ui, true),
                    4 => crate::pay_bridge::present_pay_result(&ui, false),
                    _ => ui.set_sheet_kind(i),
                }
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_sheet_dismissed(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_sheet_kind(-1);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_sheet_action(move || {
            if let Some(ui) = ui_weak.upgrade() {
                let kind = ui.get_sheet_kind();
                ui.set_sheet_kind(-1);
                match kind {
                    0 => crate::pay_bridge::open_checkout(
                        &ui,
                        demar_vpn_core::pay::CheckoutIntent::Renew,
                    ),
                    1 => crate::pay_bridge::open_checkout(
                        &ui,
                        demar_vpn_core::pay::CheckoutIntent::Buy,
                    ),
                    _ => {}
                }
            }
        });
    }
    {
        let snacks = snacks.clone();
        ui.on_service_restart_core(move || {
            demar_vpn_core::app_log::append("[ui] restart sing-box");
            demar_vpn_core::vpn::hard_restart();
            snacks.borrow_mut().show_soon();
        });
    }
    ui.on_service_crash(move || {
        demar_vpn_core::app_log::append_crash("service menu crash");
        panic!("service menu crash");
    });
    {
        let snacks = snacks.clone();
        ui.on_service_open_folder(move |which| {
            let path = match which {
                0 => std::env::current_exe()
                    .ok()
                    .and_then(|e| e.parent().map(|p| p.to_path_buf())),
                _ => Some(demar_vpn_core::paths::data_dir()),
            };
            if path.as_ref().is_none_or(|p| !win32::open_folder(p)) {
                snacks
                    .borrow_mut()
                    .show_error(demar_vpn_core::i18n::t("Could not open File Explorer"));
            }
        });
    }

    {
        let ui_weak = ui.as_weak();
        ui.on_prefer_beta_toggled(move |v| {
            let Some(ui) = ui_weak.upgrade() else { return };
            if v {
                demar_vpn_core::windows_release::set_prefer_beta(true);
                auth_bridge::check_version_async(ui_weak.clone());
                return;
            }
            // Revert switch until Got it — parity Android/C# beta-off dialog.
            ui.set_prefer_beta(true);
            ui.set_alert_with_input(false);
            ui.set_alert_input_text(SharedString::default());
            ui.set_alert_kind(2);
            ui.set_alert_title(demar_vpn_core::i18n::t("Leaving the beta channel").into());
            ui.set_alert_body(
                demar_vpn_core::i18n::t(
                    "If a beta newer than stable is installed, the app stays on the current version until a newer stable release is available — it will install automatically.",
                )
                .into(),
            );
            ui.set_alert_primary(demar_vpn_core::i18n::t("Got it").into());
            ui.set_alert_confirm(false);
        });
    }
    {
        let snacks = snacks.clone();
        ui.on_startup_toggled(move |_| {
            snacks.borrow_mut().show_soon();
        });
    }
}

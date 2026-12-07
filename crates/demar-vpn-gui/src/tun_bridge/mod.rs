//! Routing / TUN settings overlay — parity C# `TunSettingsPage` + Android Ad Block rows.

mod chips;
mod picker;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::Ordering;

use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::snackbar::Snackbar;
use crate::ui_spawn;
use crate::win32;
use crate::{AppWindow, TunChipRow, TunGroupRow};

use chips::{
    flatten_wrap, merge_app_labels, merge_site_labels, pack_plain, row_max_width, EXPANDED_APPS,
    EXPANDED_LABELS, EXPANDED_SITES, LAST_PACK_W, WRAP_CONTENT_W,
};
use picker::{close_picker, open_picker};

pub fn apply_ui(ui: &AppWindow) {
    demar_vpn_core::tun_settings::init();
    let free = demar_vpn_core::tun_settings::is_free();
    let settings = demar_vpn_core::tun_settings::settings();
    let catalog = demar_vpn_core::tun_settings::catalog();
    let max_w = row_max_width(ui);
    LAST_PACK_W.store(max_w.round() as u32, Ordering::Relaxed);

    if free && settings.ad_block_enabled.is_some() {
        demar_vpn_core::tun_settings::set_ad_block_enabled(None);
    }

    let settings = demar_vpn_core::tun_settings::settings();
    ui.set_tun_is_free(free);
    ui.set_tun_ad_block(settings.is_ad_block_enabled(free));
    ui.set_tun_rules_enabled(settings.is_rules_enabled(free));
    ui.set_tun_custom_exes(pack_plain(settings.bypass_exes.iter().cloned(), max_w));
    ui.set_tun_custom_hosts(pack_plain(settings.bypass_hosts.iter().cloned(), max_w));

    let exp_apps = EXPANDED_APPS.lock().unwrap_or_else(|e| e.into_inner());
    let app_rows: Vec<TunGroupRow> = catalog
        .app_groups
        .iter()
        .map(|g| {
            let expanded = exp_apps.contains(&g.id);
            let wrap_rows = if expanded {
                flatten_wrap(&merge_app_labels(&g.id, &g.apps), max_w)
            } else {
                ModelRc::new(VecModel::from(Vec::<TunChipRow>::new()))
            };
            TunGroupRow {
                id: g.id.clone().into(),
                title: format!("{} ({})", g.name, g.apps.len()).into(),
                enabled: settings.is_app_group_enabled(g, free),
                expanded,
                wrap_rows,
            }
        })
        .collect();
    ui.set_tun_app_groups(ModelRc::new(VecModel::from(app_rows)));

    let exp_sites = EXPANDED_SITES.lock().unwrap_or_else(|e| e.into_inner());
    let site_rows: Vec<TunGroupRow> = catalog
        .site_groups
        .iter()
        .map(|g| {
            let expanded = exp_sites.contains(&g.id);
            let wrap_rows = if expanded {
                flatten_wrap(&merge_site_labels(&g.id, &g.sites), max_w)
            } else {
                ModelRc::new(VecModel::from(Vec::<TunChipRow>::new()))
            };
            TunGroupRow {
                id: g.id.clone().into(),
                title: format!("{} ({})", g.name, g.sites.len()).into(),
                enabled: settings.is_site_group_enabled(g, free),
                expanded,
                wrap_rows,
            }
        })
        .collect();
    ui.set_tun_site_groups(ModelRc::new(VecModel::from(site_rows)));
}

pub fn open(ui: &AppWindow) {
    apply_ui(ui);
    ui.set_tun_settings_open(true);
    refresh_async(ui.as_weak());
}

pub fn refresh_async(ui_weak: slint::Weak<AppWindow>) {
    ui_spawn::spawn_bg(
        ui_weak,
        demar_vpn_core::tun_settings::refresh_groups,
        |ui, ok| {
            if ok && ui.get_tun_settings_open() {
                apply_ui(ui);
            }
        },
    );
}

/// Repack chip wrap rows when window width changes (call from size-guard timer).
pub fn maybe_repack_on_resize(ui: &AppWindow) {
    if !ui.get_tun_settings_open() {
        return;
    }
    let w = row_max_width(ui).round() as u32;
    let prev = LAST_PACK_W.swap(w, Ordering::Relaxed);
    if prev != 0 && prev != w {
        apply_ui(ui);
    }
}

/// Slint `changed width` on Routing body — immediate wrap repack.
pub fn on_wrap_width_changed(ui: &AppWindow, width: f32) {
    let w = width.round().clamp(120.0, 1200.0) as u32;
    let prev = WRAP_CONTENT_W.swap(w, Ordering::Relaxed);
    if !ui.get_tun_settings_open() || prev == w {
        return;
    }
    LAST_PACK_W.store(w, Ordering::Relaxed);
    apply_ui(ui);
}

pub fn wire(ui: &AppWindow, snacks: Rc<RefCell<Snackbar>>) {
    {
        let ui_weak = ui.as_weak();
        ui.on_routing_clicked(move || {
            if let Some(ui) = ui_weak.upgrade() {
                open(&ui);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_tun_settings_back(move || {
            if let Some(ui) = ui_weak.upgrade() {
                close_picker(&ui);
                ui.set_tun_settings_open(false);
                ui.set_tun_site_input(SharedString::default());
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_tun_ad_block_toggled(move |on| {
            if demar_vpn_core::tun_settings::is_free() {
                return;
            }
            demar_vpn_core::tun_settings::set_ad_block_enabled(Some(on));
            if let Some(ui) = ui_weak.upgrade() {
                apply_ui(&ui);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_tun_rules_toggled(move |on| {
            if demar_vpn_core::tun_settings::is_free() {
                return;
            }
            demar_vpn_core::tun_settings::set_rules_enabled(on);
            if let Some(ui) = ui_weak.upgrade() {
                apply_ui(&ui);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_tun_buy_clicked(move || {
            if let Some(ui) = ui_weak.upgrade() {
                crate::pay_bridge::open_checkout(&ui, demar_vpn_core::pay::CheckoutIntent::Buy);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_tun_add_app_clicked(move || {
            if demar_vpn_core::tun_settings::is_free() {
                return;
            }
            if !demar_vpn_core::tun_settings::settings().is_rules_enabled(false) {
                return;
            }
            if let Some(ui) = ui_weak.upgrade() {
                open_picker(&ui);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_tun_picker_dismissed(move || {
            if let Some(ui) = ui_weak.upgrade() {
                close_picker(&ui);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_tun_picker_picked(move |id| {
            demar_vpn_core::tun_settings::add_bypass_exe(id.as_str());
            if let Some(ui) = ui_weak.upgrade() {
                close_picker(&ui);
                apply_ui(&ui);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_tun_picker_browse(move || {
            if let Some(path) = win32::pick_exe() {
                demar_vpn_core::tun_settings::add_bypass_exe(&path);
                if let Some(ui) = ui_weak.upgrade() {
                    close_picker(&ui);
                    apply_ui(&ui);
                }
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        let snacks = snacks.clone();
        ui.on_tun_picker_type_submit(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            let raw = ui.get_tun_picker_type_text().to_string();
            let id = demar_vpn_core::domain::vpn::tun::exe::normalize(&raw);
            if !demar_vpn_core::domain::vpn::tun::exe::is_exe_name(&id) {
                snacks
                    .borrow_mut()
                    .show_error(demar_vpn_core::i18n::t("Name must end with .exe"));
                return;
            }
            if demar_vpn_core::domain::vpn::tun::exe::is_self(&id) {
                close_picker(&ui);
                return;
            }
            demar_vpn_core::tun_settings::add_bypass_exe(&id);
            close_picker(&ui);
            apply_ui(&ui);
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_tun_remove_exe(move |id| {
            if demar_vpn_core::tun_settings::is_free() {
                return;
            }
            demar_vpn_core::tun_settings::remove_bypass_exe(id.as_str());
            if let Some(ui) = ui_weak.upgrade() {
                apply_ui(&ui);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_tun_site_accepted(move || {
            if demar_vpn_core::tun_settings::is_free() {
                return;
            }
            let Some(ui) = ui_weak.upgrade() else { return };
            let raw = ui.get_tun_site_input();
            ui.set_tun_site_input(SharedString::default());
            demar_vpn_core::tun_settings::add_bypass_hosts(raw.as_str());
            apply_ui(&ui);
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_tun_remove_host(move |h| {
            if demar_vpn_core::tun_settings::is_free() {
                return;
            }
            demar_vpn_core::tun_settings::remove_bypass_host(h.as_str());
            if let Some(ui) = ui_weak.upgrade() {
                apply_ui(&ui);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_tun_app_group_toggled(move |id, on| {
            if demar_vpn_core::tun_settings::is_free() {
                return;
            }
            demar_vpn_core::tun_settings::set_app_group_enabled(id.as_str(), on);
            if let Some(ui) = ui_weak.upgrade() {
                apply_ui(&ui);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_tun_site_group_toggled(move |id, on| {
            if demar_vpn_core::tun_settings::is_free() {
                return;
            }
            demar_vpn_core::tun_settings::set_site_group_enabled(id.as_str(), on);
            if let Some(ui) = ui_weak.upgrade() {
                apply_ui(&ui);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_tun_app_group_expand(move |id| {
            {
                let mut g = EXPANDED_APPS.lock().unwrap_or_else(|e| e.into_inner());
                let id = id.to_string();
                if !g.insert(id.clone()) {
                    g.remove(&id);
                }
            }
            if let Some(ui) = ui_weak.upgrade() {
                apply_ui(&ui);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_tun_site_group_expand(move |id| {
            {
                let mut g = EXPANDED_SITES.lock().unwrap_or_else(|e| e.into_inner());
                let id = id.to_string();
                if !g.insert(id.clone()) {
                    g.remove(&id);
                }
            }
            if let Some(ui) = ui_weak.upgrade() {
                apply_ui(&ui);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_tun_label_expand(move |key| {
            {
                let mut g = EXPANDED_LABELS.lock().unwrap_or_else(|e| e.into_inner());
                let key = key.to_string();
                if !g.insert(key.clone()) {
                    g.remove(&key);
                }
            }
            if let Some(ui) = ui_weak.upgrade() {
                apply_ui(&ui);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_tun_wrap_width_changed(move |w| {
            if let Some(ui) = ui_weak.upgrade() {
                on_wrap_width_changed(&ui, w as f32);
            }
        });
    }
}

#[allow(dead_code)] // TUN-only refresh; login/bootstrap use session_data path instead
pub fn bootstrap_refresh(ui_weak: slint::Weak<AppWindow>) {
    refresh_async(ui_weak);
}

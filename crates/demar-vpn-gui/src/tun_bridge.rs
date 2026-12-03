//! Routing / TUN settings overlay — parity C# `TunSettingsPage` + Android Ad Block rows.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};
use std::rc::Rc;
use std::sync::{LazyLock, Mutex};

use std::sync::atomic::{AtomicU32, Ordering};

use slint::{ComponentHandle, Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, VecModel};

use crate::auth_bridge;
use crate::snackbar::Snackbar;
use crate::ui_spawn;
use crate::win32;
use crate::{AppWindow, TunChip, TunChipRow, TunExeRow, TunGroupRow};

static LAST_PACK_W: AtomicU32 = AtomicU32::new(0);
/// Chip wrap content width from Slint (`body.width − pad`); 0 → window estimate.
static WRAP_CONTENT_W: AtomicU32 = AtomicU32::new(0);

static EXPANDED_APPS: LazyLock<Mutex<HashSet<String>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));
static EXPANDED_SITES: LazyLock<Mutex<HashSet<String>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));
static EXPANDED_LABELS: LazyLock<Mutex<HashSet<String>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));

fn plain_chip(label: impl Into<SharedString>) -> TunChip {
    TunChip {
        label: label.into(),
        key: SharedString::default(),
        show_chevron: false,
        open: false,
    }
}

fn label_chip(key: String, label: String, open: bool, has_details: bool) -> TunChip {
    TunChip {
        label: label.into(),
        key: key.into(),
        show_chevron: has_details,
        open,
    }
}

/// Estimate chip width (px) for wrap packing — parity C# TunChipWrapPanel.
fn chip_width(label: &str, show_chevron: bool, can_remove: bool) -> f32 {
    let chars = label.chars().count().min(22) as f32;
    20.0 + chars * 7.2 + if show_chevron { 16.0 } else { 0.0 } + if can_remove { 26.0 } else { 0.0 }
}

fn row_max_width(ui: &AppWindow) -> f32 {
    let from_layout = WRAP_CONTENT_W.load(Ordering::Relaxed);
    if from_layout >= 120 {
        return from_layout as f32;
    }
    let phys = ui.window().size();
    let scale = ui.window().scale_factor().max(0.5);
    let logical = phys.width as f32 / scale;
    // page pad 32 + card pad 32 + margin
    (logical - 80.0).clamp(180.0, 900.0)
}

fn pack_rows(chips: Vec<TunChip>, can_remove: bool, max_w: f32) -> ModelRc<TunChipRow> {
    const GAP: f32 = 6.0;
    let mut rows: Vec<TunChipRow> = Vec::new();
    let mut cur: Vec<TunChip> = Vec::new();
    let mut used = 0.0f32;
    for c in chips {
        let w = chip_width(c.label.as_str(), c.show_chevron, can_remove);
        if !cur.is_empty() && used + GAP + w > max_w {
            rows.push(TunChipRow {
                chips: ModelRc::new(VecModel::from(std::mem::take(&mut cur))),
            });
            used = 0.0;
        }
        if !cur.is_empty() {
            used += GAP;
        }
        used += w;
        cur.push(c);
    }
    if !cur.is_empty() {
        rows.push(TunChipRow {
            chips: ModelRc::new(VecModel::from(cur)),
        });
    }
    ModelRc::new(VecModel::from(rows))
}

fn display_name(name: &str, id: &str) -> String {
    let n = name.trim();
    if n.is_empty() || n.eq_ignore_ascii_case(id) {
        id.to_string()
    } else {
        n.to_string()
    }
}

struct MergedLabel {
    key: String,
    label: String,
    open: bool,
    details: Vec<String>,
}

fn merge_app_labels(
    group_id: &str,
    apps: &[demar_vpn_core::domain::vpn::tun::TunAppRef],
) -> Vec<MergedLabel> {
    let open = EXPANDED_LABELS.lock().unwrap_or_else(|e| e.into_inner());
    let mut map: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for a in apps {
        let dn = display_name(&a.name, &a.id);
        map.entry(dn.to_lowercase())
            .or_default()
            .push((dn, a.id.clone()));
    }
    map.into_iter()
        .enumerate()
        .map(|(i, (_, mut items))| {
            items.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
            items.dedup_by(|a, b| a.1.eq_ignore_ascii_case(&b.1));
            let label = items[0].0.clone();
            let key = format!("a|{group_id}|{i}");
            let details: Vec<String> = items.into_iter().map(|(_, id)| id).collect();
            MergedLabel {
                open: open.contains(&key),
                key,
                label,
                details,
            }
        })
        .collect()
}

fn merge_site_labels(
    group_id: &str,
    sites: &[demar_vpn_core::domain::vpn::tun::TunSiteRef],
) -> Vec<MergedLabel> {
    let open = EXPANDED_LABELS.lock().unwrap_or_else(|e| e.into_inner());
    let mut map: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for s in sites {
        let dn = display_name(&s.name, &s.host);
        map.entry(dn.to_lowercase())
            .or_default()
            .push((dn, s.host.clone()));
    }
    map.into_iter()
        .enumerate()
        .map(|(i, (_, mut items))| {
            items.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
            items.dedup_by(|a, b| a.1.eq_ignore_ascii_case(&b.1));
            let label = items[0].0.clone();
            let key = format!("s|{group_id}|{i}");
            let details: Vec<String> = items.into_iter().map(|(_, host)| host).collect();
            MergedLabel {
                open: open.contains(&key),
                key,
                label,
                details,
            }
        })
        .collect()
}

/// Flatten label (+ open details) into one wrap stream — parity C# TunChipWrapPanel.
/// Chevron always shown (C# always adds FontIcon), even when the only detail equals the label.
fn flatten_wrap(labels: &[MergedLabel], max_w: f32) -> ModelRc<TunChipRow> {
    let mut chips = Vec::new();
    for lab in labels {
        chips.push(label_chip(
            lab.key.clone(),
            lab.label.clone(),
            lab.open,
            !lab.details.is_empty(),
        ));
        if lab.open {
            for d in &lab.details {
                chips.push(plain_chip(d.clone()));
            }
        }
    }
    pack_rows(chips, false, max_w)
}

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
    ui.set_tun_custom_exes(pack_rows(
        settings.bypass_exes.iter().cloned().map(plain_chip).collect(),
        true,
        max_w,
    ));
    ui.set_tun_custom_hosts(pack_rows(
        settings
            .bypass_hosts
            .iter()
            .cloned()
            .map(plain_chip)
            .collect(),
        true,
        max_w,
    ));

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

fn close_picker(ui: &AppWindow) {
    ui.set_tun_picker_open(false);
    ui.set_tun_picker_mode(0);
    ui.set_tun_picker_type_text(SharedString::default());
}

fn header_row(label: &str) -> TunExeRow {
    TunExeRow {
        label: label.into(),
        icon: Image::default(),
        has_icon: false,
        is_header: true,
    }
}

fn exe_row(exe: win32::RunningExe, with_icon: bool) -> TunExeRow {
    // Extract @2x (40) — Slint scales down to 20px with better filtering than GDI@20
    let (icon, has_icon) = if with_icon {
        match win32::exe_icon_rgba(&exe.path, 40) {
            Some((w, h, rgba)) => {
                let buf = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&rgba, w, h);
                (Image::from_rgba8(buf), true)
            }
            None => (Image::default(), false),
        }
    } else {
        (Image::default(), false)
    };
    TunExeRow {
        label: exe.name.into(),
        icon,
        has_icon,
        is_header: false,
    }
}

fn open_picker(ui: &AppWindow) {
    let (windowed, rest) = win32::running_picker_exes();
    let mut running = Vec::with_capacity(windowed.len() + rest.len() + 2);
    if !windowed.is_empty() {
        running.push(header_row("Apps"));
        running.extend(windowed.into_iter().map(|e| exe_row(e, true)));
    }
    if !rest.is_empty() {
        running.push(header_row("Processes"));
        // Skip icons for the long process list — keep picker open snappy.
        running.extend(rest.into_iter().map(|e| exe_row(e, false)));
    }
    ui.set_tun_picker_running(ModelRc::new(VecModel::from(running)));
    ui.set_tun_picker_mode(0);
    ui.set_tun_picker_type_text(SharedString::default());
    ui.set_tun_picker_open(true);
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
                auth_bridge::open_subscription_alert(&ui, 1);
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

pub fn bootstrap_refresh(ui_weak: slint::Weak<AppWindow>) {
    refresh_async(ui_weak);
}

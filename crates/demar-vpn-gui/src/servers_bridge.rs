//! Servers list / Home card / filters / details — Slint ↔ demar-vpn-core.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use demar_vpn_core::domain::vpn::{
    ApiBypassRuleSet, ServerProfile, ServerProtocol, ServerReachState, ServerTier,
};
use demar_vpn_core::i18n;
use demar_vpn_core::servers::{prefs, vpn as controller};
use demar_vpn_core::{auth_session, vpn_account};
use slint::{
    ComponentHandle, Image, Model, ModelRc, SharedString, Timer, TimerMode, VecModel, Weak,
};

use crate::auth_bridge;
use crate::session_ux;
use crate::snackbar::{self, Kind as SnackKind};
use crate::{AppWindow, FilterChip, FilterRow, ServerRowData};

static DETAILS_ID: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
static UI_DIRTY: AtomicBool = AtomicBool::new(false);

fn flags_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui/flags/countries")
}

pub fn country_flag(code: Option<&str>) -> Image {
    let file = code
        .map(str::trim)
        .filter(|c| c.len() == 2 && c.chars().all(|ch| ch.is_ascii_alphabetic()))
        .map(|c| format!("{}.png", c.to_ascii_lowercase()))
        .unwrap_or_else(|| "unknown.png".into());
    let path = flags_dir().join(file);
    Image::load_from_path(&path).unwrap_or_else(|_| {
        Image::load_from_path(&flags_dir().join("unknown.png")).unwrap_or_default()
    })
}

fn tier_kind(tier: ServerTier) -> i32 {
    match tier {
        ServerTier::Plus => 1,
        ServerTier::Vip => 2,
        _ => 0,
    }
}

fn row_data(p: &ServerProfile, selected_id: Option<&str>) -> ServerRowData {
    let reach = controller::reach_for(&p.id);
    ServerRowData {
        id: p.id.clone().into(),
        title: p.title_name().into(),
        subtitle: p.list_subtitle().into(),
        flag: country_flag(p.country_code.as_deref()),
        tier_label: p.tier().label().into(),
        tier_kind: tier_kind(p.tier()),
        show_tier: true,
        proto_label: p.protocol().label().into(),
        latency: ServerReachState::format_ms(reach.tls_ms).into(),
        favorite: prefs::is_favorite(&p.id) && !p.is_locked(),
        locked: p.is_locked(),
        selected: selected_id == Some(p.id.as_str()) && !p.is_locked(),
    }
}

/// Patch rows in place when ids match — replacing the model destroys TouchAreas mid-click.
fn sync_server_rows(ui: &AppWindow, rows: Vec<ServerRowData>) {
    let model = ui.get_server_rows();
    if let Some(vm) = model.as_any().downcast_ref::<VecModel<ServerRowData>>() {
        let n = vm.row_count();
        if n == rows.len()
            && (0..n).all(|i| vm.row_data(i).is_some_and(|old| old.id == rows[i].id))
        {
            for (i, row) in rows.into_iter().enumerate() {
                let dirty = vm.row_data(i).is_none_or(|old| {
                    old.selected != row.selected
                        || old.latency != row.latency
                        || old.favorite != row.favorite
                        || old.title != row.title
                        || old.subtitle != row.subtitle
                        || old.locked != row.locked
                });
                if dirty {
                    vm.set_row_data(i, row);
                }
            }
            return;
        }
        vm.set_vec(rows);
        return;
    }
    ui.set_server_rows(ModelRc::new(VecModel::from(rows)));
}

pub fn apply_ui(ui: &AppWindow) {
    let selected = controller::selected();
    let selected_id = selected.as_ref().map(|s| s.id.as_str());
    let rows: Vec<ServerRowData> = controller::filtered_servers()
        .iter()
        .map(|p| row_data(p, selected_id))
        .collect();
    let visible_tiers = ServerProfile::visible_tiers(&controller::servers());
    let visible_protos = ServerProfile::visible_protocols(&controller::servers());
    sync_server_rows(ui, rows);
    ui.set_servers_loading(controller::loading());
    ui.set_servers_filters_active(prefs::filters_active(&visible_tiers, &visible_protos));
    ui.set_servers_empty_text(if !ui.get_signed_in() {
        SharedString::default()
    } else if controller::loading() {
        i18n::t("Load").into()
    } else if let Some(err) = controller::error() {
        err.into()
    } else {
        i18n::t("No servers available for your subscription").into()
    });

    if let Some(sel) = selected.as_ref() {
        ui.set_has_server(true);
        ui.set_server_flag(country_flag(sel.country_code.as_deref()));
        ui.set_server_title(sel.title_name().into());
        ui.set_server_subtitle(sel.list_subtitle().into());
        ui.set_server_favorite(prefs::is_favorite(&sel.id) && !sel.is_locked());
        ui.set_server_tier_label(sel.tier().label().into());
        ui.set_server_tier_kind(tier_kind(sel.tier()));
        ui.set_server_proto_label(sel.protocol().label().into());
    } else {
        ui.set_has_server(false);
        ui.set_server_title(i18n::t("Not selected").into());
        ui.set_server_subtitle(SharedString::default());
        ui.set_server_favorite(false);
        ui.set_server_tier_label(SharedString::default());
        ui.set_server_proto_label(SharedString::default());
    }

    refresh_details_if_open(ui);
    refresh_filter_chips(ui);
}

fn refresh_filter_chips(ui: &AppWindow) {
    if !ui.get_filters_open() {
        return;
    }
    let servers = controller::servers();
    let tiers = prefs::tiers();
    let protocols = prefs::protocols();
    let mut chips = Vec::new();
    // §9 — only badges present in the current server list
    for t in ServerProfile::visible_tiers(&servers) {
        chips.push(FilterChip {
            id: t.as_str().into(),
            label: t.label().into(),
            kind: "tier".into(),
            on: tiers.contains(&t),
        });
    }
    for p in ServerProfile::visible_protocols(&servers) {
        chips.push(FilterChip {
            id: p.as_str().into(),
            label: p.label().into(),
            kind: "proto".into(),
            on: protocols.contains(&p),
        });
    }
    // §6–7 — rows of ≤3, equal spacing; short rows stretch (no empty slots)
    let mut rows = Vec::new();
    for chunk in chips.chunks(3) {
        rows.push(FilterRow {
            chips: ModelRc::new(VecModel::from(chunk.to_vec())),
        });
    }
    ui.set_filter_rows(ModelRc::new(VecModel::from(rows)));
}

fn open_details(ui: &AppWindow, id: &str) {
    let Some(p) = controller::servers().into_iter().find(|s| s.id == id) else {
        return;
    };
    *DETAILS_ID.lock().unwrap_or_else(|e| e.into_inner()) = Some(id.to_string());
    fill_details(ui, &p);
    ui.set_details_open(true);
}

fn fill_details(ui: &AppWindow, p: &ServerProfile) {
    let reach = controller::reach_for(&p.id);
    let load = p.effective_load_percent();
    ui.set_details_flag(country_flag(p.country_code.as_deref()));
    ui.set_details_name(p.display_name.clone().into());
    ui.set_details_tier_label(p.tier().label().into());
    ui.set_details_tier_kind(tier_kind(p.tier()));
    ui.set_details_show_tier(true);
    ui.set_details_proto_label(p.protocol().full_label().into());
    ui.set_details_favorite(prefs::is_favorite(&p.id));
    ui.set_details_locked(p.is_locked());
    ui.set_details_load_ratio((load as f32) / 100.0);
    ui.set_details_tcp_text(ServerReachState::format_ms(reach.latency_ms).into());
    ui.set_details_ping_label(
        if p.protocol() == ServerProtocol::Hysteria2 {
            "QUIC"
        } else {
            "TLS"
        }
        .into(),
    );
    ui.set_details_ping_text(ServerReachState::format_ms(reach.tls_ms).into());
    ui.set_details_traffic_text(traffic_for(&p.display_name).into());
    let direct = ApiBypassRuleSet::direct_country_codes(&p.bypass_rule_sets);
    let flags: Vec<Image> = direct
        .iter()
        .map(|c| country_flag(Some(c.as_str())))
        .collect();
    ui.set_details_show_direct(!flags.is_empty());
    ui.set_details_direct_flags(ModelRc::new(VecModel::from(flags)));
}

fn traffic_for(name: &str) -> String {
    let Some(t) = vpn_account::traffic() else {
        return "—".into();
    };
    t.servers
        .iter()
        .find(|s| s.name == name)
        .map(|s| vpn_account::format_bytes(s.bytes))
        .unwrap_or_else(|| "—".into())
}

fn refresh_details_if_open(ui: &AppWindow) {
    if !ui.get_details_open() {
        return;
    }
    let id = DETAILS_ID
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let Some(id) = id else { return };
    if let Some(p) = controller::servers().into_iter().find(|s| s.id == id) {
        fill_details(ui, &p);
    }
}

pub fn on_signed_out(ui: &AppWindow) {
    // Never block the Slint event loop on daemon SHUTDOWN (up to 8s).
    std::thread::spawn(|| demar_vpn_core::vpn::ensure_stopped());
    controller::on_signed_out();
    ui.set_details_open(false);
    ui.set_filters_open(false);
    apply_vpn_ui(ui);
    apply_ui(ui);
}

fn format_rate(bps: i64) -> String {
    // Parity C# HomePage: always KB/s, integer.
    let kb = if bps < 0 { 0 } else { bps / 1024 };
    format!("{kb} KB/s")
}

pub fn apply_vpn_ui(ui: &AppWindow) {
    use demar_vpn_core::vpn::{self as vpn, VpnStateKind};
    let st = vpn::state();
    let busy = st.is_busy();
    let connected = st.kind == VpnStateKind::Connected;
    ui.set_vpn_busy(busy);
    ui.set_vpn_connected(connected);
    ui.set_vpn_disconnecting(st.kind == VpnStateKind::Disconnecting);
    let status = match st.kind {
        VpnStateKind::Disconnected => i18n::t("Disconnected"),
        VpnStateKind::Connecting => i18n::t("Connecting…"),
        VpnStateKind::Connected => i18n::t("Connected"),
        VpnStateKind::Disconnecting => i18n::t("Disconnecting…"),
        VpnStateKind::Error => {
            if st.message.is_empty() {
                i18n::t("Could not connect")
            } else {
                st.message.clone()
            }
        }
    };
    ui.set_vpn_status(status.into());
    let (down, up) = vpn::throughput();
    ui.set_throughput_text(format!("↓ {}   ↑ {}", format_rate(down), format_rate(up)).into());
}

pub fn refresh_async(ui_weak: Weak<AppWindow>, probe: bool) {
    if probe && !controller::try_begin_loading() {
        return;
    }
    if let Some(ui) = ui_weak.upgrade() {
        ui.set_servers_loading(probe);
    }
    crate::ui_spawn::spawn_bg(
        ui_weak,
        move || controller::refresh_session_data(probe),
        move |ui, result| match result {
            Ok(()) => {
                apply_ui(ui);
                if probe {
                    snackbar::show(SnackKind::Success, i18n::t("Servers updated"));
                }
            }
            Err(e) if e.is_session_invalid() => {
                session_ux::invalidate_session(ui);
                snackbar::show(SnackKind::Error, i18n::t("Could not refresh servers"));
            }
            Err(_) => {
                apply_ui(ui);
                if probe {
                    snackbar::show(SnackKind::Error, i18n::t("Could not refresh servers"));
                }
            }
        },
    );
    // Reachability updates trickle in — poll UI for a bit.
    if probe {
        thread::spawn(|| {
            for _ in 0..40 {
                thread::sleep(Duration::from_millis(250));
                UI_DIRTY.store(true, Ordering::SeqCst);
            }
        });
    }
}

pub fn wire(ui: &AppWindow) {

    {
        let ui_weak = ui.as_weak();
        ui.on_tab_changed(move |tab| {
            let Some(ui) = ui_weak.upgrade() else { return };
            // Servers (1) / Account (3) require sign-in — open login, do not switch tab.
            if (tab == 1 || tab == 3) && !ui.get_signed_in() {
                auth_bridge::open_login(&ui, tab);
                return;
            }
            ui.set_tab(tab);
            if tab != 1 {
                return;
            }
            if controller::servers().is_empty() && !controller::loading() {
                refresh_async(ui_weak.clone(), true);
            } else if controller::reachability().is_empty() {
                controller::spawn_reachability();
                UI_DIRTY.store(true, Ordering::SeqCst);
            }
            apply_ui(&ui);
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_select_server(move |id| {
            let Some(ui) = ui_weak.upgrade() else { return };
            let id = id.as_str();
            let Some(p) = controller::servers().into_iter().find(|s| s.id == id) else {
                return;
            };
            if p.is_locked() {
                crate::pay_bridge::open_checkout(&ui, demar_vpn_core::pay::CheckoutIntent::Buy);
                return;
            }
            let same = controller::selected().as_ref().map(|s| s.id.as_str()) == Some(id);
            let vpn_kind = demar_vpn_core::vpn::state().kind;
            // Already on this server and connected — no reconnect.
            if same && vpn_kind == demar_vpn_core::vpn::VpnStateKind::Connected {
                return;
            }
            if !same {
                controller::select(&p);
            }
            demar_vpn_core::vpn::select_triggers_switch();
            // Prefetch in drain_switch while tunnel is up; avoid DNS race through old TUN.
            if !matches!(
                vpn_kind,
                demar_vpn_core::vpn::VpnStateKind::Connected
                    | demar_vpn_core::vpn::VpnStateKind::Connecting
                    | demar_vpn_core::vpn::VpnStateKind::Error
            ) {
                demar_vpn_core::network::uplink::warmup(p.profile.server());
            }
            apply_ui(&ui);
            if !same {
                snackbar::show(
                    SnackKind::Success,
                    i18n::t("Server {0}").replace("{0}", p.title_name()),
                );
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_details_server(move |id| {
            let Some(ui) = ui_weak.upgrade() else { return };
            open_details(&ui, id.as_str());
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_server_clicked(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            if let Some(sel) = controller::selected() {
                open_details(&ui, &sel.id);
            } else {
                ui.set_tab(1);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_servers_refresh(move || {
            if auth_session::current().is_none() {
                return;
            }
            refresh_async(ui_weak.clone(), true);
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_servers_filter(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            ui.set_filters_open(true);
            refresh_filter_chips(&ui);
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_filters_dismissed(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_filters_open(false);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_filter_toggled(move |kind, id| {
            let Some(ui) = ui_weak.upgrade() else { return };
            let kind = kind.as_str();
            let id = id.as_str();
            let servers = controller::servers();
            if kind == "tier" {
                let Some(t) = ServerTier::parse(id) else { return };
                let mut set = prefs::tiers();
                if !set.remove(&t) {
                    set.insert(t);
                }
                let protocols = prefs::protocols();
                if !ServerProfile::matches_filters(&servers, &set, &protocols) {
                    return;
                }
                prefs::set_tiers(set);
            } else {
                let Some(p) = ServerProtocol::parse(id) else { return };
                let mut set = prefs::protocols();
                if !set.remove(&p) {
                    set.insert(p);
                }
                let tiers = prefs::tiers();
                if !ServerProfile::matches_filters(&servers, &tiers, &set) {
                    return;
                }
                prefs::set_protocols(set);
            }
            apply_ui(&ui);
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_details_dismissed(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_details_open(false);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_details_favorite_toggled(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            let id = DETAILS_ID
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            let Some(id) = id else { return };
            prefs::toggle_favorite(&id);
            apply_ui(&ui);
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_connect_clicked(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            use demar_vpn_core::vpn::{self as vpn, VpnStateKind};
            let st = vpn::state();
            // Cancel a stuck Connecting; otherwise ignore Disconnecting.
            if ui.get_vpn_busy() {
                if st.kind == VpnStateKind::Connecting {
                    vpn::disconnect();
                    apply_vpn_ui(&ui);
                }
                return;
            }
            if matches!(st.kind, VpnStateKind::Connected) {
                vpn::disconnect();
                apply_vpn_ui(&ui);
                return;
            }
            if auth_session::current().is_none() {
                auth_bridge::open_login(&ui, 0);
                return;
            }
            if controller::traffic_exceeded() {
                // Parity C# OpenTrafficOrFreeAlert: free → FreeTraffic sheet; paid → pie.
                if demar_vpn_core::tun_settings::is_free() {
                    auth_bridge::open_subscription_alert(&ui, 1);
                } else {
                    crate::traffic_bridge::open_traffic_sheet(&ui);
                }
                return;
            }
            if controller::selected().is_none_or(|s| s.is_locked()) {
                ui.set_tab(1);
                return;
            }
            vpn::connect();
            apply_vpn_ui(&ui);
        });
    }

    // Poll reachability / loading / VPN dirty flag into UI.
    let ui_weak = ui.as_weak();
    let timer = Timer::default();
    let tick = Cell::new(0u32);
    let last_vpn_msg = Rc::new(RefCell::new(String::new()));
    timer.start(TimerMode::Repeated, Duration::from_millis(400), move || {
        let Some(ui) = ui_weak.upgrade() else { return };
        tick.set(tick.get().wrapping_add(1));
        let dirty = UI_DIRTY.swap(false, Ordering::SeqCst);
        let vpn_dirty = demar_vpn_core::vpn::take_ui_dirty();
        if vpn_dirty {
            apply_vpn_ui(&ui);
            let st = demar_vpn_core::vpn::state();
            if st.kind == demar_vpn_core::vpn::VpnStateKind::Error && !st.message.is_empty() {
                let mut prev = last_vpn_msg.borrow_mut();
                if *prev != st.message {
                    *prev = st.message.clone();
                    snackbar::show(SnackKind::Error, st.message.clone());
                }
            }
        }
        if dirty || vpn_dirty || controller::loading() != ui.get_servers_loading() || tick.get() % 5 == 0 {
            apply_ui(&ui);
            apply_vpn_ui(&ui);
        }
    });
    std::mem::forget(timer);
}

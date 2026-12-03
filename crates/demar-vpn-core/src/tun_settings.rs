//! Persist TUN prefs — parity C# `TunSettingsStore` (`tun_settings.json`).

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use serde::{Deserialize, Serialize};

use crate::auth_session;
use crate::domain::vpn::tun::{exe, hosts, TunCatalog, TunSettings};
use crate::paths;
use crate::servers::session_cache;
use crate::{tun_groups, vpn_account};

static GATE: LazyLock<Mutex<State>> = LazyLock::new(|| {
    Mutex::new(State {
        ready: false,
        settings: TunSettings::default(),
        catalog: TunCatalog::default(),
        groups_json: None,
    })
});

struct State {
    ready: bool,
    settings: TunSettings,
    catalog: TunCatalog,
    groups_json: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct PersistDto {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bypass_exes: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bypass_hosts: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    app_group_overrides: Option<HashMap<String, bool>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    site_group_overrides: Option<HashMap<String, bool>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rules_enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ad_block_enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    groups_json: Option<String>,
}

pub fn init() {
    let mut g = GATE.lock().unwrap_or_else(|e| e.into_inner());
    if g.ready {
        return;
    }
    load_from_disk(&mut g);
    g.ready = true;
}

pub fn settings() -> TunSettings {
    init();
    GATE.lock().unwrap_or_else(|e| e.into_inner()).settings.clone()
}

pub fn catalog() -> TunCatalog {
    init();
    GATE.lock().unwrap_or_else(|e| e.into_inner()).catalog.clone()
}

pub fn is_free() -> bool {
    let account = vpn_account::account().and_then(|a| a.vpn_subscription);
    let session = auth_session::current().and_then(|s| s.vpn_subscription);
    crate::domain::vpn::tun::is_free_subscription(account.as_deref(), session.as_deref())
}

pub fn cache_groups(catalog: TunCatalog, raw_json: Option<&str>) {
    init();
    {
        let mut g = GATE.lock().unwrap_or_else(|e| e.into_inner());
        g.catalog = catalog;
        if let Some(raw) = raw_json {
            g.groups_json = Some(raw.to_string());
        }
        save_to_disk(&g);
    }
    if let (Some(raw), Some(uid)) = (
        raw_json,
        auth_session::current().map(|s| s.user_id),
    ) {
        session_cache::save_tun(raw, &uid);
    }
}

pub fn hydrate_from_cache(raw: Option<&str>) {
    let Some(raw) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return;
    };
    init();
    let catalog = tun_groups::parse(raw);
    {
        let mut g = GATE.lock().unwrap_or_else(|e| e.into_inner());
        g.groups_json = Some(raw.to_string());
        g.catalog = catalog;
        save_to_disk(&g);
    }
}

pub fn set_rules_enabled(enabled: bool) {
    mutate(|s| {
        if s.rules_enabled == enabled {
            false
        } else {
            s.rules_enabled = enabled;
            true
        }
    });
}

pub fn set_ad_block_enabled(enabled: Option<bool>) {
    mutate(|s| {
        if s.ad_block_enabled == enabled {
            false
        } else {
            s.ad_block_enabled = enabled;
            true
        }
    });
}

pub fn add_bypass_exe(raw: &str) {
    let id = exe::normalize(raw);
    if !exe::is_exe_name(&id) || exe::is_self(&id) {
        return;
    }
    mutate(|s| {
        if s.bypass_exes
            .iter()
            .any(|e| e.eq_ignore_ascii_case(&id))
        {
            return false;
        }
        s.bypass_exes.push(id);
        s.bypass_exes
            .sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()));
        true
    });
}

pub fn remove_bypass_exe(raw: &str) {
    let id = exe::normalize(raw);
    mutate(|s| {
        let n = s.bypass_exes.len();
        s.bypass_exes
            .retain(|e| !e.eq_ignore_ascii_case(&id));
        s.bypass_exes.len() != n
    });
}

pub fn add_bypass_hosts(raw: &str) {
    let added = hosts::parse_many(raw);
    if added.is_empty() {
        return;
    }
    mutate(|s| {
        let before = s.bypass_hosts.len();
        s.bypass_hosts.extend(added);
        s.bypass_hosts
            .sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()));
        s.bypass_hosts
            .dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        s.bypass_hosts.len() != before
    });
}

pub fn remove_bypass_host(raw: &str) {
    let id = hosts::parse(raw).unwrap_or_else(|| raw.trim().to_lowercase());
    if id.is_empty() {
        return;
    }
    mutate(|s| {
        let n = s.bypass_hosts.len();
        s.bypass_hosts
            .retain(|h| !h.eq_ignore_ascii_case(&id));
        s.bypass_hosts.len() != n
    });
}

pub fn set_app_group_enabled(group_id: &str, enabled: bool) {
    let id = group_id.trim().to_lowercase();
    if id.is_empty() {
        return;
    }
    mutate(|s| {
        s.app_group_overrides.insert(id, enabled);
        true
    });
}

pub fn set_site_group_enabled(group_id: &str, enabled: bool) {
    let id = group_id.trim().to_lowercase();
    if id.is_empty() {
        return;
    }
    mutate(|s| {
        s.site_group_overrides.insert(id, enabled);
        true
    });
}

pub fn refresh_groups() -> bool {
    let Some(payload) = tun_groups::fetch() else {
        return false;
    };
    cache_groups(payload.catalog, Some(&payload.raw));
    true
}

fn mutate(edit: impl FnOnce(&mut TunSettings) -> bool) {
    init();
    let mut g = GATE.lock().unwrap_or_else(|e| e.into_inner());
    if edit(&mut g.settings) {
        save_to_disk(&g);
    }
}

fn load_from_disk(g: &mut State) {
    let Ok(raw) = paths::read_text(&paths::tun_settings_path()) else {
        return;
    };
    let Ok(dto) = serde_json::from_str::<PersistDto>(&raw) else {
        return;
    };
    let mut hosts_list: Vec<String> = dto
        .bypass_hosts
        .unwrap_or_default()
        .into_iter()
        .filter_map(|h| hosts::parse(&h))
        .collect();
    hosts_list.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()));
    hosts_list.dedup_by(|a, b| a.eq_ignore_ascii_case(b));

    g.settings = TunSettings {
        bypass_exes: dto.bypass_exes.unwrap_or_default(),
        bypass_hosts: hosts_list,
        app_group_overrides: lower_keys(dto.app_group_overrides.unwrap_or_default()),
        site_group_overrides: lower_keys(dto.site_group_overrides.unwrap_or_default()),
        rules_enabled: dto.rules_enabled.unwrap_or(true),
        ad_block_enabled: dto.ad_block_enabled,
    };
    g.groups_json = dto.groups_json.filter(|s| !s.trim().is_empty());
    if let Some(raw) = &g.groups_json {
        g.catalog = tun_groups::parse(raw);
    }
}

fn save_to_disk(g: &State) {
    let dto = PersistDto {
        bypass_exes: Some(g.settings.bypass_exes.clone()),
        bypass_hosts: Some(g.settings.bypass_hosts.clone()),
        app_group_overrides: Some(g.settings.app_group_overrides.clone()),
        site_group_overrides: Some(g.settings.site_group_overrides.clone()),
        rules_enabled: Some(g.settings.rules_enabled),
        ad_block_enabled: g.settings.ad_block_enabled,
        groups_json: g.groups_json.clone(),
    };
    if let Ok(raw) = serde_json::to_string(&dto) {
        let _ = paths::write_text(&paths::tun_settings_path(), raw);
    }
}

fn lower_keys(src: HashMap<String, bool>) -> HashMap<String, bool> {
    src.into_iter()
        .map(|(k, v)| (k.to_lowercase(), v))
        .collect()
}

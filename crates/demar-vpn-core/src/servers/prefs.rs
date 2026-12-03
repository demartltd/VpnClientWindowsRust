//! Filters + favorites — parity Apple/Android §10: disk stores only **disabled** badges.

use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};

use serde_json::{json, Value};

use crate::domain::vpn::{ServerProtocol, ServerTier};
use crate::paths;

struct State {
    /// Enabled tiers = ALL − disabled_tiers
    disabled_tiers: HashSet<ServerTier>,
    disabled_protocols: HashSet<ServerProtocol>,
    favorites: HashSet<String>,
    ready: bool,
}

fn state() -> &'static Mutex<State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(|| {
        Mutex::new(State {
            disabled_tiers: HashSet::new(),
            disabled_protocols: HashSet::new(),
            favorites: HashSet::new(),
            ready: false,
        })
    })
}

fn all_tiers() -> HashSet<ServerTier> {
    ServerTier::ALL.into_iter().collect()
}

fn all_protocols() -> HashSet<ServerProtocol> {
    ServerProtocol::ALL.into_iter().collect()
}

fn gate() -> std::sync::MutexGuard<'static, State> {
    state().lock().unwrap_or_else(|e| e.into_inner())
}

fn parse_tier_set(arr: &[Value]) -> HashSet<ServerTier> {
    arr.iter()
        .filter_map(|v| v.as_str())
        .filter_map(ServerTier::parse)
        .collect()
}

fn parse_proto_set(arr: &[Value]) -> HashSet<ServerProtocol> {
    arr.iter()
        .filter_map(|v| v.as_str())
        .filter_map(ServerProtocol::parse)
        .collect()
}

/// Prefer disabled_*; legacy enabled `tiers`/`protocols` → disabled = known − enabled.
fn load_disabled_tiers(root: &serde_json::Map<String, Value>) -> HashSet<ServerTier> {
    if let Some(Value::Array(arr)) = root.get("disabled_tiers") {
        return parse_tier_set(arr);
    }
    let Some(Value::Array(enabled_arr)) = root.get("tiers") else {
        return HashSet::new();
    };
    let enabled = parse_tier_set(enabled_arr);
    if enabled.is_empty() {
        return HashSet::new();
    }
    let known = if let Some(Value::Array(k)) = root.get("known_tiers") {
        let ks = parse_tier_set(k);
        if ks.is_empty() {
            enabled.clone()
        } else {
            ks
        }
    } else {
        enabled.clone()
    };
    known.difference(&enabled).copied().collect()
}

fn load_disabled_protocols(root: &serde_json::Map<String, Value>) -> HashSet<ServerProtocol> {
    if let Some(Value::Array(arr)) = root.get("disabled_protocols") {
        return parse_proto_set(arr);
    }
    let Some(Value::Array(enabled_arr)) = root.get("protocols") else {
        return HashSet::new();
    };
    let enabled = parse_proto_set(enabled_arr);
    if enabled.is_empty() {
        return HashSet::new();
    }
    let known = if let Some(Value::Array(k)) = root.get("known_protocols") {
        let ks = parse_proto_set(k);
        if ks.is_empty() {
            enabled.clone()
        } else {
            ks
        }
    } else {
        enabled.clone()
    };
    known.difference(&enabled).copied().collect()
}

fn ensure_loaded(g: &mut State) {
    if g.ready {
        return;
    }
    g.disabled_tiers.clear();
    g.disabled_protocols.clear();
    g.favorites.clear();
    if let Ok(raw) = paths::read_text(&paths::servers_prefs_path()) {
        if let Ok(Value::Object(root)) = serde_json::from_str(&raw) {
            g.disabled_tiers = load_disabled_tiers(&root);
            g.disabled_protocols = load_disabled_protocols(&root);
            if let Some(Value::Array(arr)) = root.get("favorites") {
                g.favorites = arr
                    .iter()
                    .filter_map(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect();
            }
        }
    }
    g.ready = true;
}

fn save(g: &State) {
    let mut favs: Vec<_> = g.favorites.iter().cloned().collect();
    favs.sort();
    let mut off_t: Vec<_> = g.disabled_tiers.iter().map(|t| t.as_str()).collect();
    off_t.sort_unstable();
    let mut off_p: Vec<_> = g.disabled_protocols.iter().map(|p| p.as_str()).collect();
    off_p.sort_unstable();
    let body = json!({
        "disabled_tiers": off_t,
        "disabled_protocols": off_p,
        "favorites": favs,
    });
    let _ = paths::write_text(&paths::servers_prefs_path(), body.to_string());
}

fn enabled_tiers(g: &State) -> HashSet<ServerTier> {
    all_tiers()
        .difference(&g.disabled_tiers)
        .copied()
        .collect()
}

fn enabled_protocols(g: &State) -> HashSet<ServerProtocol> {
    all_protocols()
        .difference(&g.disabled_protocols)
        .copied()
        .collect()
}

pub fn tiers() -> HashSet<ServerTier> {
    let mut g = gate();
    ensure_loaded(&mut g);
    enabled_tiers(&g)
}

pub fn protocols() -> HashSet<ServerProtocol> {
    let mut g = gate();
    ensure_loaded(&mut g);
    enabled_protocols(&g)
}

pub fn favorites() -> HashSet<String> {
    let mut g = gate();
    ensure_loaded(&mut g);
    g.favorites.clone()
}

pub fn is_favorite(id: &str) -> bool {
    let mut g = gate();
    ensure_loaded(&mut g);
    g.favorites.contains(id)
}

pub fn toggle_favorite(id: &str) -> bool {
    if id.trim().is_empty() {
        return false;
    }
    let mut g = gate();
    ensure_loaded(&mut g);
    if !g.favorites.remove(id) {
        g.favorites.insert(id.to_string());
    }
    save(&g);
    g.favorites.contains(id)
}

pub fn set_tiers(value: impl IntoIterator<Item = ServerTier>) {
    let mut g = gate();
    ensure_loaded(&mut g);
    let mut on: HashSet<_> = value.into_iter().collect();
    if on.is_empty() {
        on = all_tiers();
    }
    let next_off: HashSet<_> = all_tiers().difference(&on).copied().collect();
    if g.disabled_tiers == next_off {
        return;
    }
    g.disabled_tiers = next_off;
    save(&g);
}

pub fn set_protocols(value: impl IntoIterator<Item = ServerProtocol>) {
    let mut g = gate();
    ensure_loaded(&mut g);
    let mut on: HashSet<_> = value.into_iter().collect();
    if on.is_empty() {
        on = all_protocols();
    }
    let next_off: HashSet<_> = all_protocols().difference(&on).copied().collect();
    if g.disabled_protocols == next_off {
        return;
    }
    g.disabled_protocols = next_off;
    save(&g);
}

pub fn reset_filters() {
    let mut g = gate();
    ensure_loaded(&mut g);
    if g.disabled_tiers.is_empty() && g.disabled_protocols.is_empty() {
        return;
    }
    g.disabled_tiers.clear();
    g.disabled_protocols.clear();
    save(&g);
}

/// §4 — true when any currently visible chip is off.
pub fn filters_active(
    visible_tiers: &[ServerTier],
    visible_protocols: &[ServerProtocol],
) -> bool {
    let mut g = gate();
    ensure_loaded(&mut g);
    let on_t = enabled_tiers(&g);
    let on_p = enabled_protocols(&g);
    visible_tiers.iter().any(|t| !on_t.contains(t))
        || visible_protocols.iter().any(|p| !on_p.contains(p))
}

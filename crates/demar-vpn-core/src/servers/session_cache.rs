//! Disk session cache — parity C# `SessionCacheStore`.

use std::collections::HashMap;
use std::sync::Mutex;

use serde_json::{json, Map, Value};

use crate::domain::vpn::{ServerProfile, ServerReachState};
use crate::paths;
use crate::vpn_account::{self, VpnAccount, VpnTraffic};

static GATE: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone)]
pub struct Snapshot {
    pub servers: Vec<ServerProfile>,
    pub traffic_exceeded: bool,
    pub account: Option<VpnAccount>,
    pub traffic: Option<VpnTraffic>,
    pub tun_raw: Option<String>,
    pub reachability: HashMap<String, ServerReachState>,
}

pub fn load(user_id: &str) -> Option<Snapshot> {
    let _g = GATE.lock().unwrap_or_else(|e| e.into_inner());
    let root = read_root()?;
    if opt_str(&root, "userId").as_deref() != Some(user_id) {
        return None;
    }
    let servers_json = opt_str(&root, "serversJson")?;
    if servers_json.trim().is_empty() {
        return None;
    }
    let parsed = super::api::parse_servers_raw(&servers_json)?;
    let ids: std::collections::HashSet<_> = parsed.servers.iter().map(|s| s.id.clone()).collect();
    let reach_raw = opt_str(&root, "reachabilityJson").unwrap_or_default();
    let reachability = ServerReachState::decode_cache(&reach_raw)
        .into_iter()
        .filter(|(id, _)| ids.contains(id))
        .collect();
    Some(Snapshot {
        servers: parsed.servers,
        traffic_exceeded: parsed.traffic_exceeded,
        account: parse_account_json(opt_str(&root, "accountJson").as_deref()),
        traffic: parse_traffic_json(opt_str(&root, "trafficJson").as_deref()),
        tun_raw: opt_str(&root, "tunRaw"),
        reachability,
    })
}

pub fn save_servers(raw_json: &str, user_id: &str) {
    if raw_json.trim().is_empty() {
        return;
    }
    mutate(user_id, |root| {
        root.insert("serversJson".into(), Value::String(raw_json.to_string()));
    });
}

pub fn save_reachability(map: &HashMap<String, ServerReachState>, user_id: &str) {
    let pairs: Vec<_> = map.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    mutate(user_id, |root| {
        root.insert(
            "reachabilityJson".into(),
            Value::String(ServerReachState::encode_cache(&pairs)),
        );
    });
}

pub fn save_account(account: &VpnAccount, user_id: &str) {
    mutate(user_id, |root| {
        root.insert(
            "accountJson".into(),
            Value::String(
                json!({
                    "notifyNews": account.notify_news,
                    "notifyImportant": account.notify_important,
                    "vpnSubscription": account.vpn_subscription,
                    "vpnExpiresAt": account.vpn_expires_at,
                })
                .to_string(),
            ),
        );
    });
}

pub fn save_traffic(traffic: &VpnTraffic, user_id: &str) {
    mutate(user_id, |root| {
        let servers: Vec<Value> = traffic
            .servers
            .iter()
            .map(|s| json!({ "name": s.name, "bytes": s.bytes }))
            .collect();
        root.insert(
            "trafficJson".into(),
            Value::String(
                json!({
                    "y": traffic.y,
                    "m": traffic.m,
                    "total": traffic.total,
                    "limitBytes": traffic.limit_bytes,
                    "servers": servers,
                })
                .to_string(),
            ),
        );
    });
}

pub fn save_tun(raw_json: &str, user_id: &str) {
    if raw_json.trim().is_empty() {
        return;
    }
    mutate(user_id, |root| {
        root.insert("tunRaw".into(), Value::String(raw_json.to_string()));
    });
}

pub fn clear() {
    let _g = GATE.lock().unwrap_or_else(|e| e.into_inner());
    let _ = std::fs::remove_file(paths::session_cache_path());
}

fn mutate(user_id: &str, edit: impl FnOnce(&mut Map<String, Value>)) {
    if user_id.trim().is_empty() {
        return;
    }
    let _g = GATE.lock().unwrap_or_else(|e| e.into_inner());
    let mut root = read_root().unwrap_or_default();
    root.insert("userId".into(), Value::String(user_id.to_string()));
    edit(&mut root);
    let path = paths::session_cache_path();
    let _ = paths::write_text(&path, Value::Object(root).to_string());
}

fn read_root() -> Option<Map<String, Value>> {
    let raw = paths::read_text(&paths::session_cache_path()).ok()?;
    match serde_json::from_str(&raw) {
        Ok(Value::Object(m)) => Some(m),
        _ => None,
    }
}

fn opt_str(root: &Map<String, Value>, key: &str) -> Option<String> {
    match root.get(key)? {
        Value::String(s) => Some(s.clone()),
        _ => None,
    }
}

fn parse_account_json(json: Option<&str>) -> Option<VpnAccount> {
    let raw = json?.trim();
    if raw.is_empty() {
        return None;
    }
    let Value::Object(obj) = serde_json::from_str(raw).ok()? else {
        return None;
    };
    Some(vpn_account::parse_account(&obj))
}

fn parse_traffic_json(json: Option<&str>) -> Option<VpnTraffic> {
    let raw = json?.trim();
    if raw.is_empty() {
        return None;
    }
    let Value::Object(obj) = serde_json::from_str(raw).ok()? else {
        return None;
    };
    Some(vpn_account::parse_traffic(&obj))
}

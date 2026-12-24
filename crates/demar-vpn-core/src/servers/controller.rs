//! Vpn servers controller — list/select/reachability + session data refresh.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use crate::app_log;
use crate::auth_session;
use crate::domain::vpn::{ServerProfile, ServerReachState, ServerReachStatus};
use crate::http::ApiError;
use crate::paths;
use crate::servers::{prefs, reach_probe, session_cache, session_refresh};
use crate::vpn_account;

struct State {
    servers: Vec<ServerProfile>,
    selected: Option<ServerProfile>,
    reachability: HashMap<String, ServerReachState>,
    loading: bool,
    error: Option<String>,
    traffic_exceeded: bool,
    gen: u64,
    last_session_data_refresh_at: Option<Instant>,
}

static SESSION_REFRESH_GATE: Mutex<()> = Mutex::new(());

fn state() -> &'static Mutex<State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(|| {
        Mutex::new(State {
            servers: Vec::new(),
            selected: None,
            reachability: HashMap::new(),
            loading: false,
            error: None,
            traffic_exceeded: false,
            gen: 0,
            last_session_data_refresh_at: None,
        })
    })
}

static REACH_CANCEL: AtomicBool = AtomicBool::new(false);

fn gate() -> std::sync::MutexGuard<'static, State> {
    state().lock().unwrap_or_else(|e| e.into_inner())
}

pub fn servers() -> Vec<ServerProfile> {
    gate().servers.clone()
}

pub fn selected() -> Option<ServerProfile> {
    gate().selected.clone()
}

pub fn reachability() -> HashMap<String, ServerReachState> {
    gate().reachability.clone()
}

pub fn reach_for(id: &str) -> ServerReachState {
    gate()
        .reachability
        .get(id)
        .cloned()
        .unwrap_or_else(ServerReachState::checking)
}

pub fn loading() -> bool {
    gate().loading
}

/// Claim probe-refresh busy flag. Returns false if a refresh is already in flight.
pub fn try_begin_loading() -> bool {
    let mut g = gate();
    if g.loading {
        return false;
    }
    g.loading = true;
    g.error = None;
    true
}

pub fn error() -> Option<String> {
    gate().error.clone()
}

pub fn traffic_exceeded() -> bool {
    gate().traffic_exceeded
}

pub fn last_session_data_refresh_at() -> Option<Instant> {
    gate().last_session_data_refresh_at
}

pub fn filtered_servers() -> Vec<ServerProfile> {
    let servers = servers();
    let tiers = prefs::tiers();
    let protocols = prefs::protocols();
    let favs = prefs::favorites();
    let mut list = ServerProfile::filter_servers(&servers, &tiers, &protocols, Some(&favs));
    if list.is_empty() && !servers.is_empty() {
        prefs::reset_filters();
        list = ServerProfile::filter_servers(
            &servers,
            &prefs::tiers(),
            &prefs::protocols(),
            Some(&prefs::favorites()),
        );
    }
    list
}

pub fn hydrate_from_cache() {
    let Some(session) = auth_session::current() else {
        return;
    };
    let Some(cached) = session_cache::load(&session.user_id) else {
        return;
    };
    apply_server_list(cached.servers);
    {
        let mut g = gate();
        g.traffic_exceeded = cached.traffic_exceeded;
        g.reachability = cached.reachability;
    }
    if let Some(a) = cached.account {
        vpn_account::apply_account(a);
    }
    if let Some(t) = cached.traffic {
        vpn_account::apply_traffic(t);
    }
    crate::tun_settings::hydrate_from_cache(cached.tun_raw.as_deref());
    app_log::append(&format!(
        "[session] restored cache (servers={}, ping={}, account={}, traffic={})",
        servers().len(),
        reachability().len(),
        vpn_account::account().is_some(),
        vpn_account::traffic().is_some()
    ));
}

pub fn clear_servers() {
    REACH_CANCEL.store(true, Ordering::SeqCst);
    let mut g = gate();
    g.gen += 1;
    g.servers.clear();
    g.reachability.clear();
    g.selected = None;
    g.error = None;
    g.traffic_exceeded = false;
    g.loading = false;
    g.last_session_data_refresh_at = None;
}

pub fn clear_session_local() {
    clear_servers();
    vpn_account::clear();
    session_cache::clear();
}

pub fn on_signed_out() {
    clear_last_profile_id();
    clear_session_local();
}

pub fn select(profile: &ServerProfile) {
    {
        let mut g = gate();
        if g.selected.as_ref().map(|s| s.id.as_str()) == Some(profile.id.as_str()) {
            return;
        }
        g.selected = Some(profile.clone());
    }
    save_last_profile_id(&profile.id);
    app_log::append(&format!("[ui] server selected: {}", profile.display_name));
}

/// Updates + account + tun + servers — shared manual / background entry.
pub fn refresh_session_data(probe: bool) -> (Result<(), ApiError>, String) {
    let latest = crate::app_update::check_and_download();
    let _gate = SESSION_REFRESH_GATE
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if auth_session::current().is_none() {
        clear_session_local();
        return (Ok(()), latest);
    }
    if probe {
        let mut g = gate();
        g.loading = true;
        g.error = None;
    }
    let result = (|| {
        let account_ok = vpn_account::refresh(probe);
        if auth_session::current().is_none() {
            clear_session_local();
            return Err(ApiError {
                message: "session revoked".into(),
                status: 401,
                hint: None,
                retry_after: None,
            });
        }
        let _ = crate::tun_settings::refresh_groups();
        let servers_result = refresh_servers_inner(probe);
        if account_ok || servers_result.is_ok() {
            gate().last_session_data_refresh_at = Some(Instant::now());
        }
        servers_result
    })();
    if probe {
        gate().loading = false;
    }
    (result, latest)
}

/// Silent refresh when TTL elapsed — parity C# `RefreshSessionDataIfStaleAsync`.
pub fn refresh_session_data_if_stale() -> bool {
    if auth_session::current().is_none() {
        return false;
    }
    if !session_refresh::is_stale(last_session_data_refresh_at(), Instant::now()) {
        return false;
    }
    let _ = refresh_session_data(false);
    true
}

/// Retry session refresh until plan/expiry changes (pay/promo billing lag) or attempts end.
pub fn refresh_until_profile_changes(before: &vpn_account::VpnProfile) -> Result<(), ApiError> {
    const ATTEMPTS: u32 = 5;
    let mut last_err = None;
    for i in 0..ATTEMPTS {
        match refresh_session_data(i == 0).0 {
            Ok(()) => {}
            Err(e) if e.is_session_invalid() => return Err(e),
            Err(e) => last_err = Some(e),
        }
        if vpn_account::profile_changed(before) {
            return Ok(());
        }
        if i + 1 < ATTEMPTS {
            thread::sleep(Duration::from_millis(700));
        }
    }
    last_err.map_or(Ok(()), Err)
}

fn refresh_servers_inner(probe: bool) -> Result<(), ApiError> {
    let Some(session) = auth_session::current() else {
        clear_session_local();
        return Ok(());
    };
    let result = match super::api::fetch(&session.user_id, &session.login_at, probe) {
        Ok(r) => r,
        Err(e) => {
            if e.is_session_invalid() {
                return Err(e);
            }
            if probe {
                gate().error = Some(e.message.clone());
            }
            app_log::append(&format!("servers: fetch failed — {}", e.message));
            return Err(e);
        }
    };
    apply_server_list(result.servers.clone());
    {
        let mut g = gate();
        g.traffic_exceeded = result.traffic_exceeded;
        if probe {
            g.error = None;
        }
    }
    let _ = vpn_account::merge_vpn_profile(
        result.vpn_subscription.clone(),
        result.vpn_expires_at.clone(),
    );
    session_cache::save_servers(&result.raw_json, &session.user_id);
    app_log::append_ok(
        probe,
        &format!(
            "servers: loaded {} (sub={})",
            result.servers.len(),
            result.vpn_subscription.as_deref().unwrap_or("-")
        ),
    );
    if probe {
        spawn_reachability();
    }
    Ok(())
}

pub fn spawn_reachability() {
    REACH_CANCEL.store(true, Ordering::SeqCst);
    let unlocked: Vec<_> = servers().into_iter().filter(|s| !s.is_locked()).collect();
    if unlocked.is_empty() {
        return;
    }
    {
        let mut g = gate();
        let prev = g.reachability.clone();
        g.reachability = unlocked
            .iter()
            .map(|s| {
                let old = prev.get(&s.id);
                (
                    s.id.clone(),
                    ServerReachState {
                        status: ServerReachStatus::Checking,
                        latency_ms: old.and_then(|o| o.latency_ms),
                        tls_ms: old.and_then(|o| o.tls_ms),
                    },
                )
            })
            .collect();
        g.gen += 1;
    }
    REACH_CANCEL.store(false, Ordering::SeqCst);
    let gen = gate().gen;
    thread::spawn(move || {
        for profile in unlocked {
            if REACH_CANCEL.load(Ordering::SeqCst) {
                return;
            }
            let state = reach_probe::probe(&profile);
            if REACH_CANCEL.load(Ordering::SeqCst) {
                return;
            }
            {
                let mut g = gate();
                if g.gen != gen {
                    return;
                }
                g.reachability.insert(profile.id.clone(), state);
            }
        }
        if REACH_CANCEL.load(Ordering::SeqCst) {
            return;
        }
        if let Some(session) = auth_session::current() {
            session_cache::save_reachability(&reachability(), &session.user_id);
        }
    });
}

fn apply_server_list(servers: Vec<ServerProfile>) {
    let mut g = gate();
    let prev_id = g.selected.as_ref().map(|s| s.id.clone());
    let last_id = load_last_profile_id();
    g.servers = servers;
    g.selected = g
        .servers
        .iter()
        .find(|s| Some(s.id.as_str()) == prev_id.as_deref())
        .cloned()
        .or_else(|| {
            g.servers
                .iter()
                .find(|s| Some(s.id.as_str()) == last_id.as_deref())
                .cloned()
        })
        .or_else(|| g.servers.first().cloned());
    let hosts: Vec<String> = g
        .servers
        .iter()
        .map(|s| s.profile.server().to_string())
        .collect();
    let sel_id = g.selected.as_ref().map(|s| s.id.clone());
    drop(g);
    if let Some(id) = sel_id {
        save_last_profile_id(&id);
    }
    // Prefetch every uplink host so the first switch hits the resolve cache.
    crate::network::uplink::warmup_hosts(hosts.iter().map(String::as_str));
}

fn load_last_profile_id() -> Option<String> {
    paths::read_text(&paths::last_profile_id_path())
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn save_last_profile_id(id: &str) {
    let _ = paths::write_text(&paths::last_profile_id_path(), id);
}

fn clear_last_profile_id() {
    let _ = std::fs::remove_file(paths::last_profile_id_path());
}

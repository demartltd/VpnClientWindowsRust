//! VPN UX state machine — parity C# `VpnController` (daemon via supervisor).

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use crate::app_log;
use crate::domain::vpn::plan::SingBoxConnectPlan;
use crate::domain::vpn::ConnectTimeouts;
use crate::i18n;
use crate::network::uplink;
use crate::servers::controller as servers;
use crate::sync_util::lock_recover;
use crate::tun_settings;
use crate::vpn::state::{VpnState, VpnStateKind};
use crate::vpn::{config_builder, rule_sets, supervisor};

struct Ctrl {
    state: VpnState,
    throughput: (i64, i64),
    cancel: AtomicBool,
    switch_pending: AtomicU8,
}

static CTRL: OnceLock<Mutex<Ctrl>> = OnceLock::new();
static OPS: OnceLock<Mutex<()>> = OnceLock::new();
static UI_DIRTY: AtomicBool = AtomicBool::new(false);
static SWITCH_RUNNING: AtomicBool = AtomicBool::new(false);
static CONNECT_GEN: AtomicU32 = AtomicU32::new(0);

fn ctrl() -> std::sync::MutexGuard<'static, Ctrl> {
    lock_recover(CTRL.get_or_init(|| {
        Mutex::new(Ctrl {
            state: VpnState::disconnected(),
            throughput: (0, 0),
            cancel: AtomicBool::new(false),
            switch_pending: AtomicU8::new(0),
        })
    }))
}

fn ops() -> std::sync::MutexGuard<'static, ()> {
    lock_recover(OPS.get_or_init(|| Mutex::new(())))
}

pub fn state() -> VpnState {
    ctrl().state.clone()
}

pub fn throughput() -> (i64, i64) {
    ctrl().throughput
}

pub fn take_ui_dirty() -> bool {
    UI_DIRTY.swap(false, Ordering::SeqCst) | supervisor::take_dirty()
}

fn set_state(s: VpnState) {
    let mut c = ctrl();
    c.state = s;
    if c.state.kind != VpnStateKind::Connected {
        c.throughput = (0, 0);
    }
    UI_DIRTY.store(true, Ordering::SeqCst);
}

pub fn connect() {
    thread::spawn(|| {
        let _ = connect_blocking();
    });
}

pub fn disconnect() {
    thread::spawn(|| {
        let _ = disconnect_blocking();
    });
}

/// Service menu «Restart Sing-box» — Throne `resetCore`: respawn daemon then resume VPN.
pub fn hard_restart() {
    thread::spawn(|| {
        if state().kind != VpnStateKind::Connected {
            set_state(VpnState::error("VPN not connected"));
            return;
        }
        ctrl().cancel.store(true, Ordering::SeqCst);
        set_state(VpnState::disconnecting());
        app_log::append("[vpn] hard_restart: reset daemon");
        if let Err(e) =
            supervisor::restart_daemon(Duration::from_millis(ConnectTimeouts::DAEMON_MS as u64))
        {
            set_state(VpnState::error(e));
            return;
        }
        set_state(VpnState::disconnected());
        let _ = connect_blocking();
    });
}

/// Called from supervisor watch when daemon exits unexpectedly (Throne `onCoreExited`).
pub(crate) fn notify_daemon_died() {
    let kind = state().kind;
    if !matches!(kind, VpnStateKind::Connected | VpnStateKind::Connecting) {
        return;
    }
    match supervisor::crash_backoff() {
        Err(()) => {
            app_log::append("[vpn] daemon gave up after crashes");
            set_state(VpnState::error(i18n::t("Connection lost")));
        }
        Ok(delay) => {
            app_log::append(&format!("[vpn] daemon died — resume in {delay:?}"));
            set_state(VpnState::connecting());
            thread::spawn(move || {
                thread::sleep(delay);
                if state().kind != VpnStateKind::Connecting {
                    return;
                }
                // Leave Connecting so connect_blocking is not short-circuited as busy-stuck.
                set_state(VpnState::disconnected());
                let _ = connect_blocking();
            });
        }
    }
}

pub fn ensure_stopped() {
    ctrl().cancel.store(true, Ordering::SeqCst);
    ctrl().switch_pending.store(0, Ordering::SeqCst);
    let (tx, rx) = std::sync::mpsc::channel();
    thread::spawn(move || {
        // SHUTDOWN stops core — no separate STOP (parity C# single StopAsync).
        if state().kind != VpnStateKind::Disconnected {
            set_state(VpnState::disconnecting());
        }
        supervisor::shutdown_daemon();
        set_state(VpnState::disconnected());
        let _ = tx.send(());
    });
    let _ = rx.recv_timeout(Duration::from_millis(
        (ConnectTimeouts::RPC_SHORT_MS + 2_000) as u64,
    ));
}

pub fn select_triggers_switch() {
    let kind = state().kind;
    if !matches!(
        kind,
        VpnStateKind::Connected | VpnStateKind::Connecting | VpnStateKind::Error
    ) {
        return;
    }
    ctrl().switch_pending.store(1, Ordering::SeqCst);
    ctrl().cancel.store(true, Ordering::SeqCst);
    if SWITCH_RUNNING
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_ok()
    {
        thread::spawn(drain_switch);
    }
}

fn drain_switch() {
    loop {
        while ctrl().switch_pending.swap(0, Ordering::SeqCst) == 1 {
            let stop_started = Instant::now();
            {
                let _gate = ops();
                let stopped_ok = stop_to_disconnected_unlocked();
                if !stopped_ok {
                    crate::network::wait_tun_clear(ConnectTimeouts::TUN_TEARDOWN_MS);
                }
                thread::sleep(Duration::from_millis(
                    ConnectTimeouts::SWITCH_SETTLE_MS as u64,
                ));
                if ctrl().switch_pending.load(Ordering::SeqCst) == 1 {
                    continue;
                }
                ctrl().cancel.store(false, Ordering::SeqCst);
            }
            let stop_ms = stop_started.elapsed().as_millis();
            let start_started = Instant::now();
            let _ = connect_inner(true, true);
            app_log::append(&format!(
                "[vpn] switch stop={stop_ms}ms start={}ms",
                start_started.elapsed().as_millis()
            ));
            if ctrl().switch_pending.load(Ordering::SeqCst) != 1 {
                break;
            }
        }
        SWITCH_RUNNING.store(false, Ordering::SeqCst);
        if ctrl().switch_pending.load(Ordering::SeqCst) == 1
            && SWITCH_RUNNING
                .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
        {
            continue;
        }
        return;
    }
}

fn connect_blocking() -> Result<(), String> {
    connect_inner(false, true)
}

fn connect_inner(for_switch: bool, retry_ok: bool) -> Result<(), String> {
    // Show Connecting immediately so UI is busy before any HTTP / ops wait.
    // Switch drain owns cancel: a newer click must still abort this connect.
    if !for_switch {
        ctrl().cancel.store(false, Ordering::SeqCst);
    }
    if state().kind != VpnStateKind::Connected {
        set_state(VpnState::connecting());
    }
    app_log::append("[ui] windows home: connect");

    // First-connect refresh only when cache empty — hydrate already filled servers/account/tun.
    if crate::auth_session::current().is_some()
        && servers::last_session_data_refresh_at().is_none()
        && servers::servers().is_empty()
    {
        let _ = servers::refresh_session_data(true).0;
        if ctrl().cancel.load(Ordering::SeqCst) {
            set_state(VpnState::disconnected());
            return Err("cancel".into());
        }
    }

    let _gate = ops();
    if !for_switch && state().kind == VpnStateKind::Connected {
        return Ok(());
    }
    if ctrl().cancel.load(Ordering::SeqCst)
        || (for_switch && ctrl().switch_pending.load(Ordering::SeqCst) == 1)
    {
        set_state(VpnState::disconnected());
        return Err("cancel".into());
    }

    if servers::traffic_exceeded() {
        app_log::append("[vpn] connect blocked: traffic limit");
        set_state(VpnState::disconnected());
        UI_DIRTY.store(true, Ordering::SeqCst);
        return Err("traffic".into());
    }

    // Ensure Connecting under ops (may have been cleared by parallel disconnect).
    set_state(VpnState::connecting());
    if !for_switch {
        ctrl().cancel.store(false, Ordering::SeqCst);
    }

    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_w = Arc::clone(&cancel);
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(ConnectTimeouts::WATCHDOG_MS as u64));
        if cancel_w.load(Ordering::SeqCst) {
            return;
        }
        if state().kind == VpnStateKind::Connecting {
            ctrl().cancel.store(true, Ordering::SeqCst);
            stop_tun();
            set_state(VpnState::error(i18n::t("Could not connect")));
        }
    });

    let deadline = Instant::now() + Duration::from_millis(ConnectTimeouts::CONNECT_MS as u64);
    let started = Instant::now();
    let result = connect_core(deadline);
    cancel.store(true, Ordering::SeqCst);

    match result {
        Ok(()) => {
            supervisor::reset_fails();
            app_log::append(&format!(
                "[vpn] connected in {}ms",
                started.elapsed().as_millis()
            ));
            set_state(VpnState::connected());
            thread::spawn(uplink::flush_dns_cache);
            spawn_health();
            spawn_traffic();
            spawn_reprobe(CONNECT_GEN.fetch_add(1, Ordering::SeqCst) + 1, retry_ok);
            Ok(())
        }
        Err(e) if e == "cancel" => {
            stop_tun();
            if state().kind == VpnStateKind::Connecting {
                set_state(VpnState::disconnected());
            }
            Err(e)
        }
        Err(e) => {
            stop_tun();
            set_state(VpnState::error(e.clone()));
            Err(e)
        }
    }
}

fn connect_core(deadline: Instant) -> Result<(), String> {
    if cancelled(deadline) {
        return Err("cancel".into());
    }
    let selected = servers::selected().ok_or_else(|| i18n::t("Not selected"))?;

    let mut plan = SingBoxConnectPlan::from_profile(&selected.profile, &selected.bypass_rule_sets);
    let resolved = uplink::resolve_detailed(&plan.uplink_host);
    if !resolved.ips.is_empty() {
        plan = plan.with_extra_direct_ips(resolved.ips.iter().map(|s| s.as_str()));
        if SingBoxConnectPlan::prefer_resolved_dial(&selected.profile) {
            plan = plan.with_resolved_uplink(&resolved.ips[0]);
        }
    }
    let connect_target = resolved.ips.first().cloned().or_else(|| {
        if crate::domain::vpn::is_literal_ipv4(&plan.uplink_host) {
            Some(plan.uplink_host.clone())
        } else {
            None
        }
    });
    if connect_target.is_none() {
        let why = resolved.error.unwrap_or_else(|| "empty".into());
        return Err(format!(
            "{}: {} ({why})",
            i18n::t("Server unavailable"),
            plan.uplink_host
        ));
    }

    if cancelled(deadline) {
        return Err("cancel".into());
    }
    ensure_prereqs();
    if cancelled(deadline) {
        return Err("cancel".into());
    }

    let is_free = tun_settings::is_free();
    let settings = tun_settings::settings();
    let catalog = tun_settings::catalog();
    let bypass = settings.effective_bypass(&catalog, is_free);
    let want_ads = settings.is_ad_block_enabled(is_free);
    let ads = rule_sets::prepare(&mut plan, want_ads);
    let rs_dir = crate::paths::rule_sets_dir();
    app_log::append(&format!(
        "[vpn] connect uplinkHost={} target={} adblock={} rule_sets={} sets={} {}",
        plan.uplink_host,
        connect_target.as_deref().unwrap_or(""),
        ads,
        rs_dir.display(),
        plan.bypass_rule_sets.len(),
        settings.fingerprint(&catalog, is_free)
    ));

    let config = config_builder::build_tun_config_json(
        &plan,
        &bypass,
        ads,
        crate::TunInterface::NAME,
        crate::TunInterface::MTU,
        "warning",
    );

    if cancelled(deadline) {
        return Err("cancel".into());
    }

    supervisor::ensure_connected(Duration::from_millis(ConnectTimeouts::DAEMON_MS as u64))?;
    if cancelled(deadline) {
        return Err("cancel".into());
    }
    if !supervisor::elevated() {
        return Err(i18n::t(
            "No permission for TUN. Confirm the UAC prompt when connecting.",
        ));
    }

    let rsp = supervisor::start_config(&config)?;
    if !rsp.ok {
        return Err(if rsp.detail.is_empty() {
            i18n::t("Could not connect")
        } else {
            rsp.detail
        });
    }

    let probe = uplink::tunnel_probe();
    if !probe.ok {
        return Err(format!(
            "{}: {}",
            i18n::t("Could not connect"),
            probe.detail
        ));
    }
    Ok(())
}

fn cancelled(deadline: Instant) -> bool {
    Instant::now() > deadline || ctrl().cancel.load(Ordering::SeqCst)
}

fn ensure_prereqs() {
    if crate::auth_session::current().is_some() && crate::vpn_account::account().is_none() {
        let _ = crate::vpn_account::refresh(false);
    }
    let cat = tun_settings::catalog();
    if cat.app_groups.is_empty() && cat.site_groups.is_empty() {
        let _ = tun_settings::refresh_groups();
    }
}

fn disconnect_blocking() -> Result<(), String> {
    // Signal cancel before waiting on ops so a stuck Connecting can abort.
    ctrl().cancel.store(true, Ordering::SeqCst);
    ctrl().switch_pending.store(0, Ordering::SeqCst);
    let st = state();
    if matches!(
        st.kind,
        VpnStateKind::Disconnected | VpnStateKind::Disconnecting
    ) {
        return Ok(());
    }
    let _ = stop_to_disconnected();
    Ok(())
}

fn stop_to_disconnected() -> bool {
    let _gate = ops();
    stop_to_disconnected_unlocked()
}

fn stop_to_disconnected_unlocked() -> bool {
    ctrl().cancel.store(true, Ordering::SeqCst);
    set_state(VpnState::disconnecting());
    let ok = stop_tun();
    set_state(VpnState::disconnected());
    ok
}

fn stop_tun() -> bool {
    if supervisor::stop_core().is_err() {
        supervisor::force_kill_daemon();
        return false;
    }
    true
}

fn spawn_reprobe(gen: u32, allow_retry: bool) {
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(
            ConnectTimeouts::POST_CONNECT_REPROBE_MS as u64,
        ));
        if CONNECT_GEN.load(Ordering::SeqCst) != gen || state().kind != VpnStateKind::Connected {
            return;
        }
        if uplink::tunnel_probe().ok {
            return;
        }
        app_log::append("[vpn] post-connect probe failed");
        let retry = allow_retry && ctrl().switch_pending.load(Ordering::SeqCst) != 1;
        {
            let _gate = ops();
            if CONNECT_GEN.load(Ordering::SeqCst) != gen || state().kind != VpnStateKind::Connected {
                return;
            }
            let _ = stop_tun();
            if retry {
                set_state(VpnState::disconnected());
            } else {
                set_state(VpnState::error(i18n::t("Connection lost")));
            }
        }
        if retry && ctrl().switch_pending.load(Ordering::SeqCst) != 1 {
            let _ = connect_inner(false, false);
        }
    });
}

fn spawn_health() {
    thread::spawn(|| {
        let mut fails = 0u32;
        loop {
            thread::sleep(Duration::from_millis(
                ConnectTimeouts::HEALTH_INTERVAL_MS as u64,
            ));
            if state().kind != VpnStateKind::Connected {
                return;
            }
            // Daemon watch owns crash/resume; don't race it with diag Error.
            if !supervisor::is_up() {
                return;
            }
            if servers::loading() {
                fails = 0;
                continue;
            }
            let probe_ok = uplink::tunnel_probe().ok;
            if state().kind != VpnStateKind::Connected {
                return;
            }
            if probe_ok {
                fails = 0;
            } else {
                fails += 1;
                if fails >= ConnectTimeouts::HEALTH_FAIL_LIMIT {
                    app_log::append("[vpn] health: tunnel probe failed");
                    stop_tun();
                    set_state(VpnState::error(i18n::t("Connection lost")));
                    return;
                }
            }
        }
    });
}

fn spawn_traffic() {
    thread::spawn(|| {
        while state().kind == VpnStateKind::Connected {
            if let Ok(s) = supervisor::query_stats() {
                ctrl().throughput = (s.down, s.up);
                UI_DIRTY.store(true, Ordering::SeqCst);
            }
            thread::sleep(Duration::from_millis(1000));
        }
    });
}

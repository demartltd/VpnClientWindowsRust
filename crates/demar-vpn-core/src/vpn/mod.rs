//! VPN connect orchestration (GUI-side) + sing-box config.

mod config_builder;
pub mod controller;
mod rule_sets;
pub mod state;
pub mod supervisor;

pub use config_builder::{build_tun_config_json, inject_runtime_paths};
pub use controller::{
    connect, disconnect, ensure_stopped, hard_restart, select_triggers_switch, state,
    take_ui_dirty, throughput, VpnBusy,
};

/// Background-friendly warm of elevated daemon (skip if no grant).
pub fn warm_daemon() {
    match supervisor::warm_start(std::time::Duration::from_millis(
        crate::ConnectTimeouts::DAEMON_MS as u64,
    )) {
        Ok(()) => {}
        Err(e) => crate::app_log::append(&format!("[vpn] warm daemon: {e}")),
    }
}
pub use state::{VpnState, VpnStateKind};

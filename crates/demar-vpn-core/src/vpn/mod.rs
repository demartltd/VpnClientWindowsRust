//! VPN connect orchestration (GUI-side) + sing-box config.

mod config_builder;
pub mod controller;
mod rule_sets;
pub mod state;
pub mod supervisor;

pub use config_builder::{build_tun_config_json, inject_runtime_paths};
pub use controller::{
    connect, disconnect, ensure_stopped, hard_restart, select_triggers_switch, state, take_ui_dirty,
    throughput, VpnBusy,
};
pub use rule_sets::{path_for as rule_set_path, prepare as prepare_rule_sets, RuleSetsDir};
pub use state::{VpnState, VpnStateKind};

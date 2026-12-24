//! Demar VPN Windows core — version, env, paths, AppLog, device, auth, account, servers.

pub(crate) mod adapters;
pub mod app_log;
pub mod app_update;
pub mod auth;
pub mod country;
pub mod device;
pub mod discord_rpc;
pub mod domain;
pub mod elevation;
pub mod env;
pub mod http;
pub mod i18n;
pub mod ipc;
pub mod legal;
pub mod locale;
pub mod network;
pub mod paths;
pub mod pay;
mod persist;
pub mod protocol;
pub mod run_at_startup;
pub mod servers;
pub mod social;
pub mod subscription_alert;
mod sync_util;
pub mod tun_groups;
pub mod tun_settings;
pub mod version;
pub mod vpn;
pub mod vpn_account;
pub mod win_cmd;
pub mod windows_release;
pub mod wintun;

pub use auth::api as auth_api;
pub use auth::repo as auth_repo;
pub use auth::session as auth_session;

pub use domain::vpn::{
    ApiBypassRuleSet, ConnectTimeouts, ProxyProfile, ServerProfile, ServerProtocol,
    ServerReachState, ServerReachStatus, ServerTier, SingBoxConnectPlan, SingBoxDiag, SingBoxTags,
    TunInterface,
};

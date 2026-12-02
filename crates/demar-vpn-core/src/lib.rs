//! Demar VPN Windows core — version, env, paths, AppLog, connect timeouts.

pub mod app_log;
pub mod domain;
pub mod env;
pub mod paths;
pub mod version;

pub use domain::vpn::ConnectTimeouts;

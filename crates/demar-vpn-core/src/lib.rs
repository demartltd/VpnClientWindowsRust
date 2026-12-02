//! Demar VPN Windows core — version, env, paths, AppLog, device, connect timeouts.

pub mod app_log;
pub mod device;
pub mod domain;
pub mod env;
pub mod i18n;
pub mod legal;
pub mod locale;
pub mod paths;
pub mod social;
pub mod version;

pub use domain::vpn::ConnectTimeouts;

//! Demar VPN Windows core — version, env, paths, AppLog, device, auth, account.

pub mod app_log;
pub mod auth_api;
pub mod auth_repo;
pub mod auth_session;
pub mod device;
pub mod domain;
pub mod env;
pub mod http;
pub mod i18n;
pub mod legal;
pub mod locale;
pub mod paths;
pub mod protocol;
pub mod social;
pub mod subscription_alert;
pub mod version;
pub mod vpn_account;
pub mod windows_release;

pub use domain::vpn::ConnectTimeouts;

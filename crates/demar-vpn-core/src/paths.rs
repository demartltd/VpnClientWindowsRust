//! Shared app-data roots — same layout as C# `%LOCALAPPDATA%\DemarVpn\`.

use std::path::PathBuf;

/// `%LOCALAPPDATA%\DemarVpn`
pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").expect("LOCALAPPDATA");
    PathBuf::from(base).join("DemarVpn")
}

/// `%LOCALAPPDATA%\DemarVpn\demar`
pub fn journal_dir() -> PathBuf {
    data_dir().join("demar")
}

/// `%LOCALAPPDATA%\DemarVpn\demar\demar_app.log`
pub fn log_path() -> PathBuf {
    journal_dir().join("demar_app.log")
}

/// `%LOCALAPPDATA%\DemarVpn\demar_auth_session.json`
pub fn auth_session_path() -> PathBuf {
    data_dir().join("demar_auth_session.json")
}

/// `%LOCALAPPDATA%\DemarVpn\prefer_beta`
pub fn prefer_beta_path() -> PathBuf {
    data_dir().join("prefer_beta")
}

/// `%LOCALAPPDATA%\DemarVpn\oauth_handoff.uri`
pub fn oauth_handoff_path() -> PathBuf {
    data_dir().join("oauth_handoff.uri")
}

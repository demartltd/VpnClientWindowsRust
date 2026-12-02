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

//! Shared app-data roots — same layout as C# `%LOCALAPPDATA%\DemarVpn\`.

use std::io;
use std::path::{Path, PathBuf};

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

/// `%LOCALAPPDATA%\DemarVpn\locale`
pub fn locale_path() -> PathBuf {
    data_dir().join("locale")
}

/// `%LOCALAPPDATA%\DemarVpn\window_size`
pub fn window_size_path() -> PathBuf {
    data_dir().join("window_size")
}

/// `%LOCALAPPDATA%\DemarVpn\sub_alert_expiry_at`
pub fn sub_alert_expiry_path() -> PathBuf {
    data_dir().join("sub_alert_expiry_at")
}

/// `%LOCALAPPDATA%\DemarVpn\sub_alert_traffic_at`
pub fn sub_alert_traffic_path() -> PathBuf {
    data_dir().join("sub_alert_traffic_at")
}

/// `%LOCALAPPDATA%\DemarVpn\instance.pid`
pub fn instance_pid_path() -> PathBuf {
    data_dir().join("instance.pid")
}

pub fn ensure_parent(path: &Path) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    Ok(())
}

pub fn write_text(path: &Path, contents: impl AsRef<[u8]>) -> io::Result<()> {
    let _ = ensure_parent(path);
    std::fs::write(path, contents)
}

pub fn read_text(path: &Path) -> io::Result<String> {
    std::fs::read_to_string(path)
}

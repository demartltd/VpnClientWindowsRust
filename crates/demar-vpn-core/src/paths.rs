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

/// `%LOCALAPPDATA%\DemarVpn\session_cache.json`
pub fn session_cache_path() -> PathBuf {
    data_dir().join("session_cache.json")
}

/// `%LOCALAPPDATA%\DemarVpn\tun_settings.json` — shared with C# `TunSettingsStore`.
pub fn tun_settings_path() -> PathBuf {
    data_dir().join("tun_settings.json")
}

/// `%LOCALAPPDATA%\DemarVpn\servers_prefs.json`
pub fn servers_prefs_path() -> PathBuf {
    data_dir().join("servers_prefs.json")
}

/// `%LOCALAPPDATA%\DemarVpn\last_profile_id`
pub fn last_profile_id_path() -> PathBuf {
    data_dir().join("last_profile_id")
}

/// Workspace / install `native/bin` (sing-box.exe, wintun, libcronet).
pub fn native_bin_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        let beside = exe
            .parent()
            .map(|p| p.join("native").join("bin"))
            .filter(|p| p.is_dir());
        if let Some(p) = beside {
            return p;
        }
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("native")
        .join("bin")
}

pub fn singbox_exe() -> PathBuf {
    native_bin_dir().join("sing-box.exe")
}

/// Prefer `assets/singbox/bundled_version.txt` near exe, else workspace.
pub fn bundled_singbox_version() -> Option<String> {
    let candidates = [
        std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(|p| p.join("assets").join("singbox").join("bundled_version.txt"))),
        Some(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .join("assets")
                .join("singbox")
                .join("bundled_version.txt"),
        ),
    ];
    for path in candidates.into_iter().flatten() {
        if let Ok(s) = read_text(&path) {
            let t = s.trim();
            if !t.is_empty() {
                return Some(t.to_string());
            }
        }
    }
    None
}

pub fn singbox_label() -> String {
    match (
        singbox_exe().is_file(),
        bundled_singbox_version(),
    ) {
        (true, Some(v)) => format!("sing-box {v}"),
        (true, None) => "sing-box".into(),
        _ => "sing-box — not bundled".into(),
    }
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

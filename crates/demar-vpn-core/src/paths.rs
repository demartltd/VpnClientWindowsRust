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

/// `%LOCALAPPDATA%\DemarVpn\update` — downloaded Updater.exe cache.
pub fn update_dir() -> PathBuf {
    data_dir().join("update")
}

/// `%LOCALAPPDATA%\DemarVpn\pending_update` — apply on next launch.
pub fn pending_update_path() -> PathBuf {
    data_dir().join("pending_update")
}

/// `%LOCALAPPDATA%\DemarVpn\run_at_startup` — `"1"`/`"0"`, default ON when missing.
pub fn run_at_startup_path() -> PathBuf {
    data_dir().join("run_at_startup")
}

/// `%LOCALAPPDATA%\DemarVpn\discord_rpc` — `"1"`/`"0"`, default ON when missing.
pub fn discord_rpc_path() -> PathBuf {
    data_dir().join("discord_rpc")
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
        if let Some(dir) = exe.parent() {
            let beside = dir.join("native").join("bin");
            if beside.is_dir() {
                return beside;
            }
            // Packaged layout: DLLs beside exe.
            return dir.to_path_buf();
        }
    }
    #[cfg(debug_assertions)]
    {
        return PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join("native")
            .join("bin");
    }
    #[cfg(not(debug_assertions))]
    {
        PathBuf::from("native").join("bin")
    }
}

pub fn singbox_exe() -> PathBuf {
    // Prefer beside exe, then native/bin, then PATH-style search.
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let beside = dir.join("sing-box.exe");
            if beside.is_file() {
                return beside;
            }
            let nested = dir.join("native").join("bin").join("sing-box.exe");
            if nested.is_file() {
                return nested;
            }
        }
    }
    let bundled = native_bin_dir().join("sing-box.exe");
    if bundled.is_file() {
        return bundled;
    }
    PathBuf::from("sing-box.exe")
}

/// Live sing-box workdir — parity C# `%LOCALAPPDATA%\DemarVpn\demar`.
pub fn singbox_workdir() -> PathBuf {
    journal_dir()
}

/// Parity journal layout (diag UI / support). Live daemon writes under [`singbox_workdir`].
pub fn singbox_config_path() -> PathBuf {
    journal_dir().join("config.json")
}

pub fn singbox_log_path() -> PathBuf {
    journal_dir().join("sing-box.log")
}

pub fn singbox_cache_path() -> PathBuf {
    journal_dir().join("cache.db")
}

pub fn singbox_startup_log_path() -> PathBuf {
    journal_dir().join("sing-box-startup.log")
}

/// Bundled / beside-exe rule-sets directory.
pub fn rule_sets_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for cand in [
                dir.join("assets").join("rule-sets"),
                dir.join("rule-sets"),
            ] {
                if cand.is_dir() {
                    return cand;
                }
            }
            // Prefer install layout even when folder is missing (prepare logs tags).
            return dir.join("assets").join("rule-sets");
        }
    }
    #[cfg(debug_assertions)]
    {
        return PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join("assets")
            .join("rule-sets");
    }
    #[cfg(not(debug_assertions))]
    {
        PathBuf::from("assets").join("rule-sets")
    }
}

pub fn daemon_exe() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let p = dir.join("demar-vpn-daemon.exe");
            if p.is_file() {
                return p;
            }
        }
    }
    #[cfg(debug_assertions)]
    {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        for cfg in ["release", "debug"] {
            let p = root.join("target").join(cfg).join("demar-vpn-daemon.exe");
            if p.is_file() {
                return p;
            }
        }
        return root.join("target/debug/demar-vpn-daemon.exe");
    }
    #[cfg(not(debug_assertions))]
    {
        PathBuf::from("demar-vpn-daemon.exe")
    }
}

/// Install dir (parent of GUI / staged binaries). If running from `…\core\<key>\`, walks up.
pub fn grant_root() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if let Some(core) = dir.parent() {
                if core
                    .file_name()
                    .and_then(|s| s.to_str())
                    .is_some_and(|s| s.eq_ignore_ascii_case("core"))
                {
                    if let Some(install) = core.parent() {
                        return install.to_path_buf();
                    }
                }
            }
            return dir.to_path_buf();
        }
    }
    PathBuf::from(".")
}

/// `<install>\core\<key>` — elevated grant copies live next to the app (not PF\Demar VPN Core).
pub fn grant_dir(key: &str) -> PathBuf {
    grant_root().join("core").join(key)
}

/// Legacy Throne-style root — wipe on grant/uninstall migration.
pub fn legacy_grant_root() -> PathBuf {
    let pf = std::env::var_os("ProgramFiles").unwrap_or_else(|| r"C:\Program Files".into());
    PathBuf::from(pf).join("Demar VPN Core")
}

pub fn grant_json(key: &str) -> PathBuf {
    grant_dir(key).join("grant.json")
}

/// Prefer `assets/singbox/bundled_version.txt` near exe, else workspace (debug).
pub fn bundled_singbox_version() -> Option<String> {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("assets").join("singbox").join("bundled_version.txt"));
        }
    }
    #[cfg(debug_assertions)]
    {
        candidates.push(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .join("assets")
                .join("singbox")
                .join("bundled_version.txt"),
        );
    }
    for path in candidates {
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

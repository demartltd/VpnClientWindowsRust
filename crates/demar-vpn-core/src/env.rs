//! API bases: process env → compile-time embed → optional `.env` (dev). See `.env.example`.

use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

const REQUIRED: &[&str] = &[
    "DEMAR_AUTH_API_BASE",
    "DEMAR_VPN_API_BASE",
    "DEMAR_ACCOUNT_API_BASE",
    "DEMAR_SUPPORT_API_BASE",
];
const OPTIONAL: &[&str] = &["DISCORD_RPC_TOKEN"];

#[derive(Debug, Clone)]
pub struct DemarEnv {
    pub auth_api_base: String,
    pub vpn_api_base: String,
    pub account_api_base: String,
    pub support_api_base: String,
    /// Discord Application Client ID; `None` → Rich Presence stays off.
    pub discord_rpc_client_id: Option<String>,
}

impl DemarEnv {
    /// Process env → baked `option_env!` → walk-up `.env` (dev). Fail-fast on missing required keys.
    pub fn load() -> Result<Self, String> {
        let mut map = HashMap::new();
        for start in search_roots() {
            if let Some(path) = find_dotenv(&start) {
                merge_dotenv(&mut map, &path)?;
                break;
            }
        }
        for &key in REQUIRED.iter().chain(OPTIONAL.iter()) {
            if let Some(v) = baked(key) {
                map.insert(key.to_string(), v);
            }
        }
        for &key in REQUIRED.iter().chain(OPTIONAL.iter()) {
            if let Ok(v) = env::var(key) {
                if !v.trim().is_empty() {
                    map.insert(key.to_string(), v.trim().to_string());
                }
            }
        }
        Ok(Self {
            auth_api_base: required(&map, "DEMAR_AUTH_API_BASE")?,
            vpn_api_base: required(&map, "DEMAR_VPN_API_BASE")?,
            account_api_base: required(&map, "DEMAR_ACCOUNT_API_BASE")?,
            support_api_base: required(&map, "DEMAR_SUPPORT_API_BASE")?,
            discord_rpc_client_id: map
                .get("DISCORD_RPC_TOKEN")
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
        })
    }
}

fn baked(key: &str) -> Option<String> {
    let v = match key {
        "DEMAR_AUTH_API_BASE" => option_env!("DEMAR_AUTH_API_BASE"),
        "DEMAR_VPN_API_BASE" => option_env!("DEMAR_VPN_API_BASE"),
        "DEMAR_ACCOUNT_API_BASE" => option_env!("DEMAR_ACCOUNT_API_BASE"),
        "DEMAR_SUPPORT_API_BASE" => option_env!("DEMAR_SUPPORT_API_BASE"),
        "DISCORD_RPC_TOKEN" => option_env!("DISCORD_RPC_TOKEN"),
        _ => None,
    }?;
    let t = v.trim();
    (!t.is_empty()).then(|| t.to_string())
}

fn search_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Ok(exe) = env::current_exe() {
        if let Some(d) = exe.parent() {
            roots.push(d.to_path_buf());
        }
    }
    if let Ok(cwd) = env::current_dir() {
        if !roots.iter().any(|r| r == &cwd) {
            roots.push(cwd);
        }
    }
    roots
}

fn merge_dotenv(map: &mut HashMap<String, String>, path: &Path) -> Result<(), String> {
    for line in fs::read_to_string(path).map_err(|e| e.to_string())?.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let k = k.trim();
            if REQUIRED.contains(&k) || OPTIONAL.contains(&k) {
                map.insert(k.to_string(), strip_quotes(v.trim()));
            }
        }
    }
    Ok(())
}

fn required(map: &HashMap<String, String>, key: &str) -> Result<String, String> {
    map.get(key)
        .filter(|v| !v.is_empty())
        .cloned()
        .ok_or_else(|| {
            format!("DemarEnv: missing {key} — set process env, or copy .env.example → .env and rebuild")
        })
}

fn strip_quotes(s: &str) -> String {
    s.trim_matches(|c| c == '"' || c == '\'').to_string()
}

fn find_dotenv(start: &Path) -> Option<PathBuf> {
    let mut dir = Some(start);
    for _ in 0..8 {
        let d = dir?;
        let candidate = d.join(".env");
        if candidate.is_file() {
            return Some(candidate);
        }
        dir = d.parent();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn load_resolves_all_keys() {
        let _g = ENV_LOCK.lock().unwrap();
        let e = DemarEnv::load().expect("need repo .env at build or runtime");
        assert!(!e.auth_api_base.is_empty());
        assert!(!e.vpn_api_base.is_empty());
        assert!(!e.account_api_base.is_empty());
        assert!(!e.support_api_base.is_empty());
    }

    #[test]
    fn process_env_overrides_baked() {
        let _g = ENV_LOCK.lock().unwrap();
        env::set_var("DEMAR_AUTH_API_BASE", "https://auth.proc");
        let e = DemarEnv::load().unwrap();
        env::remove_var("DEMAR_AUTH_API_BASE");
        assert_eq!(e.auth_api_base, "https://auth.proc");
        assert!(!e.vpn_api_base.is_empty());
    }
}

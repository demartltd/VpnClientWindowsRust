//! API bases from repo-root `.env` (see `.env.example`).

use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

const KEYS: &[&str] = &[
    "DEMAR_AUTH_API_BASE",
    "DEMAR_VPN_API_BASE",
    "DEMAR_ACCOUNT_API_BASE",
    "DEMAR_SUPPORT_API_BASE",
];

#[derive(Debug, Clone)]
pub struct DemarEnv {
    pub auth_api_base: String,
    pub vpn_api_base: String,
    pub account_api_base: String,
    pub support_api_base: String,
}

impl DemarEnv {
    /// Load `.env` walking up from `start`, then overlay process env. Fail-fast on missing keys.
    pub fn load(start: impl AsRef<Path>) -> Result<Self, String> {
        let mut map = HashMap::new();
        if let Some(path) = find_dotenv(start.as_ref()) {
            for line in fs::read_to_string(&path).map_err(|e| e.to_string())?.lines() {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                if let Some((k, v)) = line.split_once('=') {
                    map.insert(k.trim().to_string(), strip_quotes(v.trim()));
                }
            }
        }
        for &key in KEYS {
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
        })
    }
}

fn required(map: &HashMap<String, String>, key: &str) -> Result<String, String> {
    map.get(key)
        .filter(|v| !v.is_empty())
        .cloned()
        .ok_or_else(|| {
            format!("DemarEnv: missing {key} — copy .env.example → .env next to the project or app output.")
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
    use std::io::Write;

    #[test]
    fn load_from_temp_dotenv() {
        let dir = std::env::temp_dir().join(format!("demar-env-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let mut f = fs::File::create(dir.join(".env")).unwrap();
        writeln!(
            f,
            "DEMAR_AUTH_API_BASE=https://auth.test\n\
             DEMAR_VPN_API_BASE=https://vpn.test\n\
             DEMAR_ACCOUNT_API_BASE=https://account.test\n\
             DEMAR_SUPPORT_API_BASE=https://support.test"
        )
        .unwrap();
        let e = DemarEnv::load(&dir).unwrap();
        assert_eq!(e.auth_api_base, "https://auth.test");
        assert_eq!(e.vpn_api_base, "https://vpn.test");
        let _ = fs::remove_dir_all(&dir);
    }
}

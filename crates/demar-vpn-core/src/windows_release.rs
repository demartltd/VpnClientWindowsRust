//! Windows release metadata — parity C# `WindowsReleaseApi` + `UpdateChannelStore`.

use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::{Map, Value};

use crate::app_log;
use crate::http;
use crate::paths;
use crate::version;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowsRelease {
    pub version: String,
    pub asset: String,
    pub sha256: String,
    pub download_url: String,
}

static PREFER_BETA: AtomicBool = AtomicBool::new(false);

pub fn prefer_beta() -> bool {
    PREFER_BETA.load(Ordering::SeqCst)
}

pub fn init_channel() {
    if let Ok(raw) = paths::read_text(&paths::prefer_beta_path()) {
        let t = raw.trim();
        if t == "1" || t.eq_ignore_ascii_case("true") {
            PREFER_BETA.store(true, Ordering::SeqCst);
        }
    }
}

pub fn set_prefer_beta(prefer: bool) {
    PREFER_BETA.store(prefer, Ordering::SeqCst);
    let _ = paths::write_text(&paths::prefer_beta_path(), if prefer { "1" } else { "0" });
}

fn asset_url(kind: &str) -> String {
    http::try_vpn_base()
        .map(|b| http::url(b, &format!("/windows/{kind}")))
        .unwrap_or_else(|| format!("https://vpn.invalid/windows/{kind}"))
}

pub fn fetch(prefer_beta: bool) -> Option<WindowsRelease> {
    let url = http::url(http::vpn_base(), "/windows/version");
    match http::get_json(&url, None) {
        Ok(json) => parse(&json, prefer_beta),
        Err(e) => {
            app_log::append(&format!("update: version check failed — {e}"));
            None
        }
    }
}

pub fn parse(json: &Map<String, Value>, prefer_beta: bool) -> Option<WindowsRelease> {
    let stable = release_from(json, &asset_url("download"))?;
    if !prefer_beta {
        return Some(stable);
    }
    let Some(Value::Object(beta_obj)) = json.get("beta") else {
        return Some(stable);
    };
    let Some(beta) = release_from(beta_obj, &asset_url("beta")) else {
        return Some(stable);
    };
    if is_newer(&beta.version, &stable.version) {
        Some(beta)
    } else {
        Some(stable)
    }
}

fn release_from(json: &Map<String, Value>, download_url: &str) -> Option<WindowsRelease> {
    let version = http::opt_str(json, "version")?;
    let sha256 = http::opt_str(json, "sha256")?.to_ascii_lowercase();
    if version.is_empty() || sha256.is_empty() {
        return None;
    }
    let asset = http::opt_str(json, "asset").unwrap_or_else(|| "Updater.exe".into());
    Some(WindowsRelease {
        version,
        asset,
        sha256,
        download_url: download_url.to_string(),
    })
}

pub fn is_newer(latest: &str, local: &str) -> bool {
    let Some(remote) = parse_version(latest) else {
        return false;
    };
    let Some(current) = parse_version(local) else {
        return true;
    };
    remote > current
}

pub fn parse_version(raw: &str) -> Option<(u32, u32, u32, u32)> {
    let s = raw.trim().trim_start_matches(['v', 'V']);
    if s.is_empty() {
        return None;
    }
    let parts: Vec<&str> = s.split('.').collect();
    if parts.len() == 1 {
        let major: u32 = parts[0].parse().ok()?;
        return Some((major, 0, 0, 0));
    }
    let mut nums = [0u32; 4];
    for (i, p) in parts.iter().take(4).enumerate() {
        nums[i] = p.parse().ok()?;
    }
    Some((nums[0], nums[1], nums[2], nums[3]))
}

pub(crate) fn version_label(ver: &str) -> String {
    if is_newer(ver, version::name()) {
        format!("{ver} (newer)")
    } else {
        ver.to_string()
    }
}

pub fn label_for(release: &WindowsRelease) -> String {
    version_label(&release.version)
}

pub fn fetch_latest_label() -> String {
    match fetch(prefer_beta()) {
        Some(r) => label_for(&r),
        None => "—".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::parse_object;

    #[test]
    fn newer_and_beta() {
        assert!(is_newer("1.0.46", "1.0.45"));
        assert!(!is_newer("1.0.45", "1.0.45"));
        assert!(is_newer("2", "1.9.9"));

        let json = parse_object(
            r#"{"version":"1.0.45","sha256":"abc","beta":{"version":"1.0.50","sha256":"def","asset":"Updater.exe"}}"#,
        );
        let r = parse(&json, true).unwrap();
        assert_eq!(r.version, "1.0.50");
        let s = parse(&json, false).unwrap();
        assert_eq!(s.version, "1.0.45");
    }
}

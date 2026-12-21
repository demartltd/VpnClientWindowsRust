//! GET /tun catalog — parity C# `TunGroupsApi`.

use serde_json::Value;

use crate::app_log;
use crate::domain::vpn::tun::{exe, TunAppGroup, TunAppRef, TunCatalog, TunSiteGroup, TunSiteRef};
use crate::http;

const MAX_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct Payload {
    pub raw: String,
    pub catalog: TunCatalog,
}

pub fn fetch() -> Option<Payload> {
    let url = http::url(http::vpn_base(), "/tun");
    match http::get_text(&url) {
        Ok(raw) if raw.is_empty() => {
            app_log::append("tun_groups: HTTP error");
            None
        }
        Ok(raw) if raw.len() > MAX_BYTES => {
            app_log::append("tun_groups: response too large");
            None
        }
        Ok(raw) => Some(Payload {
            catalog: parse(&raw),
            raw,
        }),
        Err(e) => {
            app_log::append(&format!("tun_groups: fetch failed — {e}"));
            None
        }
    }
}

pub fn parse(raw: &str) -> TunCatalog {
    let root = http::parse_object(raw);
    TunCatalog {
        app_groups: parse_app_groups(root.get("windows")),
        site_groups: parse_site_groups(root.get("sites")),
    }
}

fn parse_app_groups(node: Option<&Value>) -> Vec<TunAppGroup> {
    let Some(Value::Array(arr)) = node else {
        return Vec::new();
    };
    let mut list = Vec::new();
    for item in arr {
        let Some(obj) = item.as_object() else {
            continue;
        };
        let Some(name) = http::opt_str(obj, "name") else {
            continue;
        };
        list.push(TunAppGroup {
            id: TunAppGroup::id_for(&name),
            apps: parse_apps(obj.get("apps")),
            enabled_by_default: http::opt_bool(obj, "enabledByDefault", true),
            is_white_list: http::opt_bool(obj, "isWhiteList", false),
            name,
        });
    }
    list
}

fn parse_site_groups(node: Option<&Value>) -> Vec<TunSiteGroup> {
    let Some(Value::Array(arr)) = node else {
        return Vec::new();
    };
    let mut list = Vec::new();
    for item in arr {
        let Some(obj) = item.as_object() else {
            continue;
        };
        let Some(name) = http::opt_str(obj, "name") else {
            continue;
        };
        list.push(TunSiteGroup {
            id: TunSiteGroup::id_for(&name),
            sites: parse_sites(obj.get("sites")),
            enabled_by_default: http::opt_bool(obj, "enabledByDefault", true),
            is_white_list: http::opt_bool(obj, "isWhiteList", false),
            name,
        });
    }
    list
}

fn parse_apps(node: Option<&Value>) -> Vec<TunAppRef> {
    let Some(Value::Array(arr)) = node else {
        return Vec::new();
    };
    let mut list = Vec::new();
    for item in arr {
        let Some(obj) = item.as_object() else {
            continue;
        };
        let id = exe::normalize(&http::opt_str(obj, "id").unwrap_or_default());
        if id.is_empty() {
            continue;
        }
        let name = http::opt_str(obj, "name").unwrap_or_else(|| id.clone());
        list.push(TunAppRef { id, name });
    }
    list
}

fn parse_sites(node: Option<&Value>) -> Vec<TunSiteRef> {
    let Some(Value::Array(arr)) = node else {
        return Vec::new();
    };
    let mut list = Vec::new();
    for item in arr {
        let Some(obj) = item.as_object() else {
            continue;
        };
        let Some(host) = http::opt_str(obj, "host") else {
            continue;
        };
        let name = http::opt_str(obj, "name").unwrap_or_else(|| host.clone());
        list.push(TunSiteRef { host, name });
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::vpn::tun::TunSettings;
    use std::collections::HashMap;

    const SAMPLE: &str = r#"{
      "windows": [
        {
          "name": "Games",
          "apps": [
            {"name": "Steam", "id": "steam.exe"},
            {"name": "Epic", "id": "EpicGamesLauncher.exe"}
          ],
          "enabledByDefault": true,
          "isWhiteList": true
        },
        {
          "name": "RU Banks",
          "apps": [{"name": "Сбер", "id": "sber.exe"}],
          "enabledByDefault": false,
          "isWhiteList": false
        }
      ],
      "sites": [
        {
          "name": "Games",
          "sites": [{"name": "Steam", "host": "store.steampowered.com"}],
          "enabledByDefault": true,
          "isWhiteList": true
        },
        {
          "name": "VK",
          "sites": [],
          "enabledByDefault": false,
          "isWhiteList": false
        }
      ]
    }"#;

    #[test]
    fn parse_windows_and_sites() {
        let catalog = parse(SAMPLE);
        assert_eq!(catalog.app_groups.len(), 2);
        assert_eq!(catalog.app_groups[0].id, "games");
        assert_eq!(catalog.app_groups[0].apps[0].id, "steam.exe");
        assert!(catalog.app_groups[0].enabled_by_default);
        assert!(catalog.app_groups[0].is_white_list);
        assert!(!catalog.app_groups[1].enabled_by_default);
        assert_eq!(catalog.site_groups[0].sites.len(), 1);
        assert_eq!(
            catalog.site_groups[0].sites[0].host,
            "store.steampowered.com"
        );
    }

    #[test]
    fn group_enabled_defaults_and_override() {
        let catalog = parse(SAMPLE);
        let empty = TunSettings::default();
        assert!(empty.is_app_group_enabled(&catalog.app_groups[0], false));
        assert!(!empty.is_app_group_enabled(&catalog.app_groups[1], false));
        let mut overrides = HashMap::new();
        overrides.insert("ru banks".into(), true);
        let settings = TunSettings {
            app_group_overrides: overrides,
            ..Default::default()
        };
        assert!(settings.is_app_group_enabled(&catalog.app_groups[1], false));
    }

    #[test]
    fn effective_exes_free_vs_paid() {
        let catalog = parse(SAMPLE);
        let settings = TunSettings {
            bypass_exes: vec!["custom.exe".into()],
            app_group_overrides: HashMap::from([("games".into(), false)]),
            ..Default::default()
        };
        let free = settings.effective_bypass_exes(&catalog, true);
        assert!(!free.iter().any(|e| e == "custom.exe"));
        assert!(free.iter().any(|e| e == "steam.exe"));
        assert!(!free.iter().any(|e| e == "sber.exe"));
        let paid = settings.effective_bypass_exes(&catalog, false);
        assert_eq!(paid, vec!["custom.exe"]);
    }

    #[test]
    fn effective_hosts_and_rules_off() {
        let catalog = parse(SAMPLE);
        let settings = TunSettings {
            bypass_hosts: vec!["youtube.com".into(), "Example.COM".into()],
            ..Default::default()
        };
        let paid = settings.effective_bypass_hosts(&catalog, false);
        assert!(paid.iter().any(|h| h == "youtube.com"));
        assert!(paid.iter().any(|h| h == "example.com"));
        assert!(paid.iter().any(|h| h == "store.steampowered.com"));
        let free = settings.effective_bypass_hosts(&catalog, true);
        assert!(!free.iter().any(|h| h == "youtube.com"));
        assert!(free.iter().any(|h| h == "store.steampowered.com"));

        let off = TunSettings {
            bypass_exes: vec!["custom.exe".into()],
            bypass_hosts: vec!["youtube.com".into()],
            rules_enabled: false,
            ..Default::default()
        };
        assert!(off.effective_bypass_exes(&catalog, false).is_empty());
        assert!(off.effective_bypass_hosts(&catalog, false).is_empty());
    }

    #[test]
    fn fingerprint_changes() {
        let catalog = parse(SAMPLE);
        let on = TunSettings::default().fingerprint(&catalog, false);
        let off = TunSettings {
            app_group_overrides: HashMap::from([("games".into(), false)]),
            ..Default::default()
        }
        .fingerprint(&catalog, false);
        assert_ne!(on, off);
    }
}

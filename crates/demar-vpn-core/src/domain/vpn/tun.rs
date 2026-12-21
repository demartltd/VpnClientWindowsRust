//! TUN routing models — parity C# `Domain.Vpn.Tun.TunModels`.

use std::collections::HashMap;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TunAppRef {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TunSiteRef {
    pub host: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TunAppGroup {
    pub id: String,
    pub name: String,
    pub apps: Vec<TunAppRef>,
    pub enabled_by_default: bool,
    pub is_white_list: bool,
}

impl TunAppGroup {
    pub fn id_for(name: &str) -> String {
        name.trim().to_lowercase()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TunSiteGroup {
    pub id: String,
    pub name: String,
    pub sites: Vec<TunSiteRef>,
    pub enabled_by_default: bool,
    pub is_white_list: bool,
}

impl TunSiteGroup {
    pub fn id_for(name: &str) -> String {
        name.trim().to_lowercase()
    }
}

#[derive(Debug, Clone, Default)]
pub struct TunCatalog {
    pub app_groups: Vec<TunAppGroup>,
    pub site_groups: Vec<TunSiteGroup>,
}

#[derive(Debug, Clone)]
pub struct TunSettings {
    pub bypass_exes: Vec<String>,
    pub bypass_hosts: Vec<String>,
    pub app_group_overrides: HashMap<String, bool>,
    pub site_group_overrides: HashMap<String, bool>,
    pub rules_enabled: bool,
    pub ad_block_enabled: Option<bool>,
}

impl Default for TunSettings {
    fn default() -> Self {
        Self {
            bypass_exes: Vec::new(),
            bypass_hosts: Vec::new(),
            app_group_overrides: HashMap::new(),
            site_group_overrides: HashMap::new(),
            rules_enabled: true,
            ad_block_enabled: None,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct TunBypassOptions {
    pub bypass_exes: Vec<String>,
    pub bypass_hosts: Vec<String>,
}

pub mod exe {
    use super::Path;

    pub const SING_BOX: &str = "sing-box.exe";

    pub fn normalize(raw: &str) -> String {
        let t = raw.trim();
        if t.is_empty() {
            return String::new();
        }
        Path::new(t)
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| t.to_string())
            .to_lowercase()
    }

    pub fn is_exe_name(raw: &str) -> bool {
        let id = normalize(raw);
        id.len() > 4 && id.ends_with(".exe")
    }

    pub fn is_self(raw: &str) -> bool {
        let n = normalize(raw);
        if n.is_empty() || n == SING_BOX || n == "demarvpn.exe" || n == "demar vpn.exe" {
            return true;
        }
        // Whatever this process was launched as (debug/release rename)
        if let Ok(cur) = std::env::current_exe() {
            if let Some(name) = cur.file_name() {
                if n == name.to_string_lossy().to_ascii_lowercase() {
                    return true;
                }
            }
        }
        false
    }
}

pub mod hosts {
    pub fn clean(raw: &str) -> Option<String> {
        let s = raw.trim().trim_matches('.').to_string();
        if s.is_empty() {
            None
        } else {
            Some(s)
        }
    }

    pub fn parse(raw: &str) -> Option<String> {
        let t = raw.trim();
        if t.is_empty() {
            return None;
        }
        let with_scheme = if t.contains("://") || t.starts_with("//") {
            if t.starts_with("//") {
                format!("https:{t}")
            } else {
                t.to_string()
            }
        } else {
            format!("https://{t}")
        };
        let after = with_scheme.split_once("://")?.1;
        let host_port = after.split(['/', '?', '#']).next().unwrap_or("");
        let host_raw = host_port
            .rsplit_once('@')
            .map(|(_, h)| h)
            .unwrap_or(host_port);
        let mut host = host_raw.split(':').next().unwrap_or("").to_lowercase();
        if host.is_empty() {
            return None;
        }
        if let Some(rest) = host.strip_prefix("www.") {
            host = rest.to_string();
        }
        let cleaned = clean(&host)?;
        if is_bypass_domain(&cleaned) {
            Some(cleaned)
        } else {
            None
        }
    }

    pub fn parse_many(raw: &str) -> Vec<String> {
        let mut out: Vec<String> = raw
            .split([' ', '\t', '\r', '\n', ','])
            .filter_map(|t| {
                let t = t.trim();
                if t.is_empty() {
                    None
                } else {
                    parse(t)
                }
            })
            .collect();
        out.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()));
        out.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        out
    }

    fn is_bypass_domain(host: &str) -> bool {
        !is_ipv4(host) && is_domain_labels(host)
    }

    fn is_ipv4(host: &str) -> bool {
        let parts: Vec<_> = host.split('.').collect();
        parts.len() == 4
            && parts.iter().all(|p| {
                !p.is_empty()
                    && p.len() <= 3
                    && p.chars().all(|c| c.is_ascii_digit())
                    && p.parse::<u16>().is_ok_and(|n| n <= 255)
            })
    }

    /// Label.Label… with ≥1 dot; rejects bare words / leading hyphen.
    fn is_domain_labels(host: &str) -> bool {
        let labels: Vec<_> = host.split('.').collect();
        if labels.len() < 2 {
            return false;
        }
        labels.iter().all(|lab| {
            let b = lab.as_bytes();
            if b.is_empty() || b.len() > 63 {
                return false;
            }
            let first = b[0];
            let last = b[b.len() - 1];
            if !first.is_ascii_alphanumeric() || !last.is_ascii_alphanumeric() {
                return false;
            }
            b.iter().all(|&c| c.is_ascii_alphanumeric() || c == b'-')
        })
    }
}

/// Account wins over session so stale session "free" cannot mask paid.
pub fn is_free_subscription(account_sub: Option<&str>, session_sub: Option<&str>) -> bool {
    let sub = account_sub.or(session_sub);
    match sub {
        None => true,
        Some(s) if s.trim().is_empty() => true,
        Some(s) => s.eq_ignore_ascii_case("free"),
    }
}

impl TunSettings {
    pub fn is_rules_enabled(&self, is_free: bool) -> bool {
        is_free || self.rules_enabled
    }

    pub fn is_ad_block_enabled(&self, is_free: bool) -> bool {
        !is_free && self.ad_block_enabled.unwrap_or(true)
    }

    pub fn is_app_group_enabled(&self, group: &TunAppGroup, is_free: bool) -> bool {
        resolve_enabled(
            is_free,
            &self.app_group_overrides,
            &group.id,
            group.enabled_by_default,
        )
    }

    pub fn is_site_group_enabled(&self, group: &TunSiteGroup, is_free: bool) -> bool {
        resolve_enabled(
            is_free,
            &self.site_group_overrides,
            &group.id,
            group.enabled_by_default,
        )
    }

    pub fn effective_bypass_exes(&self, catalog: &TunCatalog, is_free: bool) -> Vec<String> {
        if !self.is_rules_enabled(is_free) {
            return Vec::new();
        }
        let mut out: Vec<String> = Vec::new();
        if !is_free {
            for e in &self.bypass_exes {
                let id = exe::normalize(e);
                if !id.is_empty() && !exe::is_self(&id) {
                    out.push(id);
                }
            }
        }
        for g in &catalog.app_groups {
            if !self.is_app_group_enabled(g, is_free) {
                continue;
            }
            for a in &g.apps {
                let id = exe::normalize(&a.id);
                if !id.is_empty() && !exe::is_self(&id) {
                    out.push(id);
                }
            }
        }
        sort_dedup_ci(&mut out);
        out
    }

    pub fn effective_bypass_hosts(&self, catalog: &TunCatalog, is_free: bool) -> Vec<String> {
        if !self.is_rules_enabled(is_free) {
            return Vec::new();
        }
        let mut out: Vec<String> = Vec::new();
        if !is_free {
            for h in &self.bypass_hosts {
                if let Some(p) = hosts::parse(h) {
                    out.push(p);
                }
            }
        }
        for g in &catalog.site_groups {
            if !self.is_site_group_enabled(g, is_free) {
                continue;
            }
            for s in &g.sites {
                if let Some(h) = hosts::clean(&s.host) {
                    out.push(h);
                }
            }
        }
        sort_dedup_ci(&mut out);
        out
    }

    pub fn effective_bypass(&self, catalog: &TunCatalog, is_free: bool) -> TunBypassOptions {
        TunBypassOptions {
            bypass_exes: self.effective_bypass_exes(catalog, is_free),
            bypass_hosts: self.effective_bypass_hosts(catalog, is_free),
        }
    }

    pub fn fingerprint(&self, catalog: &TunCatalog, is_free: bool) -> String {
        let bypass = self.effective_bypass(catalog, is_free);
        let mut ag: Vec<&str> = catalog
            .app_groups
            .iter()
            .filter(|g| self.is_app_group_enabled(g, is_free))
            .map(|g| g.id.as_str())
            .collect();
        ag.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()));
        let mut sg: Vec<&str> = catalog
            .site_groups
            .iter()
            .filter(|g| self.is_site_group_enabled(g, is_free))
            .map(|g| g.id.as_str())
            .collect();
        sg.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()));
        format!(
            "p={};h={};ag={};sg={};r={};ads={}",
            bypass.bypass_exes.join(","),
            bypass.bypass_hosts.join(","),
            ag.join(","),
            sg.join(","),
            self.is_rules_enabled(is_free),
            self.is_ad_block_enabled(is_free)
        )
    }
}

fn resolve_enabled(
    is_free: bool,
    overrides: &HashMap<String, bool>,
    group_id: &str,
    enabled_by_default: bool,
) -> bool {
    if is_free {
        return enabled_by_default;
    }
    overrides
        .get(&group_id.to_lowercase())
        .copied()
        .unwrap_or(enabled_by_default)
}

fn sort_dedup_ci(items: &mut Vec<String>) {
    items.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()));
    items.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_parse_normalizes() {
        assert_eq!(
            hosts::parse("https://www.youtube.com/watch?"),
            Some("youtube.com".into())
        );
        assert_eq!(
            hosts::parse("HTTP://Music.YouTube.com/path"),
            Some("music.youtube.com".into())
        );
        assert_eq!(hosts::parse("example.com"), Some("example.com".into()));
        assert_eq!(hosts::parse("www.Example.COM."), Some("example.com".into()));
        assert_eq!(hosts::parse("hello"), None);
        assert_eq!(hosts::parse("localhost"), None);
        assert_eq!(hosts::parse("1.2.3.4"), None);
        assert_eq!(hosts::parse("-bad.com"), None);
    }

    #[test]
    fn host_parse_many() {
        let hosts = hosts::parse_many("https://www.youtube.com/a, example.com  hello  vk.com");
        assert_eq!(hosts, vec!["example.com", "vk.com", "youtube.com"]);
    }

    #[test]
    fn subscription_account_wins() {
        assert!(is_free_subscription(None, None));
        assert!(is_free_subscription(None, Some("free")));
        assert!(is_free_subscription(Some("free"), Some("plus")));
        assert!(!is_free_subscription(Some("plus"), Some("free")));
        assert!(!is_free_subscription(Some("vip"), None));
        assert!(!is_free_subscription(None, Some("plus")));
    }
}

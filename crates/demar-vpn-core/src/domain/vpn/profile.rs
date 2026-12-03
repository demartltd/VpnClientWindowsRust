//! Server / proxy profiles — parity C# `ServerProfile` + `IProxyProfile`.

use std::collections::HashSet;

use crate::country;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ServerTier {
    Free,
    Dev,
    Tester,
    Plus,
    Vip,
}

impl ServerTier {
    pub const ALL: [Self; 5] = [
        Self::Free,
        Self::Dev,
        Self::Tester,
        Self::Plus,
        Self::Vip,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Dev => "DEV",
            Self::Tester => "TESTER",
            Self::Plus => "PLUS",
            Self::Vip => "VIP",
            Self::Free => "FREE",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Free => "Free",
            Self::Dev => "Dev",
            Self::Tester => "Tester",
            Self::Plus => "Plus",
            Self::Vip => "Vip",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "free" => Some(Self::Free),
            "dev" => Some(Self::Dev),
            "tester" => Some(Self::Tester),
            "plus" => Some(Self::Plus),
            "vip" => Some(Self::Vip),
            _ => None,
        }
    }

    pub fn paywall_rank(self) -> i32 {
        match self {
            Self::Tester => 1,
            Self::Plus => 2,
            Self::Vip | Self::Dev => 3,
            Self::Free => 0,
        }
    }

    pub fn subscription_rank(raw: Option<&str>) -> i32 {
        match raw.unwrap_or("free").trim().to_ascii_lowercase().as_str() {
            "tester" => 1,
            "plus" => 2,
            "vip" | "dev" => 3,
            _ => 0,
        }
    }

    pub fn requires_upgrade(self, subscription: Option<&str>) -> bool {
        Self::subscription_rank(subscription) < self.paywall_rank()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ServerProtocol {
    Hysteria2,
    Trojan,
    VlessReality,
}

impl ServerProtocol {
    pub const ALL: [Self; 3] = [Self::Hysteria2, Self::Trojan, Self::VlessReality];

    pub fn api_key(self) -> &'static str {
        match self {
            Self::Trojan => "trojan",
            Self::VlessReality => "vless_reality",
            Self::Hysteria2 => "hysteria2",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Trojan => "TRJ",
            Self::VlessReality => "VLESS",
            Self::Hysteria2 => "HY2",
        }
    }

    pub fn full_label(self) -> &'static str {
        match self {
            Self::Trojan => "Trojan",
            Self::VlessReality => "VLESS Reality",
            Self::Hysteria2 => "Hysteria2",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Hysteria2 => "Hysteria2",
            Self::Trojan => "Trojan",
            Self::VlessReality => "VlessReality",
        }
    }

    pub fn from_api(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "hysteria2" => Some(Self::Hysteria2),
            "trojan" => Some(Self::Trojan),
            "vless_reality" => Some(Self::VlessReality),
            _ => None,
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "hysteria2" => Some(Self::Hysteria2),
            "trojan" => Some(Self::Trojan),
            "vlessreality" | "vless_reality" => Some(Self::VlessReality),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiBypassRuleSet {
    pub tag: String,
}

impl ApiBypassRuleSet {
    pub fn geoip_country_code(&self) -> Option<String> {
        let t = self.tag.trim().to_ascii_lowercase();
        let rest = t.strip_prefix("geoip-")?;
        if rest.len() == 2 && rest.chars().all(|c| c.is_ascii_alphabetic()) {
            Some(rest.to_ascii_uppercase())
        } else {
            None
        }
    }

    pub fn direct_country_codes(sets: &[Self]) -> Vec<String> {
        let mut codes: Vec<String> = sets.iter().filter_map(|s| s.geoip_country_code()).collect();
        codes.sort();
        codes.dedup();
        codes
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ProxyProfile {
    Hysteria2 {
        display_name: String,
        server: String,
        port: u16,
        password: String,
        tls_server_name: String,
        alpn: Vec<String>,
        obfs_password: Option<String>,
        up_mbps: Option<i32>,
        down_mbps: Option<i32>,
    },
    Trojan {
        display_name: String,
        server: String,
        port: u16,
        password: String,
        tls_server_name: String,
    },
    VlessReality {
        display_name: String,
        server: String,
        port: u16,
        uuid: String,
        tls_server_name: String,
        public_key: String,
        short_id: String,
        flow: String,
    },
}

impl ProxyProfile {
    pub fn display_name(&self) -> &str {
        match self {
            Self::Hysteria2 { display_name, .. }
            | Self::Trojan { display_name, .. }
            | Self::VlessReality { display_name, .. } => display_name,
        }
    }

    pub fn server(&self) -> &str {
        match self {
            Self::Hysteria2 { server, .. }
            | Self::Trojan { server, .. }
            | Self::VlessReality { server, .. } => server,
        }
    }

    pub fn port(&self) -> u16 {
        match self {
            Self::Hysteria2 { port, .. }
            | Self::Trojan { port, .. }
            | Self::VlessReality { port, .. } => *port,
        }
    }

    pub fn protocol(&self) -> ServerProtocol {
        match self {
            Self::Hysteria2 { .. } => ServerProtocol::Hysteria2,
            Self::Trojan { .. } => ServerProtocol::Trojan,
            Self::VlessReality { .. } => ServerProtocol::VlessReality,
        }
    }

    pub fn has_credentials(&self) -> bool {
        match self {
            Self::Hysteria2 { password, .. } | Self::Trojan { password, .. } => {
                !password.trim().is_empty()
            }
            Self::VlessReality {
                uuid,
                public_key,
                short_id,
                ..
            } => {
                !uuid.trim().is_empty()
                    && !public_key.trim().is_empty()
                    && !short_id.trim().is_empty()
            }
        }
    }

    pub fn empty_preview(protocol: ServerProtocol, name: &str) -> Self {
        match protocol {
            ServerProtocol::Trojan => Self::Trojan {
                display_name: name.into(),
                server: String::new(),
                port: 443,
                password: String::new(),
                tls_server_name: name.into(),
            },
            ServerProtocol::VlessReality => Self::VlessReality {
                display_name: name.into(),
                server: String::new(),
                port: 443,
                uuid: String::new(),
                tls_server_name: name.into(),
                public_key: String::new(),
                short_id: String::new(),
                flow: "xtls-rprx-vision".into(),
            },
            ServerProtocol::Hysteria2 => Self::Hysteria2 {
                display_name: name.into(),
                server: String::new(),
                port: 443,
                password: String::new(),
                tls_server_name: name.into(),
                alpn: Vec::new(),
                obfs_password: None,
                up_mbps: None,
                down_mbps: None,
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ServerProfile {
    pub id: String,
    pub display_name: String,
    pub profile: ProxyProfile,
    pub country_code: Option<String>,
    pub country_name: Option<String>,
    pub city: Option<String>,
    pub bypass_rule_sets: Vec<ApiBypassRuleSet>,
    pub load_percent: Option<i32>,
}

impl ServerProfile {
    pub fn from_tag(
        profile: ProxyProfile,
        city: Option<String>,
        id: Option<String>,
        bypass: Vec<ApiBypassRuleSet>,
        load_percent: Option<i32>,
    ) -> Self {
        let display_name = profile.display_name().to_string();
        let country_code = country::code_from_tag(&display_name);
        let country_name = country_code
            .as_deref()
            .and_then(country::name_from_code);
        let id = id.unwrap_or_else(|| {
            format!("{}:{display_name}", profile.protocol().api_key())
        });
        Self {
            id,
            display_name,
            profile,
            country_code,
            country_name,
            city,
            bypass_rule_sets: bypass,
            load_percent,
        }
    }

    pub fn protocol(&self) -> ServerProtocol {
        self.profile.protocol()
    }

    pub fn is_locked(&self) -> bool {
        !self.profile.has_credentials()
    }

    pub fn effective_load_percent(&self) -> i32 {
        self.load_percent.unwrap_or(10).clamp(0, 100)
    }

    pub fn tier(&self) -> ServerTier {
        let mid = self.display_name.split('-').nth(1).unwrap_or("");
        match mid.to_ascii_uppercase().as_str() {
            "DEV" => ServerTier::Dev,
            "TESTER" => ServerTier::Tester,
            "PLUS" => ServerTier::Plus,
            "VIP" => ServerTier::Vip,
            _ => ServerTier::Free,
        }
    }

    pub fn tag_number(&self) -> Option<i32> {
        let i = self.display_name.rfind('-')?;
        self.display_name[i + 1..].parse().ok()
    }

    pub fn title_name(&self) -> &str {
        self.country_name
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&self.display_name)
    }

    pub fn list_subtitle(&self) -> String {
        match (self.tag_number(), self.city.as_deref()) {
            (Some(n), Some(city)) if !city.trim().is_empty() => format!("{city} #{n}"),
            _ => String::new(),
        }
    }

    pub fn visible_tiers(servers: &[Self]) -> Vec<ServerTier> {
        ServerTier::ALL
            .into_iter()
            .filter(|t| servers.iter().any(|s| s.tier() == *t))
            .collect()
    }

    pub fn visible_protocols(servers: &[Self]) -> Vec<ServerProtocol> {
        ServerProtocol::ALL
            .into_iter()
            .filter(|p| servers.iter().any(|s| s.protocol() == *p))
            .collect()
    }

    pub fn matches_filters(
        servers: &[Self],
        tiers: &HashSet<ServerTier>,
        protocols: &HashSet<ServerProtocol>,
    ) -> bool {
        servers.is_empty()
            || servers
                .iter()
                .any(|s| tiers.contains(&s.tier()) && protocols.contains(&s.protocol()))
    }

    pub fn filter_servers(
        servers: &[Self],
        tiers: &HashSet<ServerTier>,
        protocols: &HashSet<ServerProtocol>,
        favorite_ids: Option<&HashSet<String>>,
    ) -> Vec<Self> {
        let mut out: Vec<Self> = servers
            .iter()
            .filter(|s| tiers.contains(&s.tier()) && protocols.contains(&s.protocol()))
            .cloned()
            .collect();
        out.sort_by(|a, b| {
            a.is_locked()
                .cmp(&b.is_locked())
                .then_with(|| {
                    let fa = favorite_ids.is_some_and(|f| f.contains(&a.id));
                    let fb = favorite_ids.is_some_and(|f| f.contains(&b.id));
                    fb.cmp(&fa)
                })
                .then_with(|| a.display_name.cmp(&b.display_name))
        });
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn free(name: &str, locked: bool) -> ServerProfile {
        let mut p = ProxyProfile::empty_preview(ServerProtocol::Hysteria2, name);
        if !locked {
            if let ProxyProfile::Hysteria2 {
                password, server, ..
            } = &mut p
            {
                *password = "x".into();
                *server = "1.1.1.1".into();
            }
        }
        ServerProfile::from_tag(p, Some("NYC".into()), Some(name.into()), vec![], None)
    }

    #[test]
    fn filter_order_locked_fav_name() {
        let a = free("US-FREE-2", false);
        let b = free("US-FREE-1", false);
        let locked = free("US-PLUS-1", true);
        let favs: HashSet<String> = ["US-FREE-2".into()].into();
        let tiers: HashSet<_> = ServerTier::ALL.into_iter().collect();
        let protos: HashSet<_> = ServerProtocol::ALL.into_iter().collect();
        let list = ServerProfile::filter_servers(
            &[locked.clone(), a.clone(), b.clone()],
            &tiers,
            &protos,
            Some(&favs),
        );
        assert_eq!(list[0].id, "US-FREE-2");
        assert_eq!(list[1].id, "US-FREE-1");
        assert_eq!(list[2].id, "US-PLUS-1");
        assert!(list[2].is_locked());
        assert_eq!(list[0].list_subtitle(), "NYC #2");
    }
}

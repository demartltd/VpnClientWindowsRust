//! Connect plan / outbound JSON — parity C# `SingBoxConnectPlan`.

use serde_json::{json, Map, Value};

use super::profile::{ApiBypassRuleSet, ProxyProfile};
use super::tags::SingBoxTags;

#[derive(Debug, Clone)]
pub struct SingBoxTunOptions {
    pub dns_final: String,
    pub bootstrap_domains: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct SingBoxConnectPlan {
    pub uplink_host: String,
    pub proxy_outbound: Map<String, Value>,
    pub direct_ips: Vec<String>,
    pub tun: SingBoxTunOptions,
    pub bypass_rule_sets: Vec<ApiBypassRuleSet>,
}

impl SingBoxConnectPlan {
    pub fn from_profile(profile: &ProxyProfile, bypass: &[ApiBypassRuleSet]) -> Self {
        match profile {
            ProxyProfile::Hysteria2 { .. } => Self::hysteria2(profile, bypass),
            ProxyProfile::Trojan { .. } => Self::trojan(profile, bypass),
            ProxyProfile::VlessReality { .. } => Self::vless_reality(profile, bypass),
        }
    }

    pub fn prefer_resolved_dial(profile: &ProxyProfile) -> bool {
        !matches!(profile, ProxyProfile::Hysteria2 { .. })
    }

    pub fn with_extra_direct_ips(mut self, ips: impl IntoIterator<Item = impl AsRef<str>>) -> Self {
        for ip in ips {
            let t = ip.as_ref().trim();
            if t.is_empty() || self.direct_ips.iter().any(|x| x == t) {
                continue;
            }
            self.direct_ips.push(t.to_string());
        }
        self
    }

    pub fn with_resolved_uplink(mut self, ip: &str) -> Self {
        let t = ip.trim();
        if t.is_empty() {
            return self;
        }
        self.proxy_outbound
            .insert("server".into(), Value::String(t.to_string()));
        self
    }

    pub fn with_bypass_rule_sets(mut self, sets: Vec<ApiBypassRuleSet>) -> Self {
        let mut seen = std::collections::HashSet::new();
        self.bypass_rule_sets = sets
            .into_iter()
            .filter(|s| seen.insert(s.tag.clone()))
            .collect();
        self
    }

    fn hysteria2(profile: &ProxyProfile, bypass: &[ApiBypassRuleSet]) -> Self {
        let ProxyProfile::Hysteria2 {
            server,
            port,
            password,
            tls_server_name,
            alpn,
            obfs_password,
            up_mbps,
            down_mbps,
            ..
        } = profile
        else {
            unreachable!()
        };
        let alpn = if alpn.is_empty() {
            vec!["h3".into()]
        } else {
            alpn.clone()
        };
        let mut outbound = Map::new();
        outbound.insert("type".into(), json!("hysteria2"));
        outbound.insert("tag".into(), json!(SingBoxTags::PROXY));
        outbound.insert("server".into(), json!(server));
        outbound.insert("server_port".into(), json!(*port));
        outbound.insert("password".into(), json!(password));
        outbound.insert("udp_fragment".into(), json!(true));
        outbound.insert(
            "tls".into(),
            json!({"enabled": true, "server_name": tls_server_name, "alpn": alpn}),
        );
        outbound.insert("domain_resolver".into(), domain_resolver());
        if let Some(obfs) = obfs_password.as_ref().filter(|s| !s.is_empty()) {
            outbound.insert(
                "obfs".into(),
                json!({"type": "salamander", "password": obfs}),
            );
        }
        if let Some(u) = up_mbps.filter(|&v| v > 0) {
            outbound.insert("up_mbps".into(), json!(u));
        }
        if let Some(d) = down_mbps.filter(|&v| v > 0) {
            outbound.insert("down_mbps".into(), json!(d));
        }
        of(
            server,
            outbound,
            bootstrap_domains(server, tls_server_name),
            bypass,
        )
    }

    fn trojan(profile: &ProxyProfile, bypass: &[ApiBypassRuleSet]) -> Self {
        let ProxyProfile::Trojan {
            server,
            port,
            password,
            tls_server_name,
            ..
        } = profile
        else {
            unreachable!()
        };
        let mut outbound = Map::new();
        outbound.insert("type".into(), json!("trojan"));
        outbound.insert("tag".into(), json!(SingBoxTags::PROXY));
        outbound.insert("server".into(), json!(server));
        outbound.insert("server_port".into(), json!(*port));
        outbound.insert("password".into(), json!(password));
        outbound.insert(
            "tls".into(),
            json!({"enabled": true, "server_name": tls_server_name}),
        );
        outbound.insert("multiplex".into(), json!({"enabled": true}));
        outbound.insert("domain_resolver".into(), domain_resolver());
        of(
            server,
            outbound,
            bootstrap_domains(server, tls_server_name),
            bypass,
        )
    }

    fn vless_reality(profile: &ProxyProfile, bypass: &[ApiBypassRuleSet]) -> Self {
        let ProxyProfile::VlessReality {
            server,
            port,
            uuid,
            tls_server_name,
            public_key,
            short_id,
            flow,
            ..
        } = profile
        else {
            unreachable!()
        };
        let bootstrap = if is_hostname(server) {
            vec![server.trim().to_string()]
        } else {
            Vec::new()
        };
        let mut outbound = Map::new();
        outbound.insert("type".into(), json!("vless"));
        outbound.insert("tag".into(), json!(SingBoxTags::PROXY));
        outbound.insert("server".into(), json!(server));
        outbound.insert("server_port".into(), json!(*port));
        outbound.insert("uuid".into(), json!(uuid));
        outbound.insert(
            "tls".into(),
            json!({
                "enabled": true,
                "server_name": tls_server_name,
                "utls": {"enabled": true, "fingerprint": "chrome"},
                "reality": {"enabled": true, "public_key": public_key, "short_id": short_id},
            }),
        );
        outbound.insert("domain_resolver".into(), domain_resolver());
        if !flow.trim().is_empty() {
            outbound.insert("flow".into(), json!(flow));
        }
        of(server, outbound, bootstrap, bypass)
    }
}

fn of(
    uplink: &str,
    outbound: Map<String, Value>,
    bootstrap: Vec<String>,
    bypass: &[ApiBypassRuleSet],
) -> SingBoxConnectPlan {
    SingBoxConnectPlan {
        uplink_host: uplink.to_string(),
        proxy_outbound: outbound,
        direct_ips: direct_ips(uplink),
        tun: SingBoxTunOptions {
            dns_final: SingBoxTags::DNS_REMOTE.into(),
            bootstrap_domains: bootstrap,
        },
        bypass_rule_sets: bypass.to_vec(),
    }
}

fn domain_resolver() -> Value {
    json!({"server": SingBoxTags::DNS_DIRECT, "strategy": "ipv4_only"})
}

fn bootstrap_domains(server: &str, sni: &str) -> Vec<String> {
    let mut out = Vec::new();
    let sni = sni.trim();
    if !sni.is_empty() {
        out.push(sni.to_string());
    }
    if is_hostname(server) {
        let s = server.trim();
        if !out.iter().any(|x| x.eq_ignore_ascii_case(s)) {
            out.push(s.to_string());
        }
    }
    out
}

fn direct_ips(host: &str) -> Vec<String> {
    let t = host.trim();
    if is_literal_ipv4(t) {
        vec![t.to_string()]
    } else {
        Vec::new()
    }
}

pub fn is_literal_ipv4(s: &str) -> bool {
    let parts: Vec<_> = s.split('.').collect();
    if parts.len() != 4 {
        return false;
    }
    parts.iter().all(|p| p.parse::<u8>().is_ok())
}

pub fn is_hostname(s: &str) -> bool {
    let t = s.trim();
    !t.is_empty() && !is_literal_ipv4(t)
}

impl ApiBypassRuleSet {
    pub fn is_geosite(&self) -> bool {
        self.tag.trim().to_ascii_lowercase().starts_with("geosite")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hy2_outbound_shape() {
        let p = ProxyProfile::Hysteria2 {
            display_name: "t".into(),
            server: "hy2.example.com".into(),
            port: 443,
            password: "pw".into(),
            tls_server_name: "sni.example.com".into(),
            alpn: vec![],
            obfs_password: Some("obfs".into()),
            up_mbps: Some(10),
            down_mbps: Some(0),
        };
        let plan = SingBoxConnectPlan::from_profile(&p, &[]);
        assert_eq!(plan.proxy_outbound["type"], "hysteria2");
        assert_eq!(plan.proxy_outbound["udp_fragment"], true);
        assert!(plan.proxy_outbound.get("down_mbps").is_none());
        assert_eq!(plan.proxy_outbound["up_mbps"], 10);
        assert!(plan.direct_ips.is_empty());
    }

    #[test]
    fn resolved_uplink_keeps_host() {
        let p = ProxyProfile::Trojan {
            display_name: "t".into(),
            server: "tr.example.com".into(),
            port: 443,
            password: "pw".into(),
            tls_server_name: "sni".into(),
        };
        let plan = SingBoxConnectPlan::from_profile(&p, &[]).with_resolved_uplink("1.2.3.4");
        assert_eq!(plan.uplink_host, "tr.example.com");
        assert_eq!(plan.proxy_outbound["server"], "1.2.3.4");
        assert!(plan.proxy_outbound["multiplex"]["enabled"]
            .as_bool()
            .unwrap());
    }

    #[test]
    fn vless_bootstrap_server_only() {
        let p = ProxyProfile::VlessReality {
            display_name: "t".into(),
            server: "vless.example.com".into(),
            port: 443,
            uuid: "u".into(),
            tls_server_name: "www.cloudflare.com".into(),
            public_key: "pk".into(),
            short_id: "si".into(),
            flow: "xtls-rprx-vision".into(),
        };
        let plan = SingBoxConnectPlan::from_profile(&p, &[]);
        assert_eq!(plan.tun.bootstrap_domains, vec!["vless.example.com"]);
        assert!(plan.proxy_outbound.get("multiplex").is_none());
        assert!(plan.proxy_outbound.get("network").is_none());
    }
}

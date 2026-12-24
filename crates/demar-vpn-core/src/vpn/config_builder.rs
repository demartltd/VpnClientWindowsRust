//! Sing-box TUN config JSON — parity C# `SingBoxConfigBuilder`.

use serde_json::{json, Map, Value};

use crate::domain::vpn::plan::SingBoxConnectPlan;
use crate::domain::vpn::tags::SingBoxTags;
use crate::domain::vpn::tun::{exe, TunBypassOptions};

use super::rule_sets;

const TUN_EXCLUDE: &[&str] = &[
    "127.0.0.0/8",
    "::1/128",
    "10.0.0.0/8",
    "172.16.0.0/12",
    "192.168.0.0/16",
    "169.254.0.0/16",
];

/// ULA on TUN so Windows `strict_route` does not install a blanket WFP "block ipv6"
/// filter (that also kills IPv6 loopback `::1` used by Unreal Zen, Node, Vite, etc.).
/// Traffic still stays IPv4-first: no IPv6 `route_address`, and route rejects ip_version 6.
const TUN_ADDRESS: &[&str] = &["172.19.0.1/30", "fdfe:dcba:9876::1/126"];

pub fn build_tun_config_json(
    plan: &SingBoxConnectPlan,
    bypass: &TunBypassOptions,
    ads: bool,
    tun_name: &str,
    mtu: i32,
    log_level: &str,
) -> String {
    let bootstrap = cleaned_domains(&plan.tun.bootstrap_domains);
    let bypass_exes = self_bypass_exes(&bypass.bypass_exes);
    let bypass_hosts = cleaned_domains(&bypass.bypass_hosts);
    let rule_sets = &plan.bypass_rule_sets;

    let cfg = json!({
        "log": {"level": log_level, "timestamp": true},
        "dns": make_dns(&plan.tun.dns_final, &bootstrap, rule_sets, &bypass_exes, &bypass_hosts, ads),
        "inbounds": [
            make_tun(tun_name, mtu, &plan.direct_ips),
            {
                "type": "mixed",
                "tag": SingBoxTags::DIAG_INBOUND,
                "listen": SingBoxTags::DIAG_LISTEN_HOST,
                "listen_port": SingBoxTags::DIAG_LISTEN_PORT,
            }
        ],
        "route": make_route(&plan.direct_ips, &bootstrap, rule_sets, &bypass_exes, &bypass_hosts, ads),
        "outbounds": [
            Value::Object(plan.proxy_outbound.clone()),
            {"type": "direct", "tag": SingBoxTags::DIRECT}
        ],
        "experimental": {
            "clash_api": {
                "external_controller": format!("{}:{}", SingBoxTags::CLASH_API_HOST, SingBoxTags::CLASH_API_PORT)
            },
            "cache_file": {"enabled": true, "store_dns": true}
        }
    });
    serde_json::to_string_pretty(&cfg).unwrap_or_else(|_| "{}".into())
}

/// Inject `log.output` + `cache_file.path` (compact JSON for disk).
pub fn inject_runtime_paths(config_json: &str, log_path: &str, cache_path: &str) -> String {
    let mut v: Value = serde_json::from_str(config_json).unwrap_or_else(|_| json!({}));
    let obj = v.as_object_mut().unwrap();
    let log = obj.entry("log").or_insert_with(|| json!({}));
    if let Some(m) = log.as_object_mut() {
        m.insert("output".into(), json!(log_path));
    }
    let exp = obj.entry("experimental").or_insert_with(|| json!({}));
    if let Some(m) = exp.as_object_mut() {
        let cache = m
            .entry("cache_file")
            .or_insert_with(|| json!({"enabled": true, "store_dns": true}));
        if let Some(c) = cache.as_object_mut() {
            c.insert("enabled".into(), json!(true));
            c.insert("store_dns".into(), json!(true));
            c.insert("path".into(), json!(cache_path));
        }
    }
    serde_json::to_string(&v).unwrap_or_else(|_| config_json.to_string())
}

fn make_dns(
    dns_final: &str,
    bootstrap: &[String],
    rule_sets: &[crate::domain::vpn::ApiBypassRuleSet],
    bypass_exes: &[String],
    bypass_hosts: &[String],
    ads: bool,
) -> Value {
    let mut rules = vec![
        json!({"query_type": ["PTR"], "action": "reject", "method": "drop"}),
        json!({"domain": ["localhost"], "action": "predefined", "answer": ["localhost. IN A 127.0.0.1"]}),
    ];
    if !bypass_exes.is_empty() {
        rules.push(dns_route("process_name", bypass_exes));
    }
    if !bootstrap.is_empty() {
        rules.push(dns_route("domain", bootstrap));
    }
    if ads {
        rules.push(ads_reject());
    }
    if !bypass_hosts.is_empty() {
        rules.push(dns_route("domain_suffix", bypass_hosts));
    }
    for rs in rule_sets.iter().filter(|r| r.is_geosite()) {
        rules.push(dns_route("rule_set", &[rs.tag.clone()]));
    }
    json!({
        "servers": [
            {"type": "udp", "tag": SingBoxTags::DNS_DIRECT, "server": "1.1.1.1"},
            {"type": "https", "tag": SingBoxTags::DNS_REMOTE, "server": "1.1.1.1",
             "detour": SingBoxTags::PROXY, "connect_timeout": "8s"}
        ],
        "rules": rules,
        "final": dns_final,
        "strategy": "ipv4_only",
        "reverse_mapping": true,
        "optimistic": true
    })
}

fn make_route(
    direct_ips: &[String],
    bootstrap: &[String],
    rule_sets: &[crate::domain::vpn::ApiBypassRuleSet],
    bypass_exes: &[String],
    bypass_hosts: &[String],
    ads: bool,
) -> Value {
    let mut rules = Vec::new();
    // Diag before process bypass: GUI CONNECT to :10808 must use PROXY (exit IP),
    // not Direct — otherwise Service Menu geo shows the physical ISP country.
    rules.push(out_route(
        "inbound",
        &[SingBoxTags::DIAG_INBOUND.into()],
        SingBoxTags::PROXY,
    ));
    // ::1 before global IPv6 reject — keep localhost; reject other v6 before any
    // direct/bypass so Happy Eyeballs cannot dial unreachable AAAA via direct.
    rules.push(out_route(
        "ip_cidr",
        &["::1/128".into()],
        SingBoxTags::DIRECT,
    ));
    rules.push(json!({"ip_version": 6, "action": "reject", "method": "default"}));
    if !bypass_exes.is_empty() {
        rules.push(out_route("process_name", bypass_exes, SingBoxTags::DIRECT));
    }
    rules.push(out_route(
        "ip_cidr",
        &["127.0.0.0/8".into()],
        SingBoxTags::DIRECT,
    ));
    rules.push(json!({"ip_is_private": true, "action": "route", "outbound": SingBoxTags::DIRECT}));
    for rs in rule_sets.iter().filter(|r| !r.is_geosite()) {
        rules.push(out_route(
            "rule_set",
            &[rs.tag.clone()],
            SingBoxTags::DIRECT,
        ));
    }
    for ip in direct_ips {
        rules.push(out_route(
            "ip_cidr",
            &[format!("{ip}/32")],
            SingBoxTags::DIRECT,
        ));
    }
    rules.push(
        json!({"inbound": [SingBoxTags::TUN_INBOUND], "action": "sniff", "timeout": "300ms"}),
    );
    rules.push(json!({"protocol": "dns", "action": "hijack-dns"}));
    rules.push(json!({"network": ["udp"], "port": [443], "action": "reject", "method": "default"}));
    if ads {
        rules.push(ads_reject());
    }
    for rs in rule_sets.iter().filter(|r| r.is_geosite()) {
        rules.push(out_route(
            "rule_set",
            &[rs.tag.clone()],
            SingBoxTags::DIRECT,
        ));
    }
    if !bypass_hosts.is_empty() {
        rules.push(out_route(
            "domain_suffix",
            bypass_hosts,
            SingBoxTags::DIRECT,
        ));
    }
    if !bootstrap.is_empty() {
        rules.push(out_route("domain", bootstrap, SingBoxTags::DIRECT));
    }
    rules.push(out_route(
        "inbound",
        &[SingBoxTags::TUN_INBOUND.into()],
        SingBoxTags::PROXY,
    ));

    let mut route = Map::new();
    route.insert("auto_detect_interface".into(), json!(true));
    route.insert(
        "default_domain_resolver".into(),
        json!({"server": SingBoxTags::DNS_DIRECT, "strategy": "ipv4_only"}),
    );
    route.insert("final".into(), json!(SingBoxTags::PROXY));
    route.insert("rules".into(), Value::Array(rules));
    if !rule_sets.is_empty() || ads {
        let mut sets = Vec::new();
        for rs in rule_sets {
            sets.push(local_rule_set(&rs.tag));
        }
        if ads {
            sets.push(local_rule_set(SingBoxTags::ADS_RULE_SET));
        }
        route.insert("rule_set".into(), Value::Array(sets));
    }
    Value::Object(route)
}

fn make_tun(tun_name: &str, mtu: i32, direct_ips: &[String]) -> Value {
    let mut exclude: Vec<Value> = TUN_EXCLUDE.iter().map(|c| json!(c)).collect();
    for ip in direct_ips {
        exclude.push(json!(format!("{ip}/32")));
    }
    json!({
        "type": "tun",
        "tag": SingBoxTags::TUN_INBOUND,
        "interface_name": tun_name,
        "mtu": mtu.min(1400),
        "auto_route": true,
        "strict_route": true,
        "address": TUN_ADDRESS,
        "stack": "system",
        "udp_timeout": "5m",
        "endpoint_independent_nat": false,
        "route_address": ["0.0.0.0/1", "128.0.0.0/1"],
        "route_exclude_address": exclude
    })
}

fn ads_reject() -> Value {
    json!({"rule_set": [SingBoxTags::ADS_RULE_SET], "action": "reject", "no_drop": true})
}

fn local_rule_set(tag: &str) -> Value {
    json!({
        "tag": tag,
        "type": "local",
        "format": "binary",
        "path": rule_sets::path_string(tag)
    })
}

fn dns_route(key: &str, vals: &[String]) -> Value {
    json!({key: vals, "action": "route", "server": SingBoxTags::DNS_DIRECT})
}

fn out_route(key: &str, vals: &[String], outbound: &str) -> Value {
    json!({key: vals, "action": "route", "outbound": outbound})
}

fn self_bypass_exes(user: &[String]) -> Vec<String> {
    let mut out: Vec<String> = user
        .iter()
        .map(|s| exe::normalize(s))
        .filter(|s| !s.is_empty())
        .collect();
    out.push(exe::SING_BOX.into());
    out.push("demarvpn.exe".into());
    if let Some(self_name) = std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name().map(|s| s.to_string_lossy().to_lowercase()))
        .filter(|s| !s.is_empty())
    {
        out.push(self_name);
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|x| seen.insert(x.to_ascii_lowercase()));
    out
}

fn cleaned_domains(raw: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for s in raw {
        let t = s.trim().trim_matches('.').to_string();
        if t.is_empty() {
            continue;
        }
        if seen.insert(t.to_ascii_lowercase()) {
            out.push(t);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::vpn::plan::SingBoxConnectPlan;
    use crate::domain::vpn::ProxyProfile;
    use crate::TunInterface;

    fn hy2_plan() -> SingBoxConnectPlan {
        SingBoxConnectPlan::from_profile(
            &ProxyProfile::Hysteria2 {
                display_name: "t".into(),
                server: "hy2.example.com".into(),
                port: 443,
                password: "secret".into(),
                tls_server_name: "sni.example.com".into(),
                alpn: vec!["h3".into()],
                obfs_password: Some("obfs".into()),
                up_mbps: None,
                down_mbps: None,
            },
            &[],
        )
    }

    #[test]
    fn tun_strict_and_diag() {
        let j = build_tun_config_json(
            &hy2_plan(),
            &TunBypassOptions::default(),
            false,
            TunInterface::NAME,
            TunInterface::MTU,
            "warning",
        );
        assert!(j.contains("\"strict_route\": true"));
        assert!(j.contains("\"listen_port\": 10808"));
        assert!(j.contains("\"stack\": \"system\""));
        assert!(j.contains("sing-box.exe"));
        assert!(j.contains("demarvpn.exe"));
        assert!(j.contains("\"type\": \"hysteria2\""));
        assert!(j.contains("salamander"));
        assert!(j.contains("hijack-dns"));
        assert!(j.contains("300ms"));
        assert!(!j.contains("override_android_vpn"));
        // IPv6 ULA + ::1 exclude: avoid WFP blanket IPv6 block under strict_route.
        assert!(j.contains("fdfe:dcba:9876::1/126"));
        assert!(j.contains("::1/128"));
        assert!(j.contains("172.19.0.1/30"));
    }

    #[test]
    fn process_before_sniff() {
        let j = build_tun_config_json(
            &hy2_plan(),
            &TunBypassOptions::default(),
            false,
            TunInterface::NAME,
            TunInterface::MTU,
            "warning",
        );
        let p = j.find("process_name").unwrap();
        let s = j.find("\"action\": \"sniff\"").unwrap();
        assert!(p < s);
    }

    #[test]
    fn diag_inbound_before_process_bypass() {
        let j: Value = serde_json::from_str(&build_tun_config_json(
            &hy2_plan(),
            &TunBypassOptions::default(),
            false,
            TunInterface::NAME,
            TunInterface::MTU,
            "warning",
        ))
        .unwrap();
        let rules = j["route"]["rules"].as_array().expect("route.rules");
        let first = rules[0].as_object().unwrap();
        assert_eq!(
            first.get("inbound").and_then(|v| v[0].as_str()),
            Some(SingBoxTags::DIAG_INBOUND),
            "first route rule must be diag-in → proxy"
        );
        assert_eq!(
            first.get("outbound").and_then(|v| v.as_str()),
            Some(SingBoxTags::PROXY)
        );
    }

    #[test]
    fn ipv6_reject_right_after_localhost() {
        let j: Value = serde_json::from_str(&build_tun_config_json(
            &hy2_plan(),
            &TunBypassOptions::default(),
            false,
            TunInterface::NAME,
            TunInterface::MTU,
            "warning",
        ))
        .unwrap();
        let rules = j["route"]["rules"].as_array().expect("route.rules");
        let localhost = rules[1].as_object().unwrap();
        assert_eq!(
            localhost.get("ip_cidr").and_then(|v| v[0].as_str()),
            Some("::1/128")
        );
        assert_eq!(
            localhost.get("outbound").and_then(|v| v.as_str()),
            Some(SingBoxTags::DIRECT)
        );
        let v6 = rules[2].as_object().unwrap();
        assert_eq!(v6.get("ip_version").and_then(|v| v.as_i64()), Some(6));
        assert_eq!(v6.get("action").and_then(|v| v.as_str()), Some("reject"));
        // ULA kept for ::1 under strict_route WFP.
        let tun = &j["inbounds"][0];
        assert!(tun["address"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a.as_str() == Some("fdfe:dcba:9876::1/126")));
    }

    #[test]
    fn auto_detect_and_uplink_exclude() {
        let plan = hy2_plan().with_extra_direct_ips(["1.2.3.4"]);
        let j: Value = serde_json::from_str(&build_tun_config_json(
            &plan,
            &TunBypassOptions::default(),
            false,
            TunInterface::NAME,
            TunInterface::MTU,
            "warning",
        ))
        .unwrap();
        assert_eq!(j["route"]["auto_detect_interface"], true);
        let exclude = j["inbounds"][0]["route_exclude_address"]
            .as_array()
            .expect("route_exclude_address");
        assert!(
            exclude.iter().any(|v| v.as_str() == Some("1.2.3.4/32")),
            "uplink IP must stay off TUN: {exclude:?}"
        );
    }

    #[test]
    fn inject_paths() {
        let j = inject_runtime_paths("{}", r"C:\a\log.txt", r"C:\a\cache.db");
        assert!(j.contains("output") && j.contains("cache.db"));
    }

    #[test]
    fn inject_unicode_paths() {
        let j = inject_runtime_paths(
            "{}",
            r"D:\Инструменты\Demar VPN\sing-box.log",
            r"D:\Инструменты\Demar VPN\cache.db",
        );
        assert!(j.contains("Инструменты"));
        assert!(j.contains("Demar VPN"));
    }
}

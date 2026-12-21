//! POST /vpn/servers — parity C# `ServersApi`.

use serde_json::{Map, Value};

use crate::app_log;
use crate::domain::vpn::{ApiBypassRuleSet, ProxyProfile, ServerProfile, ServerProtocol};
use crate::http::{self, ApiError};

#[derive(Debug, Clone)]
pub struct ServersListResult {
    pub vpn_subscription: Option<String>,
    pub vpn_expires_at: Option<String>,
    pub servers: Vec<ServerProfile>,
    pub traffic_exceeded: bool,
    pub raw_json: String,
}

pub fn fetch(user_id: &str, login_at: &str, log_skip: bool) -> Result<ServersListResult, ApiError> {
    let map = http::post_json(
        &http::url(http::vpn_base(), "/vpn/servers"),
        &http::session_body(user_id, login_at),
    )?;
    Ok(parse_servers_response(&Value::Object(map), log_skip))
}

fn parse_servers_response(json: &Value, log_skip: bool) -> ServersListResult {
    let obj = json.as_object().cloned().unwrap_or_default();
    let mut profiles = Vec::new();
    if let Some(Value::Array(arr)) = obj.get("servers") {
        for item in arr {
            let Some(item) = item.as_object() else {
                continue;
            };
            match parse_server_item(item) {
                Some(p) => profiles.push(p),
                None => app_log::append_ok(
                    log_skip,
                    &format!(
                        "servers: skip unsupported protocol={} name={}",
                        http::opt_str(item, "protocol").unwrap_or_default(),
                        http::opt_str(item, "name").unwrap_or_default()
                    ),
                ),
            }
        }
    }
    ServersListResult {
        vpn_subscription: http::opt_str(&obj, "vpnSubscription"),
        vpn_expires_at: http::opt_str(&obj, "vpnExpiresAt"),
        servers: profiles,
        traffic_exceeded: matches!(obj.get("trafficExceeded"), Some(Value::Bool(true))),
        raw_json: Value::Object(obj).to_string(),
    }
}

pub fn parse_servers_raw(raw: &str) -> Option<ServersListResult> {
    let v: Value = serde_json::from_str(raw).ok()?;
    Some(parse_servers_response(&v, false))
}

fn parse_server_item(item: &Map<String, Value>) -> Option<ServerProfile> {
    let id = http::opt_str(item, "id")?;
    let name = http::opt_str(item, "name")?;
    let protocol = ServerProtocol::from_api(http::opt_str(item, "protocol")?.as_str())?;
    let city = http::opt_str(item, "city");
    let config_raw = http::opt_str(item, "clientConfigJson");
    if config_raw
        .as_deref()
        .map(str::trim)
        .unwrap_or("")
        .is_empty()
    {
        return Some(preview(protocol, &id, &name, city));
    }
    let config: Value = serde_json::from_str(config_raw.as_deref()?).ok()?;
    let config = config.as_object()?;
    match protocol {
        ServerProtocol::Hysteria2 => parse_hysteria2(&id, &name, city, config),
        ServerProtocol::Trojan => parse_trojan(&id, &name, city, config),
        ServerProtocol::VlessReality => parse_vless(&id, &name, city, config),
    }
}

fn preview(protocol: ServerProtocol, id: &str, name: &str, city: Option<String>) -> ServerProfile {
    ServerProfile::from_tag(
        ProxyProfile::empty_preview(protocol, name),
        city,
        Some(id.into()),
        vec![],
        None,
    )
}

fn parse_hysteria2(
    id: &str,
    name: &str,
    city: Option<String>,
    config: &Map<String, Value>,
) -> Option<ServerProfile> {
    let hy2 = first_outbound(config, "hysteria2")?;
    let (server, port) = dial_fields(hy2)?;
    let password = http::opt_str(hy2, "password").unwrap_or_default();
    let tls = hy2.get("tls").and_then(|v| v.as_object());
    let tls_name = tls_server_name(tls, &server);
    let alpn = tls
        .and_then(|t| t.get("alpn"))
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|a| a.as_str())
                .filter(|s| !s.trim().is_empty())
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let obfs = hy2
        .get("obfs")
        .and_then(|v| v.as_object())
        .and_then(|o| http::opt_str(o, "password"));
    let city = http::opt_str(hy2, "city").or(city);
    Some(ServerProfile::from_tag(
        ProxyProfile::Hysteria2 {
            display_name: name.into(),
            server,
            port,
            password,
            tls_server_name: tls_name,
            alpn,
            obfs_password: obfs,
            up_mbps: positive_mbps(hy2, "up_mbps"),
            down_mbps: positive_mbps(hy2, "down_mbps"),
        },
        city,
        Some(id.into()),
        parse_bypass(config),
        None,
    ))
}

fn parse_trojan(
    id: &str,
    name: &str,
    city: Option<String>,
    config: &Map<String, Value>,
) -> Option<ServerProfile> {
    let trojan = first_outbound(config, "trojan")?;
    let (server, port) = dial_fields(trojan)?;
    let password = http::opt_str(trojan, "password").unwrap_or_default();
    let tls = trojan.get("tls").and_then(|v| v.as_object());
    let tls_name = tls_server_name(tls, &server);
    let city = http::opt_str(trojan, "city").or(city);
    Some(ServerProfile::from_tag(
        ProxyProfile::Trojan {
            display_name: name.into(),
            server,
            port,
            password,
            tls_server_name: tls_name,
        },
        city,
        Some(id.into()),
        parse_bypass(config),
        None,
    ))
}

fn parse_vless(
    id: &str,
    name: &str,
    city: Option<String>,
    config: &Map<String, Value>,
) -> Option<ServerProfile> {
    let vless = first_outbound(config, "vless")?;
    let (server, port) = dial_fields(vless)?;
    let uuid = http::opt_str(vless, "uuid").unwrap_or_default();
    let tls = vless.get("tls").and_then(|v| v.as_object());
    let reality = tls
        .and_then(|t| t.get("reality"))
        .and_then(|v| v.as_object());
    let public_key = reality.and_then(|r| http::opt_str(r, "public_key"))?;
    let short_id = reality.and_then(|r| http::opt_str(r, "short_id"))?;
    if public_key.trim().is_empty() || short_id.trim().is_empty() {
        return None;
    }
    let tls_name = tls_server_name(tls, "www.cloudflare.com");
    let flow = http::opt_str(vless, "flow")
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "xtls-rprx-vision".into());
    let city = http::opt_str(vless, "city").or(city);
    Some(ServerProfile::from_tag(
        ProxyProfile::VlessReality {
            display_name: name.into(),
            server,
            port,
            uuid,
            tls_server_name: tls_name,
            public_key,
            short_id,
            flow,
        },
        city,
        Some(id.into()),
        parse_bypass(config),
        None,
    ))
}

fn first_outbound<'a>(config: &'a Map<String, Value>, ty: &str) -> Option<&'a Map<String, Value>> {
    let arr = config.get("outbounds")?.as_array()?;
    arr.iter()
        .filter_map(|v| v.as_object())
        .find(|o| http::opt_str(o, "type").as_deref() == Some(ty))
}

fn dial_fields(outbound: &Map<String, Value>) -> Option<(String, u16)> {
    let server = http::opt_str(outbound, "server")?;
    let port = http::opt_i32(outbound, "server_port").filter(|&p| p > 0)? as u16;
    Some((server, port))
}

fn tls_server_name(tls: Option<&Map<String, Value>>, fallback: &str) -> String {
    tls.and_then(|t| http::opt_str(t, "server_name"))
        .unwrap_or_else(|| fallback.to_string())
}

fn positive_mbps(obj: &Map<String, Value>, key: &str) -> Option<i32> {
    http::opt_i32(obj, key).filter(|&v| v > 0)
}

fn parse_bypass(config: &Map<String, Value>) -> Vec<ApiBypassRuleSet> {
    let Some(route) = config.get("route").and_then(|v| v.as_object()) else {
        return vec![];
    };
    let Some(arr) = route.get("rule_set").and_then(|v| v.as_array()) else {
        return vec![];
    };
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for node in arr {
        let Some(item) = node.as_object() else {
            continue;
        };
        let Some(tag) = http::opt_str(item, "tag").map(|s| s.trim().to_string()) else {
            continue;
        };
        let Some(url) = http::opt_str(item, "url").map(|s| s.trim().to_string()) else {
            continue;
        };
        if tag.is_empty() || url.is_empty() {
            continue;
        }
        let ty = http::opt_str(item, "type").unwrap_or_else(|| "remote".into());
        let format = http::opt_str(item, "format").unwrap_or_else(|| "binary".into());
        if ty != "remote" || format != "binary" {
            continue;
        }
        if seen.insert(tag.clone()) {
            out.push(ApiBypassRuleSet { tag });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_hy2_locked_and_vless() {
        let raw = r#"{
          "vpnSubscription":"plus",
          "trafficExceeded":false,
          "servers":[
            {"id":"a","name":"US-FREE-1","protocol":"hysteria2","city":"NYC"},
            {"id":"b","name":"DE-PLUS-2","protocol":"trojan","city":"FRA",
             "clientConfigJson":"{\"outbounds\":[{\"type\":\"trojan\",\"server\":\"1.2.3.4\",\"server_port\":443,\"password\":\"pw\",\"tls\":{\"server_name\":\"t.example\"}}]}"},
            {"id":"c","name":"NL-VIP-1","protocol":"vless_reality","city":"AMS",
             "clientConfigJson":"{\"outbounds\":[{\"type\":\"vless\",\"server\":\"5.6.7.8\",\"server_port\":443,\"uuid\":\"u\",\"tls\":{\"server_name\":\"v.example\",\"reality\":{\"public_key\":\"pk\",\"short_id\":\"sid\"}}}],\"route\":{\"rule_set\":[{\"tag\":\"geoip-nl\",\"type\":\"remote\",\"format\":\"binary\",\"url\":\"https://x\"}]}}"}
          ]
        }"#;
        let r = parse_servers_raw(raw).unwrap();
        assert_eq!(r.servers.len(), 3);
        assert!(r.servers[0].is_locked());
        assert!(!r.servers[1].is_locked());
        assert_eq!(r.servers[1].protocol(), ServerProtocol::Trojan);
        assert_eq!(r.servers[2].protocol(), ServerProtocol::VlessReality);
        assert_eq!(
            r.servers[2].bypass_rule_sets[0]
                .geoip_country_code()
                .as_deref(),
            Some("NL")
        );
    }
}

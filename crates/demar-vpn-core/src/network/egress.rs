//! Public egress diagnostics — parity C# `PublicEgressDiagnostics`.

use std::sync::{mpsc, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;
use ureq::{config::IpFamily, Agent};

use crate::country;
use super::probe::{self, probe_host, EgressHostProbe};
use super::route_snapshot::{self, EgressRouteSnapshot};
use super::tunnel_diag::{self, TRACE_IP_URL};

pub const PROBE_HOSTS: &[&str] = &[
    "github.com",
    "bing.com",
    "ya.ru",
    "vk.ru",
    "x.com",
    "bbc.com",
    "www.gov.cn",
];

const GEO_BUDGET: Duration = Duration::from_secs(8);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EgressRouteKind {
    Direct,
    DemarVpn,
    OtherVpn,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicEgressInfo {
    pub ip: String,
    pub country: String,
    /// `AS12345` or `"—"`.
    pub asn: String,
}

impl PublicEgressInfo {
    fn fallback() -> Self {
        Self {
            ip: "localhost".into(),
            country: "Unknown".into(),
            asn: "—".into(),
        }
    }

    fn with_ip_country(ip: String, country: String) -> Self {
        Self {
            ip,
            country,
            asn: "—".into(),
        }
    }
}

pub fn classify_route(demar_connected: bool, snapshot: Option<EgressRouteSnapshot>) -> EgressRouteKind {
    let demar = demar_connected || snapshot.map(|s| s.demar_connected).unwrap_or(false);
    if demar {
        return EgressRouteKind::DemarVpn;
    }
    if snapshot.map(|s| s.os_vpn_active).unwrap_or(false) {
        return EgressRouteKind::OtherVpn;
    }
    EgressRouteKind::Direct
}

pub fn should_use_tunnel(route: EgressRouteKind) -> bool {
    route == EgressRouteKind::DemarVpn
}

pub fn route_label(route: EgressRouteKind) -> &'static str {
    match route {
        EgressRouteKind::Direct => "Direct",
        EgressRouteKind::DemarVpn => "Demar VPN",
        EgressRouteKind::OtherVpn => "VPN",
    }
}

pub fn probe_label(probe: EgressHostProbe) -> String {
    format!(
        "TCP {} · TLS {} · HTTPS {}",
        ms(probe.tcp_ms),
        ms(probe.tls_ms),
        ms(probe.https_ms)
    )
}

fn ms(v: u32) -> String {
    if v > 0 {
        v.to_string()
    } else {
        "0".into()
    }
}

pub fn censor_public_ipv4(ip: &str) -> String {
    if ip == "localhost" || ip == "127.0.0.1" {
        return "localhost".into();
    }
    let parts: Vec<_> = ip.split('.').collect();
    if parts.len() == 4 {
        format!("**.***.{}.{}", parts[2], parts[3])
    } else {
        "**.***".into()
    }
}

pub fn resolve_route(demar_connected: bool) -> EgressRouteKind {
    let snapshot = route_snapshot::capture(demar_connected);
    classify_route(demar_connected, Some(snapshot))
}

pub fn fetch_geo(use_tunnel: bool) -> PublicEgressInfo {
    let deadline = Instant::now() + GEO_BUDGET;
    let mut info = if use_tunnel {
        first_geo(deadline, &[|| fetch_cloudflare_trace(true)])
    } else {
        first_geo(
            deadline,
            &[
                || fetch_cloudflare_trace(false),
                fetch_ipwhois,
                fetch_ipapi,
                fetch_ipify_then_whois,
            ],
        )
    }
    .unwrap_or_else(PublicEgressInfo::fallback);
    if info.asn == "—" && is_public_ipv4(&info.ip) && Instant::now() < deadline {
        if let Some(asn) = enrich_asn(&info.ip, use_tunnel) {
            info.asn = asn;
        }
    }
    crate::app_log::append(&format!(
        "egress: geo tunnel={use_tunnel} ip={} country={}",
        info.ip, info.country
    ));
    info
}

/// Probe all Service Menu hosts (parallel). `on_ready(index, probe)` for progressive UI.
pub fn probe_all_hosts(mut on_ready: impl FnMut(usize, EgressHostProbe)) {
    let (tx, rx) = mpsc::channel();
    let handles: Vec<_> = PROBE_HOSTS
        .iter()
        .enumerate()
        .map(|(i, host)| {
            let tx = tx.clone();
            let host = *host;
            thread::spawn(move || {
                let _ = tx.send((i, probe_host(host)));
            })
        })
        .collect();
    drop(tx);
    for (i, probe) in rx {
        on_ready(i, probe);
    }
    for h in handles {
        let _ = h.join();
    }
}

fn first_geo(
    deadline: Instant,
    fetches: &[fn() -> Option<PublicEgressInfo>],
) -> Option<PublicEgressInfo> {
    for fetch in fetches {
        if Instant::now() >= deadline {
            break;
        }
        if let Some(info) = fetch() {
            return Some(info);
        }
    }
    None
}

fn direct_agent() -> &'static Agent {
    static AGENT: OnceLock<Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        Agent::config_builder()
            .timeout_global(Some(Duration::from_millis(probe::TIMEOUT_MS)))
            .http_status_as_error(false)
            .proxy(None)
            .ip_family(IpFamily::Ipv4Only)
            .user_agent("DemarVpn/1.0")
            .build()
            .new_agent()
    })
}

fn http_get(url: &str) -> Option<String> {
    let mut resp = direct_agent().get(url).call().ok()?;
    if !(200..300).contains(&resp.status().as_u16()) {
        return None;
    }
    resp.body_mut().read_to_string().ok()
}

fn fetch_cloudflare_trace(use_tunnel: bool) -> Option<PublicEgressInfo> {
    let body = if use_tunnel {
        // Host URL first — native-tls SNI to hostname is more reliable than IP.
        tunnel_diag::diag_http_get(tunnel_diag::TRACE_HOST_URL)
            .or_else(|| tunnel_diag::diag_http_get(TRACE_IP_URL))?
    } else {
        http_get("https://www.cloudflare.com/cdn-cgi/trace")?
    };
    parse_cloudflare_trace(&body)
}

pub fn parse_cloudflare_trace(body: &str) -> Option<PublicEgressInfo> {
    let mut ip = None;
    let mut loc = None;
    for line in body.lines() {
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let k = k.trim();
        let v = v.trim();
        if k == "ip" && is_public_ipv4(v) {
            ip = Some(v.to_string());
        }
        if k == "loc" && v.len() == 2 {
            loc = Some(v.to_ascii_uppercase());
        }
    }
    let ip = ip?;
    let country = loc
        .as_deref()
        .map(country_name)
        .unwrap_or_else(|| "Unknown".into());
    Some(PublicEgressInfo::with_ip_country(ip, country))
}

fn fetch_ipwhois() -> Option<PublicEgressInfo> {
    parse_ipwhois(&http_get("https://ipwho.is/")?)
}

fn fetch_ipapi() -> Option<PublicEgressInfo> {
    parse_ipapi(&http_get("https://ipapi.co/json/")?)
}

fn fetch_ipify_then_whois() -> Option<PublicEgressInfo> {
    let ip = parse_ipify(&http_get("https://api.ipify.org?format=json")?)?;
    match http_get(&format!("https://ipwho.is/{ip}")) {
        Some(body) => parse_ipwhois(&body).or_else(|| {
            Some(PublicEgressInfo::with_ip_country(ip, "Unknown".into()))
        }),
        None => Some(PublicEgressInfo::with_ip_country(ip, "Unknown".into())),
    }
}

fn enrich_asn(ip: &str, use_tunnel: bool) -> Option<String> {
    let url = format!("https://ipwho.is/{ip}");
    let body = if use_tunnel {
        tunnel_diag::diag_http_get(&url)?
    } else {
        http_get(&url)?
    };
    let info = parse_ipwhois(&body)?;
    (info.asn != "—").then_some(info.asn)
}

fn parse_ipwhois(json: &str) -> Option<PublicEgressInfo> {
    let root: Value = serde_json::from_str(json).ok()?;
    if root.get("success")?.as_bool() != Some(true) {
        return None;
    }
    let ip = root.get("ip")?.as_str()?.trim().to_string();
    if !is_public_ipv4(&ip) {
        return None;
    }
    let country = root
        .get("country")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            root.get("country_code")
                .and_then(|v| v.as_str())
                .map(country_name)
        })
        .unwrap_or_else(|| "Unknown".into());
    let asn = format_asn(root.get("connection").and_then(|c| c.get("asn")));
    Some(PublicEgressInfo { ip, country, asn })
}

fn parse_ipapi(json: &str) -> Option<PublicEgressInfo> {
    let root: Value = serde_json::from_str(json).ok()?;
    let ip = root.get("ip")?.as_str()?.trim().to_string();
    if !is_public_ipv4(&ip) {
        return None;
    }
    let country = root
        .get("country_name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            root.get("country_code")
                .and_then(|v| v.as_str())
                .map(country_name)
        })
        .unwrap_or_else(|| "Unknown".into());
    let asn = format_asn(root.get("asn"));
    Some(PublicEgressInfo { ip, country, asn })
}

/// `AS12345` or `"—"`.
fn format_asn(asn: Option<&Value>) -> String {
    match asn {
        Some(Value::Number(n)) => n
            .as_u64()
            .map(|v| format!("AS{v}"))
            .or_else(|| n.as_i64().filter(|&v| v > 0).map(|v| format!("AS{v}")))
            .unwrap_or_else(|| "—".into()),
        Some(Value::String(s)) => {
            let t = s.trim();
            if t.is_empty() {
                "—".into()
            } else if t.to_ascii_uppercase().starts_with("AS") {
                t.to_string()
            } else {
                format!("AS{t}")
            }
        }
        _ => "—".into(),
    }
}

fn parse_ipify(json: &str) -> Option<String> {
    let root: Value = serde_json::from_str(json).ok()?;
    let ip = root.get("ip")?.as_str()?.trim().to_string();
    is_public_ipv4(&ip).then_some(ip)
}

fn country_name(code: &str) -> String {
    country::name_from_code(code).unwrap_or_else(|| code.to_ascii_uppercase())
}

fn is_public_ipv4(s: &str) -> bool {
    let parts: Vec<_> = s.split('.').collect();
    if parts.len() != 4 {
        return false;
    }
    parts.iter().all(|p| p.parse::<u8>().is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_connected_is_demar() {
        assert_eq!(
            classify_route(true, None),
            EgressRouteKind::DemarVpn
        );
    }

    #[test]
    fn classify_os_vpn_without_demar() {
        assert_eq!(
            classify_route(
                false,
                Some(EgressRouteSnapshot {
                    os_vpn_active: true,
                    demar_connected: false
                })
            ),
            EgressRouteKind::OtherVpn
        );
    }

    #[test]
    fn classify_disconnected_is_direct() {
        assert_eq!(classify_route(false, None), EgressRouteKind::Direct);
    }

    #[test]
    fn censor_masks_first_octets() {
        assert_eq!(censor_public_ipv4("1.2.3.4"), "**.***.3.4");
        assert_eq!(censor_public_ipv4("127.0.0.1"), "localhost");
    }

    #[test]
    fn parse_cloudflare_extracts_ip_country() {
        let body = "fl=123\nip=203.0.113.10\nloc=FI\n";
        let info = parse_cloudflare_trace(body).unwrap();
        assert_eq!(info.ip, "203.0.113.10");
        assert_eq!(info.country, "Finland");
        assert_eq!(info.asn, "—");
    }

    #[test]
    fn parse_ipwhois_asn_and_org() {
        let json = r#"{
            "success": true,
            "ip": "203.0.113.10",
            "country": "Finland",
            "connection": { "asn": 15169, "org": "Google LLC", "isp": "Google LLC" }
        }"#;
        let info = parse_ipwhois(json).unwrap();
        assert_eq!(info.asn, "AS15169");
    }

    #[test]
    fn parse_ipapi_asn_string() {
        let json = r#"{
            "ip": "203.0.113.10",
            "country_name": "Finland",
            "asn": "AS15169",
            "org": "Google LLC"
        }"#;
        let info = parse_ipapi(json).unwrap();
        assert_eq!(info.asn, "AS15169");
    }

    #[test]
    fn probe_label_formats() {
        assert_eq!(
            probe_label(EgressHostProbe {
                tcp_ms: 42,
                tls_ms: 12,
                https_ms: 88
            }),
            "TCP 42 · TLS 12 · HTTPS 88"
        );
    }
}

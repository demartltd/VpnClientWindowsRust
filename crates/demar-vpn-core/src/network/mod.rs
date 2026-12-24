//! Public egress diagnostics — parity C# `Services.Network` (Service Menu Internet).

mod egress;
mod probe;
pub(crate) mod quic;
mod route_snapshot;
pub(crate) mod salamander;
pub(crate) mod tcp_tls;
mod tunnel_diag;
pub mod uplink;

pub use egress::{
    censor_public_ipv4, classify_route, fetch_geo, parse_cloudflare_trace, probe_all_hosts,
    probe_label, resolve_route, route_label, should_use_tunnel, EgressRouteKind, PublicEgressInfo,
    PROBE_HOSTS,
};
pub use probe::{probe_host, EgressHostProbe, TIMEOUT_MS as PROBE_TIMEOUT_MS};
pub use route_snapshot::{
    capture as capture_route_snapshot, default_ipv4_if_name, wait_physical_uplink,
    EgressRouteSnapshot,
};
pub use tunnel_diag::{diag_http_get, TRACE_HOST_URL, TRACE_IP_URL};
pub use uplink::{
    diag_port_open, flush_dns_cache, resolve_detailed, tcp443_via_diag, wait_diag_closed, warmup,
};

/// Probe log latency: `42ms` or `fail`.
pub fn format_probe_ms(v: i32) -> String {
    if v >= 0 {
        format!("{v}ms")
    } else {
        "fail".into()
    }
}

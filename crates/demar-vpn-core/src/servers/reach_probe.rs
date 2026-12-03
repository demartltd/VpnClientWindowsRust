//! Lean TCP + TLS reachability — parity C# list metric (`tls_ms`); HY2 uses TLS until QUIC lands.

use crate::app_log;
use crate::domain::vpn::{ServerProfile, ServerReachState};
use crate::network::tcp_tls;

pub fn probe(profile: &ServerProfile) -> ServerReachState {
    let host = profile.profile.server().trim();
    if host.is_empty() {
        return ServerReachState::offline();
    }
    let port = profile.profile.port();
    let tcp_ms = tcp_tls::tcp_ms(host, port, false, false);
    let tls_ms = tcp_tls::tls_ms(host, port, false);
    let ping_ms = if tls_ms >= 0 {
        tls_ms
    } else if tcp_ms >= 0 {
        tcp_ms
    } else {
        -1
    };
    app_log::append(&format!(
        "InternetProbe {host}:{port} tcp={} tls={} ping={}",
        ms(tcp_ms),
        ms(tls_ms),
        ms(ping_ms)
    ));
    ServerReachState::from_probes(tcp_ms, ping_ms)
}

fn ms(v: i32) -> String {
    if v >= 0 {
        format!("{v}ms")
    } else {
        "fail".into()
    }
}

//! TCP + TLS / QUIC reachability — parity C# `ServerReachProbe`.

use std::thread;

use crate::domain::vpn::{ProxyProfile, ServerProfile, ServerProtocol, ServerReachState};
use crate::network::quic;
use crate::network::tcp_tls;

pub fn probe(profile: &ServerProfile) -> ServerReachState {
    let host = profile.profile.server().trim();
    if host.is_empty() {
        return ServerReachState::offline();
    }
    let port = profile.profile.port();
    let hy2 = profile.protocol() == ServerProtocol::Hysteria2;
    let salamander = hy2_salamander(&profile.profile);
    // Plain HY2: ignore TCP RST (~1–2ms noise). Salamander: keep TCP as fallback.
    let count_refused = !hy2 || salamander.is_some();

    let host_owned = host.to_string();
    let sal_owned = salamander.clone();
    let tcp_host = host_owned.clone();
    let hs_host = host_owned.clone();

    let tcp_h = thread::spawn(move || {
        tcp_tls::first_ok("tcp", &format!("{tcp_host}:{port}"), || {
            tcp_tls::tcp_ms(&tcp_host, port, count_refused, true)
        })
    });
    let hs_h = thread::spawn(move || {
        if hy2 {
            quic::quic_ms(&hs_host, port, sal_owned.as_deref())
        } else {
            tcp_tls::first_ok("tls", &format!("{hs_host}:{port}"), || {
                tcp_tls::tls_ms(&hs_host, port, true)
            })
        }
    });

    let tcp_ms = tcp_h.join().unwrap_or(-1);
    let hs_ms = hs_h.join().unwrap_or(-1);
    let ping_ms = if hs_ms >= 0 {
        hs_ms
    } else if hy2 && tcp_ms >= 0 {
        tcp_ms
    } else {
        -1
    };

    log_summary(host, port, hy2, tcp_ms, hs_ms, ping_ms);
    ServerReachState::from_probes(tcp_ms, ping_ms)
}

fn hy2_salamander(profile: &ProxyProfile) -> Option<String> {
    match profile {
        ProxyProfile::Hysteria2 {
            obfs_password: Some(pw),
            ..
        } if !pw.is_empty() => Some(pw.clone()),
        _ => None,
    }
}

fn log_summary(host: &str, port: u16, hy2: bool, tcp_ms: i32, hs_ms: i32, ping_ms: i32) {
    #[cfg(not(test))]
    {
        fn ms(v: i32) -> String {
            if v >= 0 {
                format!("{v}ms")
            } else {
                "fail".into()
            }
        }
        crate::app_log::append(&format!(
            "InternetProbe {host}:{port} tcp={} {}={} ping={}",
            ms(tcp_ms),
            if hy2 { "quic" } else { "tls" },
            ms(hs_ms),
            ms(ping_ms)
        ));
    }
    #[cfg(test)]
    let _ = (host, port, hy2, tcp_ms, hs_ms, ping_ms);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::vpn::ProxyProfile;
    use std::net::{TcpListener, UdpSocket};
    use std::thread;
    use std::time::Duration;

    fn hy2(server: &str, port: u16, obfs: Option<&str>) -> ServerProfile {
        ServerProfile::from_tag(
            ProxyProfile::Hysteria2 {
                display_name: "TEST-HY2-1".into(),
                server: server.into(),
                port,
                password: "p".into(),
                tls_server_name: "example.com".into(),
                alpn: vec!["h3".into()],
                obfs_password: obfs.map(str::to_string),
                up_mbps: None,
                down_mbps: None,
            },
            None,
            None,
            vec![],
            None,
        )
    }

    #[test]
    fn plain_hy2_tcp_refused_is_not_latency() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        // Brief pause so port is fully closed on Windows.
        thread::sleep(Duration::from_millis(50));
        let state = probe(&hy2("127.0.0.1", port, None));
        assert_eq!(state.status, crate::domain::vpn::ServerReachStatus::Offline);
        assert!(state.tls_ms.is_none());
    }

    #[test]
    fn salamander_hy2_tcp_fallback_when_quic_silent() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        // Keep TCP open; bind UDP same port empty so QUIC gets no reply (or port conflict — use TCP only).
        let _keep = listener;
        let _ = UdpSocket::bind(("127.0.0.1", port)); // may fail if exclusive; ignore
        let state = probe(&hy2("127.0.0.1", port, Some("secret")));
        assert_eq!(state.status, crate::domain::vpn::ServerReachStatus::Online);
        assert!(state.tls_ms.is_some());
        assert_eq!(state.latency_ms, state.tls_ms);
    }
}

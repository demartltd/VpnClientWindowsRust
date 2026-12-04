//! Uplink IPv4 resolve + tunnel CONNECT probe — parity C# `UplinkIpv4` / `TunnelPathProbe`.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::domain::vpn::plan::is_literal_ipv4;
use crate::domain::vpn::{ConnectTimeouts, SingBoxDiag};

static CACHE: Mutex<Option<HashMap<String, Vec<String>>>> = Mutex::new(None);

fn cache() -> std::sync::MutexGuard<'static, Option<HashMap<String, Vec<String>>>> {
    CACHE.lock().unwrap_or_else(|e| e.into_inner())
}

pub struct ResolveResult {
    pub ips: Vec<String>,
    pub error: Option<String>,
}

/// Two attempts × 3s; cache-first (parity C# UplinkIpv4).
pub fn resolve_detailed(host: &str) -> ResolveResult {
    let key = host.trim().to_ascii_lowercase();
    if key.is_empty() {
        return ResolveResult {
            ips: Vec::new(),
            error: Some("empty".into()),
        };
    }
    if is_literal_ipv4(&key) {
        return ResolveResult {
            ips: vec![key],
            error: None,
        };
    }
    if let Some(ips) = cache()
        .get_or_insert_with(HashMap::new)
        .get(&key)
        .filter(|v| !v.is_empty())
        .cloned()
    {
        return ResolveResult {
            ips,
            error: None,
        };
    }
    let mut last_err = None;
    for attempt in 0..2 {
        match resolve_once(&key, Duration::from_secs(3)) {
            Ok(ips) if !ips.is_empty() => {
                cache()
                    .get_or_insert_with(HashMap::new)
                    .insert(key.clone(), ips.clone());
                return ResolveResult {
                    ips,
                    error: None,
                };
            }
            Ok(_) => last_err = Some("empty".into()),
            Err(e) => last_err = Some(e),
        }
        if attempt == 0 {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    if let Some(ips) = cache()
        .get_or_insert_with(HashMap::new)
        .get(&key)
        .cloned()
    {
        return ResolveResult {
            ips,
            error: last_err,
        };
    }
    ResolveResult {
        ips: Vec::new(),
        error: last_err.or(Some("empty".into())),
    }
}

fn resolve_once(host: &str, budget: Duration) -> Result<Vec<String>, String> {
    let host = host.to_string();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let r = (host.as_str(), 0u16)
            .to_socket_addrs()
            .map(|iter| {
                iter.filter_map(|a| match a {
                    SocketAddr::V4(v4) => Some(v4.ip().to_string()),
                    _ => None,
                })
                .collect::<Vec<_>>()
            })
            .map_err(|e| e.to_string());
        let _ = tx.send(r);
    });
    match rx.recv_timeout(budget) {
        Ok(Ok(ips)) => Ok(ips),
        Ok(Err(e)) => Err(e),
        Err(_) => Err("timeout".into()),
    }
}

pub fn warmup(host: &str) {
    let host = host.to_string();
    std::thread::spawn(move || {
        let _ = resolve_detailed(&host);
    });
}

pub fn tcp_open(host: &str, port: u16, timeout: Duration) -> bool {
    let addr = format!("{host}:{port}");
    let Ok(mut iter) = addr.to_socket_addrs() else {
        return false;
    };
    let Some(sa) = iter.next() else {
        return false;
    };
    TcpStream::connect_timeout(&sa, timeout).is_ok()
}

pub fn diag_port_open(timeout: Duration) -> bool {
    tcp_open(
        SingBoxDiag::LISTEN_HOST,
        SingBoxDiag::LISTEN_PORT,
        timeout,
    )
}

pub fn wait_diag_closed(budget_ms: u32) {
    let deadline = Instant::now() + Duration::from_millis(budget_ms as u64);
    while Instant::now() < deadline {
        if !diag_port_open(Duration::from_millis(200)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

pub struct ProbeResult {
    pub ok: bool,
    pub elapsed_ms: u64,
    pub detail: String,
}

/// Raw HTTP CONNECT via diag mixed inbound.
pub fn tcp443_via_diag(target_host: &str) -> ProbeResult {
    let budget = Duration::from_millis(ConnectTimeouts::PROBE_MS as u64);
    let attempt = Duration::from_millis(ConnectTimeouts::PROBE_ATTEMPT_MS as u64);
    let start = Instant::now();
    let deadline = start + budget;
    let mut last = "no attempt".to_string();
    while Instant::now() < deadline {
        let left = deadline.saturating_duration_since(Instant::now());
        if left < Duration::from_millis(150) {
            break;
        }
        let to = attempt.min(left);
        match connect_attempt(target_host, to) {
            Ok(()) => {
                return ProbeResult {
                    ok: true,
                    elapsed_ms: start.elapsed().as_millis() as u64,
                    detail: "ok".into(),
                };
            }
            Err(e) => last = e,
        }
        std::thread::sleep(Duration::from_millis(120));
    }
    ProbeResult {
        ok: false,
        elapsed_ms: 0,
        detail: last,
    }
}

fn connect_attempt(target_host: &str, timeout: Duration) -> Result<(), String> {
    let sa = format!("{}:{}", SingBoxDiag::LISTEN_HOST, SingBoxDiag::LISTEN_PORT)
        .to_socket_addrs()
        .map_err(|e| e.to_string())?
        .next()
        .ok_or_else(|| "no addr".to_string())?;
    let mut stream =
        TcpStream::connect_timeout(&sa, timeout).map_err(|e| e.to_string())?;
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    let req = format!(
        "CONNECT {target_host}:443 HTTP/1.1\r\nHost: {target_host}:443\r\n\r\n"
    );
    stream.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    let mut buf = [0u8; 256];
    let n = stream.read(&mut buf).map_err(|e| e.to_string())?;
    let _ = stream.shutdown(Shutdown::Both);
    let text = String::from_utf8_lossy(&buf[..n]);
    if text.contains(" 200") {
        Ok(())
    } else {
        Err(format!("bad status: {}", text.lines().next().unwrap_or("")))
    }
}

/// Flush Windows DNS resolver cache (parity C# DnsFlushResolverCache).
pub fn flush_dns_cache() {
    #[link(name = "dnsapi")]
    unsafe extern "system" {
        fn DnsFlushResolverCache() -> u32;
    }
    unsafe {
        let _ = DnsFlushResolverCache();
    }
}

//! TCP / TLS / HTTPS latency probes — parity C# `InternetProbe` (Service Menu hosts).

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use ureq::Agent;

use crate::app_log;

pub const TIMEOUT_MS: u64 = 2_000;
pub const ATTEMPTS: u32 = 3;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EgressHostProbe {
    pub tcp_ms: u32,
    pub tls_ms: u32,
    pub https_ms: u32,
}

const TIMEOUT: Duration = Duration::from_millis(TIMEOUT_MS);

fn https_agent() -> &'static Agent {
    static AGENT: OnceLock<Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        Agent::config_builder()
            .timeout_global(Some(TIMEOUT))
            .http_status_as_error(false)
            .build()
            .new_agent()
    })
}

/// TCP + TLS + HTTPS in parallel-ish (three sequential metrics with retries); fail → 0.
pub fn probe_host(host: &str) -> EgressHostProbe {
    let tcp = first_ok("tcp", host, || tcp_once(host, 443));
    let tls = first_ok("tls", host, || tls_once(host, 443));
    let https = first_ok("https", host, || https_once(host));
    EgressHostProbe {
        tcp_ms: tcp.max(0) as u32,
        tls_ms: tls.max(0) as u32,
        https_ms: https.max(0) as u32,
    }
}

fn first_ok(kind: &str, host: &str, attempt: impl Fn() -> i32) -> i32 {
    for i in 1..=ATTEMPTS {
        let ms = attempt();
        if ms >= 0 {
            app_log::append(&format!(
                "InternetProbe {kind} {host}={ms}ms (attempt {i}/{ATTEMPTS})"
            ));
            return ms;
        }
    }
    app_log::append(&format!(
        "InternetProbe {kind} {host}=fail (attempts {ATTEMPTS})"
    ));
    -1
}

fn elapsed(start: Instant) -> i32 {
    start.elapsed().as_millis().max(1).min(i32::MAX as u128) as i32
}

fn tcp_once(host: &str, port: u16) -> i32 {
    let Ok(mut addrs) = (host, port).to_socket_addrs() else {
        return -1;
    };
    let Some(addr) = addrs.next() else {
        return -1;
    };
    let start = Instant::now();
    match TcpStream::connect_timeout(&addr, TIMEOUT) {
        Ok(_) => elapsed(start),
        // Connection refused still counts as RTT (parity C# countRefused).
        Err(e) if matches!(e.kind(), std::io::ErrorKind::ConnectionRefused) => elapsed(start),
        Err(_) => -1,
    }
}

fn tls_once(host: &str, port: u16) -> i32 {
    let Ok(mut addrs) = (host, port).to_socket_addrs() else {
        return -1;
    };
    let Some(addr) = addrs.next() else {
        return -1;
    };
    let start = Instant::now();
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, TIMEOUT) else {
        return -1;
    };
    let _ = stream.set_read_timeout(Some(TIMEOUT));
    let _ = stream.set_write_timeout(Some(TIMEOUT));
    let hello = tls_client_hello(host);
    if stream.write_all(&hello).is_err() {
        return -1;
    }
    let mut buf = [0u8; 5];
    if stream.read_exact(&mut buf).is_err() {
        return -1;
    }
    if buf[0] != 22 && buf[0] != 21 {
        return -1;
    }
    elapsed(start)
}

fn https_once(host: &str) -> i32 {
    let start = Instant::now();
    let Ok(resp) = https_agent().get(&format!("https://{host}/")).call() else {
        return -1;
    };
    if !(200..300).contains(&resp.status().as_u16()) {
        return -1;
    }
    elapsed(start)
}

fn tls_client_hello(sni: &str) -> Vec<u8> {
    let sni_bytes = sni.as_bytes();
    let mut ext = Vec::new();
    let sni_list_len = 1 + 2 + sni_bytes.len();
    let sni_ext_len = 2 + sni_list_len;
    ext.extend_from_slice(&0u16.to_be_bytes());
    ext.extend_from_slice(&(sni_ext_len as u16).to_be_bytes());
    ext.extend_from_slice(&(sni_list_len as u16).to_be_bytes());
    ext.push(0);
    ext.extend_from_slice(&(sni_bytes.len() as u16).to_be_bytes());
    ext.extend_from_slice(sni_bytes);
    ext.extend_from_slice(&43u16.to_be_bytes());
    ext.extend_from_slice(&3u16.to_be_bytes());
    ext.push(2);
    ext.extend_from_slice(&0x0303u16.to_be_bytes());

    let mut body = Vec::new();
    body.extend_from_slice(&0x0303u16.to_be_bytes());
    body.extend_from_slice(&[0u8; 32]);
    body.push(0);
    body.extend_from_slice(&2u16.to_be_bytes());
    body.extend_from_slice(&0x002fu16.to_be_bytes());
    body.push(1);
    body.push(0);
    body.extend_from_slice(&(ext.len() as u16).to_be_bytes());
    body.extend_from_slice(&ext);

    let mut hs = Vec::new();
    hs.push(1);
    hs.push(0);
    hs.extend_from_slice(&(body.len() as u16).to_be_bytes());
    hs.extend_from_slice(&body);

    let mut rec = Vec::new();
    rec.push(22);
    rec.extend_from_slice(&0x0301u16.to_be_bytes());
    rec.extend_from_slice(&(hs.len() as u16).to_be_bytes());
    rec.extend_from_slice(&hs);
    rec
}

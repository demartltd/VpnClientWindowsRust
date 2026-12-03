//! Lean TCP + TLS reachability — parity C# list metric (`tls_ms`); HY2 uses TLS until QUIC lands.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

use crate::app_log;
use crate::domain::vpn::{ServerProfile, ServerReachState};

const TIMEOUT: Duration = Duration::from_millis(2_000);

pub fn probe(profile: &ServerProfile) -> ServerReachState {
    let host = profile.profile.server().trim();
    if host.is_empty() {
        return ServerReachState::offline();
    }
    let port = profile.profile.port();
    let tcp_ms = probe_tcp_ms(host, port);
    let tls_ms = probe_tls_ms(host, port);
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

fn probe_tcp_ms(host: &str, port: u16) -> i32 {
    let Ok(mut addrs) = (host, port).to_socket_addrs() else {
        return -1;
    };
    let Some(addr) = addrs.next() else {
        return -1;
    };
    let start = Instant::now();
    match TcpStream::connect_timeout(&addr, TIMEOUT) {
        Ok(_) => start.elapsed().as_millis().min(i32::MAX as u128) as i32,
        Err(_) => -1,
    }
}

fn probe_tls_ms(host: &str, port: u16) -> i32 {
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
    // Minimal ClientHello (TLS 1.2) — enough to measure handshake RTT; ignore cert.
    let hello = tls_client_hello(host);
    if stream.write_all(&hello).is_err() {
        return -1;
    }
    let mut buf = [0u8; 5];
    if stream.read_exact(&mut buf).is_err() {
        return -1;
    }
    // ContentType handshake (22) or alert (21)
    if buf[0] != 22 && buf[0] != 21 {
        return -1;
    }
    start.elapsed().as_millis().min(i32::MAX as u128) as i32
}

fn tls_client_hello(sni: &str) -> Vec<u8> {
    // Compact fixed ClientHello with SNI; not a full stack — server reply proves reachability.
    let sni_bytes = sni.as_bytes();
    let mut ext = Vec::new();
    // extension: server_name
    let sni_list_len = 1 + 2 + sni_bytes.len();
    let sni_ext_len = 2 + sni_list_len;
    ext.extend_from_slice(&0u16.to_be_bytes()); // type server_name
    ext.extend_from_slice(&(sni_ext_len as u16).to_be_bytes());
    ext.extend_from_slice(&(sni_list_len as u16).to_be_bytes());
    ext.push(0); // host_name
    ext.extend_from_slice(&(sni_bytes.len() as u16).to_be_bytes());
    ext.extend_from_slice(sni_bytes);
    // supported_versions → TLS1.2
    ext.extend_from_slice(&43u16.to_be_bytes());
    ext.extend_from_slice(&3u16.to_be_bytes());
    ext.push(2);
    ext.extend_from_slice(&0x0303u16.to_be_bytes());

    let mut body = Vec::new();
    body.extend_from_slice(&0x0303u16.to_be_bytes()); // version
    body.extend_from_slice(&[0u8; 32]); // random
    body.push(0); // session id len
    body.extend_from_slice(&2u16.to_be_bytes()); // cipher len
    body.extend_from_slice(&0x002fu16.to_be_bytes()); // TLS_RSA_WITH_AES_128_CBC_SHA
    body.push(1); // compression len
    body.push(0);
    body.extend_from_slice(&(ext.len() as u16).to_be_bytes());
    body.extend_from_slice(&ext);

    let mut hs = Vec::new();
    hs.push(1); // client_hello
    hs.push(0);
    hs.extend_from_slice(&(body.len() as u16).to_be_bytes());
    hs.extend_from_slice(&body);

    let mut rec = Vec::new();
    rec.push(22); // handshake
    rec.extend_from_slice(&0x0301u16.to_be_bytes());
    rec.extend_from_slice(&(hs.len() as u16).to_be_bytes());
    rec.extend_from_slice(&hs);
    rec
}

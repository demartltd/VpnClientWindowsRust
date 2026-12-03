//! Shared TCP / TLS RTT primitives (Service Menu + server reach).

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

pub const TIMEOUT_MS: u64 = 2_000;
const TIMEOUT: Duration = Duration::from_millis(TIMEOUT_MS);

fn elapsed(start: Instant, floor_one: bool) -> i32 {
    let ms = start.elapsed().as_millis().min(i32::MAX as u128) as i32;
    if floor_one {
        ms.max(1)
    } else {
        ms
    }
}

/// TCP connect RTT. `count_refused`: ConnectionRefused counts as success (Service Menu parity).
pub fn tcp_ms(host: &str, port: u16, count_refused: bool, floor_one_ms: bool) -> i32 {
    let Ok(mut addrs) = (host, port).to_socket_addrs() else {
        return -1;
    };
    let Some(addr) = addrs.next() else {
        return -1;
    };
    let start = Instant::now();
    match TcpStream::connect_timeout(&addr, TIMEOUT) {
        Ok(_) => elapsed(start, floor_one_ms),
        Err(e)
            if count_refused && matches!(e.kind(), std::io::ErrorKind::ConnectionRefused) =>
        {
            elapsed(start, floor_one_ms)
        }
        Err(_) => -1,
    }
}

/// Minimal TLS ClientHello RTT (handshake/alert record proves reachability).
pub fn tls_ms(host: &str, port: u16, floor_one_ms: bool) -> i32 {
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
    elapsed(start, floor_one_ms)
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

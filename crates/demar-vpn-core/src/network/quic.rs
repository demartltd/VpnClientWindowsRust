//! QUIC Version Negotiation RTT for HY2 — parity C# `InternetProbe.ProbeQuicMsAsync`.

use std::net::UdpSocket;
use std::time::{Duration, Instant};

use super::salamander;
use super::tcp_tls::{self, TIMEOUT_MS};

const TIMEOUT: Duration = Duration::from_millis(TIMEOUT_MS);

/// Long-header Initial, GREASE version `0x0a0a0a0a`, padded to 1200 bytes.
pub fn grease_initial() -> [u8; 1200] {
    let mut out = [0u8; 1200];
    out[0] = 0xc0;
    out[1] = 0x0a;
    out[2] = 0x0a;
    out[3] = 0x0a;
    out[4] = 0x0a;
    out[5] = 8;
    getrandom::fill(&mut out[6..14]).ok();
    out[14] = 8;
    getrandom::fill(&mut out[15..23]).ok();
    out[23] = 0x00;
    out
}

/// QUIC VN RTT (−1 if all attempts fail). Optional salamander wrap.
pub fn quic_ms(host: &str, port: u16, salamander_password: Option<&str>) -> i32 {
    let label = format!("{host}:{port}");
    tcp_tls::first_ok("quic", &label, || {
        quic_once(host, port, salamander_password)
    })
}

fn quic_once(host: &str, port: u16, salamander_password: Option<&str>) -> i32 {
    let Some(addr) = tcp_tls::resolve_v4(host, port) else {
        return -1;
    };
    let Ok(sock) = UdpSocket::bind("0.0.0.0:0") else {
        return -1;
    };
    let _ = sock.set_read_timeout(Some(TIMEOUT));
    let _ = sock.set_write_timeout(Some(TIMEOUT));

    let grease = grease_initial();
    let owned;
    let pkt: &[u8] = match salamander_password.filter(|s| !s.is_empty()) {
        Some(pw) => {
            owned = salamander::wrap(&grease, pw);
            &owned
        }
        None => &grease,
    };

    let start = Instant::now();
    if sock.send_to(pkt, addr).is_err() {
        return -1;
    }
    let mut buf = [0u8; 1500];
    if sock.recv_from(&mut buf).is_err() {
        return -1;
    }
    start.elapsed().as_millis().max(1).min(i32::MAX as u128) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grease_is_long_header_padded_1200() {
        let pkt = grease_initial();
        assert_eq!(pkt.len(), 1200);
        assert_eq!(pkt[0], 0xc0);
        assert_eq!(pkt[1], 0x0a);
        assert_eq!(pkt[4], 0x0a);
    }
}

//! sing-box diag HTTPS via raw CONNECT — parity C# `TunnelPathProbe.DiagClient`.
//! Does **not** use ureq proxy (can miss tunnel / show physical IP).

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::OnceLock;
use std::time::Duration;

use native_tls::TlsConnector;

use crate::app_log;
use crate::domain::vpn::{ConnectTimeouts, SingBoxDiag};

pub const TRACE_IP_URL: &str = "https://1.1.1.1/cdn-cgi/trace";
pub const TRACE_HOST_URL: &str = "https://cloudflare.com/cdn-cgi/trace";

fn tls() -> &'static TlsConnector {
    static TLS: OnceLock<TlsConnector> = OnceLock::new();
    TLS.get_or_init(|| TlsConnector::new().expect("tls connector"))
}

/// GET via diag mixed inbound (`127.0.0.1:10808` → CONNECT → TLS). Returns body on 2xx.
pub fn diag_http_get(url: &str) -> Option<String> {
    match diag_https_once(url) {
        Ok(body) => Some(body),
        Err(e) => {
            app_log::append(&format!("diag_http {url} err={e}"));
            None
        }
    }
}

fn diag_https_once(url: &str) -> Result<String, String> {
    let (host, port, path) = parse_https_url(url)?;
    let timeout = Duration::from_millis(ConnectTimeouts::PROBE_MS as u64);
    let sa = SocketAddr::from(([127, 0, 0, 1], SingBoxDiag::LISTEN_PORT));
    debug_assert_eq!(SingBoxDiag::LISTEN_HOST, "127.0.0.1");
    let mut stream =
        TcpStream::connect_timeout(&sa, timeout).map_err(|e| format!("diag connect: {e}"))?;
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));

    let connect_req = format!("CONNECT {host}:{port} HTTP/1.1\r\nHost: {host}:{port}\r\n\r\n");
    stream
        .write_all(connect_req.as_bytes())
        .map_err(|e| format!("CONNECT write: {e}"))?;
    let mut hdr = Vec::with_capacity(256);
    read_until_double_crlf(&mut stream, &mut hdr)?;
    let status = String::from_utf8_lossy(&hdr);
    if !status.contains(" 200") {
        return Err(format!(
            "CONNECT {}",
            status.lines().next().unwrap_or("?").trim()
        ));
    }

    let mut tls = tls()
        .connect(host, stream)
        .map_err(|e| format!("tls: {e}"))?;
    let req = format!(
        "GET {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: DemarVpn/1.0\r\nAccept: */*\r\nConnection: close\r\n\r\n"
    );
    tls.write_all(req.as_bytes())
        .map_err(|e| format!("GET write: {e}"))?;
    let mut raw = Vec::new();
    tls.read_to_end(&mut raw)
        .map_err(|e| format!("GET read: {e}"))?;
    split_http_body(&raw)
}

fn parse_https_url(url: &str) -> Result<(&str, u16, &str), String> {
    let rest = url
        .strip_prefix("https://")
        .ok_or_else(|| "need https://".to_string())?;
    let (host_port, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    if host_port.is_empty() {
        return Err("empty host".into());
    }
    let (host, port) = match host_port.rsplit_once(':') {
        Some((h, p)) if !h.is_empty() && p.parse::<u16>().is_ok() => (h, p.parse().unwrap()),
        _ => (host_port, 443),
    };
    Ok((host, port, path))
}

fn read_until_double_crlf(stream: &mut TcpStream, out: &mut Vec<u8>) -> Result<(), String> {
    let mut b = [0u8; 1];
    while out.len() < 2048 {
        let n = stream
            .read(&mut b)
            .map_err(|e| format!("CONNECT read: {e}"))?;
        if n == 0 {
            break;
        }
        out.push(b[0]);
        if out.windows(4).any(|w| w == b"\r\n\r\n") {
            return Ok(());
        }
    }
    Err("CONNECT header truncated".into())
}

fn split_http_body(raw: &[u8]) -> Result<String, String> {
    let text = String::from_utf8_lossy(raw);
    let (head, body) = text
        .split_once("\r\n\r\n")
        .or_else(|| text.split_once("\n\n"))
        .ok_or_else(|| "no HTTP body".to_string())?;
    let code = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|c| c.parse::<u16>().ok())
        .unwrap_or(0);
    if !(200..300).contains(&code) {
        return Err(format!("HTTP {code}"));
    }
    Ok(body.to_string())
}

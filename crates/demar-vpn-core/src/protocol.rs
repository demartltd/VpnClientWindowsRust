//! `demarvpn://` registration + OAuth handoff — parity C# `ProtocolRegistration` / auth parse.

use std::fs;

use crate::app_log;
use crate::paths;

pub const SCHEME: &str = "demarvpn";

pub fn ensure_registered(exe: &str) {
    if exe.is_empty() {
        return;
    }
    match (|| -> Result<(), Box<dyn std::error::Error>> {
        let key = windows_registry::CURRENT_USER.create(format!("Software\\Classes\\{SCHEME}"))?;
        key.set_string("", "URL:Demar VPN")?;
        key.set_string("URL Protocol", "")?;
        let icon = key.create("DefaultIcon")?;
        icon.set_string("", format!("\"{exe}\",0"))?;
        let cmd = key.create("shell\\open\\command")?;
        cmd.set_string("", format!("\"{exe}\" \"%1\""))?;
        let _ = windows_registry::CURRENT_USER.remove_tree("Software\\Classes\\demar");
        Ok(())
    })() {
        Ok(()) => app_log::append(&format!("protocol: demarvpn:// → {exe}")),
        Err(e) => app_log::append(&format!("protocol register failed: {e}")),
    }
}

pub fn write_pending_uri(uri: &str) {
    let path = paths::oauth_handoff_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Err(e) = fs::write(&path, uri) {
        app_log::append(&format!("protocol handoff write failed: {e}"));
    }
}

pub fn consume_pending_uri() -> Option<String> {
    let path = paths::oauth_handoff_path();
    let raw = fs::read_to_string(&path).ok()?;
    let _ = fs::remove_file(&path);
    let t = raw.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.to_string())
    }
}

pub fn clear_pending_uri() {
    let _ = fs::remove_file(paths::oauth_handoff_path());
}

pub fn find_demar_uri<'a>(args: impl IntoIterator<Item = &'a str>) -> Option<String> {
    for arg in args {
        let t = arg.trim().trim_matches('"');
        if t.to_ascii_lowercase().starts_with(&format!("{SCHEME}:")) {
            return Some(t.to_string());
        }
    }
    None
}

/// `demarvpn://auth/callback?token=…` or `?code=…`
pub fn parse_auth_handoff(uri: &str) -> Option<AuthHandoff> {
    let uri = uri.trim();
    let lower = uri.to_ascii_lowercase();
    if !lower.starts_with("demarvpn://auth") {
        return None;
    }
    // Accept demarvpn://auth/callback?... or demarvpn://auth?...
    let q = uri.find('?').map(|i| &uri[i + 1..]).unwrap_or("");
    let mut code = None;
    for part in q.split('&').filter(|p| !p.is_empty()) {
        let Some((k, v)) = part.split_once('=') else {
            continue;
        };
        let key = percent_decode(k);
        let val = percent_decode(v);
        if val.trim().is_empty() {
            continue;
        }
        if key.eq_ignore_ascii_case("token") {
            return Some(AuthHandoff::Token(val));
        }
        if key.eq_ignore_ascii_case("code") {
            code = Some(val);
        }
    }
    code.map(AuthHandoff::Code)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthHandoff {
    Token(String),
    Code(String),
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(h), Some(l)) = (from_hex(bytes[i + 1]), from_hex(bytes[i + 2])) {
                out.push((h << 4) | l);
                i += 3;
                continue;
            }
        }
        if bytes[i] == b'+' {
            out.push(b' ');
        } else {
            out.push(bytes[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn from_hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auth_handoff_token_and_code() {
        assert_eq!(
            parse_auth_handoff("demarvpn://auth/callback?token=abc"),
            Some(AuthHandoff::Token("abc".into()))
        );
        assert_eq!(
            parse_auth_handoff("demarvpn://auth/callback?code=xyz"),
            Some(AuthHandoff::Code("xyz".into()))
        );
        assert!(parse_auth_handoff("https://example.com").is_none());
    }
}

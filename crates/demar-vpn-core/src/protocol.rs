//! `demarvpn://` registration + deep-link parse — parity C# `ProtocolRegistration` / `DemarNavigation`.

use std::fs;

use crate::app_log;
use crate::paths;

pub const SCHEME: &str = "demarvpn";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthHandoff {
    Token(String),
    Code(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountSheet {
    Buy,
    Plans,
    Traffic,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DemarLink {
    Auth(AuthHandoff),
    PayReturn { success: bool },
    Account(AccountSheet),
}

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
    if let Err(e) = paths::write_text(&path, uri) {
        app_log::append(&format!("protocol handoff write failed: {e}"));
    }
}

pub fn peek_pending_uri() -> Option<String> {
    let raw = paths::read_text(&paths::oauth_handoff_path()).ok()?;
    let t = raw.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.to_string())
    }
}

pub fn consume_pending_uri() -> Option<String> {
    let path = paths::oauth_handoff_path();
    let raw = paths::read_text(&path).ok()?;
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

/// Parse any supported `demarvpn://` deep link (auth / pay / account).
pub fn parse_link(uri: &str) -> Option<DemarLink> {
    let uri = uri.trim();
    let parts = path_parts(uri)?;
    if parts.is_empty() {
        return None;
    }

    // auth — query-based
    if parts[0].eq_ignore_ascii_case("auth") {
        return parse_auth_handoff(uri).map(DemarLink::Auth);
    }

    if parts.len() == 2 && parts[0].eq_ignore_ascii_case("pay") {
        if parts[1].eq_ignore_ascii_case("ok") {
            return Some(DemarLink::PayReturn { success: true });
        }
        if parts[1].eq_ignore_ascii_case("fail") {
            return Some(DemarLink::PayReturn { success: false });
        }
        return None;
    }

    if parts.len() == 2 {
        let host = &parts[0];
        let leaf = &parts[1];
        if host.eq_ignore_ascii_case("settings") && leaf.eq_ignore_ascii_case("traffic") {
            return Some(DemarLink::Account(AccountSheet::Traffic));
        }
        if host.eq_ignore_ascii_case("account") {
            if leaf.eq_ignore_ascii_case("buy") {
                return Some(DemarLink::Account(AccountSheet::Buy));
            }
            if leaf.eq_ignore_ascii_case("plans") {
                return Some(DemarLink::Account(AccountSheet::Plans));
            }
            if leaf.eq_ignore_ascii_case("traffic") {
                return Some(DemarLink::Account(AccountSheet::Traffic));
            }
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

/// host + AbsolutePath segments; strip optional leading `open`.
fn path_parts(uri: &str) -> Option<Vec<String>> {
    let lower = uri.to_ascii_lowercase();
    let prefix = format!("{SCHEME}://");
    if !lower.starts_with(&prefix) {
        return None;
    }
    let rest = &uri[prefix.len()..];
    let rest = rest.split('?').next().unwrap_or(rest);
    let mut parts: Vec<String> = rest
        .split('/')
        .filter(|s| !s.is_empty())
        .map(|s| percent_decode(s))
        .collect();
    if parts
        .first()
        .is_some_and(|p| p.eq_ignore_ascii_case("open"))
    {
        parts.remove(0);
    }
    Some(parts)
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
        assert_eq!(
            parse_link("demarvpn://auth?token=t1"),
            Some(DemarLink::Auth(AuthHandoff::Token("t1".into())))
        );
    }

    #[test]
    fn pay_and_account_links() {
        assert_eq!(
            parse_link("demarvpn://pay/ok"),
            Some(DemarLink::PayReturn { success: true })
        );
        assert_eq!(
            parse_link("demarvpn://open/pay/fail"),
            Some(DemarLink::PayReturn { success: false })
        );
        assert_eq!(
            parse_link("demarvpn://account/buy"),
            Some(DemarLink::Account(AccountSheet::Buy))
        );
        assert_eq!(
            parse_link("demarvpn://account/plans"),
            Some(DemarLink::Account(AccountSheet::Plans))
        );
        assert_eq!(
            parse_link("demarvpn://open/account/traffic"),
            Some(DemarLink::Account(AccountSheet::Traffic))
        );
        assert_eq!(
            parse_link("demarvpn://settings/traffic"),
            Some(DemarLink::Account(AccountSheet::Traffic))
        );
        assert!(parse_link("demarvpn://pay/other").is_none());
        assert!(parse_link("demar://pay/ok").is_none());
        assert!(parse_link("demarvpn://account/family").is_none());
        assert!(parse_link("https://example.com/pay/ok").is_none());
    }
}

//! sing-box diag HTTP proxy helpers (parity C# `TunnelPathProbe` geo path).

use std::sync::OnceLock;
use std::time::Duration;

use ureq::{Agent, Proxy};

use crate::domain::vpn::{ConnectTimeouts, SingBoxDiag};

pub const TRACE_IP_URL: &str = "https://1.1.1.1/cdn-cgi/trace";

fn diag_agent() -> &'static Agent {
    static AGENT: OnceLock<Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        let url = format!(
            "http://{}:{}",
            SingBoxDiag::LISTEN_HOST,
            SingBoxDiag::LISTEN_PORT
        );
        let proxy = Proxy::new(url.as_str()).expect("diag proxy url");
        Agent::config_builder()
            .timeout_global(Some(Duration::from_millis(ConnectTimeouts::PROBE_MS as u64)))
            .proxy(Some(proxy))
            .http_status_as_error(false)
            .build()
            .new_agent()
    })
}

/// GET via local diag HTTP proxy (`127.0.0.1:10808`). Returns body on 2xx.
pub fn diag_http_get(url: &str) -> Option<String> {
    let mut resp = diag_agent().get(url).call().ok()?;
    if !(200..300).contains(&resp.status().as_u16()) {
        return None;
    }
    resp.body_mut().read_to_string().ok()
}

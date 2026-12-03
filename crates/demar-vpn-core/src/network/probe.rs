//! TCP / TLS / HTTPS latency probes — parity C# `InternetProbe` (Service Menu hosts).

use std::sync::OnceLock;
use std::time::{Duration, Instant};

use ureq::Agent;

use crate::app_log;

use super::tcp_tls;

pub const TIMEOUT_MS: u64 = tcp_tls::TIMEOUT_MS;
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
    let tcp = first_ok("tcp", host, || tcp_tls::tcp_ms(host, 443, true, true));
    let tls = first_ok("tls", host, || tcp_tls::tls_ms(host, 443, true));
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

fn https_once(host: &str) -> i32 {
    let start = Instant::now();
    let Ok(resp) = https_agent().get(&format!("https://{host}/")).call() else {
        return -1;
    };
    if !(200..300).contains(&resp.status().as_u16()) {
        return -1;
    }
    start.elapsed().as_millis().max(1).min(i32::MAX as u128) as i32
}

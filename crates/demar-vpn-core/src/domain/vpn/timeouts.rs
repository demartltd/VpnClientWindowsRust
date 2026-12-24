/// Connect pipeline deadlines (parity C# `ConnectTimeouts` / readme-core).
pub struct ConnectTimeouts;

impl ConnectTimeouts {
    pub const CONNECT_MS: u32 = 70_000;
    pub const WATCHDOG_MS: u32 = Self::CONNECT_MS + 2_000;
    pub const STARTUP_MS: u32 = 25_000;
    pub const STARTUP_POLL_MS: u32 = 100;
    pub const PROBE_MS: u32 = 3_000;
    pub const PROBE_ATTEMPT_MS: u32 = 900;
    pub const HEALTH_INTERVAL_MS: u32 = 25_000;
    pub const HEALTH_FAIL_LIMIT: u32 = 2;
    pub const SWITCH_SETTLE_MS: u32 = 100;
    /// One delayed CONNECT re-probe after Connected; fail → single Stop+Start.
    pub const POST_CONNECT_REPROBE_MS: u32 = 2_000;
    pub const DIAG_PORT_CLOSE_MS: u32 = 1_200;
    /// netsh delete + wait until `DemarVPN` disappears.
    pub const TUN_TEARDOWN_MS: u32 = 5_000;
    /// One automatic Start retry after TUN stall / leftover adapter.
    pub const TUN_START_RETRIES: u32 = 1;
    pub const RPC_START_MS: u32 = 55_000;
    /// Stop/Hello; must cover TUN teardown.
    pub const RPC_SHORT_MS: u32 = 12_000;
    pub const DAEMON_MS: u32 = 20_000;
    /// Throne CoreSupervisor: unexpected daemon exits before give-up.
    pub const CORE_GIVE_UP: u32 = 5;
    pub const CORE_BACKOFF_BASE_MS: u32 = 500;
    pub const CORE_BACKOFF_CAP_MS: u32 = 30_000;
    pub const CORE_INTENT_DELAY_MS: u32 = 200;
    /// Parked daemon waits for a new `core_launch.json` pipe after unexpected IPC loss.
    pub const REBIND_MS: u32 = 120_000;
    /// GUI accept window for a live parked daemon before `schtasks /End` + fresh `/Run`.
    pub const ACCEPT_PARK_MS: u32 = 3_000;
}

/// sing-box diag inbound (parity C# `SingBoxTags`).
pub struct SingBoxDiag;

impl SingBoxDiag {
    pub const LISTEN_HOST: &'static str = "127.0.0.1";
    pub const LISTEN_PORT: u16 = 10_808;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watchdog_is_connect_plus_2s() {
        assert_eq!(ConnectTimeouts::WATCHDOG_MS, 72_000);
        assert_eq!(ConnectTimeouts::STARTUP_MS, 25_000);
        assert_eq!(ConnectTimeouts::RPC_START_MS, 55_000);
        assert_eq!(ConnectTimeouts::CONNECT_MS, 70_000);
        assert_eq!(ConnectTimeouts::TUN_TEARDOWN_MS, 5_000);
        assert_eq!(ConnectTimeouts::SWITCH_SETTLE_MS, 100);
        assert_eq!(ConnectTimeouts::POST_CONNECT_REPROBE_MS, 2_000);
        assert_eq!(ConnectTimeouts::TUN_START_RETRIES, 1);
        assert_eq!(ConnectTimeouts::HEALTH_INTERVAL_MS, 25_000);
        assert_eq!(ConnectTimeouts::CORE_GIVE_UP, 5);
        assert_eq!(ConnectTimeouts::CORE_BACKOFF_CAP_MS, 30_000);
        assert_eq!(ConnectTimeouts::REBIND_MS, 120_000);
        assert_eq!(ConnectTimeouts::ACCEPT_PARK_MS, 3_000);
    }
}

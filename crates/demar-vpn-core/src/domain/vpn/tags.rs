//! Sing-box tag constants — parity C# `SingBoxTags`.

pub struct SingBoxTags;

impl SingBoxTags {
    pub const TUN_INBOUND: &'static str = "demar-tun";
    pub const DIAG_INBOUND: &'static str = "diag-in";
    pub const DIAG_LISTEN_HOST: &'static str = "127.0.0.1";
    pub const DIAG_LISTEN_PORT: u16 = 10808;
    pub const CLASH_API_HOST: &'static str = "127.0.0.1";
    pub const CLASH_API_PORT: u16 = 19090;
    pub const PROXY: &'static str = "proxy";
    pub const DIRECT: &'static str = "direct";
    pub const DNS_DIRECT: &'static str = "dns-direct";
    pub const DNS_REMOTE: &'static str = "dns-remote";
    pub const ADS_RULE_SET: &'static str = "geosite-category-ads";
}

/// Wintun interface name + MTU shared by config builder and daemon teardown.
pub struct TunInterface;

impl TunInterface {
    pub const NAME: &'static str = "DemarVPN";
    pub const MTU: i32 = 1492;
}

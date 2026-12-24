//! OS egress route snapshot — parity C# `WindowsEgressRouteSnapshot`.

use std::net::Ipv4Addr;
use std::time::Duration;

use windows::Win32::Foundation::NO_ERROR;
use windows::Win32::NetworkManagement::IpHelper::{GetBestInterface, IF_TYPE_PPP, IP_ADAPTER_ADDRESSES_LH};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;

use crate::adapters;
use crate::sync_util::wait_until;
use crate::wintun;
use crate::TunInterface;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EgressRouteSnapshot {
    pub os_vpn_active: bool,
    pub demar_connected: bool,
}

pub fn capture(demar_connected: bool) -> EgressRouteSnapshot {
    EgressRouteSnapshot {
        os_vpn_active: !demar_connected && os_vpn_active(),
        demar_connected,
    }
}

fn os_vpn_active() -> bool {
    let mut active = false;
    adapters::for_each(|a| {
        if !active && a.OperStatus == IfOperStatusUp && looks_like_vpn(a) {
            active = true;
        }
    });
    active
}

fn looks_like_vpn(a: &IP_ADAPTER_ADDRESSES_LH) -> bool {
    if a.IfType == IF_TYPE_PPP {
        return true;
    }
    let name = adapters::pwstr(a.FriendlyName);
    let desc = adapters::pwstr(a.Description);
    let text = format!("{name} {desc}").to_ascii_uppercase();
    ["VPN", "WIREGUARD", "WINTUN", "TAP", "TUNNEL"]
        .iter()
        .any(|k| text.contains(k))
}

fn default_ipv4_if_name() -> String {
    let ip: Ipv4Addr = crate::network::uplink::PROBE_HOST
        .parse()
        .expect("PROBE_HOST");
    let dest = u32::from_ne_bytes(ip.octets());
    let mut idx = 0u32;
    let err = unsafe { GetBestInterface(dest, &mut idx) };
    if err != NO_ERROR.0 || idx == 0 {
        return String::new();
    }
    adapters::name_by_index(idx)
}

pub(crate) fn uplink_if_ready(name: &str, tun_present: bool) -> bool {
    if tun_present {
        return false;
    }
    let t = name.trim();
    if t.is_empty() {
        return false;
    }
    let u = t.to_ascii_uppercase();
    u != TunInterface::NAME.to_ascii_uppercase() && !u.contains("WINTUN")
}

/// Diag closed, `DemarVPN` gone, default IPv4 on a physical NIC.
pub fn tun_clear_ready() -> bool {
    tun_is_clear(
        crate::network::uplink::diag_port_open(Duration::from_millis(150)),
        wintun::present(),
        &default_ipv4_if_name(),
    )
}

pub(crate) fn tun_is_clear(diag_open: bool, tun_present: bool, if_name: &str) -> bool {
    if diag_open || tun_present {
        return false;
    }
    if_name.trim().is_empty() || uplink_if_ready(if_name, false)
}

/// Wait until leftover TUN is gone. Returns immediately when already clear.
pub fn wait_tun_clear(budget_ms: u32) -> bool {
    wait_until(budget_ms, tun_clear_ready);
    tun_clear_ready()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::vpn::ConnectTimeouts;

    #[test]
    fn empty_and_tun_are_not_ready() {
        assert!(!uplink_if_ready("", false));
        assert!(!uplink_if_ready("   ", false));
        assert!(!uplink_if_ready(TunInterface::NAME, false));
        assert!(!uplink_if_ready("demarvpn", false));
        assert!(!uplink_if_ready("Ethernet", true));
        assert!(uplink_if_ready("Ethernet", false));
        assert!(!uplink_if_ready("Wintun Userspace Tunnel", false));
    }

    #[test]
    fn tun_clear_skips_when_already_gone() {
        assert!(tun_is_clear(false, false, "Ethernet"));
        assert!(tun_is_clear(false, false, ""));
        assert!(!tun_is_clear(true, false, "Ethernet"));
        assert!(!tun_is_clear(false, true, "Ethernet"));
        assert!(!tun_is_clear(false, false, TunInterface::NAME));
    }

    #[test]
    fn wait_skips_when_already_ready() {
        let started = std::time::Instant::now();
        crate::sync_util::wait_until(ConnectTimeouts::TUN_TEARDOWN_MS, || {
            tun_is_clear(false, false, "Ethernet")
        });
        assert!(started.elapsed() < std::time::Duration::from_millis(50));
    }
}

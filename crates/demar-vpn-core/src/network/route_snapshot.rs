//! OS egress route snapshot — parity C# `WindowsEgressRouteSnapshot`.

use std::net::Ipv4Addr;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::NO_ERROR;
use windows::Win32::NetworkManagement::IpHelper::{
    GetAdaptersAddresses, GetBestInterface, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER,
    GAA_FLAG_SKIP_MULTICAST, GAA_FLAG_SKIP_UNICAST, IF_TYPE_PPP, IP_ADAPTER_ADDRESSES_LH,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::AF_UNSPEC;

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
    let flags = GAA_FLAG_SKIP_UNICAST
        | GAA_FLAG_SKIP_ANYCAST
        | GAA_FLAG_SKIP_MULTICAST
        | GAA_FLAG_SKIP_DNS_SERVER;
    let mut size = 0u32;
    let family = AF_UNSPEC.0 as u32;
    unsafe {
        let _ = GetAdaptersAddresses(family, flags, None, None, &mut size);
    }
    if size == 0 {
        return false;
    }
    let mut buf = vec![0u8; size as usize];
    let head = buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH;
    let err = unsafe { GetAdaptersAddresses(family, flags, None, Some(head), &mut size) };
    if err != 0 {
        return false;
    }
    let mut cur = head;
    while !cur.is_null() {
        let a = unsafe { &*cur };
        if a.OperStatus == IfOperStatusUp && looks_like_vpn(a) {
            return true;
        }
        cur = a.Next;
    }
    false
}

fn looks_like_vpn(a: &IP_ADAPTER_ADDRESSES_LH) -> bool {
    if a.IfType == IF_TYPE_PPP {
        return true;
    }
    let name = pwstr(a.FriendlyName);
    let desc = pwstr(a.Description);
    let text = format!("{name} {desc}").to_ascii_uppercase();
    ["VPN", "WIREGUARD", "WINTUN", "TAP", "TUNNEL"]
        .iter()
        .any(|k| text.contains(k))
}

fn pwstr(p: windows::core::PWSTR) -> String {
    if p.is_null() {
        return String::new();
    }
    unsafe { p.to_string().unwrap_or_default() }
}

/// Friendly name of the IPv4 default-route NIC (`GetBestInterface` → `1.1.1.1`).
pub fn default_ipv4_if_name() -> String {
    let dest = u32::from_ne_bytes(Ipv4Addr::new(1, 1, 1, 1).octets());
    let mut idx = 0u32;
    let err = unsafe { GetBestInterface(dest, &mut idx) };
    if err != NO_ERROR.0 || idx == 0 {
        return String::new();
    }
    adapter_name_by_index(idx)
}

/// TUN gone and default IPv4 is a physical NIC (not `DemarVPN` / Wintun).
pub fn physical_uplink_ready() -> bool {
    uplink_if_ready(&default_ipv4_if_name(), wintun::present())
}

pub fn uplink_if_ready(name: &str, tun_present: bool) -> bool {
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

/// Wait until leftover TUN is gone and Windows default IPv4 is off DemarVPN.
pub fn wait_physical_uplink(budget_ms: u32) {
    let deadline = Instant::now() + Duration::from_millis(budget_ms as u64);
    while Instant::now() < deadline {
        if physical_uplink_ready() {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn adapter_name_by_index(want: u32) -> String {
    let flags = GAA_FLAG_SKIP_UNICAST
        | GAA_FLAG_SKIP_ANYCAST
        | GAA_FLAG_SKIP_MULTICAST
        | GAA_FLAG_SKIP_DNS_SERVER;
    let mut size = 0u32;
    let family = AF_UNSPEC.0 as u32;
    unsafe {
        let _ = GetAdaptersAddresses(family, flags, None, None, &mut size);
    }
    if size == 0 {
        return String::new();
    }
    let mut buf = vec![0u8; size as usize];
    let head = buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH;
    let err = unsafe { GetAdaptersAddresses(family, flags, None, Some(head), &mut size) };
    if err != 0 {
        return String::new();
    }
    let mut cur = head;
    while !cur.is_null() {
        let a = unsafe { &*cur };
        let idx = unsafe { a.Anonymous1.Anonymous.IfIndex };
        if idx == want {
            return pwstr(a.FriendlyName);
        }
        cur = a.Next;
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;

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
}

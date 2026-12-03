//! OS egress route snapshot — parity C# `WindowsEgressRouteSnapshot`.

use windows::Win32::NetworkManagement::IpHelper::{
    GetAdaptersAddresses, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST,
    GAA_FLAG_SKIP_UNICAST, IF_TYPE_PPP, IP_ADAPTER_ADDRESSES_LH,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::AF_UNSPEC;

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

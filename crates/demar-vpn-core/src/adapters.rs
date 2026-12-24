//! Shared `GetAdaptersAddresses` walk for Wintun presence and default-route lookup.

use windows::Win32::NetworkManagement::IpHelper::{
    GetAdaptersAddresses, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST,
    GAA_FLAG_SKIP_UNICAST, GET_ADAPTERS_ADDRESSES_FLAGS, IP_ADAPTER_ADDRESSES_LH,
};
use windows::Win32::Networking::WinSock::AF_UNSPEC;

const GAA_FLAGS: GET_ADAPTERS_ADDRESSES_FLAGS = GET_ADAPTERS_ADDRESSES_FLAGS(
    GAA_FLAG_SKIP_UNICAST.0
        | GAA_FLAG_SKIP_ANYCAST.0
        | GAA_FLAG_SKIP_MULTICAST.0
        | GAA_FLAG_SKIP_DNS_SERVER.0,
);

pub fn pwstr(p: windows::core::PWSTR) -> String {
    if p.is_null() {
        String::new()
    } else {
        unsafe { p.to_string().unwrap_or_default() }
    }
}

pub fn for_each(mut f: impl FnMut(&IP_ADAPTER_ADDRESSES_LH)) {
    let mut size = 0u32;
    let family = AF_UNSPEC.0 as u32;
    unsafe {
        let _ = GetAdaptersAddresses(family, GAA_FLAGS, None, None, &mut size);
    }
    if size == 0 {
        return;
    }
    let mut buf = vec![0u8; size as usize];
    let head = buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH;
    let err = unsafe { GetAdaptersAddresses(family, GAA_FLAGS, None, Some(head), &mut size) };
    if err != 0 {
        return;
    }
    let mut cur = head;
    while !cur.is_null() {
        let a = unsafe { &*cur };
        f(a);
        cur = a.Next;
    }
}

pub fn named(want: &str) -> bool {
    let mut found = false;
    for_each(|a| {
        if !found && pwstr(a.FriendlyName).eq_ignore_ascii_case(want) {
            found = true;
        }
    });
    found
}

pub fn name_by_index(want: u32) -> String {
    let mut name = String::new();
    for_each(|a| {
        if name.is_empty() && unsafe { a.Anonymous1.Anonymous.IfIndex } == want {
            name = pwstr(a.FriendlyName);
        }
    });
    name
}

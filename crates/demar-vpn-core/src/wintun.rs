//! DemarVPN Wintun adapter teardown — shared by daemon start/stop.

use std::process::Command;
use std::time::{Duration, Instant};

use windows::Win32::NetworkManagement::IpHelper::{
    GetAdaptersAddresses, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST,
    GAA_FLAG_SKIP_UNICAST, IP_ADAPTER_ADDRESSES_LH,
};
use windows::Win32::Networking::WinSock::AF_UNSPEC;

use crate::domain::vpn::{ConnectTimeouts, TunInterface};
use crate::win_cmd;

/// Delete leftover adapter and wait until Windows drops it.
pub fn prepare() {
    remove_demar_adapter();
    wait_gone(ConnectTimeouts::TUN_TEARDOWN_MS);
}

pub fn present() -> bool {
    adapter_named(TunInterface::NAME)
}

pub fn remove_demar_adapter() {
    let mut cmd = Command::new("netsh");
    cmd.args([
        "interface",
        "delete",
        "interface",
        &format!("name={}", TunInterface::NAME),
    ]);
    win_cmd::null_stdio(&mut cmd);
    let Ok(mut child) = cmd.spawn() else {
        return;
    };
    wait_child(
        &mut child,
        Duration::from_millis(ConnectTimeouts::TUN_TEARDOWN_MS as u64),
    );
}

pub fn wait_gone(budget_ms: u32) {
    let deadline = Instant::now() + Duration::from_millis(budget_ms as u64);
    while Instant::now() < deadline {
        if !present() {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn wait_child(child: &mut std::process::Child, budget: Duration) {
    let deadline = Instant::now() + budget;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return,
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(_) => return,
        }
    }
}

fn adapter_named(want: &str) -> bool {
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
        if pwstr(a.FriendlyName).eq_ignore_ascii_case(want) {
            return true;
        }
        cur = a.Next;
    }
    false
}

fn pwstr(p: windows::core::PWSTR) -> String {
    if p.is_null() {
        String::new()
    } else {
        unsafe { p.to_string().unwrap_or_default() }
    }
}

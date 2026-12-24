//! DemarVPN Wintun adapter teardown + cold-start driver preload.

use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use windows::core::{s, PCWSTR};
use windows::Win32::Foundation::{FreeLibrary, GetLastError, HMODULE};
use windows::Win32::NetworkManagement::IpHelper::{
    GetAdaptersAddresses, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST,
    GAA_FLAG_SKIP_UNICAST, IP_ADAPTER_ADDRESSES_LH,
};
use windows::Win32::Networking::WinSock::AF_UNSPEC;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

use crate::domain::vpn::{ConnectTimeouts, TunInterface};
use crate::paths;
use crate::win_cmd;

type CreateAdapter =
    unsafe extern "system" fn(*const u16, *const u16, *const core::ffi::c_void) -> isize;
type CloseAdapter = unsafe extern "system" fn(isize);

/// Delete leftover adapter and wait until Windows drops it. No-op when absent.
pub fn prepare() {
    if !present() {
        return;
    }
    remove_demar_adapter();
    wait_gone(ConnectTimeouts::TUN_TEARDOWN_MS);
}

/// Load wintun, create+close `DemarVPN` so the first user Start skips driver install.
pub fn preload() -> Result<(), String> {
    prepare();
    let dll = dll_path().ok_or_else(|| "wintun.dll missing".to_string())?;
    let module = load_dll(&dll)?;
    let result = create_close(module);
    unsafe {
        let _ = FreeLibrary(module);
    }
    result?;
    prepare();
    Ok(())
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

fn dll_path() -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let beside = dir.join("wintun.dll");
            if beside.is_file() {
                return Some(beside);
            }
        }
    }
    let bundled = paths::native_bin_dir().join("wintun.dll");
    bundled.is_file().then_some(bundled)
}

fn load_dll(path: &std::path::Path) -> Result<HMODULE, String> {
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    unsafe { LoadLibraryW(PCWSTR(wide.as_ptr())) }
        .map_err(|e| format!("load {}: {e}", path.display()))
}

fn create_close(module: HMODULE) -> Result<(), String> {
    unsafe {
        let create = GetProcAddress(module, s!("WintunCreateAdapter"))
            .ok_or_else(|| "WintunCreateAdapter missing".to_string())?;
        let close = GetProcAddress(module, s!("WintunCloseAdapter"))
            .ok_or_else(|| "WintunCloseAdapter missing".to_string())?;
        let create: CreateAdapter = std::mem::transmute(create);
        let close: CloseAdapter = std::mem::transmute(close);
        let name: Vec<u16> = TunInterface::NAME.encode_utf16().chain(Some(0)).collect();
        let kind: Vec<u16> = "Demar".encode_utf16().chain(Some(0)).collect();
        let adapter = create(name.as_ptr(), kind.as_ptr(), std::ptr::null());
        if adapter == 0 {
            return Err(format!("WintunCreateAdapter: {:?}", GetLastError()));
        }
        close(adapter);
    }
    wait_gone(ConnectTimeouts::TUN_TEARDOWN_MS);
    Ok(())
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

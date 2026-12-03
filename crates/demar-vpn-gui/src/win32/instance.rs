use std::sync::atomic::{AtomicIsize, Ordering};

use windows::core::{BOOL, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HWND, LPARAM};
use windows::Win32::System::Threading::{
    AttachThreadInput, CreateMutexW, GetCurrentProcessId, GetCurrentThreadId,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, EnumWindows, GetForegroundWindow, GetWindow, GetWindowTextW,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible, SetForegroundWindow, SetWindowPos,
    ShowWindow, GW_OWNER, HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
    SW_RESTORE,
};

const MUTEX_NAME: PCWSTR = windows::core::w!("Local\\DemarVpn");

pub struct InstanceGuard(windows::Win32::Foundation::HANDLE);

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

pub fn claim_or_activate() -> InstanceGuard {
    let handle = unsafe { CreateMutexW(None, false, MUTEX_NAME) }.expect("CreateMutexW");
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        let args: Vec<String> = std::env::args().skip(1).collect();
        if let Some(uri) =
            demar_vpn_core::protocol::find_demar_uri(args.iter().map(String::as_str))
        {
            demar_vpn_core::protocol::write_pending_uri(&uri);
        }
        if let Some(hwnd) = find_peer_hwnd() {
            let mut pid = 0u32;
            unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
            if pid != 0 {
                let _ = unsafe { AllowSetForegroundWindow(pid) };
            }
            bring_to_front(hwnd);
        }
        std::process::exit(0);
    }
    InstanceGuard(handle)
}

fn find_peer_hwnd() -> Option<HWND> {
    let self_pid = unsafe { GetCurrentProcessId() };
    static FOUND: AtomicIsize = AtomicIsize::new(0);
    FOUND.store(0, Ordering::SeqCst);

    unsafe extern "system" fn proc(hwnd: HWND, self_pid: LPARAM) -> BOOL {
        let self_pid = self_pid.0 as u32;
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if pid == 0 || pid == self_pid {
            return BOOL(1);
        }
        if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
            return BOOL(1);
        }
        if unsafe { GetWindow(hwnd, GW_OWNER) }.unwrap_or_default() != HWND::default() {
            return BOOL(1);
        }
        let mut buf = [0u16; 96];
        let n = unsafe { GetWindowTextW(hwnd, &mut buf) };
        if n <= 0 {
            return BOOL(1);
        }
        let title = String::from_utf16_lossy(&buf[..n as usize]);
        if title.starts_with("Demar VPN") {
            FOUND.store(hwnd.0 as isize, Ordering::SeqCst);
            return BOOL(0);
        }
        BOOL(1)
    }

    let _ = unsafe { EnumWindows(Some(proc), LPARAM(self_pid as isize)) };
    let v = FOUND.load(Ordering::SeqCst);
    (v != 0).then_some(HWND(v as *mut _))
}

fn bring_to_front(hwnd: HWND) {
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let fg = GetForegroundWindow();
        let fg_thread = GetWindowThreadProcessId(fg, None);
        let cur = GetCurrentThreadId();
        let attached = fg_thread != 0
            && fg_thread != cur
            && AttachThreadInput(cur, fg_thread, true).as_bool();
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
        );
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_NOTOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
        );
        let _ = SetForegroundWindow(hwnd);
        if attached {
            let _ = AttachThreadInput(cur, fg_thread, false);
        }
    }
}

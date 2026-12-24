use std::fs;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::time::Duration;

use windows::core::{BOOL, PCWSTR};
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, HANDLE, HWND, LPARAM,
    LRESULT, WAIT_TIMEOUT, WPARAM,
};
use windows::Win32::System::Threading::{
    AttachThreadInput, CreateMutexW, GetCurrentProcessId, GetCurrentThreadId, OpenProcess,
    TerminateProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, EnumWindows, GetForegroundWindow, GetWindow, GetWindowTextW,
    GetWindowThreadProcessId, IsHungAppWindow, IsIconic, IsWindowVisible, SendMessageTimeoutW,
    SetForegroundWindow, SetWindowPos, ShowWindow, GW_OWNER, HWND_NOTOPMOST, HWND_TOPMOST,
    SMTO_ABORTIFHUNG, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_RESTORE, SW_SHOW, WM_NULL,
};

const MUTEX_NAME: PCWSTR = windows::core::w!("Local\\DemarVpn");
const HUNG_MS: u32 = 2_000;

pub struct InstanceGuard(HANDLE);

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
        let _ = fs::remove_file(demar_vpn_core::paths::instance_pid_path());
    }
}

pub fn claim_or_activate() -> InstanceGuard {
    for _ in 0..3 {
        let handle = match unsafe { CreateMutexW(None, false, MUTEX_NAME) } {
            Ok(h) => h,
            Err(_) => {
                // ACCESS_DENIED from a higher-integrity peer — try activate / exit.
                handoff_uri();
                if let Some(hwnd) = find_peer_hwnd() {
                    activate_peer(hwnd);
                }
                std::process::exit(0);
            }
        };
        let err = unsafe { GetLastError() };
        if err != ERROR_ALREADY_EXISTS && err != ERROR_ACCESS_DENIED {
            write_pid();
            return InstanceGuard(handle);
        }

        handoff_uri();
        match peer_action() {
            PeerAction::Activate(hwnd) => {
                activate_peer(hwnd);
                let _ = unsafe { CloseHandle(handle) };
                std::process::exit(0);
            }
            PeerAction::TakeOver(pid) => {
                let _ = unsafe { CloseHandle(handle) };
                kill_pid(pid);
                std::thread::sleep(Duration::from_millis(200));
                continue;
            }
            PeerAction::Gone => {
                let _ = unsafe { CloseHandle(handle) };
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
        }
    }
    // Last resort: exit rather than running two GUIs.
    std::process::exit(0);
}

enum PeerAction {
    Activate(HWND),
    TakeOver(u32),
    Gone,
}

fn peer_action() -> PeerAction {
    if let Some(hwnd) = find_peer_hwnd() {
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if pid != 0 && window_responsive(hwnd) {
            return PeerAction::Activate(hwnd);
        }
        if pid != 0 {
            return PeerAction::TakeOver(pid);
        }
    }
    match read_pid() {
        Some(pid) if pid != unsafe { GetCurrentProcessId() } && process_alive(pid) => {
            PeerAction::TakeOver(pid)
        }
        _ => PeerAction::Gone,
    }
}

fn window_responsive(hwnd: HWND) -> bool {
    if unsafe { IsHungAppWindow(hwnd) }.as_bool() {
        return false;
    }
    let mut result = 0usize;
    let ok = unsafe {
        SendMessageTimeoutW(
            hwnd,
            WM_NULL,
            WPARAM(0),
            LPARAM(0),
            SMTO_ABORTIFHUNG,
            HUNG_MS,
            Some(&mut result),
        )
    };
    ok != LRESULT(0)
}

fn activate_peer(hwnd: HWND) {
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if pid != 0 {
        let _ = unsafe { AllowSetForegroundWindow(pid) };
    }
    bring_hwnd_to_front(hwnd);
}

fn handoff_uri() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(uri) = demar_vpn_core::protocol::find_demar_uri(args.iter().map(String::as_str)) {
        demar_vpn_core::protocol::write_pending_uri(&uri);
    }
}

fn write_pid() {
    let path = demar_vpn_core::paths::instance_pid_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(path, format!("{}", unsafe { GetCurrentProcessId() }));
}

fn read_pid() -> Option<u32> {
    let s = fs::read_to_string(demar_vpn_core::paths::instance_pid_path()).ok()?;
    s.trim().parse().ok()
}

fn process_alive(pid: u32) -> bool {
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) else {
            return false;
        };
        let r = WaitForSingleObject(h, 0);
        let _ = CloseHandle(h);
        r == WAIT_TIMEOUT
    }
}

fn kill_pid(pid: u32) {
    unsafe {
        if let Ok(h) = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, false, pid) {
            let _ = TerminateProcess(h, 1);
            let _ = WaitForSingleObject(h, 3_000);
            let _ = CloseHandle(h);
        }
    }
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
        // Close hides the window; still restore that instance instead of killing the PID.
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

pub(super) fn bring_hwnd_to_front(hwnd: HWND) {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let fg = GetForegroundWindow();
        let fg_thread = GetWindowThreadProcessId(fg, None);
        let cur = GetCurrentThreadId();
        let attached =
            fg_thread != 0 && fg_thread != cur && AttachThreadInput(cur, fg_thread, true).as_bool();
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

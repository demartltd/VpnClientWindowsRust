//! sing-box subprocess + JobObject.

use std::fs;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use demar_vpn_core::app_log;
use demar_vpn_core::domain::vpn::{ConnectTimeouts, SingBoxDiag};
use demar_vpn_core::network::uplink;
use demar_vpn_core::paths;
use demar_vpn_core::vpn::inject_runtime_paths;
use demar_vpn_core::win_cmd;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};

use crate::wintun;

struct JobHandle(HANDLE);
// HANDLE is a raw pointer; we only move it under Mutex and never share across threads unsafely.
unsafe impl Send for JobHandle {}

struct Eng {
    child: Option<Child>,
    job: Option<JobHandle>,
    up: i64,
    down: i64,
}

static ENG: Mutex<Eng> = Mutex::new(Eng {
    child: None,
    job: None,
    up: 0,
    down: 0,
});
static STOPPED: AtomicBool = AtomicBool::new(true);

fn eng() -> std::sync::MutexGuard<'static, Eng> {
    ENG.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn start(config_json: &str) -> Result<(), String> {
    stop_local();

    let work = runtime_dir();
    let _ = fs::create_dir_all(&work);
    let log_path = work.join("sing-box.log");
    let cache_path = work.join("cache.db");
    let config_path = work.join("config.json");
    let _ = fs::remove_file(&log_path);

    let injected = inject_runtime_paths(
        config_json,
        &log_path.to_string_lossy(),
        &cache_path.to_string_lossy(),
    );
    fs::write(&config_path, injected).map_err(|e| e.to_string())?;

    let exe = singbox_path();
    if !exe.is_file() {
        return Err(format!("sing-box missing: {}", exe.display()));
    }

    let mut cmd = Command::new(&exe);
    cmd.args(["run", "-c"])
        .arg(&config_path)
        .current_dir(exe.parent().unwrap_or(work.as_path()));
    win_cmd::null_stdio(&mut cmd);

    // Prepend workdir to PATH for wintun.dll
    if let Some(dir) = exe.parent() {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let mut new_path = dir.as_os_str().to_os_string();
        new_path.push(";");
        new_path.push(path);
        cmd.env("PATH", new_path);
    }

    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let job = create_kill_job(&mut child);
    STOPPED.store(false, Ordering::SeqCst);

    wait_diag(&log_path)?;

    let mut g = eng();
    g.child = Some(child);
    g.job = job;
    g.up = 0;
    g.down = 0;
    app_log::append("[daemon] sing-box started");
    Ok(())
}

/// Kill owned child + orphans by name. No netsh / diag wait.
pub fn stop_local() {
    let mut g = eng();
    if let Some(mut c) = g.child.take() {
        let _ = c.kill();
        let _ = c.wait();
    }
    if let Some(JobHandle(h)) = g.job.take() {
        unsafe {
            let _ = CloseHandle(h);
        }
    }
    kill_singbox_by_name();
    g.up = 0;
    g.down = 0;
    STOPPED.store(true, Ordering::SeqCst);
}

/// Full stop: local kill, then netsh only if process/port still live (parity C# StopElevatedIfNeeded).
pub fn stop() {
    if STOPPED.swap(true, Ordering::SeqCst) && !any_singbox() && !diag_up() {
        return;
    }
    stop_local();
    if !any_singbox() && !diag_up() {
        return;
    }
    wintun::remove_demar_adapter();
    uplink::wait_diag_closed(ConnectTimeouts::DIAG_PORT_CLOSE_MS);
}

pub fn already_stopped() -> bool {
    STOPPED.load(Ordering::SeqCst)
}

pub fn set_stats(up: i64, down: i64) {
    let mut g = eng();
    g.up = up;
    g.down = down;
}

pub fn stats() -> (i64, i64) {
    let g = eng();
    (g.up, g.down)
}

pub fn is_running() -> bool {
    let mut g = eng();
    match g.child.as_mut() {
        Some(c) => matches!(c.try_wait(), Ok(None)),
        None => false,
    }
}

fn diag_up() -> bool {
    uplink::diag_port_open(Duration::from_millis(150))
}

fn runtime_dir() -> PathBuf {
    // Prefer grant folder when running from there; else LOCALAPPDATA demar.
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if dir.join("sing-box.exe").is_file() {
                return dir.join("runtime");
            }
        }
    }
    paths::journal_dir()
}

fn singbox_path() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let p = dir.join("sing-box.exe");
            if p.is_file() {
                return p;
            }
        }
    }
    paths::singbox_exe()
}

fn create_kill_job(child: &mut Child) -> Option<JobHandle> {
    unsafe {
        let job = CreateJobObjectW(None, None).ok()?;
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const _,
            std::mem::size_of_val(&info) as u32,
        )
        .is_err()
        {
            let _ = CloseHandle(job);
            return None;
        }
        use std::os::windows::io::AsRawHandle;
        let h = HANDLE(child.as_raw_handle() as _);
        if AssignProcessToJobObject(job, h).is_err() {
            let _ = CloseHandle(job);
            return None;
        }
        Some(JobHandle(job))
    }
}

fn wait_diag(log_path: &PathBuf) -> Result<(), String> {
    let deadline =
        Instant::now() + Duration::from_millis(ConnectTimeouts::STARTUP_MS as u64);
    while Instant::now() < deadline {
        if let Some(err) = scan_log_fatal(log_path) {
            stop();
            return Err(err);
        }
        if uplink::diag_port_open(Duration::from_millis(500)) {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(
            ConnectTimeouts::STARTUP_POLL_MS as u64,
        ));
    }
    let detail = scan_log_fatal(log_path).unwrap_or_else(|| {
        format!(
            "{}: diag port unreachable",
            demar_vpn_core::i18n::t("Could not connect")
        )
    });
    stop();
    Err(detail)
}

fn scan_log_fatal(path: &PathBuf) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    let tail = if text.len() > 4096 {
        &text[text.len() - 4096..]
    } else {
        &text
    };
    let low = tail.to_ascii_lowercase();
    if low.contains("wintun") {
        return Some("wintun.dll not found — run scripts/for_builds/singbox-fetch.ps1".into());
    }
    if low.contains("cronet") {
        return Some("libcronet.dll not found — run scripts/for_builds/singbox-fetch.ps1".into());
    }
    if low.contains("access is denied") || low.contains("access denied") {
        return Some(demar_vpn_core::i18n::t(
            "No permission for TUN. Confirm the UAC prompt when connecting.",
        ));
    }
    if low.contains("fatal") || low.contains("panic:") {
        let snip: String = tail.chars().rev().take(200).collect::<String>().chars().rev().collect();
        return Some(snip);
    }
    let _ = SingBoxDiag::LISTEN_PORT;
    None
}

fn any_singbox() -> bool {
    singbox_pids().next().is_some()
}

fn kill_singbox_by_name() {
    for pid in singbox_pids() {
        unsafe {
            if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid) {
                let _ = TerminateProcess(h, 1);
                let _ = CloseHandle(h);
            }
        }
    }
}

fn singbox_pids() -> impl Iterator<Item = u32> {
    let mut pids = Vec::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return pids.into_iter();
        };
        let mut pe = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snap, &mut pe).is_ok() {
            loop {
                let name = String::from_utf16_lossy(
                    &pe.szExeFile[..pe.szExeFile.iter().position(|&c| c == 0).unwrap_or(pe.szExeFile.len())],
                );
                if name.eq_ignore_ascii_case("sing-box.exe") {
                    pids.push(pe.th32ProcessID);
                }
                if Process32NextW(snap, &mut pe).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    pids.into_iter()
}

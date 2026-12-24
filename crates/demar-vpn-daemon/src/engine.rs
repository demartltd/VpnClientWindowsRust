//! sing-box subprocess + JobObject.

use std::fs;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use demar_vpn_core::app_log;
use demar_vpn_core::domain::vpn::ConnectTimeouts;
use demar_vpn_core::network::uplink;
use demar_vpn_core::paths;
use demar_vpn_core::vpn::inject_runtime_paths;
use demar_vpn_core::win_cmd;
use demar_vpn_core::wintun;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};

struct JobHandle(HANDLE);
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
static LAST_CONFIG: Mutex<Option<String>> = Mutex::new(None);
static BABYSIT_GEN: AtomicU32 = AtomicU32::new(0);

fn eng() -> std::sync::MutexGuard<'static, Eng> {
    ENG.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn start(config_json: &str) -> Result<(), String> {
    let gen = BABYSIT_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    if let Ok(mut g) = LAST_CONFIG.lock() {
        *g = Some(config_json.to_string());
    }
    let mut last = String::new();
    for n in 0..=ConnectTimeouts::TUN_START_RETRIES {
        match start_inner(config_json) {
            Ok(()) => {
                spawn_babysit(gen);
                return Ok(());
            }
            Err(e) => {
                last = e;
                if n == ConnectTimeouts::TUN_START_RETRIES || !retryable(&last) {
                    break;
                }
                app_log::append(&format!("[daemon] tun start retry {}", n + 1));
            }
        }
    }
    Err(last)
}

fn retryable(err: &str) -> bool {
    let low = err.to_ascii_lowercase();
    if low.contains("fatal")
        || low.contains("panic:")
        || low.contains("access is denied")
        || low.contains("wintun.dll")
        || low.contains("libcronet")
        || low.contains("sing-box missing")
    {
        return false;
    }
    low.contains("open interface take too much time")
        || low.contains("uplink not ready")
        || wintun::present()
        || low.contains("diag port unreachable")
}

/// Cold daemon boot: drop leftovers, then preload Wintun before IPC.
pub fn cold_start() {
    settle();
    match wintun::preload() {
        Ok(()) => app_log::append("[daemon] wintun ready"),
        Err(e) => app_log::append(&format!("[daemon] wintun preload: {e}")),
    }
}

/// Kill leftovers and drop `DemarVPN` / diag only when they are still up.
pub fn settle() {
    if eng().child.is_some() || any_singbox() {
        stop_local();
        wait_singbox_gone();
    } else {
        STOPPED.store(true, Ordering::SeqCst);
    }
    wintun::prepare();
    demar_vpn_core::network::wait_tun_clear(ConnectTimeouts::TUN_TEARDOWN_MS);
}

fn leftover() -> bool {
    eng().child.is_some() || any_singbox() || diag_up() || wintun::present()
}

fn start_inner(config_json: &str) -> Result<(), String> {
    if leftover() {
        settle();
    }
    if !demar_vpn_core::network::tun_clear_ready()
        && !demar_vpn_core::network::wait_tun_clear(ConnectTimeouts::TUN_TEARDOWN_MS)
    {
        return Err("uplink not ready".into());
    }

    let work = paths::singbox_workdir();
    let _ = fs::create_dir_all(&work);
    let log_path = paths::singbox_log_path();
    let cache_path = paths::singbox_cache_path();
    let config_path = paths::singbox_config_path();
    let startup_path = paths::singbox_startup_log_path();
    let _ = fs::remove_file(&log_path);
    let _ = fs::write(&startup_path, b"");

    let injected = inject_runtime_paths(
        config_json,
        &log_path.to_string_lossy(),
        &cache_path.to_string_lossy(),
    );
    fs::write(&config_path, injected).map_err(|e| e.to_string())?;

    let exe = paths::singbox_exe();
    if !exe.is_file() {
        return Err(format!("sing-box missing: {}", exe.display()));
    }

    let stderr_file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&startup_path)
        .map_err(|e| e.to_string())?;

    let mut cmd = Command::new(&exe);
    cmd.args(["run", "-c"])
        .arg(&config_path)
        .current_dir(exe.parent().unwrap_or(work.as_path()));
    win_cmd::no_window(&mut cmd)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::from(stderr_file));

    if let Some(dir) = exe.parent() {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let mut new_path = dir.as_os_str().to_os_string();
        new_path.push(";");
        new_path.push(path);
        cmd.env("PATH", new_path);
    }

    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let job = create_kill_job(&mut child);
    {
        let mut g = eng();
        g.child = Some(child);
        g.job = job;
        g.up = 0;
        g.down = 0;
    }
    STOPPED.store(false, Ordering::SeqCst);

    wait_diag(&log_path, &startup_path)?;
    app_log::append("[daemon] sing-box started");
    Ok(())
}

fn spawn_babysit(gen: u32) {
    thread::spawn(move || loop {
        thread::sleep(Duration::from_millis(500));
        if STOPPED.load(Ordering::SeqCst) || BABYSIT_GEN.load(Ordering::SeqCst) != gen {
            return;
        }
        let exited = {
            let mut g = eng();
            match g.child.as_mut() {
                Some(c) => matches!(c.try_wait(), Ok(Some(_))),
                None => false,
            }
        };
        if !exited {
            continue;
        }
        app_log::append("[daemon] sing-box exited unexpectedly");
        for n in 0..ConnectTimeouts::CORE_GIVE_UP {
            if STOPPED.load(Ordering::SeqCst) || BABYSIT_GEN.load(Ordering::SeqCst) != gen {
                return;
            }
            let shift = n.min(6);
            let ms = (u64::from(ConnectTimeouts::CORE_BACKOFF_BASE_MS) << shift)
                .min(u64::from(ConnectTimeouts::CORE_BACKOFF_CAP_MS));
            thread::sleep(Duration::from_millis(ms));
            let cfg = LAST_CONFIG
                .lock()
                .ok()
                .and_then(|g| g.clone())
                .unwrap_or_default();
            if cfg.is_empty() {
                return;
            }
            app_log::append(&format!("[daemon] sing-box restart {}", n + 1));
            match start_inner(&cfg) {
                Ok(()) => break,
                Err(e) => app_log::append(&format!("[daemon] sing-box restart failed: {e}")),
            }
        }
        if !is_running() {
            app_log::append("[daemon] sing-box babysit gave up");
            return;
        }
    });
}

/// Kill owned child + orphans by name. No netsh / diag wait.
pub fn stop_local() {
    let mut g = eng();
    if let Some(mut c) = g.child.take() {
        let _ = c.kill();
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            match c.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                _ => break,
            }
        }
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

/// Full stop: kill, always tear down DemarVPN TUN, then wait for diag close.
pub fn stop() {
    BABYSIT_GEN.fetch_add(1, Ordering::SeqCst);
    if let Ok(mut g) = LAST_CONFIG.lock() {
        *g = None;
    }
    if STOPPED.swap(true, Ordering::SeqCst)
        && !any_singbox()
        && demar_vpn_core::network::tun_clear_ready()
    {
        return;
    }
    settle();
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

fn fail_start(log_path: &PathBuf, startup_path: &PathBuf, detail: &str) {
    let tail = collect_startup_tail(log_path, startup_path);
    app_log::append(&format!("[daemon] start failed: {detail}"));
    if !tail.trim().is_empty() {
        let snip: String = tail
            .chars()
            .rev()
            .take(240)
            .collect::<String>()
            .chars()
            .rev()
            .collect();
        app_log::append(&format!("[daemon] startup log: {snip}"));
    }
    settle();
}

fn wait_diag(log_path: &PathBuf, startup_path: &PathBuf) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_millis(ConnectTimeouts::STARTUP_MS as u64);
    while Instant::now() < deadline {
        if let Some(err) = startup_fatal(log_path, startup_path) {
            fail_start(log_path, startup_path, &err);
            return Err(err);
        }
        if !is_running() && !any_singbox() {
            let detail = format_startup_error(collect_startup_tail(log_path, startup_path))
                .unwrap_or_else(|| {
                    format!(
                        "{}: sing-box exited",
                        demar_vpn_core::i18n::t("Could not connect")
                    )
                });
            fail_start(log_path, startup_path, &detail);
            return Err(detail);
        }
        if uplink::diag_port_open(Duration::from_millis(100)) {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(
            ConnectTimeouts::STARTUP_POLL_MS as u64,
        ));
    }
    let detail =
        format_startup_error(collect_startup_tail(log_path, startup_path)).unwrap_or_else(|| {
            format!(
                "{}: diag port unreachable",
                demar_vpn_core::i18n::t("Could not connect")
            )
        });
    fail_start(log_path, startup_path, &detail);
    Err(detail)
}

fn read_tail(path: &PathBuf) -> String {
    let Ok(bytes) = fs::read(path) else {
        return String::new();
    };
    let start = if bytes.len() > 4096 {
        let mut i = bytes.len() - 4096;
        while i < bytes.len() && (bytes[i] & 0xC0) == 0x80 {
            i += 1;
        }
        i
    } else {
        0
    };
    String::from_utf8_lossy(&bytes[start..]).into_owned()
}

fn collect_startup_tail(log_path: &PathBuf, startup_path: &PathBuf) -> String {
    let mut s = read_tail(log_path);
    s.push_str(&read_tail(startup_path));
    s
}

/// During poll: only hard fatals (parity C# `ContainsFatal`).
fn startup_fatal(log_path: &PathBuf, startup_path: &PathBuf) -> Option<String> {
    let tail = collect_startup_tail(log_path, startup_path);
    let low = tail.to_ascii_lowercase();
    if !(low.contains("fatal") || low.contains("panic:") || low.contains("access is denied")) {
        return None;
    }
    format_startup_error(tail)
}

fn format_startup_error(tail: String) -> Option<String> {
    if tail.trim().is_empty() {
        return None;
    }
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
    let snip: String = tail
        .chars()
        .rev()
        .take(200)
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    Some(snip)
}

fn any_singbox() -> bool {
    singbox_pids().next().is_some()
}

fn wait_singbox_gone() {
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && any_singbox() {
        std::thread::sleep(Duration::from_millis(50));
    }
    if any_singbox() {
        kill_singbox_by_name();
    }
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
    proc_pids("sing-box.exe")
}

fn proc_pids(want: &str) -> impl Iterator<Item = u32> {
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
                    &pe.szExeFile[..pe
                        .szExeFile
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(pe.szExeFile.len())],
                );
                if name.eq_ignore_ascii_case(want) {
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

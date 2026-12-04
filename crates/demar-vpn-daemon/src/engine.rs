//! sing-box subprocess + JobObject.

use std::fs;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use demar_vpn_core::app_log;
use demar_vpn_core::domain::vpn::{ConnectTimeouts, SingBoxDiag};
use demar_vpn_core::network::uplink;
use demar_vpn_core::paths;
use demar_vpn_core::vpn::inject_runtime_paths;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows::Win32::System::Threading::GetCurrentProcess;

use crate::wintun;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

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

fn eng() -> std::sync::MutexGuard<'static, Eng> {
    ENG.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn start(config_json: &str) -> Result<(), String> {
    stop();
    wintun::remove_demar_adapter();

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
        .current_dir(exe.parent().unwrap_or(work.as_path()))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW);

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

    wait_diag(&log_path)?;

    let mut g = eng();
    g.child = Some(child);
    g.job = job;
    g.up = 0;
    g.down = 0;
    app_log::append("[daemon] sing-box started");
    Ok(())
}

pub fn stop() {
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
    wintun::remove_demar_adapter();
    uplink::wait_diag_closed(ConnectTimeouts::DIAG_PORT_CLOSE_MS);
    g.up = 0;
    g.down = 0;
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
            let _ = GetCurrentProcess();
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

fn kill_singbox_by_name() {
    let _ = Command::new("taskkill")
        .args(["/IM", "sing-box.exe", "/F", "/T"])
        .creation_flags(CREATE_NO_WINDOW)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

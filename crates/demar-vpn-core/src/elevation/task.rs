//! Start / stop elevated daemon via schtasks.

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};

use super::grant::{self, GrantStatus};
use crate::app_log;
use crate::domain::vpn::ConnectTimeouts;
use crate::paths;
use crate::win_cmd;

/// Launch elevated daemon (reads launch.json). Falls back to direct spawn if already admin / no grant for dev.
pub fn run_elevated_daemon() -> Result<(), String> {
    match grant::evaluate() {
        GrantStatus::Granted => {
            let name = grant::task_name(&grant::grant_key());
            let mut cmd = Command::new("schtasks");
            cmd.args(["/Run", "/TN", &name])
                .stdout(Stdio::null())
                .stderr(Stdio::piped());
            win_cmd::no_window(&mut cmd);
            let out = cmd.output().map_err(|e| e.to_string())?;
            if !out.status.success() {
                return Err(format!(
                    "schtasks run failed: {}",
                    String::from_utf8_lossy(&out.stderr)
                ));
            }
            app_log::append(&format!("[vpn] elevated task started: {name}"));
            Ok(())
        }
        GrantStatus::Stale | GrantStatus::NotGranted => {
            let daemon = paths::daemon_exe();
            if !daemon.is_file() {
                return Err(format!("daemon missing: {}", daemon.display()));
            }
            let mut cmd = Command::new(&daemon);
            cmd.arg("--elevated");
            win_cmd::null_stdio(&mut cmd)
                .spawn()
                .map_err(|e| e.to_string())?;
            app_log::append("[vpn] daemon spawned (no grant / same token)");
            Ok(())
        }
    }
}

pub fn stop_elevated_task() {
    if !daemon_running() {
        return;
    }
    if grant::evaluate() == GrantStatus::Granted {
        let name = grant::task_name(&grant::grant_key());
        let mut cmd = Command::new("schtasks");
        cmd.args(["/End", "/TN", &name]);
        let _ = win_cmd::null_stdio(&mut cmd).status();
    }
    wait_daemon_gone();
}

fn wait_daemon_gone() {
    let deadline = Instant::now() + Duration::from_millis(ConnectTimeouts::TUN_TEARDOWN_MS as u64);
    while Instant::now() < deadline {
        if !daemon_running() {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

pub fn daemon_running() -> bool {
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return false;
        };
        let mut pe = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut found = false;
        if Process32FirstW(snap, &mut pe).is_ok() {
            loop {
                let name = String::from_utf16_lossy(
                    &pe.szExeFile[..pe
                        .szExeFile
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(pe.szExeFile.len())],
                );
                if name.eq_ignore_ascii_case("demar-vpn-daemon.exe") {
                    found = true;
                    break;
                }
                if Process32NextW(snap, &mut pe).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
        found
    }
}

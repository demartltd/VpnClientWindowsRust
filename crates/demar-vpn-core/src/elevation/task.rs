//! Start / stop elevated daemon via schtasks.

use std::process::{Command, Stdio};

use super::grant::{self, GrantStatus};
use crate::app_log;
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
            // Dev / already-admin: spawn local daemon with --elevated flag (same token).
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
    if grant::evaluate() != GrantStatus::Granted {
        return;
    }
    let name = grant::task_name(&grant::grant_key());
    let mut cmd = Command::new("schtasks");
    cmd.args(["/End", "/TN", &name]);
    let _ = win_cmd::null_stdio(&mut cmd).status();
}

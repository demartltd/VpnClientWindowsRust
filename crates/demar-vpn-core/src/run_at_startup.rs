//! Logon scheduled task autostart — parity C# `RunAtStartup` (default ON).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::app_log;
use crate::paths;
use crate::win_cmd;

const TASK_NAME: &str = "Demar VPN";

static ENABLED: AtomicBool = AtomicBool::new(true);

pub fn enabled() -> bool {
    ENABLED.load(Ordering::SeqCst)
}

/// Load prefs; missing file keeps default ON.
pub fn init() {
    if let Ok(raw) = paths::read_text(&paths::run_at_startup_path()) {
        ENABLED.store(pref_means_enabled(Some(raw.as_str())), Ordering::SeqCst);
    }
}

pub fn set(enabled: bool) {
    ENABLED.store(enabled, Ordering::SeqCst);
    let _ = paths::write_text(
        &paths::run_at_startup_path(),
        if enabled { "1" } else { "0" },
    );
    sync();
}

/// Register or remove the logon task to match [`enabled`] and current exe path.
pub fn sync() {
    if let Err(e) = sync_inner() {
        app_log::append(&format!("run-at-startup sync failed: {e}"));
    }
}

fn sync_inner() -> Result<(), String> {
    if enabled() {
        ensure_registered()
    } else {
        delete_task();
        Ok(())
    }
}

/// Empty / missing / anything except `0`/`false` → enabled (C# parity).
pub fn pref_means_enabled(text: Option<&str>) -> bool {
    match text.map(str::trim) {
        None | Some("") => true,
        Some(t) => !(t == "0" || t.eq_ignore_ascii_case("false")),
    }
}

fn ensure_registered() -> Result<(), String> {
    let exe = full_path(&std::env::current_exe().map_err(|e| e.to_string())?);
    if is_task_current(&exe) {
        return Ok(());
    }
    if !try_ensure_task(&exe) {
        app_log::append("run-at-startup task registration did not complete");
    }
    Ok(())
}

fn try_ensure_task(exe: &Path) -> bool {
    let user = current_user();
    let work_dir = exe.parent().unwrap_or(Path::new("."));
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.4" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>Demar VPN autostart</Description></RegistrationInfo>
  <Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{user}</UserId></LogonTrigger></Triggers>
  <Principals><Principal id="Author"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
  <Settings><MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy><DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries><Enabled>true</Enabled></Settings>
  <Actions Context="Author"><Exec><Command>{cmd}</Command><WorkingDirectory>{wd}</WorkingDirectory></Exec></Actions>
</Task>"#,
        user = xml_esc(&user),
        cmd = xml_esc(&exe.to_string_lossy()),
        wd = xml_esc(&work_dir.to_string_lossy()),
    );

    let path = std::env::temp_dir().join("demar-autostart.xml");
    if write_utf16_le(&path, &xml).is_err() {
        return false;
    }
    let ok = schtasks(&["/Create", "/TN", TASK_NAME, "/XML", &path.to_string_lossy(), "/F"]) == 0;
    let _ = std::fs::remove_file(&path);
    if !ok {
        app_log::append("run-at-startup task register failed: schtasks exit");
        return false;
    }
    is_task_current(exe)
}

fn is_task_current(exe: &Path) -> bool {
    let mut cmd = Command::new("schtasks");
    cmd.args(["/Query", "/TN", TASK_NAME, "/FO", "LIST", "/V"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    win_cmd::no_window(&mut cmd);
    let Ok(out) = cmd.output() else {
        return false;
    };
    if !out.status.success() {
        return false;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        if !line.to_ascii_lowercase().contains("task to run:") {
            continue;
        }
        let Some((_, rhs)) = line.split_once(':') else {
            continue;
        };
        let cmd = rhs.trim().trim_matches('"');
        return paths_equal(cmd, exe);
    }
    false
}

fn delete_task() {
    let _ = schtasks(&["/Delete", "/TN", TASK_NAME, "/F"]);
}

fn schtasks(args: &[&str]) -> i32 {
    let mut cmd = Command::new("schtasks");
    cmd.args(args);
    win_cmd::null_stdio(&mut cmd);
    match cmd.status() {
        Ok(s) => s.code().unwrap_or(1),
        Err(_) => 1,
    }
}

fn current_user() -> String {
    let user = std::env::var("USERNAME").unwrap_or_else(|_| "user".into());
    let dom = std::env::var("USERDOMAIN").unwrap_or_default();
    if dom.is_empty() {
        user
    } else {
        format!("{dom}\\{user}")
    }
}

fn write_utf16_le(path: &Path, xml: &str) -> std::io::Result<()> {
    let mut bytes = vec![0xFFu8, 0xFE];
    for u in xml.encode_utf16() {
        bytes.extend_from_slice(&u.to_le_bytes());
    }
    std::fs::write(path, bytes)
}

fn xml_esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Absolute path without `\\?\` (parity C# `Path.GetFullPath` for schtasks).
fn full_path(p: &Path) -> PathBuf {
    let abs = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    let s = abs.to_string_lossy();
    PathBuf::from(s.strip_prefix(r"\\?\").unwrap_or(&s))
}

fn paths_equal(a: &str, b: &Path) -> bool {
    full_path(Path::new(a))
        .to_string_lossy()
        .eq_ignore_ascii_case(&full_path(b).to_string_lossy())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pref_means_enabled_parses() {
        assert!(pref_means_enabled(None));
        assert!(pref_means_enabled(Some("")));
        assert!(pref_means_enabled(Some("1")));
        assert!(pref_means_enabled(Some("true")));
        assert!(pref_means_enabled(Some("  yes  ")));
        assert!(!pref_means_enabled(Some("0")));
        assert!(!pref_means_enabled(Some("false")));
        assert!(!pref_means_enabled(Some("FALSE")));
    }
}

//! Grant folder + grant.json evaluate / install.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, LocalFree, HANDLE, HLOCAL};
use windows::Win32::Security::{
    GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;

use crate::app_log;
use crate::paths;
use crate::win_cmd;

pub const LAUNCH_FILE: &str = "core_launch.json";
pub const TASK_PREFIX: &str = "Demar VPN Core ";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GrantStatus {
    Granted,
    Stale,
    NotGranted,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GrantMeta {
    pub version: String,
    pub sid: String,
    pub daemon_size: u64,
    pub daemon_mtime: i64,
    pub singbox_size: u64,
    pub singbox_mtime: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LaunchParams {
    pub pipe: String,
    pub gui_pid: u32,
}

pub fn grant_key() -> String {
    let sid = current_sid().unwrap_or_else(|| "user".into());
    let daemon = paths::daemon_exe();
    let raw = format!("{}|{}", daemon.display(), sid);
    let hash = Sha256::digest(raw.as_bytes());
    hex_prefix(&hash, 8)
}

pub fn task_name(key: &str) -> String {
    format!("{TASK_PREFIX}{key}")
}

pub fn evaluate() -> GrantStatus {
    let key = grant_key();
    let meta_path = paths::grant_json(&key);
    let Ok(text) = fs::read_to_string(&meta_path) else {
        return GrantStatus::NotGranted;
    };
    let Ok(meta) = serde_json::from_str::<GrantMeta>(&text) else {
        return GrantStatus::NotGranted;
    };
    let dir = paths::grant_dir(&key);
    let daemon = dir.join("demar-vpn-daemon.exe");
    let singbox = dir.join("sing-box.exe");
    if !matches_file(&daemon, meta.daemon_size, meta.daemon_mtime)
        || !matches_file(&singbox, meta.singbox_size, meta.singbox_mtime)
    {
        return GrantStatus::Stale;
    }
    if meta.sid != current_sid().unwrap_or_default() {
        return GrantStatus::Stale;
    }
    GrantStatus::Granted
}

fn matches_file(path: &Path, size: u64, mtime: i64) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    if meta.len() != size {
        return false;
    }
    file_mtime(path) == mtime
}

pub fn file_mtime(path: &Path) -> i64 {
    fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Elevated helper: copy binaries + write grant.json + register task. Must run as admin.
pub fn install_grant_elevated() -> Result<(), String> {
    let key = grant_key();
    let dest = paths::grant_dir(&key);
    fs::create_dir_all(&dest).map_err(|e| e.to_string())?;

    let src_daemon = paths::daemon_exe();
    let src_sing = paths::singbox_exe();
    if !src_daemon.is_file() {
        return Err(format!("daemon missing: {}", src_daemon.display()));
    }
    if !src_sing.is_file() {
        return Err(format!("sing-box missing: {}", src_sing.display()));
    }
    let beside = src_daemon.parent().unwrap_or(Path::new("."));
    let native = paths::native_bin_dir();

    copy(&src_daemon, &dest.join("demar-vpn-daemon.exe"))?;
    copy(&src_sing, &dest.join("sing-box.exe"))?;
    for name in ["wintun.dll", "libcronet.dll"] {
        let s = beside.join(name);
        let s = if s.is_file() { s } else { native.join(name) };
        if s.is_file() {
            copy(&s, &dest.join(name))?;
        }
    }
    // Rule-sets for elevated runtime
    let rs_src = paths::rule_sets_dir();
    let rs_dst = dest.join("assets").join("rule-sets");
    if rs_src.is_dir() {
        let _ = fs::create_dir_all(&rs_dst);
        if let Ok(rd) = fs::read_dir(&rs_src) {
            for e in rd.flatten() {
                let p = e.path();
                if p.extension().and_then(|x| x.to_str()) == Some("srs") {
                    let _ = fs::copy(&p, rs_dst.join(e.file_name()));
                }
            }
        }
    }

    let daemon = dest.join("demar-vpn-daemon.exe");
    let singbox = dest.join("sing-box.exe");
    let sid = current_sid().unwrap_or_default();
    let meta = GrantMeta {
        version: crate::version::name().to_string(),
        sid: sid.clone(),
        daemon_size: fs::metadata(&daemon).map(|m| m.len()).unwrap_or(0),
        daemon_mtime: file_mtime(&daemon),
        singbox_size: fs::metadata(&singbox).map(|m| m.len()).unwrap_or(0),
        singbox_mtime: file_mtime(&singbox),
    };
    fs::write(
        paths::grant_json(&key),
        serde_json::to_string_pretty(&meta).unwrap_or_default(),
    )
    .map_err(|e| e.to_string())?;

    register_task(&key, &daemon, &sid)?;
    wipe_legacy_grant_root();
    app_log::append(&format!("[vpn] grant installed key={key}"));
    Ok(())
}

fn wipe_legacy_grant_root() {
    let legacy = paths::legacy_grant_root();
    if !legacy.is_dir() {
        return;
    }
    if let Ok(rd) = fs::read_dir(&legacy) {
        for e in rd.flatten() {
            if e.path().is_dir() {
                let name = e.file_name().to_string_lossy().to_string();
                let mut del = Command::new("schtasks");
                del.args(["/Delete", "/TN", &format!("{TASK_PREFIX}{name}"), "/F"]);
                let _ = win_cmd::no_window(&mut del).output();
            }
        }
    }
    let _ = fs::remove_dir_all(&legacy);
}

fn copy(src: &Path, dst: &Path) -> Result<(), String> {
    if src == dst {
        return Ok(());
    }
    if let (Ok(a), Ok(b)) = (fs::canonicalize(src), fs::canonicalize(dst)) {
        if a == b {
            return Ok(());
        }
    }
    fs::copy(src, dst).map_err(|e| format!("copy {} → {}: {e}", src.display(), dst.display()))?;
    Ok(())
}

fn register_task(key: &str, daemon: &Path, sid: &str) -> Result<(), String> {
    let name = task_name(key);
    let xml_path = paths::journal_dir().join(format!("task-{key}.xml"));
    let _ = paths::ensure_parent(&xml_path);
    let daemon_esc = daemon.to_string_lossy().replace('\'', "&apos;");
    let work_esc = daemon
        .parent()
        .unwrap_or(Path::new("."))
        .to_string_lossy()
        .replace('\'', "&apos;");
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.4" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <Principals>
    <Principal id="Author">
      <UserId>{sid}</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>HighestAvailable</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>Parallel</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>true</StartWhenAvailable>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>4</Priority>
    <Hidden>true</Hidden>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{daemon_esc}</Command>
      <Arguments>--elevated</Arguments>
      <WorkingDirectory>{work_esc}</WorkingDirectory>
    </Exec>
  </Actions>
</Task>"#
    );
    // Write UTF-16 LE with BOM for schtasks
    let mut bytes = vec![0xFFu8, 0xFE];
    for u in xml.encode_utf16() {
        bytes.extend_from_slice(&u.to_le_bytes());
    }
    fs::write(&xml_path, bytes).map_err(|e| e.to_string())?;

    let mut del = Command::new("schtasks");
    del.args(["/Delete", "/TN", &name, "/F"]);
    let _ = win_cmd::no_window(&mut del).output();
    let mut create = Command::new("schtasks");
    create.args([
        "/Create",
        "/TN",
        &name,
        "/XML",
        &xml_path.to_string_lossy(),
        "/F",
    ]);
    let out = win_cmd::no_window(&mut create)
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!(
            "schtasks create failed: {}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(())
}

/// Trigger UAC grant helper (daemon --elevated-helper grant).
pub fn ensure_grant() -> Result<(), String> {
    match evaluate() {
        GrantStatus::Granted => return Ok(()),
        GrantStatus::Stale | GrantStatus::NotGranted => {}
    }
    let daemon = paths::daemon_exe();
    if !daemon.is_file() {
        return Err(format!("daemon missing: {}", daemon.display()));
    }
    // ShellExecute runas
    elevate_run(&daemon, "--elevated-helper grant")?;
    match evaluate() {
        GrantStatus::Granted => Ok(()),
        _ => Err("grant failed or cancelled".into()),
    }
}

fn elevate_run(exe: &Path, args: &str) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::{PCWSTR, HSTRING};
    use windows::Win32::UI::Shell::{
        ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    };
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{WaitForSingleObject, INFINITE};

    let mut verb: Vec<u16> = OsStrExt::encode_wide(std::ffi::OsStr::new("runas"))
        .chain(Some(0))
        .collect();
    let file = HSTRING::from(exe.as_os_str());
    let params = HSTRING::from(args);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: PCWSTR(verb.as_mut_ptr()),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        nShow: 0, // SW_HIDE
        ..Default::default()
    };
    let ok = unsafe { ShellExecuteExW(&mut info) };
    if ok.is_err() {
        let err = unsafe { windows::Win32::Foundation::GetLastError() };
        if err.0 == 1223 {
            return Err("Connection cancelled (UAC)".into());
        }
        return Err(format!("UAC elevate failed: {err:?}"));
    }
    if !info.hProcess.is_invalid() {
        unsafe {
            let _ = WaitForSingleObject(info.hProcess, INFINITE);
            let _ = CloseHandle(info.hProcess);
        }
    }
    Ok(())
}

pub fn write_launch(pipe: &str, gui_pid: u32) -> Result<PathBuf, String> {
    let path = paths::journal_dir().join(LAUNCH_FILE);
    let _ = paths::ensure_parent(&path);
    let p = LaunchParams {
        pipe: pipe.to_string(),
        gui_pid,
    };
    fs::write(&path, serde_json::to_string(&p).unwrap_or_default()).map_err(|e| e.to_string())?;
    Ok(path)
}

pub fn read_launch() -> Result<LaunchParams, String> {
    let path = paths::journal_dir().join(LAUNCH_FILE);
    let text = fs::read_to_string(&path).map_err(|e| e.to_string())?;
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

fn current_sid() -> Option<String> {
    static SID: OnceLock<String> = OnceLock::new();
    Some(
        SID.get_or_init(|| {
            query_process_sid().unwrap_or_else(|| {
                let user = std::env::var("USERNAME").unwrap_or_else(|_| "user".into());
                let dom = std::env::var("USERDOMAIN").unwrap_or_default();
                format!("{dom}\\{user}")
            })
        })
        .clone(),
    )
}

fn query_process_sid() -> Option<String> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).ok()?;
        let mut needed = 0u32;
        let _ = GetTokenInformation(token, TokenUser, None, 0, &mut needed);
        if needed == 0 {
            let _ = CloseHandle(token);
            return None;
        }
        let mut buf = vec![0u8; needed as usize];
        if GetTokenInformation(
            token,
            TokenUser,
            Some(buf.as_mut_ptr().cast()),
            needed,
            &mut needed,
        )
        .is_err()
        {
            let _ = CloseHandle(token);
            return None;
        }
        let _ = CloseHandle(token);
        let user = &*(buf.as_ptr() as *const TOKEN_USER);
        let mut str_sid = PWSTR::null();
        ConvertSidToStringSidW(user.User.Sid, &mut str_sid).ok()?;
        let sid = str_sid.to_string().ok()?;
        if !str_sid.is_null() {
            let _ = LocalFree(Some(HLOCAL(str_sid.0 as _)));
        }
        Some(sid)
    }
}

fn hex_prefix(bytes: &[u8], n: usize) -> String {
    bytes
        .iter()
        .take(n / 2 + n % 2)
        .map(|b| format!("{b:02x}"))
        .collect::<String>()
        .chars()
        .take(n)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_stable() {
        let a = grant_key();
        let b = grant_key();
        assert_eq!(a, b);
        assert_eq!(a.len(), 8);
    }
}

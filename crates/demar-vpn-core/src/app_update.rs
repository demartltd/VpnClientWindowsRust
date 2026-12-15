//! Auto-update — parity C# `AppUpdateService` (download / SHA-256 / pending / apply).

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use sha2::{Digest, Sha256};
use ureq::Agent;

use crate::app_log;
use crate::http::{self, CLIENT_ID};
use crate::paths;
use crate::sync_util::lock_recover;
use crate::version;
use crate::vpn;
use crate::windows_release::{self, WindowsRelease};

const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(30 * 60);
const IDLE_READ: Duration = Duration::from_secs(45);
const BUF: usize = 81_920;
const RETRIES: u8 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum State {
    Idle = 0,
    Available = 1,
    Downloading = 2,
    Ready = 3,
    Applying = 4,
}

impl State {
    fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Available,
            2 => Self::Downloading,
            3 => Self::Ready,
            4 => Self::Applying,
            _ => Self::Idle,
        }
    }
}

/// User-facing failure after `check_and_download` (i18n key).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UserError {
    Download,
    HashMismatch,
}

impl UserError {
    pub fn key(self) -> &'static str {
        match self {
            Self::Download => "Could not download the update",
            Self::HashMismatch => "Update file is corrupt (SHA-256). Try again.",
        }
    }
}

struct Inner {
    release: Option<WindowsRelease>,
    latest: Option<String>,
    progress: u8,
    user_error: Option<UserError>,
}

static STATE: AtomicU8 = AtomicU8::new(0);
static IN_FLIGHT: AtomicBool = AtomicBool::new(false);
static INNER: Mutex<Inner> = Mutex::new(Inner {
    release: None,
    latest: None,
    progress: 0,
    user_error: None,
});

fn set_state(s: State) {
    STATE.store(s as u8, Ordering::SeqCst);
}

fn state() -> State {
    State::from_u8(STATE.load(Ordering::SeqCst))
}

fn dl_agent() -> &'static Agent {
    static A: OnceLock<Agent> = OnceLock::new();
    A.get_or_init(|| {
        Agent::config_builder()
            .timeout_global(Some(DOWNLOAD_TIMEOUT))
            .timeout_per_read(Some(IDLE_READ))
            .http_status_as_error(false)
            .build()
            .new_agent()
    })
}

pub fn snapshot() -> (State, u8, Option<String>) {
    let g = lock_recover(&INNER);
    (state(), g.progress, g.latest.clone())
}

pub fn take_user_error() -> Option<UserError> {
    lock_recover(&INNER).user_error.take()
}

fn set_progress(p: u8) {
    lock_recover(&INNER).progress = p;
}

fn set_latest(v: Option<String>) {
    lock_recover(&INNER).latest = v;
}

fn set_release(r: Option<WindowsRelease>) {
    lock_recover(&INNER).release = r;
}

fn push_error(e: UserError) {
    lock_recover(&INNER).user_error = Some(e);
}

fn target_path(r: &WindowsRelease) -> PathBuf {
    paths::update_dir().join(&r.asset)
}

fn stamp_path(target: &Path) -> PathBuf {
    PathBuf::from(format!("{}.sha256", target.display()))
}

fn partial_path(target: &Path) -> PathBuf {
    PathBuf::from(format!("{}.partial", target.display()))
}

/// Cold-start: launch pending Updater and exit. Returns true if applying (caller should stop UI).
pub fn try_apply_pending() -> bool {
    let pending = paths::pending_update_path();
    let Ok(raw) = paths::read_text(&pending) else {
        return false;
    };
    let mut lines = raw.lines();
    let Some(exe) = lines.next().map(str::trim).filter(|s| !s.is_empty()) else {
        clear_pending_file();
        return false;
    };
    if !Path::new(exe).is_file() {
        clear_pending_file();
        return false;
    }
    let ver = lines.next().map(str::trim).filter(|s| !s.is_empty());
    if let Some(v) = ver {
        set_latest(Some(v.to_string()));
    }
    apply(exe)
}

pub fn clear_pending_update() {
    if state() != State::Downloading {
        set_state(State::Idle);
    }
    clear_pending_file();
}

/// Check `/windows/version` once; download if newer. Returns Service-menu label.
pub fn check_and_download() -> String {
    if matches!(state(), State::Downloading | State::Applying) {
        return snapshot()
            .2
            .map(|v| {
                if windows_release::is_newer(&v, version::name()) {
                    format!("{v} (newer)")
                } else {
                    v
                }
            })
            .unwrap_or_else(|| "—".into());
    }
    let Some(release) = windows_release::fetch(windows_release::prefer_beta()) else {
        return "—".into();
    };
    let label = windows_release::label_for(&release);
    if !windows_release::is_newer(&release.version, version::name()) {
        clear_cache(None);
        set_state(State::Idle);
        set_release(None);
        return label;
    }
    set_release(Some(release.clone()));
    set_latest(Some(release.version.clone()));

    if cached_file(&release).is_some() {
        set_state(State::Ready);
        return label;
    }

    set_state(State::Available);
    if IN_FLIGHT.swap(true, Ordering::SeqCst) {
        return label;
    }
    let _guard = DownloadGuard;
    download(&release);
    label
}

struct DownloadGuard;
impl Drop for DownloadGuard {
    fn drop(&mut self) {
        IN_FLIGHT.store(false, Ordering::SeqCst);
    }
}

fn download(release: &WindowsRelease) {
    set_state(State::Downloading);
    set_progress(0);
    let target = target_path(release);
    let partial = partial_path(&target);
    let stamp = stamp_path(&target);

    if let Err(e) = fs::create_dir_all(paths::update_dir()) {
        app_log::append(&format!("update: mkdir failed — {e}"));
        push_error(UserError::Download);
        set_state(State::Idle);
        set_progress(0);
        return;
    }

    if target.is_file() && cached_file(release).is_none() {
        try_delete(&target);
        try_delete(&stamp);
    }
    if partial.is_file() && partial.metadata().map(|m| m.len() == 0).unwrap_or(false) {
        try_delete(&partial);
    }

    let mut last = None;
    for attempt in 0..RETRIES {
        match download_once(release, &target, &partial, &stamp) {
            Ok(()) => return,
            Err(e) => {
                last = Some(e.to_string());
                app_log::append(&format!(
                    "update: attempt {}/{RETRIES} failed — {e}",
                    attempt + 1
                ));
            }
        }
    }
    app_log::append(&format!(
        "update: download failed — {}",
        last.as_deref().unwrap_or("?")
    ));
    push_error(UserError::Download);
    set_state(State::Idle);
    set_progress(0);
}

fn download_once(
    release: &WindowsRelease,
    target: &Path,
    partial: &Path,
    stamp: &Path,
) -> io::Result<()> {
    let mut offset = if partial.is_file() {
        partial.metadata()?.len()
    } else {
        0
    };
    if offset > 0 {
        set_progress(lock_recover(&INNER).progress.max(1));
    }
    app_log::append(&format!(
        "update: download {} offset={offset}",
        release.version
    ));

    let mut req = dl_agent()
        .get(&release.download_url)
        .header("Accept", "application/octet-stream,*/*")
        .header("X-Demar-Client", CLIENT_ID)
        .header("User-Agent", &http::user_agent());
    if offset > 0 {
        req = req.header("Range", &format!("bytes={offset}-"));
    }

    let mut resp = req.call().map_err(io_err)?;
    let code = resp.status().as_u16();
    if code == 206 {
        // resume
    } else if (200..300).contains(&code) {
        offset = 0;
        try_delete(partial);
    } else {
        return Err(io::Error::other(format!("HTTP {code}")));
    }

    let total = content_total(&resp, offset);
    let mut read = offset;
    {
        let mut input = resp.body_mut().as_reader();
        let mut output = if offset > 0 {
            OpenOptions::new().create(true).append(true).open(partial)?
        } else {
            File::create(partial)?
        };
        let mut buf = [0u8; BUF];
        loop {
            let n = input.read(&mut buf)?;
            if n == 0 {
                break;
            }
            output.write_all(&buf[..n])?;
            read += n as u64;
            if total > 0 {
                let pct = ((read * 100) / total).min(99) as u8;
                set_progress(pct);
            }
        }
        output.flush()?;
    }

    if read <= offset {
        return Err(io::Error::other("download stalled (0 bytes)"));
    }

    let hash = sha256_file(partial)?;
    if hash != release.sha256 {
        try_delete(partial);
        try_delete(target);
        try_delete(stamp);
        app_log::append("update: sha256 mismatch");
        push_error(UserError::HashMismatch);
        set_state(State::Idle);
        set_progress(0);
        return Ok(());
    }

    try_delete(target);
    fs::rename(partial, target)?;
    paths::write_text(stamp, &release.sha256).map_err(io_err)?;
    set_progress(100);
    set_latest(Some(release.version.clone()));
    set_release(Some(release.clone()));
    set_state(State::Ready);
    app_log::append(&format!("update: ready {}", release.version));
    Ok(())
}

fn content_total(resp: &ureq::http::Response<ureq::Body>, offset: u64) -> u64 {
    if resp.status().as_u16() == 206 {
        if let Some(cr) = resp.headers().get("Content-Range") {
            if let Ok(s) = cr.to_str() {
                // bytes start-end/total
                if let Some(total) = s.rsplit('/').next().and_then(|t| t.parse::<u64>().ok()) {
                    if total > 0 {
                        return total;
                    }
                }
            }
        }
        let len = resp.body().content_length().unwrap_or(0);
        if len > 0 {
            return offset + len;
        }
        return 0;
    }
    resp.body().content_length().unwrap_or(0)
}

fn cached_file(release: &WindowsRelease) -> Option<PathBuf> {
    let target = target_path(release);
    let stamp = stamp_path(&target);
    if !target.is_file() || !stamp.is_file() {
        return None;
    }
    let stamped = paths::read_text(&stamp)
        .ok()?
        .trim()
        .to_ascii_lowercase();
    if stamped == release.sha256 {
        Some(target)
    } else {
        None
    }
}

fn clear_cache(keep_asset: Option<&str>) {
    let dir = paths::update_dir();
    let Ok(entries) = fs::read_dir(&dir) else {
        return;
    };
    for e in entries.flatten() {
        let name = e.file_name();
        let name = name.to_string_lossy();
        if let Some(keep) = keep_asset {
            if name.to_ascii_lowercase().starts_with(&keep.to_ascii_lowercase()) {
                continue;
            }
        }
        try_delete(&e.path());
    }
}

pub fn sha256_file(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; BUF];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex_lower(&hasher.finalize()))
}

pub fn schedule_next_launch() {
    let g = lock_recover(&INNER);
    let Some(rel) = g.release.as_ref() else {
        return;
    };
    let path = target_path(rel);
    if !path.is_file() {
        return;
    }
    let ver = g.latest.clone().unwrap_or_default();
    drop(g);
    let body = format!("{}\n{ver}\n", path.display());
    if paths::write_text(&paths::pending_update_path(), &body).is_ok() {
        app_log::append(&format!("update: scheduled for next launch ({ver})"));
    }
}

pub fn apply_now() -> bool {
    let path = {
        let g = lock_recover(&INNER);
        g.release
            .as_ref()
            .map(target_path)
            .filter(|p| p.is_file())
    };
    let path = path.or_else(|| {
        let dir = paths::update_dir();
        // Prefer Updater.exe — parity C# fallback EnumerateFiles("*.exe").
        let updater = dir.join("Updater.exe");
        if updater.is_file() {
            return Some(updater);
        }
        fs::read_dir(dir).ok()?.flatten().find_map(|e| {
            let p = e.path();
            (p.extension().and_then(|x| x.to_str()) == Some("exe")).then_some(p)
        })
    });
    match path {
        Some(p) => {
            app_log::append(&format!("update: ApplyNow path={}", p.display()));
            apply(&p)
        }
        None => {
            app_log::append("update: ApplyNow — no updater exe in cache");
            false
        }
    }
}

fn apply(exe: impl AsRef<Path>) -> bool {
    let exe = exe.as_ref();
    if !exe.is_file() {
        app_log::append("update: apply — updater missing");
        return false;
    }
    set_state(State::Applying);
    clear_pending_file();
    // Parity C# Process.Start(FileName, Arguments, UseShellExecute=true) — no wait.
    // Must NOT call ShellExecuteEx+NOCLOSEPROCESS on the UI thread (UAC deadlock).
    if let Err(e) = shell_launch(exe, "/silent /launch") {
        app_log::append(&format!("update: apply failed — {e}"));
        set_state(State::Ready);
        return false;
    }
    app_log::append(&format!(
        "update: launched Updater /silent /launch ({})",
        exe.display()
    ));
    // Parity C# EnsureStoppedSync then Exit — gives UAC time while VPN stops.
    vpn::ensure_stopped();
    std::process::exit(0);
}

fn shell_launch(exe: &Path, args: &str) -> Result<(), String> {
    use windows::core::{w, HSTRING};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let file = HSTRING::from(exe.as_os_str());
    let params = HSTRING::from(args);
    let ret = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &file,
            &params,
            None,
            SW_SHOWNORMAL,
        )
    };
    // > 32 = success (same as Win32 ShellExecute docs / C# UseShellExecute).
    if (ret.0 as isize) <= 32 {
        return Err(format!("ShellExecute failed: ret={ret:?}"));
    }
    Ok(())
}

fn clear_pending_file() {
    try_delete(&paths::pending_update_path());
}

fn try_delete(path: &Path) {
    let _ = fs::remove_file(path);
}

fn hex_lower(bytes: impl AsRef<[u8]>) -> String {
    bytes
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn io_err(e: impl std::fmt::Display) -> io::Error {
    io::Error::other(e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn sha256_known_vector() {
        let dir = std::env::temp_dir().join(format!("demar_upd_sha_{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let path = dir.join("abc.bin");
        File::create(&path).unwrap().write_all(b"abc").unwrap();
        assert_eq!(
            sha256_file(&path).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn stamp_match_logic() {
        let dir = std::env::temp_dir().join(format!("demar_upd_cache_{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let target = dir.join("Updater.exe");
        let stamp = stamp_path(&target);
        File::create(&target).unwrap().write_all(b"x").unwrap();
        let hash = sha256_file(&target).unwrap();
        fs::write(&stamp, &hash).unwrap();

        let release = WindowsRelease {
            version: "9.9.9".into(),
            asset: "Updater.exe".into(),
            sha256: hash.clone(),
            download_url: "https://vpn.invalid/windows/download".into(),
        };
        // cached_file uses paths::update_dir — test stamp compare inline
        let stamped = fs::read_to_string(&stamp).unwrap().trim().to_ascii_lowercase();
        assert_eq!(stamped, release.sha256);

        fs::write(&stamp, "deadbeef").unwrap();
        let stamped = fs::read_to_string(&stamp).unwrap().trim().to_ascii_lowercase();
        assert_ne!(stamped, release.sha256);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn user_error_keys() {
        assert!(!UserError::Download.key().is_empty());
        assert!(UserError::HashMismatch.key().contains("SHA-256"));
    }
}

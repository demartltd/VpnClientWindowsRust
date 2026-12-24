//! Auto-update — parity C# `AppUpdateService` (download / SHA-256 / pending / apply).

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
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
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const RECV_RESPONSE: Duration = Duration::from_secs(25);
const IDLE_READ: Duration = Duration::from_secs(45);
const BUF: usize = 81_920;
const RETRIES: u8 = 3;
/// Exclusive writer — C# `FileShare.None`.
const SHARE_NONE: u32 = 0;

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
            .timeout_connect(Some(CONNECT_TIMEOUT))
            .timeout_recv_response(Some(RECV_RESPONSE))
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

fn set_progress_at_least(min: u8) {
    let mut g = lock_recover(&INNER);
    g.progress = g.progress.max(min);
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

fn file_len(path: &Path) -> u64 {
    path.metadata().map(|m| m.len()).unwrap_or(0)
}

fn drop_empty(path: &Path) -> bool {
    if file_len(path) != 0 {
        return false;
    }
    try_delete(path);
    true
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
    let path = Path::new(exe);
    if !verified_exe(path) {
        app_log::append("update: pending updater failed SHA-256/stamp check");
        clear_pending_file();
        return false;
    }
    if let Some(v) = lines.next().map(str::trim).filter(|s| !s.is_empty()) {
        set_latest(Some(v.to_string()));
    }
    apply(path)
}

pub fn clear_pending_update() {
    if state() != State::Downloading {
        set_state(State::Idle);
    }
    clear_pending_file();
}

/// Check `/windows/version` once; download if newer. Returns Service-menu label.
/// Download runs on a worker so session refresh is not blocked (parity C#).
pub fn check_and_download() -> String {
    if matches!(state(), State::Downloading | State::Applying) {
        return snapshot()
            .2
            .as_deref()
            .map(windows_release::version_label)
            .unwrap_or_else(|| "—".into());
    }
    let Some(release) = windows_release::fetch(windows_release::prefer_beta()) else {
        return "—".into();
    };
    let label = windows_release::label_for(&release);
    if !windows_release::is_newer(&release.version, version::name()) {
        clear_cache();
        set_state(State::Idle);
        set_release(None);
        return label;
    }
    set_release(Some(release.clone()));
    set_latest(Some(release.version.clone()));

    if is_cached(&release) {
        set_state(State::Ready);
        return label;
    }

    set_state(State::Available);
    if IN_FLIGHT.swap(true, Ordering::SeqCst) {
        return label;
    }
    std::thread::spawn(move || {
        let _guard = DownloadGuard;
        download(&release);
    });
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
    let target = target_path(release);
    let partial = partial_path(&target);
    let stamp = stamp_path(&target);
    if let Err(e) = fs::create_dir_all(paths::update_dir()) {
        app_log::append(&format!("update: mkdir failed — {e}"));
        fail(UserError::Download);
        return;
    }

    if target.is_file() && !is_cached(release) {
        try_delete(&target);
        try_delete(&stamp);
    }
    if drop_empty(&partial) {
        set_progress(0);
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
    fail(UserError::Download);
}

fn reset_idle() {
    set_state(State::Idle);
    set_progress(0);
}

fn fail(err: UserError) {
    push_error(err);
    reset_idle();
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Resume {
    Append,
    Restart,
    Reset,
}

fn resume_mode(code: u16, offset: u64) -> Result<Resume, u16> {
    match code {
        206 if offset > 0 => Ok(Resume::Append),
        200..=299 => Ok(Resume::Restart),
        416 => Ok(Resume::Reset),
        other => Err(other),
    }
}

fn download_complete(read: u64, total: u64) -> bool {
    total == 0 || read == total
}

fn progress_pct(read: u64, total: u64) -> u8 {
    if read == 0 {
        return 0;
    }
    if total == 0 {
        return 1;
    }
    (((read.saturating_mul(100)) / total).min(99) as u8).max(1)
}

fn publish_progress(read: u64, total: u64) {
    set_progress_at_least(progress_pct(read, total));
}

fn download_once(
    release: &WindowsRelease,
    target: &Path,
    partial: &Path,
    stamp: &Path,
) -> io::Result<()> {
    let mut offset = file_len(partial);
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
    match resume_mode(resp.status().as_u16(), offset) {
        Ok(Resume::Append) => {}
        Ok(Resume::Restart) => {
            offset = 0;
            try_delete(partial);
            set_progress(0);
        }
        Ok(Resume::Reset) => {
            try_delete(partial);
            return Err(io::Error::other("HTTP 416"));
        }
        Err(code) => return Err(io::Error::other(format!("HTTP {code}"))),
    }

    let total = parse_content_total(
        resp.status().as_u16(),
        resp.headers()
            .get("Content-Range")
            .and_then(|v| v.to_str().ok()),
        resp.body().content_length().unwrap_or(0),
        offset,
    );
    if total > 0 && offset > total {
        try_delete(partial);
        return Err(io::Error::other("partial larger than Content-Range"));
    }

    let mut read = offset;
    publish_progress(read, total);
    {
        let mut input = resp.body_mut().as_reader();
        let mut output = open_partial(partial, offset > 0)?;
        let mut buf = [0u8; BUF];
        loop {
            let n = input.read(&mut buf)?;
            if n == 0 {
                break;
            }
            output.write_all(&buf[..n])?;
            read += n as u64;
            publish_progress(read, total);
        }
        output.flush()?;
    }

    if read <= offset {
        return Err(io::Error::other("download stalled (0 bytes)"));
    }
    if !download_complete(read, total) {
        return Err(io::Error::other(format!(
            "download incomplete ({read}/{total})"
        )));
    }

    let hash = sha256_file(partial)?;
    if hash != release.sha256 {
        try_delete(partial);
        try_delete(target);
        try_delete(stamp);
        app_log::append("update: sha256 mismatch");
        fail(UserError::HashMismatch);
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

fn open_partial(path: &Path, append: bool) -> io::Result<File> {
    let mut opt = OpenOptions::new();
    opt.write(true).create(true).share_mode(SHARE_NONE);
    if append {
        opt.append(true);
    } else {
        opt.truncate(true);
    }
    opt.open(path)
}

fn parse_content_total(
    status: u16,
    content_range: Option<&str>,
    content_length: u64,
    offset: u64,
) -> u64 {
    if status == 206 {
        if let Some(total) = content_range
            .and_then(|s| s.rsplit('/').next())
            .and_then(|t| t.parse::<u64>().ok())
            .filter(|&t| t > 0)
        {
            return total;
        }
        if content_length > 0 {
            return offset + content_length;
        }
        return 0;
    }
    content_length
}

fn stamp_sha(path: &Path) -> Option<String> {
    let stamped = paths::read_text(&stamp_path(path)).ok()?;
    let t = stamped.trim().to_ascii_lowercase();
    (!t.is_empty()).then_some(t)
}

fn verified_exe(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    let Some(expected) = stamp_sha(path) else {
        return false;
    };
    sha256_file(path).ok().as_deref() == Some(expected.as_str())
}

fn is_cached(release: &WindowsRelease) -> bool {
    let target = target_path(release);
    target.is_file() && stamp_sha(&target).as_deref() == Some(release.sha256.as_str())
}

fn clear_cache() {
    let dir = paths::update_dir();
    let Ok(entries) = fs::read_dir(&dir) else {
        return;
    };
    for e in entries.flatten() {
        try_delete(&e.path());
    }
}

fn sha256_file(path: &Path) -> io::Result<String> {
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
    let (path, ver) = {
        let g = lock_recover(&INNER);
        let Some(rel) = g.release.as_ref() else {
            return;
        };
        (target_path(rel), g.latest.clone().unwrap_or_default())
    };
    if !verified_exe(&path) {
        return;
    }
    let body = format!("{}\n{ver}\n", path.display());
    if paths::write_text(&paths::pending_update_path(), &body).is_ok() {
        app_log::append(&format!("update: scheduled for next launch ({ver})"));
    }
}

pub fn apply_now() -> bool {
    let path = {
        let g = lock_recover(&INNER);
        g.release.as_ref().map(target_path)
    }
    .filter(|p| verified_exe(p));
    let path = path.or_else(|| {
        let updater = paths::update_dir().join("Updater.exe");
        verified_exe(&updater).then_some(updater)
    });
    match path {
        Some(p) => {
            app_log::append(&format!("update: ApplyNow path={}", p.display()));
            apply(&p)
        }
        None => {
            app_log::append("update: ApplyNow — no verified updater in cache");
            false
        }
    }
}

fn apply(exe: impl AsRef<Path>) -> bool {
    let exe = exe.as_ref();
    if !verified_exe(exe) {
        app_log::append("update: apply — updater missing or unverified");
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
    let ret = unsafe { ShellExecuteW(None, w!("open"), &file, &params, None, SW_SHOWNORMAL) };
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
    bytes.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

fn io_err(e: impl std::fmt::Display) -> io::Error {
    io::Error::other(e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("demar_upd_{tag}_{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        dir
    }

    #[test]
    fn sha256_known_vector() {
        let dir = temp_dir("sha");
        let path = dir.join("abc.bin");
        File::create(&path).unwrap().write_all(b"abc").unwrap();
        assert_eq!(
            sha256_file(&path).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn empty_partial_is_dropped() {
        let dir = temp_dir("empty");
        let partial = dir.join("Updater.exe.partial");
        File::create(&partial).unwrap();
        assert!(drop_empty(&partial));
        assert!(!partial.is_file());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn resume_http_modes() {
        assert_eq!(resume_mode(206, 10).unwrap(), Resume::Append);
        assert_eq!(resume_mode(200, 10).unwrap(), Resume::Restart);
        assert_eq!(resume_mode(416, 10).unwrap(), Resume::Reset);
        assert_eq!(resume_mode(404, 0).unwrap_err(), 404);
    }

    #[test]
    fn incomplete_body_is_not_ready() {
        assert!(!download_complete(50, 100));
        assert!(download_complete(100, 100));
        assert!(download_complete(50, 0));
    }

    #[test]
    fn content_total_206() {
        assert_eq!(
            parse_content_total(206, Some("bytes 10-99/100"), 90, 10),
            100
        );
        assert_eq!(parse_content_total(206, None, 40, 10), 50);
        assert_eq!(parse_content_total(200, None, 80, 0), 80);
    }

    #[test]
    fn apply_requires_stamp() {
        let dir = temp_dir("stamp");
        let target = dir.join("Updater.exe");
        File::create(&target).unwrap().write_all(b"x").unwrap();
        assert!(!verified_exe(&target));
        let hash = sha256_file(&target).unwrap();
        fs::write(stamp_path(&target), &hash).unwrap();
        assert!(verified_exe(&target));
        fs::write(stamp_path(&target), "deadbeef").unwrap();
        assert!(!verified_exe(&target));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn user_error_keys() {
        assert!(!UserError::Download.key().is_empty());
        assert!(UserError::HashMismatch.key().contains("SHA-256"));
    }

    #[test]
    fn progress_pct_starts_at_one_and_never_uses_zero_after_bytes() {
        assert_eq!(progress_pct(0, 112_604_235), 0);
        assert_eq!(progress_pct(81_920, 112_604_235), 1);
        assert_eq!(progress_pct(40_304_150, 112_604_235), 35);
        assert_eq!(progress_pct(112_604_235, 112_604_235), 99);
        assert_eq!(progress_pct(10, 0), 1);
    }

    #[test]
    fn publish_progress_is_monotonic() {
        set_progress(0);
        publish_progress(40_304_150, 112_604_235);
        assert_eq!(snapshot().1, 35);
        publish_progress(81_920, 112_604_235);
        assert_eq!(snapshot().1, 35);
        set_progress(0);
    }
}

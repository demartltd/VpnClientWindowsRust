//! GUI-side named-pipe server + daemon lifecycle (Throne CoreSupervisor lean).

use std::io::{self, Write};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use interprocess::os::windows::named_pipe::{pipe_mode, DuplexPipeStream, PipeListenerOptions};
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Threading::{
    OpenProcess, WaitForSingleObject, INFINITE, PROCESS_SYNCHRONIZE,
};

use crate::app_log;
use crate::domain::vpn::ConnectTimeouts;
use crate::elevation::{self, GrantStatus};
use crate::ipc::{self, protocol as proto, FrameError};

struct Live {
    stream: DuplexPipeStream<pipe_mode::Bytes>,
    elevated: bool,
    gen: u32,
}

static LIVE: Mutex<Option<Live>> = Mutex::new(None);
/// Serializes warm_start ↔ ensure_connected so only one pipe/schtasks attempt runs.
static CONNECT_DAEMON: Mutex<()> = Mutex::new(());
static NEXT_ID: AtomicU32 = AtomicU32::new(1);
static GEN: AtomicU32 = AtomicU32::new(0);
static EXPECTED_EXIT: AtomicBool = AtomicBool::new(false);
static FAILS: AtomicU32 = AtomicU32::new(0);
static CLEAR_LIVE: AtomicBool = AtomicBool::new(false);
static DIRTY: AtomicBool = AtomicBool::new(false);
static LAST_ERR: OnceLock<Mutex<String>> = OnceLock::new();

fn live() -> std::sync::MutexGuard<'static, Option<Live>> {
    LIVE.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn is_up() -> bool {
    live().is_some()
}

pub fn elevated() -> bool {
    live().as_ref().map(|l| l.elevated).unwrap_or(false)
}

pub fn reset_fails() {
    FAILS.store(0, Ordering::SeqCst);
}

/// Throne-style crash backoff. `Err` = give up after `CORE_GIVE_UP`.
pub fn crash_backoff() -> Result<Duration, ()> {
    let n = FAILS.fetch_add(1, Ordering::SeqCst) + 1;
    if n > ConnectTimeouts::CORE_GIVE_UP {
        return Err(());
    }
    let shift = (n - 1).min(6);
    let ms = (u64::from(ConnectTimeouts::CORE_BACKOFF_BASE_MS) << shift)
        .min(u64::from(ConnectTimeouts::CORE_BACKOFF_CAP_MS));
    Ok(Duration::from_millis(ms))
}

/// Ensure daemon connected; grant if needed. Blocks calling thread.
pub fn ensure_connected(timeout: Duration) -> Result<(), String> {
    if live().is_some() {
        return Ok(());
    }
    if elevation::evaluate() != GrantStatus::Granted {
        elevation::ensure_grant()?;
    }
    connect_daemon(timeout)
}

/// Warm elevated daemon at GUI start when grant already exists (no UAC, no sing-box).
pub fn warm_start(timeout: Duration) -> Result<(), String> {
    if live().is_some() {
        return Ok(());
    }
    if elevation::evaluate() != GrantStatus::Granted {
        return Ok(());
    }
    connect_daemon(timeout)
}

/// Intentional core restart (Throne `resetCore`): kill daemon, spawn fresh IPC.
pub fn restart_daemon(timeout: Duration) -> Result<(), String> {
    EXPECTED_EXIT.store(true, Ordering::SeqCst);
    GEN.fetch_add(1, Ordering::SeqCst);
    if let Some(mut l) = live().take() {
        let _ = call::<_, proto::Empty>(&mut l.stream, proto::method::SHUTDOWN, &proto::Empty {});
    }
    elevation::stop_elevated_task();
    thread::sleep(Duration::from_millis(ConnectTimeouts::CORE_INTENT_DELAY_MS as u64));
    EXPECTED_EXIT.store(false, Ordering::SeqCst);
    CLEAR_LIVE.store(false, Ordering::SeqCst);
    if elevation::evaluate() != GrantStatus::Granted {
        elevation::ensure_grant()?;
    }
    connect_daemon(timeout)
}

fn connect_daemon(timeout: Duration) -> Result<(), String> {
    let _gate = CONNECT_DAEMON.lock().unwrap_or_else(|e| e.into_inner());
    if live().is_some() {
        return Ok(());
    }
    let pipe_name = proto::new_pipe_name();
    let path = proto::pipe_path(&pipe_name);
    let gui_pid = std::process::id();
    elevation::grant::write_launch(&pipe_name, gui_pid)?;

    let listener = PipeListenerOptions::new()
        .path(std::ffi::OsStr::new(&path))
        .create_duplex::<pipe_mode::Bytes>()
        .map_err(|e| format!("pipe listen: {e}"))?;

    elevation::run_elevated_daemon()?;

    let deadline = Instant::now() + timeout;
    let stream = accept_with_deadline(&listener, deadline)?;
    let mut stream = stream;
    let hello: proto::HelloRsp = call(&mut stream, proto::method::HELLO, &proto::Empty {})?;
    let gen = GEN.fetch_add(1, Ordering::SeqCst) + 1;
    app_log::append(&format!(
        "[vpn] daemon hello elevated={} pid={} gen={gen}",
        hello.elevated, hello.pid
    ));
    *live() = Some(Live {
        stream,
        elevated: hello.elevated,
        gen,
    });
    spawn_watch(hello.pid, gen);
    Ok(())
}

fn spawn_watch(pid: u32, gen: u32) {
    thread::spawn(move || {
        wait_process(pid);
        if GEN.load(Ordering::SeqCst) != gen {
            return;
        }
        {
            let mut g = live();
            if g.as_ref().is_some_and(|l| l.gen == gen) {
                g.take();
            }
        }
        mark_dirty();
        let expected = EXPECTED_EXIT.swap(false, Ordering::SeqCst);
        app_log::append(&format!(
            "[vpn] daemon exited pid={pid} expected={expected}"
        ));
        if expected {
            FAILS.store(0, Ordering::SeqCst);
            return;
        }
        crate::vpn::controller::notify_daemon_died();
    });
}

fn wait_process(pid: u32) {
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) else {
            return;
        };
        let _ = WaitForSingleObject(h, INFINITE);
        let _ = CloseHandle(h);
    }
}

fn accept_with_deadline(
    listener: &interprocess::os::windows::named_pipe::PipeListener<
        pipe_mode::Bytes,
        pipe_mode::Bytes,
    >,
    deadline: Instant,
) -> Result<DuplexPipeStream<pipe_mode::Bytes>, String> {
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return Err("daemon connect timeout".into());
    }
    let (tx, rx) = std::sync::mpsc::channel();
    thread::scope(|scope| {
        scope.spawn(|| {
            let r = listener.accept().map_err(|e| e.to_string());
            let _ = tx.send(r);
        });
        match rx.recv_timeout(left) {
            Ok(Ok(s)) => Ok(s),
            Ok(Err(e)) => Err(e),
            Err(_) => Err("daemon connect timeout".into()),
        }
    })
}

fn frame_broken(e: &FrameError) -> bool {
    match e {
        FrameError::Io(io) => io_broken(io),
        FrameError::Truncated => true,
        _ => false,
    }
}

fn io_broken(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::BrokenPipe
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::UnexpectedEof
    ) || matches!(e.raw_os_error(), Some(232 | 109))
}

fn note_frame(e: &FrameError) {
    if frame_broken(e) {
        CLEAR_LIVE.store(true, Ordering::SeqCst);
    }
}

fn call<T: serde::Serialize, R: serde::de::DeserializeOwned>(
    stream: &mut DuplexPipeStream<pipe_mode::Bytes>,
    method: &str,
    body: &T,
) -> Result<R, String> {
    let id = NEXT_ID.fetch_add(1, Ordering::SeqCst);
    let bytes = serde_json::to_vec(body).unwrap_or_default();
    ipc::write_req(stream, id, method, &bytes).map_err(|e| {
        note_frame(&e);
        e.to_string()
    })?;
    stream.flush().map_err(|e| {
        let msg = e.to_string();
        note_frame(&FrameError::Io(e));
        msg
    })?;
    let (rid, ok, rsp) = ipc::read_rsp(stream).map_err(|e| {
        note_frame(&e);
        e.to_string()
    })?;
    if rid != id {
        return Err("rpc id mismatch".into());
    }
    if !ok {
        return Err(String::from_utf8_lossy(&rsp).into_owned());
    }
    serde_json::from_slice(&rsp).map_err(|e| e.to_string())
}

fn with_live<R>(f: impl FnOnce(&mut Live) -> Result<R, String>) -> Result<R, String> {
    let mut g = live();
    let live = g.as_mut().ok_or_else(|| "daemon not connected".to_string())?;
    let result = f(live);
    if CLEAR_LIVE.swap(false, Ordering::SeqCst) {
        g.take();
        mark_dirty();
    }
    result
}

pub fn start_config(config_json: &str) -> Result<proto::StartRsp, String> {
    with_live(|l| {
        call(
            &mut l.stream,
            proto::method::START,
            &proto::StartReq {
                config_json: config_json.to_string(),
            },
        )
    })
}

pub fn stop_core() -> Result<(), String> {
    with_live(|l| {
        let _: proto::Empty = call(&mut l.stream, proto::method::STOP, &proto::Empty {})?;
        Ok(())
    })
}

pub fn query_stats() -> Result<proto::StatsRsp, String> {
    with_live(|l| call(&mut l.stream, proto::method::QUERY_STATS, &proto::Empty {}))
}

pub fn shutdown_daemon() {
    EXPECTED_EXIT.store(true, Ordering::SeqCst);
    GEN.fetch_add(1, Ordering::SeqCst);
    if let Some(mut l) = live().take() {
        let _ = call::<_, proto::Empty>(&mut l.stream, proto::method::SHUTDOWN, &proto::Empty {});
    }
    elevation::stop_elevated_task();
    CLEAR_LIVE.store(false, Ordering::SeqCst);
    // Watch may early-return on gen mismatch without clearing the flag.
    EXPECTED_EXIT.store(false, Ordering::SeqCst);
}

pub fn mark_dirty() {
    DIRTY.store(true, Ordering::SeqCst);
}

pub fn take_dirty() -> bool {
    DIRTY.swap(false, Ordering::SeqCst)
}

pub fn set_last_error(msg: &str) {
    *LAST_ERR
        .get_or_init(|| Mutex::new(String::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = msg.to_string();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn io_broken_detects_232() {
        let e = io::Error::from_raw_os_error(232);
        assert!(io_broken(&e));
        let e = io::Error::from_raw_os_error(109);
        assert!(io_broken(&e));
        let e = io::Error::new(io::ErrorKind::BrokenPipe, "x");
        assert!(io_broken(&e));
        let e = io::Error::new(io::ErrorKind::Other, "x");
        assert!(!io_broken(&e));
    }
}

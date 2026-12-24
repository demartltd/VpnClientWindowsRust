//! GUI-side named-pipe server + daemon lifecycle (Throne CoreSupervisor lean).

use std::io::{self, Write};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;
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
use crate::sync_util::lock_recover;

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

const ACCEPT_POLL_MS: u64 = 50;

fn rpc_start() -> Duration {
    Duration::from_millis(ConnectTimeouts::RPC_START_MS as u64)
}

fn rpc_short() -> Duration {
    Duration::from_millis(ConnectTimeouts::RPC_SHORT_MS as u64)
}

fn daemon_timeout() -> Duration {
    Duration::from_millis(ConnectTimeouts::DAEMON_MS as u64)
}

fn live() -> std::sync::MutexGuard<'static, Option<Live>> {
    lock_recover(&LIVE)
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
    elevation::ensure_grant()?;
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
    teardown_daemon();
    thread::sleep(Duration::from_millis(
        ConnectTimeouts::CORE_INTENT_DELAY_MS as u64,
    ));
    elevation::ensure_grant()?;
    connect_daemon(timeout)
}

pub fn shutdown_daemon() {
    teardown_daemon();
}

/// Drop LIVE + schtasks /End without waiting forever on a hung pipe.
pub fn force_kill_daemon() {
    teardown_daemon();
}

fn teardown_daemon() {
    EXPECTED_EXIT.store(true, Ordering::SeqCst);
    GEN.fetch_add(1, Ordering::SeqCst);
    if let Some(l) = live().take() {
        let (tx, rx) = std::sync::mpsc::channel();
        thread::spawn(move || {
            let mut l = l;
            let _ = call_sync::<_, proto::Empty>(
                &mut l.stream,
                proto::method::SHUTDOWN,
                &proto::Empty {},
            );
            let _ = tx.send(());
        });
        if rx.recv_timeout(rpc_short()).is_err() {
            // Worker still holds the stream; kill daemon so read unblocks and drops.
            elevation::stop_elevated_task();
            thread::spawn(move || {
                let _ = rx.recv_timeout(Duration::from_secs(30));
            });
        }
    }
    elevation::stop_elevated_task();
    CLEAR_LIVE.store(false, Ordering::SeqCst);
    EXPECTED_EXIT.store(false, Ordering::SeqCst);
}

fn connect_daemon(timeout: Duration) -> Result<(), String> {
    let _gate = lock_recover(&CONNECT_DAEMON);
    if live().is_some() {
        return Ok(());
    }
    let pipe_name = proto::new_pipe_name();
    let path = proto::pipe_path(&pipe_name);
    let gui_pid = std::process::id();

    let listener = PipeListenerOptions::new()
        .path(std::ffi::OsStr::new(&path))
        .nonblocking(true)
        .create_duplex::<pipe_mode::Bytes>()
        .map_err(|e| format!("pipe listen: {e}"))?;

    // Publish launch only after listen — parked daemon must not race an absent pipe.
    elevation::grant::write_launch(&pipe_name, gui_pid)?;

    // Park only when a daemon process exists; cold start runs the task immediately.
    let stream = if elevation::daemon_running() {
        let park = Duration::from_millis(ConnectTimeouts::ACCEPT_PARK_MS as u64);
        match accept_quiet(&listener, Instant::now() + park) {
            Ok(s) => {
                app_log::append("[vpn] accepted parked daemon");
                s
            }
            Err(_) => {
                elevation::stop_elevated_task();
                elevation::run_elevated_daemon()?;
                accept_with_deadline(&listener, Instant::now() + timeout)?
            }
        }
    } else {
        elevation::run_elevated_daemon()?;
        accept_with_deadline(&listener, Instant::now() + timeout)?
    };
    stream
        .set_nonblocking(false)
        .map_err(|e| format!("pipe blocking: {e}"))?;

    let (hello, stream) = rpc_owned::<_, proto::HelloRsp>(
        stream,
        proto::method::HELLO,
        proto::Empty {},
        rpc_short(),
    )?;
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

fn accept_quiet(
    listener: &interprocess::os::windows::named_pipe::PipeListener<
        pipe_mode::Bytes,
        pipe_mode::Bytes,
    >,
    deadline: Instant,
) -> Result<DuplexPipeStream<pipe_mode::Bytes>, String> {
    loop {
        if Instant::now() >= deadline {
            return Err("daemon park accept timeout".into());
        }
        match listener.accept() {
            Ok(s) => return Ok(s),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(ACCEPT_POLL_MS));
            }
            Err(e) => return Err(e.to_string()),
        }
    }
}

fn accept_with_deadline(
    listener: &interprocess::os::windows::named_pipe::PipeListener<
        pipe_mode::Bytes,
        pipe_mode::Bytes,
    >,
    deadline: Instant,
) -> Result<DuplexPipeStream<pipe_mode::Bytes>, String> {
    match accept_quiet(listener, deadline) {
        Ok(s) => Ok(s),
        Err(e) => {
            elevation::stop_elevated_task();
            Err(if e.contains("park accept") {
                "daemon connect timeout".into()
            } else {
                e
            })
        }
    }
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
        io::ErrorKind::BrokenPipe | io::ErrorKind::ConnectionReset | io::ErrorKind::UnexpectedEof
    ) || matches!(e.raw_os_error(), Some(232 | 109))
}

fn note_frame(e: &FrameError) {
    if frame_broken(e) {
        CLEAR_LIVE.store(true, Ordering::SeqCst);
    }
}

/// After soft IPC loss, re-open pipe so a parked daemon can rebind (no schtasks /End).
fn schedule_rebind() {
    thread::spawn(|| {
        thread::sleep(Duration::from_millis(
            ConnectTimeouts::CORE_INTENT_DELAY_MS as u64,
        ));
        if live().is_some() || EXPECTED_EXIT.load(Ordering::SeqCst) {
            return;
        }
        app_log::append("[vpn] soft rebind after ipc loss");
        if let Err(e) = ensure_connected(daemon_timeout()) {
            app_log::append(&format!("[vpn] soft rebind failed: {e}"));
        }
    });
}

fn call_sync<T: serde::Serialize, R: serde::de::DeserializeOwned>(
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

fn rpc_owned<T, R>(
    mut stream: DuplexPipeStream<pipe_mode::Bytes>,
    method: &'static str,
    body: T,
    timeout: Duration,
) -> Result<(R, DuplexPipeStream<pipe_mode::Bytes>), String>
where
    T: serde::Serialize + Send + 'static,
    R: serde::de::DeserializeOwned + Send + 'static,
{
    let (tx, rx) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let result = call_sync::<T, R>(&mut stream, method, &body);
        let _ = tx.send((result, stream));
    });
    match rx.recv_timeout(timeout) {
        Ok((Ok(r), stream)) => Ok((r, stream)),
        Ok((Err(e), _)) => Err(e),
        Err(_) => {
            // Soft: drop hung stream; parked daemon rebinds — do not schtasks /End.
            mark_dirty();
            schedule_rebind();
            thread::spawn(move || {
                let _ = rx.recv_timeout(Duration::from_secs(30));
            });
            Err("daemon rpc timeout".into())
        }
    }
}

fn with_live_timeout<R, F>(timeout: Duration, f: F) -> Result<R, String>
where
    R: Send + 'static,
    F: FnOnce(&mut Live) -> Result<R, String> + Send + 'static,
{
    let mut taken = live()
        .take()
        .ok_or_else(|| "daemon not connected".to_string())?;
    let (tx, rx) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let result = f(&mut taken);
        let _ = tx.send((result, taken));
    });
    match rx.recv_timeout(timeout) {
        Ok((result, taken)) => {
            if CLEAR_LIVE.swap(false, Ordering::SeqCst) {
                drop(taken);
                mark_dirty();
                schedule_rebind();
            } else {
                *live() = Some(taken);
            }
            result
        }
        Err(_) => {
            // Soft: abandon LIVE; daemon sees pipe EOF and parks if session armed.
            CLEAR_LIVE.store(false, Ordering::SeqCst);
            mark_dirty();
            schedule_rebind();
            thread::spawn(move || {
                let _ = rx.recv_timeout(Duration::from_secs(30));
            });
            Err("daemon rpc timeout".into())
        }
    }
}

pub fn start_config(config_json: &str) -> Result<proto::StartRsp, String> {
    let config_json = config_json.to_string();
    with_live_timeout(rpc_start(), move |l| {
        call_sync(
            &mut l.stream,
            proto::method::START,
            &proto::StartReq { config_json },
        )
    })
}

pub fn stop_core() -> Result<(), String> {
    with_live_timeout(rpc_short(), |l| {
        let _: proto::Empty = call_sync(&mut l.stream, proto::method::STOP, &proto::Empty {})?;
        Ok(())
    })
}

pub fn query_stats() -> Result<proto::StatsRsp, String> {
    with_live_timeout(rpc_short(), |l| {
        call_sync(&mut l.stream, proto::method::QUERY_STATS, &proto::Empty {})
    })
}

pub fn mark_dirty() {
    DIRTY.store(true, Ordering::SeqCst);
}

pub fn take_dirty() -> bool {
    DIRTY.swap(false, Ordering::SeqCst)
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

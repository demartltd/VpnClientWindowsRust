//! GUI-side named-pipe server + daemon lifecycle (Throne CoreSupervisor lean).

use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use interprocess::os::windows::named_pipe::{pipe_mode, DuplexPipeStream, PipeListenerOptions};

use crate::app_log;
use crate::elevation::{self, GrantStatus};
use crate::ipc::{self, protocol as proto};

struct Live {
    stream: DuplexPipeStream<pipe_mode::Bytes>,
    elevated: bool,
}

static LIVE: Mutex<Option<Live>> = Mutex::new(None);
static NEXT_ID: AtomicU32 = AtomicU32::new(1);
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

fn connect_daemon(timeout: Duration) -> Result<(), String> {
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
    app_log::append(&format!(
        "[vpn] daemon hello elevated={} pid={}",
        hello.elevated, hello.pid
    ));
    *live() = Some(Live {
        stream,
        elevated: hello.elevated,
    });
    Ok(())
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

fn call<T: serde::Serialize, R: serde::de::DeserializeOwned>(
    stream: &mut DuplexPipeStream<pipe_mode::Bytes>,
    method: &str,
    body: &T,
) -> Result<R, String> {
    let id = NEXT_ID.fetch_add(1, Ordering::SeqCst);
    let bytes = serde_json::to_vec(body).unwrap_or_default();
    ipc::write_req(stream, id, method, &bytes).map_err(|e| e.to_string())?;
    stream.flush().map_err(|e| e.to_string())?;
    let (rid, ok, rsp) = ipc::read_rsp(stream).map_err(|e| e.to_string())?;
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
    f(live)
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
    if let Some(mut l) = live().take() {
        let _ = call::<_, proto::Empty>(&mut l.stream, proto::method::SHUTDOWN, &proto::Empty {});
    }
    elevation::stop_elevated_task();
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

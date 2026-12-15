//! Named-pipe RPC server (daemon connects as client).

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use demar_vpn_core::app_log;
use demar_vpn_core::domain::vpn::ConnectTimeouts;
use demar_vpn_core::elevation::grant;
use demar_vpn_core::ipc::{self, protocol as proto};
use demar_vpn_core::version;
use interprocess::os::windows::named_pipe::{pipe_mode, DuplexPipeStream};
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};

use crate::engine;

/// Intentional Shutdown RPC — full teardown.
static SHUTDOWN: AtomicBool = AtomicBool::new(false);
/// Unexpected IPC / GUI loss — park if session armed.
static PIPE_LOST: AtomicBool = AtomicBool::new(false);
static PARENT_GEN: AtomicU32 = AtomicU32::new(0);

pub fn serve(pipe_name: &str, gui_pid: u32) -> Result<(), String> {
    spawn_traffic_loop();
    let mut pipe = pipe_name.to_string();
    let mut gui = gui_pid;

    loop {
        SHUTDOWN.store(false, Ordering::SeqCst);
        PIPE_LOST.store(false, Ordering::SeqCst);

        let mut stream = match connect_pipe(&pipe) {
            Ok(s) => s,
            Err(e) if !engine::already_stopped() => {
                // Listener not ready yet — keep parking on same session.
                app_log::append(&format!("[daemon] rebind connect: {e}"));
                match wait_rebind(&pipe, gui) {
                    Ok((p, g)) => {
                        pipe = p;
                        gui = g;
                        continue;
                    }
                    Err(e) => {
                        if !engine::already_stopped() {
                            engine::stop();
                        }
                        return Err(e);
                    }
                }
            }
            Err(e) => return Err(e),
        };
        let elevated = is_elevated();
        let gen = PARENT_GEN.fetch_add(1, Ordering::SeqCst) + 1;
        spawn_parent_watch(gui, gen);

        app_log::append(&format!(
            "[daemon] connected pipe elevated={elevated} gui={gui}"
        ));

        while !SHUTDOWN.load(Ordering::SeqCst) && !PIPE_LOST.load(Ordering::SeqCst) {
            let (id, method, body) = match ipc::read_req(&mut stream) {
                Ok(v) => v,
                Err(e) => {
                    app_log::append(&format!("[daemon] pipe closed: {e}"));
                    PIPE_LOST.store(true, Ordering::SeqCst);
                    break;
                }
            };
            let (ok, rsp) = dispatch(&method, &body, elevated);
            if let Err(e) = ipc::write_rsp(&mut stream, id, ok, &rsp) {
                app_log::append(&format!("[daemon] write rsp: {e}"));
                PIPE_LOST.store(true, Ordering::SeqCst);
                break;
            }
            if method == proto::method::SHUTDOWN {
                SHUTDOWN.store(true, Ordering::SeqCst);
                break;
            }
        }
        drop(stream);

        if SHUTDOWN.load(Ordering::SeqCst) {
            if !engine::already_stopped() {
                engine::stop();
            }
            return Ok(());
        }

        // Unexpected disconnect: keep sing-box if session armed.
        if engine::already_stopped() {
            return Ok(());
        }

        app_log::append("[daemon] parking for rebind");
        PARENT_GEN.fetch_add(1, Ordering::SeqCst); // invalidate parent_watch
        match wait_rebind(&pipe, gui) {
            Ok((p, g)) => {
                pipe = p;
                gui = g;
                app_log::append(&format!("[daemon] rebind pipe gui={gui}"));
            }
            Err(e) => {
                app_log::append(&format!("[daemon] rebind failed: {e}"));
                if !engine::already_stopped() {
                    engine::stop();
                }
                return Err(e);
            }
        }
    }
}

fn connect_pipe(pipe_name: &str) -> Result<DuplexPipeStream<pipe_mode::Bytes>, String> {
    let path = proto::pipe_path(pipe_name);
    let mut last_err = None;
    // ~3s — match ConnectTimeouts::ACCEPT_PARK_MS so park accept and connect overlap.
    for _ in 0..60 {
        match DuplexPipeStream::<pipe_mode::Bytes>::connect_by_path(std::ffi::OsStr::new(&path)) {
            Ok(s) => return Ok(s),
            Err(e) => {
                last_err = Some(e.to_string());
                thread::sleep(Duration::from_millis(50));
            }
        }
    }
    Err(last_err.unwrap_or_else(|| "pipe connect failed".into()))
}

fn wait_rebind(old_pipe: &str, old_gui: u32) -> Result<(String, u32), String> {
    let deadline =
        Instant::now() + Duration::from_millis(ConnectTimeouts::REBIND_MS as u64);
    while Instant::now() < deadline {
        if SHUTDOWN.load(Ordering::SeqCst) {
            return Err("shutdown during rebind".into());
        }
        if let Ok(l) = grant::read_launch() {
            // Do not probe-connect — that would steal GUI's Accept. Outer connect_pipe retries.
            if l.pipe != old_pipe || l.gui_pid != old_gui {
                return Ok((l.pipe, l.gui_pid));
            }
        }
        thread::sleep(Duration::from_millis(200));
    }
    Err("rebind timeout".into())
}

fn dispatch(method: &str, body: &[u8], elevated: bool) -> (bool, Vec<u8>) {
    match method {
        proto::method::HELLO | proto::method::IS_PRIVILEGED => {
            let rsp = proto::HelloRsp {
                elevated,
                pid: std::process::id(),
                version: version::name().to_string(),
            };
            (true, serde_json::to_vec(&rsp).unwrap_or_default())
        }
        proto::method::START => match serde_json::from_slice::<proto::StartReq>(body) {
            Ok(req) => match engine::start(&req.config_json) {
                Ok(()) => (
                    true,
                    serde_json::to_vec(&proto::StartRsp {
                        ok: true,
                        detail: String::new(),
                    })
                    .unwrap_or_default(),
                ),
                Err(e) => (
                    true,
                    serde_json::to_vec(&proto::StartRsp {
                        ok: false,
                        detail: e,
                    })
                    .unwrap_or_default(),
                ),
            },
            Err(e) => (false, e.to_string().into_bytes()),
        },
        proto::method::STOP => {
            engine::stop();
            (true, b"{}".to_vec())
        }
        proto::method::QUERY_STATS => {
            let (up, down) = engine::stats();
            (
                true,
                serde_json::to_vec(&proto::StatsRsp { up, down }).unwrap_or_default(),
            )
        }
        proto::method::SHUTDOWN => {
            engine::stop();
            (true, b"{}".to_vec())
        }
        _ => (false, format!("unknown method {method}").into_bytes()),
    }
}

fn spawn_parent_watch(gui_pid: u32, gen: u32) {
    thread::spawn(move || {
        unsafe {
            let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, gui_pid) else {
                if PARENT_GEN.load(Ordering::SeqCst) == gen {
                    app_log::append("[daemon] cannot open gui process");
                    PIPE_LOST.store(true, Ordering::SeqCst);
                }
                return;
            };
            let _ = WaitForSingleObject(h, 0xFFFF_FFFF); // INFINITE
            let _ = CloseHandle(h);
        }
        if PARENT_GEN.load(Ordering::SeqCst) != gen {
            return;
        }
        app_log::append("[daemon] gui exited — parking");
        PIPE_LOST.store(true, Ordering::SeqCst);
    });
}

fn spawn_traffic_loop() {
    thread::spawn(|| {
        loop {
            if SHUTDOWN.load(Ordering::SeqCst) && engine::already_stopped() {
                return;
            }
            if engine::is_running() {
                if let Some((up, down)) = poll_clash_traffic() {
                    engine::set_stats(up, down);
                }
            }
            thread::sleep(Duration::from_millis(500));
        }
    });
}

fn poll_clash_traffic() -> Option<(i64, i64)> {
    let url = format!(
        "http://{}:{}/traffic",
        demar_vpn_core::SingBoxTags::CLASH_API_HOST,
        demar_vpn_core::SingBoxTags::CLASH_API_PORT
    );
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(2)))
        .build()
        .new_agent();
    let mut rsp = agent.get(&url).call().ok()?;
    let mut reader = rsp.body_mut().as_reader();
    let mut line = String::new();
    use std::io::BufRead;
    let mut buf = std::io::BufReader::new(&mut reader);
    buf.read_line(&mut line).ok()?;
    let v: serde_json::Value = serde_json::from_str(line.trim()).ok()?;
    Some((
        v.get("up").and_then(|x| x.as_i64()).unwrap_or(0),
        v.get("down").and_then(|x| x.as_i64()).unwrap_or(0),
    ))
}

fn is_elevated() -> bool {
    use windows::Win32::UI::Shell::IsUserAnAdmin;
    unsafe { IsUserAnAdmin().as_bool() }
}

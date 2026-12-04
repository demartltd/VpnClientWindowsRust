//! Named-pipe RPC server (daemon connects as client).

use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use demar_vpn_core::app_log;
use demar_vpn_core::ipc::{self, protocol as proto};
use demar_vpn_core::version;
use interprocess::os::windows::named_pipe::{pipe_mode, DuplexPipeStream};
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};

use crate::engine;

static SHUTDOWN: AtomicBool = AtomicBool::new(false);

pub fn serve(pipe_name: &str, gui_pid: u32) -> Result<(), String> {
    let path = proto::pipe_path(pipe_name);
    let mut last_err = None;
    let mut stream = None;
    for _ in 0..40 {
        match DuplexPipeStream::<pipe_mode::Bytes>::connect_by_path(std::ffi::OsStr::new(&path)) {
            Ok(s) => {
                stream = Some(s);
                break;
            }
            Err(e) => {
                last_err = Some(e.to_string());
                thread::sleep(Duration::from_millis(50));
            }
        }
    }
    let mut stream = stream.ok_or_else(|| last_err.unwrap_or_else(|| "pipe connect failed".into()))?;

    let elevated = is_elevated();
    spawn_parent_watch(gui_pid);
    spawn_traffic_loop();

    app_log::append(&format!(
        "[daemon] connected pipe elevated={elevated} gui={gui_pid}"
    ));

    while !SHUTDOWN.load(Ordering::SeqCst) {
        let (id, method, body) = match ipc::read_req(&mut stream) {
            Ok(v) => v,
            Err(e) => {
                app_log::append(&format!("[daemon] pipe closed: {e}"));
                break;
            }
        };
        let (ok, rsp) = dispatch(&method, &body, elevated);
        if let Err(e) = ipc::write_rsp(&mut stream, id, ok, &rsp) {
            app_log::append(&format!("[daemon] write rsp: {e}"));
            break;
        }
        if method == proto::method::SHUTDOWN {
            SHUTDOWN.store(true, Ordering::SeqCst);
            break;
        }
    }
    // STOP/SHUTDOWN already ran engine::stop; parent_watch may race — idempotent.
    if !engine::already_stopped() {
        engine::stop();
    }
    Ok(())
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

fn spawn_parent_watch(gui_pid: u32) {
    thread::spawn(move || {
        unsafe {
            let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, gui_pid) else {
                app_log::append("[daemon] cannot open gui process");
                SHUTDOWN.store(true, Ordering::SeqCst);
                return;
            };
            let _ = WaitForSingleObject(h, 0xFFFF_FFFF); // INFINITE
            let _ = CloseHandle(h);
        }
        app_log::append("[daemon] gui exited — stopping");
        SHUTDOWN.store(true, Ordering::SeqCst);
        if !engine::already_stopped() {
            engine::stop();
        }
        std::process::exit(0);
    });
}

fn spawn_traffic_loop() {
    thread::spawn(|| {
        while !SHUTDOWN.load(Ordering::SeqCst) {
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

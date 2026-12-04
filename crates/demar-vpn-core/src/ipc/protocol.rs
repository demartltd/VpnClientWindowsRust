//! JSON RPC method bodies.

use serde::{Deserialize, Serialize};

pub const ENV_PIPE: &str = "DEMAR_CORE_PIPE";
pub const ENV_GUI_PID: &str = "DEMAR_GUI_PID";
pub const ENV_GRANT_DIR: &str = "DEMAR_GRANT_DIR";

pub mod method {
    pub const HELLO: &str = "Hello";
    pub const START: &str = "Start";
    pub const STOP: &str = "Stop";
    pub const QUERY_STATS: &str = "QueryStats";
    pub const IS_PRIVILEGED: &str = "IsPrivileged";
    pub const SHUTDOWN: &str = "Shutdown";
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HelloRsp {
    pub elevated: bool,
    pub pid: u32,
    pub version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StartReq {
    pub config_json: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StartRsp {
    pub ok: bool,
    #[serde(default)]
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Empty {}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StatsRsp {
    pub up: i64,
    pub down: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrivilegedRsp {
    pub elevated: bool,
    pub pid: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum PushEvent {
    StateChanged { state: String, #[serde(default)] detail: String },
    Traffic { up: i64, down: i64 },
    Log { line: String },
}

pub fn pipe_path(name: &str) -> String {
    format!(r"\\.\pipe\{name}")
}

pub fn new_pipe_name() -> String {
    format!("demar-vpn-{}", uuid::Uuid::new_v4().simple())
}

//! JSON RPC method bodies.

use serde::{Deserialize, Serialize};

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

pub fn pipe_path(name: &str) -> String {
    format!(r"\\.\pipe\{name}")
}

pub fn new_pipe_name() -> String {
    format!("demar-vpn-{}", uuid::Uuid::new_v4().simple())
}

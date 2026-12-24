//! One-shot elevation grant via Scheduled Task — lean Throne pattern.

pub mod grant;
mod task;

pub use grant::{ensure_grant, evaluate, grant_key, GrantStatus, LAUNCH_FILE};
pub use task::{daemon_running, run_elevated_daemon, stop_elevated_task};

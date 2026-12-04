//! Remove leftover DemarVPN TUN adapter.

use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn remove_demar_adapter() {
    let _ = Command::new("netsh")
        .args(["interface", "delete", "interface", "name=DemarVPN"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .status();
}

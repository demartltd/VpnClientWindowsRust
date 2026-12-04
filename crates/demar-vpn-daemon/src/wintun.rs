//! Remove leftover DemarVPN TUN adapter.

use std::process::Command;

use demar_vpn_core::win_cmd;

pub fn remove_demar_adapter() {
    let mut cmd = Command::new("netsh");
    cmd.args(["interface", "delete", "interface", "name=DemarVPN"]);
    let _ = win_cmd::null_stdio(&mut cmd).status();
}

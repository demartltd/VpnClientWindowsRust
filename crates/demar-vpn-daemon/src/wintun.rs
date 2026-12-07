//! Remove leftover DemarVPN TUN adapter.

use std::process::Command;
use std::time::{Duration, Instant};

use demar_vpn_core::win_cmd;
use demar_vpn_core::TunInterface;

pub fn remove_demar_adapter() {
    let mut cmd = Command::new("netsh");
    cmd.args([
        "interface",
        "delete",
        "interface",
        &format!("name={}", TunInterface::NAME),
    ]);
    win_cmd::null_stdio(&mut cmd);
    let Ok(mut child) = cmd.spawn() else {
        return;
    };
    let deadline = Instant::now() + Duration::from_secs(1);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return,
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(_) => return,
        }
    }
}

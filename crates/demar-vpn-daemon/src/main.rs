//! Demar VPN daemon — separate process supervising sing-box (Throne-style).

#![windows_subsystem = "windows"]

mod engine;
mod rpc;

use demar_vpn_core::app_log;
use demar_vpn_core::elevation::grant;
use demar_vpn_core::wintun;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args
        .iter()
        .any(|a| a.eq_ignore_ascii_case("--elevated-helper"))
    {
        app_log::init();
        if args.iter().any(|a| a.eq_ignore_ascii_case("grant")) {
            match grant::install_grant_elevated() {
                Ok(()) => std::process::exit(0),
                Err(e) => {
                    app_log::append(&format!("[daemon] grant failed: {e}"));
                    eprintln!("{e}");
                    std::process::exit(1);
                }
            }
        }
        std::process::exit(2);
    }

    app_log::init();
    let launch = match grant::read_launch() {
        Ok(l) => l,
        Err(e) => {
            app_log::append(&format!("[daemon] launch params: {e}"));
            std::process::exit(1);
        }
    };

    // Cold start only — rebind keeps the existing TUN/session inside serve().
    wintun::prepare();
    match rpc::serve(&launch.pipe, launch.gui_pid) {
        Ok(()) => {}
        Err(e) => {
            app_log::append(&format!("[daemon] serve: {e}"));
            if !engine::already_stopped() {
                engine::stop();
            }
            std::process::exit(1);
        }
    }
}

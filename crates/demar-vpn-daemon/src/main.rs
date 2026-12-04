//! Demar VPN daemon — separate process supervising sing-box (Throne-style).

#![windows_subsystem = "windows"]

mod engine;
mod rpc;
mod wintun;

use demar_vpn_core::app_log;
use demar_vpn_core::elevation::grant;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a.eq_ignore_ascii_case("--elevated-helper")) {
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
    let _ = args.iter().any(|a| a.eq_ignore_ascii_case("--elevated"));
    let launch = match grant::read_launch() {
        Ok(l) => l,
        Err(e) => {
            app_log::append(&format!("[daemon] launch params: {e}"));
            std::process::exit(1);
        }
    };

    wintun::remove_demar_adapter();
    if let Err(e) = rpc::serve(&launch.pipe, launch.gui_pid) {
        app_log::append(&format!("[daemon] serve: {e}"));
        if !engine::already_stopped() {
            engine::stop();
        }
        std::process::exit(1);
    }
}

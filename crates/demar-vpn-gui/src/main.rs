//! Minimal Demar VPN GUI (Slint) — theme + shell + stub VPN.

#![windows_subsystem = "windows"]

mod win32;

use std::time::Duration;

slint::include_modules!();

fn main() -> Result<(), slint::PlatformError> {
    let _instance = win32::claim_or_activate();

    let ui = AppWindow::new()?;
    ui.set_app_title(
        format!(
            "Demar VPN {} ({})",
            demar_vpn_core::version::name(),
            demar_vpn_core::version::code()
        )
        .into(),
    );

    let ui_weak = ui.as_weak();
    ui.on_connect_clicked(move || {
        let Some(ui) = ui_weak.upgrade() else { return };
        if ui.get_vpn_busy() {
            return;
        }
        if ui.get_vpn_connected() {
            ui.set_vpn_connected(false);
            ui.set_vpn_status("Disconnected".into());
            return;
        }
        ui.set_snack_kind(0);
        ui.set_snack_text("VPN core not wired".into());
        ui.set_snack_open(true);
    });

    let ui_weak = ui.as_weak();
    ui.on_server_clicked(move || {
        let Some(ui) = ui_weak.upgrade() else { return };
        ui.set_tab(1);
        ui.set_snack_kind(0);
        ui.set_snack_text("Servers coming soon".into());
        ui.set_snack_open(true);
    });

    let ui_weak = ui.as_weak();
    ui.on_snack_dismissed(move || {
        let Some(ui) = ui_weak.upgrade() else { return };
        ui.set_snack_open(false);
    });

    ui.on_tab_changed(|_| {});

    let ui_weak = ui.as_weak();
    ui.on_minimize_clicked(move || {
        let Some(ui) = ui_weak.upgrade() else { return };
        ui.window().set_minimized(true);
    });

    let ui_weak = ui.as_weak();
    ui.on_close_clicked(move || {
        let Some(ui) = ui_weak.upgrade() else { return };
        win32::save_window_size(ui.window());
        let _ = ui.window().hide();
    });

    let ui_weak = ui.as_weak();
    ui.window().on_close_requested(move || {
        if let Some(ui) = ui_weak.upgrade() {
            win32::save_window_size(ui.window());
        }
        slint::CloseRequestResponse::HideWindow
    });

    ui.show()?;
    win32::clear_maximize_box(ui.window());
    win32::apply_saved_size_and_center(ui.window());
    win32::apply_dwm_shadow(ui.window());

    // Win11 top-snap: undo maximize/oversize without WndProc (keeps title drag working).
    let ui_weak = ui.as_weak();
    let guard = slint::Timer::default();
    guard.start(slint::TimerMode::Repeated, Duration::from_millis(50), move || {
        let Some(ui) = ui_weak.upgrade() else { return };
        win32::enforce_size_limits(ui.window());
    });
    std::mem::forget(guard);

    ui.run()
}

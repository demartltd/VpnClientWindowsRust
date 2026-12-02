//! Demar VPN GUI (Slint) — shell wiring.

#![windows_subsystem = "windows"]

mod auth_bridge;
mod docs_bridge;
mod journal_bridge;
mod settings_bridge;
mod snackbar;
mod traffic_bridge;
mod ui_spawn;
mod win32;

use std::time::Duration;

use slint::{SharedString, Timer};

slint::include_modules!();

fn main() -> Result<(), slint::PlatformError> {
    let _instance = win32::claim_or_activate();
    demar_vpn_core::app_log::init();
    demar_vpn_core::locale::init(&demar_vpn_core::device::windows_locale_for_init());

    let env = demar_vpn_core::env::DemarEnv::load(
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_default()),
    )
    .or_else(|_| demar_vpn_core::env::DemarEnv::load(std::env::current_dir().unwrap_or_default()))
    .unwrap_or_else(|e| {
        demar_vpn_core::app_log::append(&format!("DemarEnv: {e}"));
        eprintln!("{e}");
        std::process::exit(1);
    });
    demar_vpn_core::http::init(env);
    demar_vpn_core::windows_release::init_channel();
    demar_vpn_core::auth_session::load();
    demar_vpn_core::protocol::ensure_registered(
        std::env::current_exe()
            .ok()
            .and_then(|p| p.into_os_string().into_string().ok())
            .unwrap_or_default()
            .as_str(),
    );

    let ui = AppWindow::new()?;
    settings_bridge::apply_locale_ui(&ui);

    let name = demar_vpn_core::version::name();
    let code = demar_vpn_core::version::code();
    let ver = format!("{name} ({code})");
    ui.set_app_title(format!("Demar VPN {ver}").into());
    ui.set_version_line(format!("Demar VPN - {name} - Windows").into());
    ui.set_core_line(demar_vpn_core::i18n::t("sing-box — not bundled").into());
    ui.set_about_version(ver.into());
    ui.set_prefer_beta(demar_vpn_core::windows_release::prefer_beta());
    ui.set_account_purchase_label(demar_vpn_core::i18n::t("Buy subscription").into());
    ui.set_journal_count(demar_vpn_core::app_log::snapshot().len() as i32);
    ui.set_journal_text(SharedString::default());
    auth_bridge::apply_account_ui(&ui);

    let snacks = snackbar::Snackbar::new(ui.as_weak());
    auth_bridge::wire(&ui, snacks.clone());
    docs_bridge::wire(&ui);
    journal_bridge::wire(&ui, snacks.clone());
    settings_bridge::wire(&ui, snacks.clone());
    auth_bridge::bootstrap_async(ui.as_weak());

    {
        let args: Vec<String> = std::env::args().skip(1).collect();
        if let Some(uri) =
            demar_vpn_core::protocol::find_demar_uri(args.iter().map(String::as_str))
        {
            auth_bridge::handle_handoff(ui.as_weak(), &uri);
        } else {
            auth_bridge::poll_pending_handoff(ui.as_weak());
        }
    }
    std::mem::forget(auth_bridge::start_handoff_poll(ui.as_weak()));

    {
        let snacks = snacks.clone();
        let ui_weak = ui.as_weak();
        ui.on_connect_clicked(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            if ui.get_vpn_busy() {
                return;
            }
            if ui.get_vpn_connected() {
                ui.set_vpn_connected(false);
                ui.set_vpn_status(demar_vpn_core::i18n::t("Disconnected").into());
                return;
            }
            snacks
                .borrow_mut()
                .show_info(demar_vpn_core::i18n::t("VPN core not wired"));
        });
    }
    {
        let snacks = snacks.clone();
        let ui_weak = ui.as_weak();
        ui.on_server_clicked(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_tab(1);
            }
            snacks.borrow_mut().show_soon();
        });
    }
    {
        let snacks = snacks.clone();
        ui.on_snack_dismissed(move || snacks.borrow_mut().dismiss());
    }
    {
        let snacks = snacks.clone();
        ui.on_snack_copy(move || snacks.borrow().copy_current());
    }

    let ui_weak = ui.as_weak();
    ui.on_minimize_clicked(move || {
        if let Some(ui) = ui_weak.upgrade() {
            ui.window().set_minimized(true);
        }
    });
    let ui_weak = ui.as_weak();
    ui.on_close_clicked(move || {
        if let Some(ui) = ui_weak.upgrade() {
            win32::save_window_size(ui.window());
            let _ = ui.window().hide();
        }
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
    {
        let ui_weak = ui.as_weak();
        let t = Timer::default();
        t.start(
            slint::TimerMode::SingleShot,
            Duration::from_millis(100),
            move || {
                if let Some(ui) = ui_weak.upgrade() {
                    win32::apply_dwm_shadow(ui.window());
                }
            },
        );
        std::mem::forget(t);
    }
    {
        let ui_weak = ui.as_weak();
        let guard = Timer::default();
        guard.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(50),
            move || {
                if let Some(ui) = ui_weak.upgrade() {
                    win32::enforce_size_limits(ui.window());
                }
            },
        );
        std::mem::forget(guard);
    }

    ui.run()
}

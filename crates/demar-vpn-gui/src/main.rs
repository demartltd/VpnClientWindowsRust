//! Demar VPN GUI (Slint) — shell wiring.

#![windows_subsystem = "windows"]

mod auth_bridge;
mod docs_bridge;
mod journal_bridge;
mod pay_bridge;
mod servers_bridge;
mod session_ux;
mod settings_bridge;
mod snackbar;
mod traffic_bridge;
mod tun_bridge;
mod ui_alert;
mod ui_spawn;
mod update_bridge;
mod win32;

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use slint::{SharedString, Timer};

static STOP_ONCE: AtomicBool = AtomicBool::new(false);

fn stop_once() {
    if STOP_ONCE.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(|| demar_vpn_core::vpn::ensure_stopped());
}

slint::include_modules!();

fn main() -> Result<(), slint::PlatformError> {
    let _instance = win32::claim_or_activate();
    demar_vpn_core::app_log::init();
    let prev_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        demar_vpn_core::app_log::append_crash(&format!("panic: {info}"));
        prev_hook(info);
    }));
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
    if demar_vpn_core::app_update::try_apply_pending() {
        return Ok(());
    }
    demar_vpn_core::run_at_startup::init();
    std::thread::spawn(|| demar_vpn_core::run_at_startup::sync());
    demar_vpn_core::tun_settings::init();
    demar_vpn_core::auth_session::load();
    demar_vpn_core::servers::vpn::hydrate_from_cache();
    // Throne-style: elevate daemon early so first Connect skips schtasks/pipe cold start.
    std::thread::spawn(|| demar_vpn_core::vpn::warm_daemon());
    demar_vpn_core::protocol::ensure_registered(
        std::env::current_exe()
            .ok()
            .and_then(|p| p.into_os_string().into_string().ok())
            .unwrap_or_default()
            .as_str(),
    );

    let ui = AppWindow::new()?;
    ui.global::<EditKeys>().on_physical_letter(|| {
        win32::ctrl_latin_letter()
            .map(|c| SharedString::from(c.to_string()))
            .unwrap_or_default()
    });
    ui.global::<FieldLimits>().on_take(|s, n| {
        s.chars().take(n.max(0) as usize).collect::<String>().into()
    });
    ui.global::<FieldLimits>().on_digits(|s| {
        s.chars()
            .filter(|c| c.is_ascii_digit())
            .collect::<String>()
            .into()
    });
    settings_bridge::apply_locale_ui(&ui);

    let name = demar_vpn_core::version::name();
    let code = demar_vpn_core::version::code();
    let ver = format!("{name} ({code})");
    ui.set_app_title("Demar VPN".into());
    ui.set_version_line(format!("Demar VPN - {name} - Windows").into());
    let core = demar_vpn_core::paths::singbox_label();
    ui.set_core_line(core.clone().into());
    ui.set_about_core(core.into());
    ui.set_about_version(ver.into());
    ui.set_prefer_beta(demar_vpn_core::windows_release::prefer_beta());
    ui.set_startup_enabled(demar_vpn_core::run_at_startup::enabled());
    ui.set_account_purchase_label(demar_vpn_core::i18n::t("Buy subscription").into());
    ui.set_journal_count(demar_vpn_core::app_log::snapshot().len() as i32);
    ui.set_journal_text(SharedString::default());
    auth_bridge::apply_account_ui(&ui);
    servers_bridge::apply_ui(&ui);

    let snacks = snackbar::Snackbar::new(ui.as_weak());
    snackbar::install(snacks.clone());
    auth_bridge::wire(&ui);
    traffic_bridge::wire(&ui);
    pay_bridge::wire(&ui);
    docs_bridge::wire(&ui);
    journal_bridge::wire(&ui, snacks.clone());
    settings_bridge::wire(&ui, snacks.clone());
    servers_bridge::wire(&ui);
    tun_bridge::wire(&ui, snacks.clone());
    update_bridge::wire(&ui);
    auth_bridge::bootstrap_async(ui.as_weak());
    auth_bridge::start_background_refresh(ui.as_weak());

    {
        let args: Vec<String> = std::env::args().skip(1).collect();
        if let Some(uri) =
            demar_vpn_core::protocol::find_demar_uri(args.iter().map(String::as_str))
        {
            let _ = pay_bridge::dispatch_uri(&ui, &uri);
        } else {
            auth_bridge::poll_pending_handoff(ui.as_weak());
        }
    }
    std::mem::forget(auth_bridge::start_handoff_poll(ui.as_weak()));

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
            let _ = ui.window().hide();
            stop_once();
        }
    });
    ui.window().on_close_requested(move || {
        stop_once();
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
                    // After first layout — early WM_SETICON can be cleared by Slint/winit.
                    win32::apply_app_icon(ui.window());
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
                    win32::tick_persist_size(ui.window());
                    tun_bridge::maybe_repack_on_resize(&ui);
                }
            },
        );
        std::mem::forget(guard);
    }
    // Window.Activated parity — edge-detect foreground without WndProc subclass.
    {
        let ui_weak = ui.as_weak();
        let was_fg = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let focus = Timer::default();
        focus.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(250),
            move || {
                let Some(ui) = ui_weak.upgrade() else { return };
                let now = win32::is_foreground(ui.window());
                let prev = was_fg.swap(now, Ordering::SeqCst);
                if now && !prev {
                    auth_bridge::evaluate_subscription_alerts(&ui);
                }
            },
        );
        std::mem::forget(focus);
    }

    ui.run()
}

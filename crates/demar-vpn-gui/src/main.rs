//! Demar VPN GUI (Slint) — shell, AppLog, SnackBar, ServiceMenu, sheets, App settings / Journal.

#![windows_subsystem = "windows"]

mod snackbar;
mod win32;

use std::cell::Cell;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use slint::{Image, ModelRc, SharedString, Timer, VecModel};

slint::include_modules!();

fn journal_body() -> (i32, SharedString) {
    let lines = demar_vpn_core::app_log::snapshot();
    let count = lines.len() as i32;
    let text: SharedString = lines
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
        .join("\n")
        .into();
    (count, text)
}

fn apply_journal(ui: &AppWindow, expanded: bool) {
    let (count, text) = journal_body();
    ui.set_journal_count(count);
    if expanded {
        ui.set_journal_text(text);
    } else {
        ui.set_journal_text(SharedString::default());
    }
}

fn device_model(rows: Vec<(String, String)>) -> ModelRc<DeviceKv> {
    let items: Vec<DeviceKv> = rows
        .into_iter()
        .map(|(key, value)| DeviceKv {
            key: key.into(),
            value: value.into(),
        })
        .collect();
    ModelRc::new(VecModel::from(items))
}

fn flag_image(code: &str) -> Image {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("ui/flags")
        .join(format!("{code}.png"));
    Image::load_from_path(&path).unwrap_or_default()
}

fn language_model(selected: &str) -> ModelRc<LangItem> {
    let items: Vec<LangItem> = demar_vpn_core::locale::languages()
        .into_iter()
        .map(|(tag, name, flag_code)| LangItem {
            selected: tag.eq_ignore_ascii_case(selected),
            tag: tag.into(),
            name: name.into(),
            flag: flag_image(&flag_code),
        })
        .collect();
    ModelRc::new(VecModel::from(items))
}

fn apply_locale_ui(ui: &AppWindow) {
    let lang = demar_vpn_core::locale::slint_lang();
    match slint::select_bundled_translation(&lang) {
        Ok(()) => demar_vpn_core::app_log::append(&format!(
            "[i18n] bundled lang={}",
            if lang.is_empty() { "en" } else { &lang }
        )),
        Err(e) => demar_vpn_core::app_log::append(&format!(
            "[i18n] select_bundled_translation({lang:?}) failed: {e:?}"
        )),
    }
    ui.set_language_display(demar_vpn_core::locale::display_name().into());
    ui.set_language_items(language_model(&demar_vpn_core::locale::tag()));
    if !ui.get_vpn_connected() {
        ui.set_vpn_status("Disconnected".into());
    }
    ui.set_server_title(demar_vpn_core::i18n::t("Not selected").into());
}

fn open_info_sheet(ui: &AppWindow, kind: i32) {
    let highlight = match kind {
        1 => "500 MB",
        _ => "2 hours",
    };
    ui.set_sheet_highlight(highlight.into());
    ui.set_sheet_kind(kind);
}

fn load_device_async(ui_weak: slint::Weak<AppWindow>) {
    if let Some(ui) = ui_weak.upgrade() {
        ui.set_device_busy(true);
        ui.set_device_rows(ModelRc::new(VecModel::<DeviceKv>::default()));
    }
    thread::spawn(move || {
        let rows = demar_vpn_core::device::load(false);
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_device_rows(device_model(rows));
                ui.set_device_busy(false);
            }
        });
    });
}

fn os_ui_culture() -> String {
    demar_vpn_core::device::windows_locale_for_init()
}

fn main() -> Result<(), slint::PlatformError> {
    let _instance = win32::claim_or_activate();
    demar_vpn_core::app_log::init();
    demar_vpn_core::locale::init(&os_ui_culture());

    let ui = AppWindow::new()?;
    apply_locale_ui(&ui);

    let name = demar_vpn_core::version::name();
    let code = demar_vpn_core::version::code();
    let ver = format!("{name} ({code})");
    ui.set_app_title(format!("Demar VPN {ver}").into());
    ui.set_version_line(format!("Demar VPN - {name} - Windows").into());
    ui.set_core_line("sing-box - stub".into());
    ui.set_about_version(ver.into());
    ui.set_journal_count(demar_vpn_core::app_log::snapshot().len() as i32);
    ui.set_journal_text(SharedString::default());

    let snacks = snackbar::Snackbar::new(ui.as_weak());

    {
        let ui_weak = ui.as_weak();
        demar_vpn_core::app_log::subscribe(Arc::new(move || {
            let ui_weak = ui_weak.clone();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = ui_weak.upgrade() {
                    apply_journal(&ui, ui.get_journal_expanded());
                }
            });
        }));
    }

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
                ui.set_vpn_status("Disconnected".into());
                return;
            }
            snacks.borrow_mut().show_info("VPN core not wired");
        });
    }

    {
        let snacks = snacks.clone();
        let ui_weak = ui.as_weak();
        ui.on_server_clicked(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            ui.set_tab(1);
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

    ui.on_tab_changed(|_| {});

    {
        let snacks = snacks.clone();
        ui.on_menu_soon(move || snacks.borrow_mut().show_soon());
    }

    {
        ui.on_social_clicked(move |i| {
            let idx = i as usize;
            if let Some(link) = demar_vpn_core::social::ALL.get(idx) {
                win32::open_url(link.url);
            }
        });
    }

    {
        let ui_weak = ui.as_weak();
        ui.on_app_settings_clicked(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_app_settings_open(true);
                ui.set_journal_count(demar_vpn_core::app_log::snapshot().len() as i32);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_app_settings_back(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_language_open(false);
                ui.set_app_settings_open(false);
                ui.set_journal_expanded(false);
                ui.set_journal_text(SharedString::default());
            }
        });
    }

    {
        let ui_weak = ui.as_weak();
        ui.on_language_clicked(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_language_items(language_model(&demar_vpn_core::locale::tag()));
                ui.set_language_open(true);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_language_dismissed(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_language_open(false);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_language_picked(move |tag| {
            let tag = tag.as_str();
            if !demar_vpn_core::locale::set(tag) {
                if let Some(ui) = ui_weak.upgrade() {
                    ui.set_language_open(false);
                }
                return;
            }
            if let Some(ui) = ui_weak.upgrade() {
                apply_locale_ui(&ui);
                ui.set_language_open(false);
            }
        });
    }

    let tap_count = Cell::new(0u8);
    let tap_window = Cell::new(Instant::now());
    {
        let ui_weak = ui.as_weak();
        ui.on_version_tapped(move || {
            let now = Instant::now();
            if now.duration_since(tap_window.get()) > Duration::from_secs(2) {
                tap_count.set(0);
            }
            tap_window.set(now);
            let n = tap_count.get() + 1;
            tap_count.set(n);
            if n >= 3 {
                tap_count.set(0);
                if let Some(ui) = ui_weak.upgrade() {
                    ui.set_language_open(false);
                    ui.set_app_settings_open(false);
                    ui.set_service_menu_open(true);
                    demar_vpn_core::app_log::append("[ui] service menu open");
                    load_device_async(ui.as_weak());
                }
            }
        });
    }

    {
        let ui_weak = ui.as_weak();
        ui.on_journal_expand(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            let open = !ui.get_journal_expanded();
            if open {
                apply_journal(&ui, true);
                ui.set_journal_expanded(true);
            } else {
                ui.set_journal_expanded(false);
                ui.set_journal_text(SharedString::default());
            }
        });
    }
    {
        let snacks = snacks.clone();
        let ui_weak = ui.as_weak();
        ui.on_journal_clear(move || {
            demar_vpn_core::app_log::clear();
            if let Some(ui) = ui_weak.upgrade() {
                apply_journal(&ui, ui.get_journal_expanded());
            }
            snacks
                .borrow_mut()
                .show_success(demar_vpn_core::i18n::t("Journal cleared."));
        });
    }
    {
        let snacks = snacks.clone();
        ui.on_journal_share(move || {
            let body = demar_vpn_core::app_log::read_persisted_utf8();
            let trimmed = body.trim();
            if trimmed.is_empty() {
                snacks
                    .borrow_mut()
                    .show_info(demar_vpn_core::i18n::t("Journal is empty — nothing to share."));
                return;
            }
            win32::set_clipboard_text(trimmed);
            snacks
                .borrow_mut()
                .show_success(demar_vpn_core::i18n::t("Journal copied to clipboard."));
        });
    }

    {
        let ui_weak = ui.as_weak();
        ui.on_service_menu_back(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_sheet_kind(-1);
                ui.set_service_menu_open(false);
            }
        });
    }

    {
        let snacks = snacks.clone();
        ui.on_service_refresh_egress(move || snacks.borrow_mut().show_soon());
    }
    {
        let snacks = snacks.clone();
        ui.on_service_snack_demo(move |k| {
            let kind = match k {
                1 => snackbar::Kind::Success,
                2 => snackbar::Kind::Warning,
                3 => snackbar::Kind::Error,
                _ => snackbar::Kind::Info,
            };
            snacks
                .borrow_mut()
                .show(kind, format!("Demo: {}", kind.label()));
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_service_info_sheet(move |i| {
            if let Some(ui) = ui_weak.upgrade() {
                open_info_sheet(&ui, i);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_sheet_dismissed(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_sheet_kind(-1);
            }
        });
    }
    {
        let snacks = snacks.clone();
        let ui_weak = ui.as_weak();
        ui.on_sheet_action(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_sheet_kind(-1);
            }
            snacks.borrow_mut().show_soon();
        });
    }
    {
        let snacks = snacks.clone();
        ui.on_service_restart_core(move || {
            demar_vpn_core::app_log::append("[ui] restart sing-box (stub)");
            snacks.borrow_mut().show_soon();
        });
    }
    ui.on_service_crash(move || {
        demar_vpn_core::app_log::append_crash("service menu crash");
        panic!("service menu crash");
    });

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

    ui.run()
}

//! Demar VPN GUI (Slint) — shell, AppLog, SnackBar, ServiceMenu, sheets, App settings / Journal.

#![windows_subsystem = "windows"]

mod auth_bridge;
mod snackbar;
mod win32;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use demar_vpn_core::legal::{DocChunk, LegalDocument};
use slint::{Image, ModelRc, SharedString, StyledText, Timer, VecModel};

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

fn document_title(doc: LegalDocument) -> SharedString {
    match doc {
        LegalDocument::Terms => demar_vpn_core::i18n::t("Terms of use").into(),
        LegalDocument::Privacy => demar_vpn_core::i18n::t("Privacy").into(),
    }
}

fn styled_from_md(md: &str) -> StyledText {
    StyledText::from_markdown(md).unwrap_or_else(|_| StyledText::from_plain_text(md))
}

fn styled_plain(s: &str) -> StyledText {
    StyledText::from_plain_text(s)
}

fn styled_heading(text: &str) -> StyledText {
    let md = format!("**{text}**");
    styled_from_md(&md)
}

fn document_blocks(md: &str) -> ModelRc<DocBlock> {
    let empty = StyledText::default();
    let empty_s = SharedString::default();
    let items: Vec<DocBlock> = demar_vpn_core::legal::chunks(md)
        .into_iter()
        .map(|chunk| match chunk {
            DocChunk::Text(text) => DocBlock {
                kind: 0,
                plain: text.clone().into(),
                body: styled_from_md(&text),
                body2: empty.clone(),
                plain2: empty_s.clone(),
                header: false,
            },
            DocChunk::TableRow { header, col0, col1 } => {
                let (a, b) = if header {
                    (styled_heading(&col0), styled_heading(&col1))
                } else {
                    (styled_plain(&col0), styled_plain(&col1))
                };
                DocBlock {
                    kind: 1,
                    body: a,
                    body2: b,
                    plain: col0.into(),
                    plain2: col1.into(),
                    header,
                }
            }
            DocChunk::Rule => DocBlock {
                kind: 2,
                body: empty.clone(),
                body2: empty.clone(),
                plain: empty_s.clone(),
                plain2: empty_s.clone(),
                header: false,
            },
            DocChunk::Heading { level, text } => DocBlock {
                kind: 2 + level as i32, // 3/4/5
                plain: text.clone().into(),
                body: styled_heading(&text),
                body2: empty.clone(),
                plain2: empty_s.clone(),
                header: false,
            },
        })
        .collect();
    ModelRc::new(VecModel::from(items))
}

fn doc_still_open(ui_weak: &slint::Weak<AppWindow>) -> bool {
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let ui_weak = ui_weak.clone();
    let _ = slint::invoke_from_event_loop(move || {
        let open = ui_weak
            .upgrade()
            .map(|ui| ui.get_document_open())
            .unwrap_or(false);
        let _ = tx.send(open);
    });
    rx.recv_timeout(Duration::from_secs(2)).unwrap_or(false)
}

fn load_document_async(ui_weak: slint::Weak<AppWindow>, doc: LegalDocument) {
    if let Some(ui) = ui_weak.upgrade() {
        ui.set_document_state(0);
        ui.set_document_blocks(ModelRc::new(VecModel::<DocBlock>::default()));
        ui.set_document_title(document_title(doc));
        ui.set_document_open(true);
    }
    thread::spawn(move || {
        loop {
            match demar_vpn_core::legal::load(doc) {
                Ok(md) => {
                    let ui_weak = ui_weak.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        let Some(ui) = ui_weak.upgrade() else { return };
                        if !ui.get_document_open() {
                            return;
                        }
                        ui.set_document_blocks(document_blocks(&md));
                        ui.set_document_state(1);
                    });
                    return;
                }
                Err(e) => {
                    demar_vpn_core::app_log::append(&format!("[docs] load failed, retry: {e}"));
                    thread::sleep(Duration::from_millis(1500));
                    if !doc_still_open(&ui_weak) {
                        return;
                    }
                }
            }
        }
    });
}

fn os_ui_culture() -> String {
    demar_vpn_core::device::windows_locale_for_init()
}

fn main() -> Result<(), slint::PlatformError> {
    let _instance = win32::claim_or_activate();
    demar_vpn_core::app_log::init();
    demar_vpn_core::locale::init(&os_ui_culture());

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
    apply_locale_ui(&ui);

    let name = demar_vpn_core::version::name();
    let code = demar_vpn_core::version::code();
    let ver = format!("{name} ({code})");
    ui.set_app_title(format!("Demar VPN {ver}").into());
    ui.set_version_line(format!("Demar VPN - {name} - Windows").into());
    ui.set_core_line("sing-box - stub".into());
    ui.set_about_version(ver.into());
    ui.set_prefer_beta(demar_vpn_core::windows_release::prefer_beta());
    ui.set_account_purchase_label(demar_vpn_core::i18n::t("Buy subscription").into());
    ui.set_journal_count(demar_vpn_core::app_log::snapshot().len() as i32);
    ui.set_journal_text(SharedString::default());
    auth_bridge::apply_account_ui(&ui);

    let snacks = snackbar::Snackbar::new(ui.as_weak());
    auth_bridge::wire(&ui, snacks.clone());
    auth_bridge::bootstrap_async(ui.as_weak());

    // Cold-start protocol argv + staged handoff from second instance.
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

    let open_doc = Rc::new(Cell::new(LegalDocument::Terms));
    {
        let ui_weak = ui.as_weak();
        ui.on_documents_clicked(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_documents_open(true);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_documents_dismissed(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_documents_open(false);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        let open_doc = open_doc.clone();
        ui.on_document_picked(move |i| {
            let Some(doc) = LegalDocument::from_index(i) else { return };
            open_doc.set(doc);
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_documents_open(false);
            }
            load_document_async(ui_weak.clone(), doc);
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_document_back(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_document_open(false);
                ui.set_document_state(0);
                ui.set_document_blocks(ModelRc::new(VecModel::<DocBlock>::default()));
                ui.set_document_title(SharedString::default());
            }
        });
    }
    {
        ui.on_document_link(move |url| {
            win32::open_url(url.as_str());
        });
    }
    {
        ui.on_clipboard_ensure(move |plain| {
            win32::ensure_clipboard_text(plain.as_str());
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
                    auth_bridge::check_version_async(ui.as_weak());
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
                // Service menu "Traffic" → real traffic sheet (parity C#).
                if i == 2 {
                    auth_bridge::open_traffic_sheet(&ui);
                } else {
                    open_info_sheet(&ui, i);
                }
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
    // Re-apply once the HWND is fully mapped — first call can race composition.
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

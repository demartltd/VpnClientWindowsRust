//! Home update FAB + Ready dialog — parity C# `HomePage` update UX.

use std::cell::RefCell;
use std::time::Duration;

use demar_vpn_core::app_update::{self, State};
use demar_vpn_core::{i18n, version, windows_release};
use slint::{ComponentHandle, Timer, TimerMode, Weak};

use crate::snackbar::{self, Kind as SnackKind};
use crate::ui_alert::{self, AlertSpec, ALERT_UPDATE};
use crate::ui_spawn;
use crate::AppWindow;

pub fn wire(ui: &AppWindow) {
    {
        let ui_weak = ui.as_weak();
        ui.on_update_fab_clicked(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            if app_update::snapshot().0 != State::Ready {
                return;
            }
            // Manual reopen only — does not reset the one-shot auto flag.
            present_dialog(&ui);
        });
    }

    let ui_weak = ui.as_weak();
    let timer = Timer::default();
    timer.start(
        TimerMode::Repeated,
        Duration::from_millis(400),
        move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            refresh_update_ui(&ui);
        },
    );
    std::mem::forget(timer);
    sync_ui(ui);
}

thread_local! {
    /// Ready version for which the auto-dialog was already shown (one-shot).
    static AUTO_SHOWN: RefCell<Option<String>> = const { RefCell::new(None) };
}

fn mark_auto_shown(ver: &str) {
    AUTO_SHOWN.with(|s| *s.borrow_mut() = Some(ver.to_string()));
}

fn sync_ui(ui: &AppWindow) {
    let (state, pct, _) = app_update::snapshot();
    let show = matches!(
        state,
        State::Available | State::Downloading | State::Ready | State::Applying
    );
    ui.set_update_visible(show);
    ui.set_update_downloading(state == State::Downloading);
    ui.set_update_percent(pct as i32);
    ui.set_update_ready(state == State::Ready);
    ui.set_update_hint(i18n::t("Downloading").into());
}

fn flush_errors() {
    if let Some(err) = app_update::take_user_error() {
        snackbar::show(SnackKind::Error, i18n::t(err.key()));
    }
}

fn refresh_update_ui(ui: &AppWindow) {
    sync_ui(ui);
    flush_errors();
    maybe_prompt(ui);
}

/// Auto-prompt once after download reaches Ready; never again for that version.
fn maybe_prompt(ui: &AppWindow) {
    let (state, _, latest) = app_update::snapshot();
    if state != State::Ready {
        return;
    }
    let ver = latest.unwrap_or_default();
    if AUTO_SHOWN.with(|s| s.borrow().as_ref() == Some(&ver)) {
        return;
    }
    if ui.get_alert_kind() > 0 {
        return;
    }
    if ui.get_service_menu_open()
        || ui.get_app_settings_open()
        || ui.get_document_open()
        || ui.get_login_open()
    {
        return;
    }
    mark_auto_shown(&ver);
    present_dialog(ui);
}

fn present_dialog(ui: &AppWindow) {
    let (_, _, latest) = app_update::snapshot();
    let latest = latest.unwrap_or_else(|| "?".into());
    let body = i18n::t("Installed version {0}. Available {1}.")
        .replace("{0}", version::name())
        .replace("{1}", &latest);
    ui_alert::present(
        ui,
        AlertSpec::confirm(
            ALERT_UPDATE,
            i18n::t("Update available"),
            body,
            i18n::t("Update now"),
            i18n::t("On next launch"),
        ),
    );
}

pub fn on_primary(ui: &AppWindow) {
    demar_vpn_core::app_log::append("update: Update now clicked");
    ui_alert::clear(ui);
    if let Some(ver) = app_update::snapshot().2 {
        mark_auto_shown(&ver);
    }
    // Off UI thread — parity C# ApplyNow, avoids UAC/message-pump deadlock.
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        if app_update::apply_now() {
            return; // process exits inside apply
        }
        demar_vpn_core::app_log::append("update: ApplyNow returned false");
        let _ = weak.upgrade_in_event_loop(|_ui| {
            snackbar::show(SnackKind::Error, i18n::t("Could not download the update"));
        });
    });
}

pub fn on_secondary(ui: &AppWindow) {
    ui_alert::clear(ui);
    if let Some(ver) = app_update::snapshot().2 {
        mark_auto_shown(&ver);
    }
    app_update::schedule_next_launch();
}

/// Service menu / label only — no prompt reset.
pub fn refresh_label_async(ui_weak: Weak<AppWindow>) {
    ui_spawn::spawn_bg(
        ui_weak,
        windows_release::fetch_latest_label,
        |ui, latest| ui.set_latest_version(latest.into()),
    );
}

/// Channel change — clear pending + download; new Ready version may prompt once.
pub fn recheck_async(ui_weak: Weak<AppWindow>) {
    app_update::clear_pending_update();
    ui_spawn::spawn_bg(
        ui_weak,
        check_tick,
        after_tick,
    );
}

pub fn check_tick() -> String {
    app_update::check_and_download();
    windows_release::fetch_latest_label()
}

pub fn after_tick(ui: &AppWindow, latest: String) {
    ui.set_latest_version(latest.into());
    refresh_update_ui(ui);
}

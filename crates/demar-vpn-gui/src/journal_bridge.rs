//! AppLog journal UI binding.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use slint::{ComponentHandle, SharedString};

use crate::snackbar::Snackbar;
use crate::win32;
use crate::AppWindow;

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

pub fn apply(ui: &AppWindow, expanded: bool) {
    let (count, text) = journal_body();
    ui.set_journal_count(count);
    if expanded {
        ui.set_journal_text(text);
    } else {
        ui.set_journal_text(SharedString::default());
    }
}

pub fn wire(ui: &AppWindow, snacks: Rc<RefCell<Snackbar>>) {
    {
        let ui_weak = ui.as_weak();
        demar_vpn_core::app_log::subscribe(Arc::new(move || {
            let ui_weak = ui_weak.clone();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = ui_weak.upgrade() {
                    apply(&ui, ui.get_journal_expanded());
                }
            });
        }));
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_journal_expand(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            let open = !ui.get_journal_expanded();
            if open {
                apply(&ui, true);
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
                apply(&ui, ui.get_journal_expanded());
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
}

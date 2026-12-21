//! Snackbar host rules — parity C# `SnackbarService` + `DemarSnackbarHost`.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use slint::{Timer, TimerMode, Weak};

use crate::AppWindow;

const MAX_CHARS: usize = 256;

thread_local! {
    static HOST: RefCell<Option<Rc<RefCell<Snackbar>>>> = const { RefCell::new(None) };
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Info = 0,
    Success = 1,
    Warning = 2,
    Error = 3,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Info => "Info",
            Self::Success => "Success",
            Self::Warning => "Warning",
            Self::Error => "Error",
        }
    }
}

/// Install the UI host so [`show`] works from any bridge callback.
pub fn install(snacks: Rc<RefCell<Snackbar>>) {
    HOST.with(|slot| *slot.borrow_mut() = Some(snacks));
}

/// Show via the installed host (no-op if not installed).
pub fn show(kind: Kind, text: impl Into<String>) {
    HOST.with(|slot| {
        if let Some(s) = slot.borrow().as_ref() {
            s.borrow_mut().show(kind, text);
        }
    });
}

pub fn show_soon() {
    show(Kind::Info, demar_vpn_core::i18n::t("Coming soon"));
}

pub struct Snackbar {
    ui: Weak<AppWindow>,
    timer: Timer,
}

impl Snackbar {
    pub fn new(ui: Weak<AppWindow>) -> Rc<RefCell<Self>> {
        Rc::new(RefCell::new(Self {
            ui,
            timer: Timer::default(),
        }))
    }

    pub fn show(&mut self, kind: Kind, text: impl Into<String>) {
        let mut msg = text.into();
        if msg.chars().count() > MAX_CHARS {
            msg = msg.chars().take(MAX_CHARS - 3).collect::<String>() + "...";
        }
        demar_vpn_core::app_log::append(&format!("[snack] {}: {msg}", kind.label()));
        let Some(ui) = self.ui.upgrade() else { return };
        ui.set_snack_kind(kind as i32);
        ui.set_snack_text(msg.into());
        ui.set_snack_open(true);
        let secs = if kind == Kind::Error { 6 } else { 3 };
        let ui_weak = self.ui.clone();
        self.timer.start(
            TimerMode::SingleShot,
            Duration::from_secs(secs),
            move || {
                if let Some(ui) = ui_weak.upgrade() {
                    ui.set_snack_open(false);
                }
            },
        );
    }

    pub fn show_info(&mut self, text: impl Into<String>) {
        self.show(Kind::Info, text);
    }
    pub fn show_success(&mut self, text: impl Into<String>) {
        self.show(Kind::Success, text);
    }
    pub fn show_error(&mut self, text: impl Into<String>) {
        self.show(Kind::Error, text);
    }
    pub fn show_soon(&mut self) {
        self.show_info(demar_vpn_core::i18n::t("Coming soon"));
    }

    pub fn dismiss(&mut self) {
        self.timer.stop();
        if let Some(ui) = self.ui.upgrade() {
            ui.set_snack_open(false);
        }
    }

    pub fn copy_current(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        if !ui.get_snack_open() {
            return;
        }
        crate::win32::set_clipboard_text(&ui.get_snack_text());
    }
}

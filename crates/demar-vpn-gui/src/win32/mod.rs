//! Single-instance, DWM shadow, center, window size persist (parity C# DemarVpn).
//! No WndProc subclass — it broke WindowMoveArea drag.

#![allow(unused_imports)] // re-exports keep former `crate::win32::*` surface

mod clipboard;
mod exe_icon;
mod file_dialog;
mod instance;
mod keyboard;
mod open_url;
mod process_exes;
mod window;

pub use clipboard::{ensure_clipboard_text, get_clipboard_text, set_clipboard_text};
pub use exe_icon::exe_icon_rgba;
pub use file_dialog::pick_exe;
pub use instance::{claim_or_activate, InstanceGuard};
pub use keyboard::{ctrl_latin_letter, keyboard_prefer_us_english, keyboard_restore};
pub use open_url::{open_folder, open_url};
pub use process_exes::{running_all_exes, running_picker_exes, running_window_exes, RunningExe};
pub use window::{
    activate_window, apply_app_icon, apply_dwm_shadow, apply_saved_size_and_center,
    clear_maximize_box, enforce_size_limits, focus_window, is_foreground, load_window_size,
    save_window_size, tick_persist_size, DEF_H, DEF_W, MAX_H, MAX_W, MIN_H, MIN_W,
};

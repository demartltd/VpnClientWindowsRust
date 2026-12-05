use std::path::Path;

use windows::core::{w, HSTRING};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// Shell “open” for a URL or filesystem path. Returns false if ShellExecute failed.
pub fn open_shell(target: &str) -> bool {
    if target.is_empty() {
        return false;
    }
    let ret = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(target),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    let ok = (ret.0 as isize) > 32;
    if !ok {
        demar_vpn_core::app_log::append(&format!(
            "shell open failed: {target} — ShellExecute={ret:?}"
        ));
    }
    ok
}

pub fn open_url(url: &str) {
    let _ = open_shell(url);
}

pub fn open_folder(path: &Path) -> bool {
    let _ = std::fs::create_dir_all(path);
    path.to_str().is_some_and(open_shell)
}

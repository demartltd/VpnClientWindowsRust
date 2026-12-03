pub fn open_url(url: &str) {
    if url.is_empty() {
        return;
    }
    use windows::core::{w, HSTRING};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    // Direct shell open — no `cmd /C start` (avoids console flash).
    let ret = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(url),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    if (ret.0 as isize) <= 32 {
        demar_vpn_core::app_log::append(&format!(
            "link open failed: {url} — ShellExecute={ret:?}"
        ));
    }
}

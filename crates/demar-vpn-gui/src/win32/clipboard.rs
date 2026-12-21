use windows::Win32::Foundation::HGLOBAL;
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE,
};
use windows::Win32::System::Ole::CF_UNICODETEXT;

/// Copy UTF-16 text to the Windows clipboard (snackbar / document copy).
pub fn set_clipboard_text(text: &str) {
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    wide.push(0);
    let bytes = wide.len() * 2;
    unsafe {
        let _ = OpenClipboard(None);
        let _ = EmptyClipboard();
        if let Ok(h) = GlobalAlloc(GMEM_MOVEABLE, bytes) {
            let ptr = GlobalLock(h);
            if !ptr.is_null() {
                std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr as *mut u16, wide.len());
                let _ = GlobalUnlock(h);
                let handle = windows::Win32::Foundation::HANDLE(h.0);
                let _ = SetClipboardData(CF_UNICODETEXT.0 as u32, Some(handle));
            }
        }
        let _ = CloseClipboard();
    }
}

/// Read UTF-16 text from the Windows clipboard (empty if none / unavailable).
pub fn get_clipboard_text() -> String {
    unsafe {
        if OpenClipboard(None).is_err() {
            return String::new();
        }
        let handle = GetClipboardData(CF_UNICODETEXT.0 as u32);
        let text = match handle {
            Ok(h) if !h.is_invalid() => {
                let hg = HGLOBAL(h.0);
                let ptr = GlobalLock(hg);
                if ptr.is_null() {
                    String::new()
                } else {
                    let bytes = GlobalSize(hg);
                    let n = (bytes / 2).saturating_sub(1); // exclude trailing NUL if present
                    let slice = std::slice::from_raw_parts(ptr as *const u16, n);
                    let len = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
                    let s = String::from_utf16_lossy(&slice[..len]);
                    let _ = GlobalUnlock(hg);
                    s
                }
            }
            _ => String::new(),
        };
        let _ = CloseClipboard();
        text
    }
}

/// After Slint `StyledText.copy()`, push via Win32 (fallback to `plain` if selection empty).
pub fn ensure_clipboard_text(plain: &str) {
    let got = get_clipboard_text();
    let text = if got.trim().is_empty() {
        plain
    } else {
        got.as_str()
    };
    if !text.is_empty() {
        set_clipboard_text(text);
    }
}

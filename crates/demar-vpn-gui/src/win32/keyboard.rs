use std::sync::Mutex;

use windows::core::PCWSTR;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ActivateKeyboardLayout, GetKeyboardLayout, LoadKeyboardLayoutW, ACTIVATE_KEYBOARD_LAYOUT_FLAGS,
    HKL, KLF_ACTIVATE,
};

const EN_US_KLID: PCWSTR = windows::core::w!("00000409");

/// Previous HKL while promo (or similar) forces US English — parity C# `KeyboardLayout`.
static PREV_HKL: Mutex<Option<isize>> = Mutex::new(None);

/// Switch to EN-US and remember the prior layout (promo input).
pub fn keyboard_prefer_us_english() {
    let cur = unsafe { GetKeyboardLayout(0) };
    if let Ok(mut g) = PREV_HKL.lock() {
        if g.is_none() {
            *g = Some(cur.0 as isize);
        }
    }
    if let Ok(hkl) = unsafe { LoadKeyboardLayoutW(EN_US_KLID, KLF_ACTIVATE) } {
        let _ = unsafe { ActivateKeyboardLayout(hkl, ACTIVATE_KEYBOARD_LAYOUT_FLAGS(0)) };
    }
}

/// Restore layout saved by [`keyboard_prefer_us_english`].
pub fn keyboard_restore() {
    let prev = PREV_HKL.lock().ok().and_then(|mut g| g.take());
    let Some(raw) = prev.filter(|&h| h != 0) else {
        return;
    };
    let _ = unsafe { ActivateKeyboardLayout(HKL(raw as *mut _), ACTIVATE_KEYBOARD_LAYOUT_FLAGS(0)) };
}

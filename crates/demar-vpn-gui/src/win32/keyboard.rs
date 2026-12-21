use std::sync::{Mutex, OnceLock};

use windows::core::PCWSTR;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ActivateKeyboardLayout, GetAsyncKeyState, GetKeyboardLayout, GetKeyboardState,
    LoadKeyboardLayoutW, MapVirtualKeyExW, ToUnicodeEx, ACTIVATE_KEYBOARD_LAYOUT_FLAGS, HKL,
    KLF_ACTIVATE, KLF_NOTELLSHELL, MAPVK_VK_TO_VSC_EX, VK_CONTROL, VK_LCONTROL, VK_LMENU, VK_MENU,
    VK_RCONTROL, VK_RMENU,
};

const EN_US_KLID: PCWSTR = windows::core::w!("00000409");

/// Previous HKL while promo (or similar) forces US English — parity C# `KeyboardLayout`.
static PREV_HKL: Mutex<Option<isize>> = Mutex::new(None);

fn us_hkl() -> Option<HKL> {
    static HKL_US: OnceLock<isize> = OnceLock::new();
    let raw = *HKL_US.get_or_init(|| {
        unsafe { LoadKeyboardLayoutW(EN_US_KLID, KLF_NOTELLSHELL) }
            .map(|h| h.0 as isize)
            .unwrap_or(0)
    });
    (raw != 0).then_some(HKL(raw as *mut _))
}

/// Layout-independent Latin letter for Ctrl+letter shortcuts via `ToUnicodeEx` + EN-US HKL.
///
/// Windows `VK_A`…`VK_Z` are physical (US-QWERTY positions). We clear Ctrl/Alt in the key state
/// so `ToUnicodeEx` yields `c`/`v`/… instead of C0 control chars.
pub fn ctrl_latin_letter() -> Option<char> {
    let hkl = us_hkl()?;
    unsafe {
        let mut state = [0u8; 256];
        let _ = GetKeyboardState(&mut state);
        for vk in [
            VK_CONTROL.0,
            VK_LCONTROL.0,
            VK_RCONTROL.0,
            VK_MENU.0,
            VK_LMENU.0,
            VK_RMENU.0,
        ] {
            state[vk as usize] = 0;
        }

        for vk in 0x41u32..=0x5A {
            if GetAsyncKeyState(vk as i32) as u16 & 0x8000 == 0 {
                continue;
            }
            let scan = MapVirtualKeyExW(vk, MAPVK_VK_TO_VSC_EX, Some(hkl));
            let mut buf = [0u16; 8];
            let n = ToUnicodeEx(vk, scan, &state, &mut buf, 0, Some(hkl));
            if n > 0 {
                if let Some(c) = String::from_utf16_lossy(&buf[..n as usize])
                    .chars()
                    .next()
                    .filter(|c| c.is_ascii_alphabetic())
                {
                    return Some(c.to_ascii_lowercase());
                }
            }
            // VK_A..Z are stable across layouts on Windows.
            return Some((b'a' + (vk as u8 - b'A')) as char);
        }
    }
    None
}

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
    let _ =
        unsafe { ActivateKeyboardLayout(HKL(raw as *mut _), ACTIVATE_KEYBOARD_LAYOUT_FLAGS(0)) };
}

//! ISO2 → English country name (parity C# `RegionInfo.EnglishName`).

use windows::core::PCWSTR;
use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_SENGLISHCOUNTRYNAME};

/// English short country name for ISO 3166-1 alpha-2, or `None`.
pub fn name_from_code(code: &str) -> Option<String> {
    let code = code.trim();
    if code.len() != 2 || !code.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let locale: Vec<u16> = format!("en-{}\0", code.to_ascii_uppercase())
        .encode_utf16()
        .collect();
    let mut buf = [0u16; 80];
    let n = unsafe {
        GetLocaleInfoEx(
            PCWSTR(locale.as_ptr()),
            LOCALE_SENGLISHCOUNTRYNAME,
            Some(&mut buf),
        )
    };
    if n <= 1 {
        return None;
    }
    Some(String::from_utf16_lossy(&buf[..(n as usize - 1)]))
}

/// First two letters before `-` in tag (`US-FREE-1` → `US`).
pub fn code_from_tag(tag: &str) -> Option<String> {
    let dash = tag.find('-')?;
    if dash == 0 {
        return None;
    }
    let code = &tag[..dash];
    if code.len() == 2 && code.chars().all(|c| c.is_ascii_alphabetic()) {
        Some(code.to_ascii_uppercase())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tag_prefix() {
        assert_eq!(code_from_tag("US-FREE-1").as_deref(), Some("US"));
        assert_eq!(code_from_tag("de-plus-2").as_deref(), Some("DE"));
        assert_eq!(code_from_tag("X-FREE-1"), None);
    }
}

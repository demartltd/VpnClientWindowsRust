//! App UI language — parity C# `LocaleStore` (`%LOCALAPPDATA%\DemarVpn\locale`).

use std::sync::Mutex;

use crate::paths;

pub const EN: &str = "en";
pub const RU: &str = "ru";
pub const UK: &str = "uk";
pub const TR: &str = "tr";
pub const UZ: &str = "uz";
pub const ZH_HANS: &str = "zh-Hans";
pub const ZH_HANT: &str = "zh-Hant";
pub const KO: &str = "ko";
pub const JA: &str = "ja";
pub const ES: &str = "es";
pub const DE: &str = "de";
pub const FR: &str = "fr";
pub const HI: &str = "hi";

pub const SUPPORTED: &[&str] = &[EN, RU, UK, TR, UZ, ZH_HANS, ZH_HANT, KO, JA, ES, DE, FR, HI];

struct Meta {
    tag: &'static str,
    name: &'static str,
    /// ISO country code for `Assets/Flags/{code}.png` (parity C# CountryFlags).
    flag_code: &'static str,
}

const META: &[Meta] = &[
    Meta {
        tag: EN,
        name: "English",
        flag_code: "us",
    },
    Meta {
        tag: RU,
        name: "Русский",
        flag_code: "ru",
    },
    Meta {
        tag: UK,
        name: "Українська",
        flag_code: "ua",
    },
    Meta {
        tag: TR,
        name: "Türkçe",
        flag_code: "tr",
    },
    Meta {
        tag: UZ,
        name: "Oʻzbekcha",
        flag_code: "uz",
    },
    Meta {
        tag: ZH_HANS,
        name: "简体中文",
        flag_code: "cn",
    },
    Meta {
        tag: ZH_HANT,
        name: "繁體中文",
        flag_code: "tw",
    },
    Meta {
        tag: KO,
        name: "한국어",
        flag_code: "kr",
    },
    Meta {
        tag: JA,
        name: "日本語",
        flag_code: "jp",
    },
    Meta {
        tag: ES,
        name: "Español",
        flag_code: "es",
    },
    Meta {
        tag: DE,
        name: "Deutsch",
        flag_code: "de",
    },
    Meta {
        tag: FR,
        name: "Français",
        flag_code: "fr",
    },
    Meta {
        tag: HI,
        name: "हिन्दी",
        flag_code: "in",
    },
];

static TAG: Mutex<String> = Mutex::new(String::new());

fn meta_of(tag: &str) -> Option<&'static Meta> {
    META.iter().find(|m| m.tag.eq_ignore_ascii_case(tag))
}

fn meta_name(tag: &str) -> &'static str {
    meta_of(tag).map(|m| m.name).unwrap_or(EN)
}

fn is_zh_hans(n: &str) -> bool {
    let l = n.to_ascii_lowercase();
    l.starts_with("zh-hans") || l == "zh-cn" || l == "zh-sg"
}

fn is_zh_hant(n: &str) -> bool {
    let l = n.to_ascii_lowercase();
    l.starts_with("zh-hant") || l == "zh-tw" || l == "zh-hk" || l == "zh-mo"
}

/// Canonical tag from saved value or OS culture (e.g. zh-CN → zh-Hans).
pub fn match_tag(raw: &str) -> Option<&'static str> {
    let s = raw.trim().replace('_', "-");
    if s.is_empty() {
        return None;
    }
    for &tag in SUPPORTED {
        if tag.eq_ignore_ascii_case(&s) {
            return Some(tag);
        }
    }
    if is_zh_hans(&s) {
        return Some(ZH_HANS);
    }
    if is_zh_hant(&s) {
        return Some(ZH_HANT);
    }
    if s.eq_ignore_ascii_case("zh") {
        return Some(ZH_HANS);
    }

    // Walk BCP-47 parents: en-US → en
    let mut cur = s.as_str();
    loop {
        if is_zh_hans(cur) {
            return Some(ZH_HANS);
        }
        if is_zh_hant(cur) {
            return Some(ZH_HANT);
        }
        for &tag in SUPPORTED {
            if tag.eq_ignore_ascii_case(cur) {
                return Some(tag);
            }
            if tag.len() == 2 && cur.len() >= 2 && tag.eq_ignore_ascii_case(&cur[..2]) {
                return Some(tag);
            }
        }
        if let Some((head, _)) = cur.rsplit_once('-') {
            if head.is_empty() {
                break;
            }
            cur = head;
        } else {
            break;
        }
    }

    if s.len() >= 2 {
        let two = &s[..2];
        for &tag in SUPPORTED {
            if tag.len() == 2 && tag.eq_ignore_ascii_case(two) {
                return Some(tag);
            }
        }
    }
    None
}

pub fn resolve_initial(saved: Option<&str>, ui_culture: &str) -> &'static str {
    saved
        .and_then(match_tag)
        .or_else(|| match_tag(ui_culture))
        .unwrap_or(EN)
}

pub fn display_name_of(tag: &str) -> &'static str {
    meta_name(tag)
}

pub fn tag() -> String {
    TAG.lock().unwrap().clone()
}

pub fn display_name() -> &'static str {
    let t = tag();
    display_name_of(&t)
}

/// Parity C# `LocaleStore.DefaultCurrency` — RU → RUB, else EUR.
pub fn default_currency() -> &'static str {
    if tag().eq_ignore_ascii_case(RU) {
        "RUB"
    } else {
        "EUR"
    }
}

/// Parity C# `LocaleStore.UsesSlavicPlurals` (ru / uk).
pub fn uses_slavic_plurals() -> bool {
    let t = tag();
    t.eq_ignore_ascii_case(RU) || t.eq_ignore_ascii_case(UK)
}

/// Pick one/few/many catalog key for count `n` (English: one vs many).
pub fn plural_key(
    n: i32,
    one: &'static str,
    few: &'static str,
    many: &'static str,
) -> &'static str {
    if !uses_slavic_plurals() {
        return if n == 1 { one } else { many };
    }
    let m100 = n.unsigned_abs() % 100;
    let m10 = m100 % 10;
    if (11..=14).contains(&m100) {
        many
    } else if m10 == 1 {
        one
    } else if (2..=4).contains(&m10) {
        few
    } else {
        many
    }
}

/// `(tag, display_name, flag_country_code)` — PNG via C# `CountryFlags`.
pub fn languages() -> Vec<(String, String, String)> {
    META.iter()
        .map(|m| {
            (
                m.tag.to_string(),
                m.name.to_string(),
                m.flag_code.to_string(),
            )
        })
        .collect()
}

fn apply(next: &'static str, persist: bool) {
    *TAG.lock().unwrap() = next.to_string();
    // Never touch real LocalAppData from `cargo test` (install_release runs workspace tests).
    if persist && !cfg!(test) {
        let _ = paths::write_text(&paths::locale_path(), next);
    }
}

fn read_saved() -> Result<Option<String>, std::io::Error> {
    match paths::read_text(&paths::locale_path()) {
        Ok(raw) => {
            let s = raw.trim().trim_start_matches('\u{feff}').trim().to_string();
            Ok((!s.is_empty()).then_some(s))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// First launch: OS UI culture if supported; else en. Writes file when nothing saved matched.
pub fn init(ui_culture: &str) {
    let saved = match read_saved() {
        Ok(v) => v,
        Err(e) => {
            // IO error (locked/AV): keep session language from OS, do not overwrite disk.
            crate::app_log::append(&format!("locale: read failed ({e}) — not overwriting"));
            apply(resolve_initial(None, ui_culture), false);
            return;
        }
    };
    let had_match = saved.as_deref().and_then(match_tag).is_some();
    let next = resolve_initial(saved.as_deref(), ui_culture);
    apply(next, !had_match);
}

pub fn set(raw: &str) -> bool {
    let Some(next) = match_tag(raw) else {
        return false;
    };
    if tag().eq_ignore_ascii_case(next) {
        return false;
    }
    apply(next, true);
    true
}

/// Slint bundled folder: empty string for English default.
pub fn slint_lang() -> String {
    let t = tag();
    if t.eq_ignore_ascii_case(EN) {
        String::new()
    } else {
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn match_basic_and_zh() {
        assert_eq!(match_tag("ru"), Some(RU));
        assert_eq!(match_tag("RU-ru"), Some(RU));
        assert_eq!(match_tag("zh-CN"), Some(ZH_HANS));
        assert_eq!(match_tag("zh_TW"), Some(ZH_HANT));
        assert_eq!(match_tag("en-US"), Some(EN));
        assert_eq!(match_tag("nope"), None);
    }

    #[test]
    fn resolve_prefers_saved() {
        assert_eq!(resolve_initial(Some("ja"), "ru-RU"), JA);
        assert_eq!(resolve_initial(None, "de-DE"), DE);
        assert_eq!(resolve_initial(None, "xx-YY"), EN);
    }

    #[test]
    fn set_updates_tag_in_memory() {
        apply(EN, false);
        assert!(set("ru"));
        assert_eq!(tag(), RU);
        assert_eq!(display_name(), "Русский");
        assert!(!set("ru"));
    }
}

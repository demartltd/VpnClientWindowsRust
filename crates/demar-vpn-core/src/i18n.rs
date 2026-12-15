//! String catalog — key = English source text (`locales/*.json`).

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::locale::{self, EN};

type Table = HashMap<String, String>;

fn parse(raw: &str) -> Table {
    serde_json::from_str(raw).unwrap_or_default()
}

fn en_table() -> &'static Table {
    static T: OnceLock<Table> = OnceLock::new();
    T.get_or_init(|| parse(include_str!("../locales/en.json")))
}

macro_rules! locked_table {
    ($raw:expr) => {{
        static T: OnceLock<Table> = OnceLock::new();
        T.get_or_init(|| parse($raw))
    }};
}

fn table_for(tag: &str) -> Option<&'static Table> {
    Some(match tag.to_ascii_lowercase().as_str() {
        "en" => return None,
        "ru" => locked_table!(include_str!("../locales/ru.json")),
        "uk" => locked_table!(include_str!("../locales/uk.json")),
        "tr" => locked_table!(include_str!("../locales/tr.json")),
        "uz" => locked_table!(include_str!("../locales/uz.json")),
        "zh-hans" => locked_table!(include_str!("../locales/zh-Hans.json")),
        "zh-hant" => locked_table!(include_str!("../locales/zh-Hant.json")),
        "ko" => locked_table!(include_str!("../locales/ko.json")),
        "ja" => locked_table!(include_str!("../locales/ja.json")),
        "es" => locked_table!(include_str!("../locales/es.json")),
        "de" => locked_table!(include_str!("../locales/de.json")),
        "fr" => locked_table!(include_str!("../locales/fr.json")),
        "hi" => locked_table!(include_str!("../locales/hi.json")),
        _ => return None,
    })
}

/// Translate `key` for the current [`locale::tag`]. Falls back to English, then the key.
pub fn t(key: &str) -> String {
    t_for(&locale::tag(), key)
}

pub fn t_for(tag: &str, key: &str) -> String {
    if !tag.is_empty() && !tag.eq_ignore_ascii_case(EN) {
        if let Some(map) = table_for(tag) {
            if let Some(v) = map.get(key) {
                return v.clone();
            }
        }
    }
    en_table()
        .get(key)
        .cloned()
        .unwrap_or_else(|| key.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::locale::{self, RU};

    #[test]
    fn english_identity() {
        assert_eq!(t_for(EN, "Language"), "Language");
        assert_eq!(t_for(EN, "Coming soon"), "Coming soon");
    }

    #[test]
    fn russian_lookup() {
        assert_eq!(t_for(RU, "Language"), "Язык");
        assert_eq!(t_for(RU, "Coming soon"), "Скоро");
    }

    #[test]
    fn unknown_key_echo() {
        assert_eq!(t_for(EN, "___missing___"), "___missing___");
    }

    #[test]
    fn follows_locale_tag() {
        // In-memory only — must not write %LOCALAPPDATA%\DemarVpn\locale (see locale::apply).
        assert!(locale::set("en") || locale::tag() == EN);
        assert!(locale::set("ru") || locale::tag() == RU);
        assert_eq!(t("Journal"), "Журнал");
    }
}

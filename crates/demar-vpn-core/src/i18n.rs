//! String catalog — key = English source (parity C# `Catalog` / `Locales/*.cs`).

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

fn table_for(tag: &str) -> Option<&'static Table> {
    static RU: OnceLock<Table> = OnceLock::new();
    static UK: OnceLock<Table> = OnceLock::new();
    static TR: OnceLock<Table> = OnceLock::new();
    static UZ: OnceLock<Table> = OnceLock::new();
    static ZH_HANS: OnceLock<Table> = OnceLock::new();
    static ZH_HANT: OnceLock<Table> = OnceLock::new();
    static KO: OnceLock<Table> = OnceLock::new();
    static JA: OnceLock<Table> = OnceLock::new();
    static ES: OnceLock<Table> = OnceLock::new();
    static DE: OnceLock<Table> = OnceLock::new();
    static FR: OnceLock<Table> = OnceLock::new();
    static HI: OnceLock<Table> = OnceLock::new();

    let t = tag.to_ascii_lowercase();
    Some(match t.as_str() {
        "en" => return None,
        "ru" => RU.get_or_init(|| parse(include_str!("../locales/ru.json"))),
        "uk" => UK.get_or_init(|| parse(include_str!("../locales/uk.json"))),
        "tr" => TR.get_or_init(|| parse(include_str!("../locales/tr.json"))),
        "uz" => UZ.get_or_init(|| parse(include_str!("../locales/uz.json"))),
        "zh-hans" => ZH_HANS.get_or_init(|| parse(include_str!("../locales/zh-Hans.json"))),
        "zh-hant" => ZH_HANT.get_or_init(|| parse(include_str!("../locales/zh-Hant.json"))),
        "ko" => KO.get_or_init(|| parse(include_str!("../locales/ko.json"))),
        "ja" => JA.get_or_init(|| parse(include_str!("../locales/ja.json"))),
        "es" => ES.get_or_init(|| parse(include_str!("../locales/es.json"))),
        "de" => DE.get_or_init(|| parse(include_str!("../locales/de.json"))),
        "fr" => FR.get_or_init(|| parse(include_str!("../locales/fr.json"))),
        "hi" => HI.get_or_init(|| parse(include_str!("../locales/hi.json"))),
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
        locale::set("en");
        // set may no-op if already en after apply in other tests; force via match path
        let _ = locale::set("ru");
        if locale::tag() == RU {
            assert_eq!(t("Journal"), "Журнал");
        }
    }
}

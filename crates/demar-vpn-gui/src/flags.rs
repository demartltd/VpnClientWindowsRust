//! Embedded ISO2 country flags (Home / Servers / Language).

use std::cell::RefCell;
use std::collections::HashMap;

use rust_embed::Embed;
use slint::Image;

#[derive(Embed)]
#[folder = "ui/flags/countries/"]
struct Flags;

thread_local! {
    static CACHE: RefCell<HashMap<String, Image>> = RefCell::new(HashMap::new());
}

pub fn country_flag(code: Option<&str>) -> Image {
    let key = code
        .map(str::trim)
        .filter(|c| c.len() == 2 && c.chars().all(|ch| ch.is_ascii_alphabetic()))
        .map(|c| format!("{}.png", c.to_ascii_lowercase()))
        .unwrap_or_else(|| "unknown.png".into());

    CACHE.with(|c| {
        let mut m = c.borrow_mut();
        if let Some(img) = m.get(&key) {
            return img.clone();
        }
        let img = Flags::get(&key)
            .or_else(|| Flags::get("unknown.png"))
            .and_then(|f| Image::load_from_data(f.data.as_ref(), Some("png")).ok())
            .unwrap_or_default();
        m.insert(key, img.clone());
        img
    })
}

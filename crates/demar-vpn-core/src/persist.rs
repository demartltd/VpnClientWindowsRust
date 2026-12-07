//! JSON object read/write helpers for app-data files.

use serde_json::{Map, Value};

use crate::paths;

pub fn read_json_map(path: &std::path::Path) -> Option<Map<String, Value>> {
    let raw = paths::read_text(path).ok()?;
    match serde_json::from_str(&raw) {
        Ok(Value::Object(m)) => Some(m),
        _ => None,
    }
}

pub fn write_json_map(path: &std::path::Path, root: &Map<String, Value>) {
    let _ = paths::write_text(path, Value::Object(root.clone()).to_string());
}

pub fn write_json_value(path: &std::path::Path, value: &Value) {
    let _ = paths::write_text(path, value.to_string());
}

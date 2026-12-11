//! App version from repo-root `version.properties` (baked at compile time).

const RAW: &str = include_str!("../../../version.properties");

fn prop(key: &str) -> &'static str {
    RAW.lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                return None;
            }
            let (k, v) = line.split_once('=')?;
            (k.trim() == key).then_some(v.trim())
        })
        .next()
        .unwrap_or_else(|| panic!("version.properties: missing {key}"))
}

pub fn name() -> &'static str {
    prop("VERSION_NAME")
}

pub fn code() -> u32 {
    prop("VERSION_CODE")
        .parse()
        .unwrap_or_else(|_| panic!("version.properties: bad VERSION_CODE"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_version_properties() {
        assert!(!name().is_empty());
        assert!(name().chars().all(|c| c.is_ascii_digit() || c == '.'));
        assert!(code() >= 1);
    }
}

//! Hide console windows when spawning Windows console PE helpers.

use std::io;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};

pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn no_window(cmd: &mut Command) -> &mut Command {
    cmd.creation_flags(CREATE_NO_WINDOW)
}

pub fn null_stdio(cmd: &mut Command) -> &mut Command {
    no_window(cmd)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
}

pub fn xml_esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// UTF-16 LE with BOM — Task Scheduler XML.
pub fn write_utf16_le(path: &Path, xml: &str) -> io::Result<()> {
    let mut bytes = vec![0xFFu8, 0xFE];
    for u in xml.encode_utf16() {
        bytes.extend_from_slice(&u.to_le_bytes());
    }
    std::fs::write(path, bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xml_esc_specials() {
        assert_eq!(
            xml_esc(r#"D:\A&B\<C>"'\тест"#),
            "D:\\A&amp;B\\&lt;C&gt;&quot;&apos;\\тест"
        );
    }
}

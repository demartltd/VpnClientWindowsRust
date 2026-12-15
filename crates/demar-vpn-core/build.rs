//! Embed repo-root `.env` API bases via `cargo::rustc-env` (no plaintext next to install).

use std::env;
use std::fs;
use std::path::PathBuf;

const REQUIRED: &[&str] = &[
    "DEMAR_AUTH_API_BASE",
    "DEMAR_VPN_API_BASE",
    "DEMAR_ACCOUNT_API_BASE",
    "DEMAR_SUPPORT_API_BASE",
];
/// Optional — Discord Application Client ID (Rich Presence). Empty → RPC stays off.
const OPTIONAL: &[&str] = &["DISCORD_RPC_TOKEN"];

fn main() {
    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("../..");
    let env_path = root.join(".env");
    println!("cargo::rerun-if-changed={}", env_path.display());

    let release = env::var("PROFILE").as_deref() == Ok("release");
    let text = match fs::read_to_string(&env_path) {
        Ok(t) => t,
        Err(_) if release => {
            panic!("release build needs .env at repo root — copy .env.example → .env");
        }
        Err(_) => return,
    };

    let mut found = 0usize;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let k = k.trim();
        let v = v.trim().trim_matches(|c| c == '"' || c == '\'');
        if v.is_empty() {
            continue;
        }
        if REQUIRED.contains(&k) {
            println!("cargo::rustc-env={k}={v}");
            found += 1;
        } else if OPTIONAL.contains(&k) {
            println!("cargo::rustc-env={k}={v}");
        }
    }
    if release && found < REQUIRED.len() {
        panic!("release .env must define all of: {}", REQUIRED.join(", "));
    }
}

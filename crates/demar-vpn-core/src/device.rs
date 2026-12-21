//! Device identity KV rows + fingerprint (parity C# DeviceIdentity).

use std::collections::BTreeMap;
use std::sync::Mutex;

use sha2::{Digest, Sha256};
use windows::Win32::Globalization::GetUserDefaultLocaleName;
use windows::Win32::System::SystemInformation::{
    GetNativeSystemInfo, GlobalMemoryStatusEx, MEMORYSTATUSEX, PROCESSOR_ARCHITECTURE_AMD64,
    PROCESSOR_ARCHITECTURE_ARM, PROCESSOR_ARCHITECTURE_ARM64, PROCESSOR_ARCHITECTURE_INTEL,
    SYSTEM_INFO,
};
use windows::Win32::System::Time::{GetDynamicTimeZoneInformation, DYNAMIC_TIME_ZONE_INFORMATION};
use windows_registry::LOCAL_MACHINE;

const DASH: &str = "—";

static CACHE: Mutex<Option<Vec<(String, String)>>> = Mutex::new(None);

/// Labeled rows for Service menu / diagnostics. Cached after first load.
pub fn load(force_refresh: bool) -> Vec<(String, String)> {
    if !force_refresh {
        if let Some(rows) = crate::sync_util::lock_recover(&CACHE).as_ref() {
            return rows.clone();
        }
    }
    let rows = rows_from(collect());
    *crate::sync_util::lock_recover(&CACHE) = Some(rows.clone());
    rows
}

fn collect() -> BTreeMap<&'static str, String> {
    let (os_name, os_display, os_build) = read_os();
    let board = read_board();
    let mut m = BTreeMap::from([
        ("windows_computer_name", env_or("COMPUTERNAME")),
        ("windows_os", format_windows_product(&os_name, &os_build)),
        ("windows_display", or_dash(os_display)),
        ("windows_build", or_dash(os_build)),
        ("windows_arch", os_arch()),
        (
            "windows_cpu",
            reg_str(
                r"HARDWARE\DESCRIPTION\System\CentralProcessor\0",
                "ProcessorNameString",
            )
            .unwrap_or_else(|| DASH.into()),
        ),
        ("windows_gpu", read_gpu().unwrap_or_else(|| DASH.into())),
        ("windows_board", board),
        ("windows_ram", format_ram_gb(total_phys_bytes())),
        ("windows_user", env_or("USERNAME")),
        ("windows_locale", locale_name()),
        ("windows_timezone", timezone_id()),
        (
            "windows_machine_guid",
            reg_str(r"SOFTWARE\Microsoft\Cryptography", "MachineGuid")
                .unwrap_or_else(|| DASH.into()),
        ),
    ]);
    let fp = fingerprint(&m);
    m.insert("fingerprint_sha256", fp);
    m
}

fn fingerprint(fields: &BTreeMap<&'static str, String>) -> String {
    let mut parts: Vec<String> = fields
        .iter()
        .filter(|(k, v)| **k != "fingerprint_sha256" && !v.is_empty() && v.as_str() != DASH)
        .map(|(k, v)| format!("{k}={v}"))
        .collect();
    parts.sort();
    sha256_prefix32(&parts.join("|"))
}

fn rows_from(fields: BTreeMap<&'static str, String>) -> Vec<(String, String)> {
    const ORDER: &[&str] = &[
        "windows_computer_name",
        "windows_os",
        "windows_display",
        "windows_build",
        "windows_arch",
        "windows_cpu",
        "windows_gpu",
        "windows_board",
        "windows_ram",
        "windows_user",
        "windows_locale",
        "windows_timezone",
        "windows_machine_guid",
        "fingerprint_sha256",
    ];
    let mut seen = std::collections::HashSet::new();
    let mut rows = Vec::with_capacity(ORDER.len());
    for k in ORDER {
        if let Some(v) = fields.get(k) {
            seen.insert(*k);
            rows.push((label(k), v.clone()));
        }
    }
    for (k, v) in &fields {
        if seen.contains(k) {
            continue;
        }
        rows.push((label(k), v.clone()));
    }
    rows
}

fn label(key: &str) -> String {
    match key {
        "windows_computer_name" => "PC Name",
        "windows_os" => "Windows",
        "windows_display" => "Release",
        "windows_build" => "Build",
        "windows_arch" => "Arch",
        "windows_cpu" => "CPU",
        "windows_gpu" => "GPU",
        "windows_board" => "Board",
        "windows_ram" => "RAM",
        "windows_user" => "User",
        "windows_locale" => "Locale",
        "windows_timezone" => "Timezone",
        "windows_machine_guid" => "MachineGuid",
        "fingerprint_sha256" => "Fingerprint",
        other => other,
    }
    .into()
}

fn format_windows_product(product: &str, build: &Option<String>) -> String {
    let mut name = if product.trim().is_empty() {
        "Windows".into()
    } else {
        product.trim().to_string()
    };
    if let Some(b) = build {
        if let Ok(n) = b.parse::<u32>() {
            if n >= 22000 {
                name = name.replace("Windows 10", "Windows 11");
            }
        }
    }
    name
}

fn read_os() -> (String, Option<String>, Option<String>) {
    const PATH: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    (
        reg_str(PATH, "ProductName").unwrap_or_default(),
        reg_str(PATH, "DisplayVersion").or_else(|| reg_str(PATH, "ReleaseId")),
        reg_str(PATH, "CurrentBuild").or_else(|| reg_str(PATH, "CurrentBuildNumber")),
    )
}

fn read_board() -> String {
    const BIOS: &str = r"HARDWARE\DESCRIPTION\System\BIOS";
    join_non_empty(
        " / ",
        &[
            reg_str(BIOS, "BaseBoardManufacturer"),
            reg_str(BIOS, "BaseBoardProduct"),
        ],
    )
    .or_else(|| {
        join_non_empty(
            " / ",
            &[
                reg_str(BIOS, "SystemManufacturer"),
                reg_str(BIOS, "SystemProductName"),
            ],
        )
    })
    .unwrap_or_else(|| DASH.into())
}

fn read_gpu() -> Option<String> {
    const ROOT: &str =
        r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
    let key = LOCAL_MACHINE.open(ROOT).ok()?;
    let mut names = Vec::new();
    for sub in key
        .keys()
        .ok()?
        .filter(|s| s.len() == 4 && s.chars().all(|c| c.is_ascii_digit()))
    {
        let Ok(adapter) = key.open(&sub) else {
            continue;
        };
        let Ok(desc) = adapter.get_string("DriverDesc") else {
            continue;
        };
        let desc = desc.trim();
        if desc.is_empty() {
            continue;
        }
        if desc.contains("Microsoft Basic Display") || desc.contains("Remote Desktop") {
            continue;
        }
        if !names.iter().any(|n: &String| n.eq_ignore_ascii_case(desc)) {
            names.push(desc.to_string());
        }
    }
    if names.is_empty() {
        None
    } else {
        Some(names.join(", "))
    }
}

fn reg_str(path: &str, name: &str) -> Option<String> {
    let key = LOCAL_MACHINE.open(path).ok()?;
    let v = key.get_string(name).ok()?.trim().to_string();
    if v.is_empty() {
        None
    } else {
        Some(v)
    }
}

fn join_non_empty(sep: &str, parts: &[Option<String>]) -> Option<String> {
    let ok: Vec<_> = parts
        .iter()
        .flatten()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();
    if ok.is_empty() {
        None
    } else {
        Some(ok.join(sep))
    }
}

fn format_ram_gb(bytes: Option<u64>) -> String {
    match bytes {
        Some(b) if b > 0 => {
            let gb = (b as f64 / (1024.0 * 1024.0 * 1024.0) * 10.0).round() / 10.0;
            format!("{gb} GB")
        }
        _ => DASH.into(),
    }
}

fn total_phys_bytes() -> Option<u64> {
    unsafe {
        let mut status = MEMORYSTATUSEX {
            dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        GlobalMemoryStatusEx(&mut status)
            .ok()
            .map(|_| status.ullTotalPhys)
    }
}

fn os_arch() -> String {
    unsafe {
        let mut info = SYSTEM_INFO::default();
        GetNativeSystemInfo(&mut info);
        match info.Anonymous.Anonymous.wProcessorArchitecture {
            PROCESSOR_ARCHITECTURE_AMD64 => "X64",
            PROCESSOR_ARCHITECTURE_ARM64 => "Arm64",
            PROCESSOR_ARCHITECTURE_ARM => "Arm",
            PROCESSOR_ARCHITECTURE_INTEL => "X86",
            _ => "Unknown",
        }
        .into()
    }
}

/// OS UI locale name (e.g. `en-US`) for [`crate::locale::init`].
pub fn windows_locale_for_init() -> String {
    locale_name()
}

fn locale_name() -> String {
    let mut buf = [0u16; 85];
    let n = unsafe { GetUserDefaultLocaleName(&mut buf) };
    if n > 0 {
        String::from_utf16_lossy(&buf[..(n as usize).saturating_sub(1)])
    } else {
        DASH.into()
    }
}

fn timezone_id() -> String {
    unsafe {
        let mut info = DYNAMIC_TIME_ZONE_INFORMATION::default();
        let _ = GetDynamicTimeZoneInformation(&mut info);
        let s = wide_trim(&info.TimeZoneKeyName);
        if s.is_empty() {
            DASH.into()
        } else {
            s
        }
    }
}

fn wide_trim(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end]).trim().to_string()
}

fn env_or(key: &str) -> String {
    std::env::var(key)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DASH.into())
}

fn or_dash(v: Option<String>) -> String {
    v.filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| DASH.into())
}

fn sha256_prefix32(input: &str) -> String {
    let hex = hex_lower(&Sha256::digest(input.as_bytes()));
    hex.chars().take(32).collect()
}

fn hex_lower(bytes: impl AsRef<[u8]>) -> String {
    bytes.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprint_stable_order() {
        let mut a = BTreeMap::new();
        a.insert("windows_arch", "X64".into());
        a.insert("windows_user", "alice".into());
        let mut b = BTreeMap::new();
        b.insert("windows_user", "alice".into());
        b.insert("windows_arch", "X64".into());
        assert_eq!(fingerprint(&a), fingerprint(&b));
        assert_eq!(fingerprint(&a).len(), 32);
    }

    #[test]
    fn load_returns_rows() {
        let rows = load(true);
        assert!(rows.iter().any(|(k, _)| k == "PC Name"));
        assert!(rows.iter().any(|(k, _)| k == "Fingerprint"));
    }
}

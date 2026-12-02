# Структура проекта

Windows-only. Rust (Cargo workspace) + Slint GUI + sing-box subprocess.

По мере появления файлов синхронизируй дерево.

## Workspace

```
demar_vpn_windows_rust/
├── Cargo.toml                     # workspace members + package.*
├── version.properties             # VERSION_NAME, VERSION_CODE
├── .env.example                   # API bases
├── LICENSE                        # GPLv3 + Demar trademark rider
├── readme.md / readme-core.md / filestree.md
├── crates/
│   ├── demar-vpn-core/            # lib: version, env, domain/vpn stubs
│   └── demar-vpn-gui/             # bin demar-vpn-gui — Slint dark Demar MVP
│       ├── build.rs               # slint_build::compile(ui/app.slint)
│       ├── src/
│       │   ├── main.rs            # shell wiring (VPN stub)
│       │   └── win32.rs           # single-instance, DWM shadow, size persist, center
│       └── ui/
│           ├── app.slint          # frameless Window + title bar + shell
│           ├── theme.slint        # DemarTheme (bg MCU + toolbar XAML tokens)
│           ├── fonts/             # Material Icons Outlined + Filled (.otf/.ttf)
│           ├── components/        # title_bar, toolbar, demar_icon, connect, …
│           └── pages/             # home + stub
├── assets/
│   ├── singbox/                   # bundled_version.txt + README (binaries via fetch)
│   └── rule-sets/                 # *.srs synced on build (gitignore)
├── native/bin/                    # sing-box.exe, wintun.dll, libcronet.dll (gitignore)
└── scripts/
    ├── journal.ps1                # AppLog journal (parity adb/journal.sh)
    └── for_builds/
        ├── build_windows.ps1      # cargo build/test (+ sync / release)
        ├── singbox-fetch.ps1      # official zip + wintun + cronet → native/bin
        └── sync_rulesets.ps1      # ads + geosite/geoip RU/IR/CN → assets/rule-sets/
```

## Version

```
version.properties               # VERSION_NAME, VERSION_CODE
```

Синхронизация sing-box TAGS с `demar_vpn_windows` / Android scripts.

См. также `readme.md`, `readme-core.md`.

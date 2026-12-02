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
│   ├── demar-vpn-core/            # lib: version, env, paths, AppLog, device, auth, account
│   │   ├── locales/               # *.json string tables (EN keys, parity C# Locales)
│   │   └── src/
│   │       ├── paths.rs           # %LOCALAPPDATA%\DemarVpn (+ helpers)
│   │       ├── http.rs            # DemarHttp (ureq) + ApiError
│   │       ├── auth/              # api / repo / session
│   │       ├── vpn_account.rs     # /vpn/account|traffic|notify + AccountStore
│   │       ├── subscription_alert.rs
│   │       ├── windows_release.rs # GET /windows/version + prefer_beta
│   │       ├── protocol.rs        # demarvpn:// + oauth handoff
│   │       ├── app_log.rs         # 512-line journal
│   │       ├── device.rs          # DeviceIdentity
│   │       ├── locale.rs          # LocaleStore + plurals
│   │       ├── i18n.rs            # Catalog::t from JSON
│   │       ├── legal.rs           # ToS/PP
│   │       └── social.rs          # SocialLinks
│   └── demar-vpn-gui/             # bin demar-vpn-gui — Slint dark Demar MVP
│       ├── build.rs
│       ├── src/
│       │   ├── main.rs            # init + thin shell wire
│       │   ├── auth_bridge.rs     # login / session / notify / handoff
│       │   ├── traffic_bridge.rs  # traffic sheet + donut
│       │   ├── docs_bridge.rs     # legal documents
│       │   ├── journal_bridge.rs  # AppLog journal UI
│       │   ├── settings_bridge.rs # language / service menu / beta / startup
│       │   ├── ui_spawn.rs        # bg → UI helper
│       │   ├── snackbar.rs
│       │   └── win32.rs
│       └── ui/
│           ├── app.slint
│           ├── theme.slint
│           ├── translations/
│           ├── fonts/             # Material Icons
│           ├── flags/
│           ├── components/        # overlay_header, demar_card, settings_toggle_row, …
│           └── pages/             # home, settings, app_settings, document,
│                                  # service_menu, account, stub
├── assets/
│   ├── singbox/
│   └── rule-sets/
├── native/bin/                    # gitignore
└── scripts/
    ├── journal.ps1
    ├── sync_locales.ps1
    └── for_builds/
        ├── build_windows.ps1
        ├── singbox-fetch.ps1
        └── sync_rulesets.ps1
```

## Version

```
version.properties               # VERSION_NAME, VERSION_CODE
```

Синхронизация sing-box TAGS с `demar_vpn_windows` / Android scripts.

См. также `readme.md`, `readme-core.md`.

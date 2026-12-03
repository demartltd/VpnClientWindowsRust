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
│   ├── demar-vpn-core/            # lib: version, env, paths, AppLog, device, auth, account, servers
│   │   ├── locales/               # *.json string tables (EN keys, parity C# Locales)
│   │   └── src/
│   │       ├── paths.rs           # %LOCALAPPDATA%\DemarVpn (+ servers/sing-box helpers)
│   │       ├── http.rs            # DemarHttp (ureq) + ApiError
│   │       ├── country.rs         # ISO2 → English name (Win32 locale)
│   │       ├── auth/              # api / repo / session
│   │       ├── vpn_account.rs     # /vpn/account|traffic|notify + AccountStore
│   │       ├── servers/           # api / session_cache / prefs / controller / reach_probe
│   │       ├── network/           # egress + tcp_tls + site probes (Service Menu)
│   │       ├── tun_settings.rs    # tun_settings.json (shared C#) + EffectiveBypass
│   │       ├── tun_groups.rs      # GET /tun → windows[] + sites[]
│   │       ├── subscription_alert.rs
│   │       ├── windows_release.rs # GET /windows/version + prefer_beta
│   │       ├── protocol.rs        # demarvpn:// + oauth handoff
│   │       ├── app_log.rs         # 512-line journal
│   │       ├── device.rs          # DeviceIdentity
│   │       ├── locale.rs          # LocaleStore + plurals
│   │       ├── i18n.rs            # Catalog::t from JSON
│   │       ├── legal.rs           # ToS/PP
│   │       ├── social.rs          # SocialLinks
│   │       └── domain/vpn/        # timeouts, SingBoxDiag, profiles, reach, tun/
│   └── demar-vpn-gui/             # bin demar-vpn-gui — Slint dark Demar
│       ├── build.rs
│       ├── src/
│       │   ├── main.rs            # init + thin shell wire
│       │   ├── auth_bridge/       # account / login / handoff / promo
│       │   ├── servers_bridge.rs  # servers list / home card / filters / details
│       │   ├── traffic_bridge.rs  # traffic sheet + donut
│       │   ├── docs_bridge.rs     # legal documents
│       │   ├── journal_bridge.rs  # AppLog journal UI
│       │   ├── settings_bridge.rs # language / service menu / beta / startup
│       │   ├── tun_bridge/        # Routing: chips wrap / picker / wire
│       │   ├── ui_spawn.rs        # bg → UI helper
│       │   ├── snackbar.rs        # host + install/show
│       │   └── win32/             # instance / window / clipboard / exes / icons
│       └── ui/
│           ├── app.slint
│           ├── theme.slint
│           ├── translations/
│           ├── fonts/             # Material Icons
│           ├── flags/             # language ISO + countries/ (ISO2 PNG)
│           ├── components/        # server_row/card/badge/filters/details, …
│           └── pages/             # home, servers, settings, app_settings, tun_settings,
│                                  # document, service_menu, account
├── assets/
│   ├── singbox/
│   └── rule-sets/
├── native/bin/                    # gitignore — sing-box.exe, wintun, libcronet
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

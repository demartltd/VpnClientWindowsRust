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
│   │       ├── paths.rs           # %LOCALAPPDATA%\DemarVpn (+ session, prefer_beta, handoff)
│   │       ├── http.rs            # DemarHttp (ureq) + AuthError
│   │       ├── auth_api.rs        # mobile email/TOTP/session + Telegram OAuth URL
│   │       ├── auth_session.rs    # demar_auth_session.json (PascalCase, C# parity)
│   │       ├── auth_repo.rs       # send/confirm/exchange/check/logout orchestration
│   │       ├── vpn_account.rs     # /vpn/account|traffic|notify + AccountStore
│   │       ├── subscription_alert.rs # upsell highlight + cooldown (parity C#)
│   │       ├── windows_release.rs # GET /windows/version + prefer_beta
│   │       ├── protocol.rs        # demarvpn:// registry + oauth handoff parse
│   │       ├── app_log.rs         # 512-line journal (parity C# AppLog)
│   │       ├── device.rs          # DeviceIdentity KV + fingerprint (parity C#)
│   │       ├── locale.rs          # LocaleStore → locale file (13 tags)
│   │       ├── i18n.rs            # Catalog::t from JSON
│   │       ├── legal.rs           # ToS/PP URLs, HTTPS fetch+cache, MD normalize
│   │       └── social.rs          # SocialLinks URLs
│   └── demar-vpn-gui/             # bin demar-vpn-gui — Slint dark Demar MVP
│       ├── build.rs               # slint_build + bundled translations
│       ├── src/
│       │   ├── main.rs            # shell wiring (auth bootstrap, locale, sheets, docs)
│       │   ├── auth_bridge.rs     # Account/login/notify/version ↔ core
│       │   ├── snackbar.rs        # SnackBar service (3s/6s, truncate, log)
│       │   └── win32.rs           # single-instance (+ oauth handoff), DWM, clipboard
│       └── ui/
│           ├── app.slint          # frameless Window + title bar + shell + overlays
│           ├── theme.slint        # DemarTheme (bg MCU + toolbar XAML tokens)
│           ├── translations/      # <lang>/LC_MESSAGES/demar-vpn-gui.po
│           ├── fonts/             # Material Icons (+ optional fa-brands)
│           ├── flags/             # language picker PNGs (parity C# Assets/Flags)
│           ├── components/        # title_bar, toolbar, demar_*, snackbar,
│           │                      # bottom_sheet, info_sheets, login_sheet,
│           │                      # notify_sheet, language_sheet, documents_sheet, …
│           └── pages/             # home, settings, app_settings, document,
│                                  # service_menu, account, stub
├── assets/
│   ├── singbox/                   # bundled_version.txt + README (binaries via fetch)
│   └── rule-sets/                 # *.srs synced on build (gitignore)
├── native/bin/                    # sing-box.exe, wintun.dll, libcronet.dll (gitignore)
└── scripts/
    ├── journal.ps1                # AppLog journal (parity adb/journal.sh)
    ├── sync_locales.ps1           # C# Locales → JSON + .po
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

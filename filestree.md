# Структура проекта

Windows-only. Rust (Cargo workspace) + Slint GUI + отдельный daemon + sing-box subprocess.

По мере появления файлов синхронизируй дерево.

## Workspace

```
demar_vpn_windows_rust/
├── Cargo.toml                     # workspace members + package.*
├── version.properties             # VERSION_NAME, VERSION_CODE
├── .env.example                   # API bases (copy → .env; build embeds, not shipped)
├── LICENSE                        # GPLv3 + Demar trademark rider
├── readme.md / readme-core.md / filestree.md
├── crates/
│   ├── demar-vpn-core/            # lib: auth, servers, config builder, IPC, elevation, VpnController
│   │   ├── build.rs               # embed DEMAR_*_API_BASE from repo .env (cargo::rustc-env)
│   │   ├── locales/               # *.json string tables (EN keys, parity C# Locales)
│   │   └── src/
│   │       ├── paths.rs           # %LOCALAPPDATA%\DemarVpn + <install>\core\<key> grant helpers
│   │       ├── persist.rs         # JSON map read/write for app-data files
│   │       ├── adapters.rs        # GetAdaptersAddresses walk (Wintun + default route)
│   │       ├── sync_util.rs       # Mutex poison recovery + wait_until
│   │       ├── env.rs             # DemarEnv: process → baked → optional .env (dev)
│   │       ├── http.rs            # DemarHttp (ureq) + ApiError
│   │       ├── country.rs         # ISO2 → English name (Win32 locale)
│   │       ├── auth/              # api / repo / session
│   │       ├── vpn_account.rs     # /vpn/account|traffic|notify + AccountStore
│   │       ├── servers/           # api / session_cache / session_refresh / prefs / controller / reach_probe
│   │       ├── network/           # egress + tcp_tls + uplink + tunnel_diag
│   │       ├── vpn/               # config_builder / rule_sets / controller / supervisor / state
│   │       ├── ipc/               # named-pipe frames + protocol (GUI↔daemon)
│   │       ├── elevation/         # grant + Scheduled Task (lean Throne)
│   │       ├── wintun.rs          # netsh delete DemarVPN + wait gone
│   │       ├── win_cmd.rs         # CREATE_NO_WINDOW + XML UTF-16 helpers
│   │       ├── tun_settings.rs    # tun_settings.json (shared C#) + EffectiveBypass
│   │       ├── tun_groups.rs      # GET /tun → windows[] + sites[]
│   │       ├── subscription_alert.rs
│   │       ├── windows_release.rs # GET /windows/version + prefer_beta
│   │       ├── app_update.rs      # download Updater + SHA-256 + pending /silent apply
│   │       ├── run_at_startup.rs  # logon Task Scheduler autostart (default ON)
│   │       ├── discord_rpc.rs     # Discord Rich Presence prefs (default ON; free locked)
│   │       ├── protocol.rs        # demarvpn:// auth|pay|account (+ open/)
│   │       ├── app_log.rs         # 512-line journal
│   │       ├── device.rs          # DeviceIdentity
│   │       ├── locale.rs          # LocaleStore + plurals
│   │       ├── i18n.rs            # Catalog::t from JSON
│   │       ├── legal.rs           # ToS/PP
│   │       ├── pay.rs             # /vpn/pay/plans|create + CheckoutIntent
│   │       ├── social.rs          # SocialLinks
│   │       └── domain/vpn/        # timeouts, tags, plan, profiles, reach, tun/
│   ├── demar-vpn-daemon/          # bin demar-vpn-daemon — supervises sing-box (Throne-style)
│   │   └── src/
│   │       ├── main.rs            # --elevated-helper grant | --elevated core
│   │       ├── engine.rs          # sing-box JobObject + diag wait + TUN prepare/retry
│   │       └── rpc.rs             # named-pipe client + RPC
│   └── demar-vpn-gui/             # cargo bin DemarVPN → DemarVPN.exe
│       ├── build.rs               # Slint + winresource (AppIcon.ico)
│       ├── assets/                # AppIcon.ico
│       ├── src/
│       │   ├── main.rs            # init + thin shell wire + ensure_stopped on close
│       │   ├── auth_bridge/       # account / login / handoff / promo
│       │   ├── flags.rs           # embedded ISO2 PNG (Home / Servers / Language)
│       │   ├── servers_bridge.rs  # servers list / home card / VPN connect UI
│       │   ├── traffic_bridge.rs  # traffic sheet + donut
│       │   ├── pay_bridge/        # checkout / compare / pay return / deep links
│       │   ├── docs_bridge.rs     # legal documents
│       │   ├── journal_bridge.rs  # AppLog journal UI
│       │   ├── settings_bridge.rs # language / service menu / beta / startup
│       │   ├── discord_bridge.rs  # Discord Rich Presence IPC worker
│       │   ├── update_bridge.rs   # Home FAB + Ready dialog + apply/defer
│       │   ├── tun_bridge/        # Routing: chips wrap / picker / wire
│       │   ├── session_ux.rs      # invalidate session + refresh signed-in UI
│       │   ├── ui_alert.rs        # ConfirmAlert present/clear
│       │   ├── ui_spawn.rs        # bg → UI helper
│       │   ├── snackbar.rs        # host + install/show
│       │   └── win32/             # instance / window / clipboard / exes / icons
│       └── ui/
│           ├── app.slint
│           ├── theme.slint
│           ├── translations/
│           ├── fonts/             # Material Icons
│           ├── flags/countries/   # ISO2 PNG (languages + servers)
│           ├── components/        # h_rule, checkout_sheet, plan_compare_sheet, bottom_sheet, …
│           └── pages/             # home, servers, settings, app_settings, tun_settings,
│                                  # document, service_menu, account
├── assets/
│   ├── singbox/
│   └── rule-sets/
├── native/bin/                    # gitignore — sing-box.exe, wintun, libcronet
├── installer/
│   └── DemarVpn.Installer/        # C# Updater (WPF+payload) + Uninstall AOT
│       ├── DemarVpn.Installer.csproj
│       ├── InstallService.cs      # install / uninstall / ARP / shortcut / demarvpn://
│       ├── InstallerMode.cs       # /silent /uninstall /launch /D=
│       ├── UninstallProgram.cs    # Native AOT Win32 Demar UI
│       └── Resources/             # payload.zip + uninstall.exe (generated)
├── artifacts/                     # gitignore — Updater.exe after release build
└── scripts/                       # gitignore — local only (не на GitHub)
    ├── journal.ps1
    ├── install_release.ps1        # silent Updater /silent + launch app
    ├── increment_version.ps1      # manual VERSION_NAME + VERSION_CODE
    ├── increment_version_auto.ps1 # patch +1, CODE +1
    └── for_builds/
        ├── build_windows.ps1      # cargo + (release) payload → Updater.exe
        ├── release_to_github.ps1  # → demartltd/VpnClientWindowsRust releases
        ├── singbox-fetch.ps1
        └── sync_rulesets.ps1
```

## Version

```
version.properties               # VERSION_NAME, VERSION_CODE
```

Синхронизация sing-box TAGS с `demar_vpn_windows` / Android scripts.

См. также `readme.md`, `readme-core.md`.

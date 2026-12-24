**Demar VPN Windows** — native VPN client in Rust (Cargo) + Slint

License: [GNU GPL v3](LICENSE) (copyleft / open source). Names **Demar VPN** / **Demar Proxy** and Demar product identifiers are reserved — see LICENSE additional terms.

Platform: **Windows only** (x64). Android/iOS/macOS are out of scope.

**Min OS:** Windows 10 19041+.

Core: **sing-box latest** (**Hysteria2 + Trojan + VLESS Reality**). Docs: https://sing-box.sagernet.org/

**UI:** Slint, **dark theme only** (DemarTheme tokens; WinUI fallback parity). Shell + Home (centered connect + server card with flag/badges + **update FAB**) + Servers (list, filters, details, favorites, reachability) + Account (email OTP / TOTP / Telegram OAuth + notify toggles + **checkout / plan compare** → browser pay → `demarvpn://pay/ok|fail`) + API session (`demar_auth_session.json`) + **auto-update** (`GET /windows/version` → SHA-256 download Updater → `/silent /launch`; beta channel; pending next launch; leftover `.partial` resumes on a worker and does not block session/UI; apply only after stamp+SHA-256) + SnackBar + ServiceMenu + Settings + **Routing** (Ad Block / master rules / custom apps·sites / API groups; shared `tun_settings.json`) + **Discord Rich Presence** (default ON; disable only with premium; `DISCORD_RPC_TOKEN` = Application Client ID) + Documents + **13 languages**.

**VPN:** Throne-style architecture — GUI never hosts sing-box. Separate `demar-vpn-daemon.exe` over named-pipe IPC; one-shot elevation grant (Scheduled Task → `<install>\core\<key>\`) then connect without UAC every time. Config built in `demar-vpn-core` (HY2 / Trojan / VLESS Reality), daemon supervises `sing-box.exe` + Wintun. (https://github.com/throneproj/Throne)

**Installer:** C# `Updater.exe` (same UX as `demar_vpn_windows`) embeds Rust payload. CLI: `/silent` `/s` `/verysilent`, `/D=C:\Path`, `/launch` `/open`, `/uninstall`. Path: `%LOCALAPPDATA%\DemarVpn\install_location` → ARP → `%ProgramFiles%\Demar VPN`. Payload ships as `Demar VPN.exe` (+ daemon, sing-box, rule-sets). API bases from repo `.env` are **compiled into** the binary (not installed as a plaintext file).

**Language:** App settings → Language. Persist `%LOCALAPPDATA%\DemarVpn\locale`. Catalogs live in-repo: `crates/demar-vpn-core/locales/*.json` + Slint `.po` under `crates/demar-vpn-gui/ui/translations/`.

Layout: `filestree.md` · core: `readme-core.md`

### Rust layout (modules)

- Prefer **≤500 lines** per `.rs` file unless a single cohesive unit truly needs more.
- Split reusable helpers into their own module/file; call them from the bridge/service that owns the feature. Keep a stable public path via `mod` + `pub use` (e.g. `crate::win32::…`, `crate::auth_bridge::…`).
- Dedup shared logic (snackbar host, TCP/TLS probe primitives, formatters) instead of copy-paste across bridges.
- Do **not** delete stubs or unfinished surfaces that still map to the C# client (`demar_vpn_windows`) — support hooks, family `Coming soon`, timeouts / diag stay until ported.

### App data (shared with C# `demar_vpn_windows`)

Rust and C# clients use the **same** directory and file layout under:

`%LOCALAPPDATA%\DemarVpn\`

Examples: `window_size` (`W,H` physical px), `instance.pid`, logs under `demar\`, `tun_settings.json` (Routing / Ad Block / bypass), `prefer_beta`, `update\` + `pending_update`, auth/cache and other runtime files as in the C# app. The Rust build must **read and write** these paths the same way — do not introduce a separate app-data root.

Window bounds (parity C# `WindowSizing`): min **400×620**, max **1300×900**, default **480×700**; size restored from `window_size` on start, saved after resize settles (~300ms idle).

---

## First build

Requires **Windows** + [Rust](https://rustup.rs/) (`x86_64-pc-windows-msvc`). Release installer also needs [.NET SDK](https://dotnet.microsoft.com/download) (net10, WPF, Native AOT).

```powershell
# once
winget install Rustlang.Rustup
# copy .env.example → .env (API bases; embedded at cargo build — not shipped next to install)
cargo build
cargo test
.\scripts\for_builds\build_windows.ps1 -Fast
```

GUI:

```powershell
cargo run -p demar-vpn-gui
```

Native runtime + installer:

```powershell
.\scripts\for_builds\singbox-fetch.ps1
.\scripts\for_builds\build_windows.ps1          # → artifacts\Updater.exe
.\scripts\install_release.ps1                   # silent install + launch
```

Version: `version.properties`. Bump: `scripts\increment_version.ps1` (manual) / `scripts\increment_version_auto.ps1` (patch+1).

Artifacts: `target/debug|release/DemarVPN.exe`, `demar-vpn-daemon.exe`, `native/bin/*`, `assets/rule-sets/*.srs`.  
Release: `artifacts/Updater.exe` — install into chosen folder (default `Program Files\Demar VPN\`): `Demar VPN.exe`, `demar-vpn-daemon.exe`, `sing-box.exe`, `Uninstall.exe`, Start Menu `Demar VPN.lnk`.

---

## Debug

Journal: `%LOCALAPPDATA%\DemarVpn\demar\demar_app.log` (same path as C# `AppLog`).

```powershell
pwsh scripts/journal.ps1
```

Journal: Settings → App settings → Show journal / Clear / Share.

ServiceMenu: Settings → tap version footer 3× within 2s.

Tests: `cargo test`

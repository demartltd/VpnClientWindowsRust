# Ядро VPN: Sing-box (Hysteria2 + Trojan + VLESS Reality) — Demar VPN Windows (Rust)

Целевая версия core: **sing-box latest**. Фактическая — в `assets/singbox/bundled_version.txt` после `scripts/for_builds/singbox-fetch.ps1`.

Документация: https://sing-box.sagernet.org/

- [Hysteria2 outbound](https://sing-box.sagernet.org/configuration/outbound/hysteria2/)
- [Trojan outbound](https://sing-box.sagernet.org/configuration/outbound/trojan/)
- [VLESS outbound](https://sing-box.sagernet.org/configuration/outbound/vless/)
- [TLS / Reality](https://sing-box.sagernet.org/configuration/shared/tls/)
- [NaiveProxy outbound](https://sing-box.sagernet.org/configuration/outbound/naive/) (Windows → `libcronet.dll`)
- [DNS rule action](https://sing-box.sagernet.org/configuration/dns/rule_action/)
- [Dial Fields](https://sing-box.sagernet.org/configuration/shared/dial/) — `domain_resolver`

Платформа: **Windows only** (Rust core + sing-box.exe subprocess; GUI = `demar-vpn-gui` / Slint).

Стек (цель): `VpnController` (list/select/reach — готово), `SingBoxConfigBuilder`, `SingBoxProcessEngine` в `crates/demar-vpn-core`. Auth — `auth_api` / `auth_repo` / `auth_session` (готово); account — `vpn_account`; servers — `POST /vpn/servers` + session cache / prefs / last_profile_id (готово). Connect engine — next.

Connect pipeline: `UplinkIpv4` (attempts=2) → DNS resolve success → config → subprocess (full stop before start) → diag `:10808` → `TunnelPathProbe` (poll CONNECT). Hysteria2 = QUIC/UDP — **без TCP preflight**; Trojan/VLESS — `preferResolvedDial` → `withResolvedUplink`.

### Таймауты (`ConnectTimeouts`)

| Константа | Значение | Назначение |
|-----------|----------|------------|
| `CONNECT_MS` | 35 000 | единый deadline pipeline |
| `WATCHDOG_MS` | 37 000 | аварийный стоп при зависании в Connecting |
| `STARTUP_MS` | 10 000 | старт sing-box + diag-port 10808 |
| `STARTUP_POLL_MS` | 100 | poll diag |
| `PROBE_MS` | 3 000 | budget CONNECT через diag после старта |
| `PROBE_ATTEMPT_MS` | 900 | один attempt внутри ProbeMs |
| `HEALTH_INTERVAL_MS` | 25 000 | post-connect health (diag TCP) |
| `HEALTH_FAIL_LIMIT` | 2 | подряд fail → auto Error |
| `SWITCH_SETTLE_MS` | 100 | пауза stop→connect при смене сервера |
| `DIAG_PORT_CLOSE_MS` | 1 200 | ожидание закрытия diag при stop |

Реализация v0: `crates/demar-vpn-core/src/domain/vpn/timeouts.rs`.

---

## Pipeline

```
ServerProfile → SingBoxConnectPlan → [resolveUplinkIpv4s] → SingBoxConfigBuilder → config.json
```

Список: `POST /vpn/servers` → `hysteria2` / `trojan` / `vless_reality` (остальное skip).

---

## DNS / Route / TUN

- TUN: **Wintun**, `strict_route: true`, `172.19.0.1/30`
- Diag mixed `127.0.0.1:10808`; Clash API `127.0.0.1:19090`
- Bundled `.srs` local (ads + geosite/geoip RU/IR/CN) — `assets/rule-sets/` via `sync_rulesets.ps1`
- User Routing prefs: `%LOCALAPPDATA%\DemarVpn\tun_settings.json` + `GET /tun` (`tun_settings` / `tun_groups`; shared with C#) — applied on Connect (engine next)
- Headers: `X-Demar-Client: demar-vpn`, `User-Agent: DemarVPN/{ver} (windows)`

---

## Сборка ядра (Windows)

```powershell
cargo build --release
.\scripts\for_builds\singbox-fetch.ps1
.\scripts\for_builds\sync_rulesets.ps1
```

Runtime в `native/bin/`: `sing-box.exe`, `wintun.dll`, `libcronet.dll`.

---

## Rust layout

| Путь | Роль |
|------|------|
| `crates/demar-vpn-core/src/domain/vpn/` | timeouts, ServerProfile, ProxyProfile, reach, tun |
| `crates/demar-vpn-core/src/tun_settings.rs` / `tun_groups.rs` | Routing JSON + GET /tun catalog |
| `crates/demar-vpn-core/src/servers/` | API, cache, prefs, controller, lean TCP/TLS probe |
| `crates/demar-vpn-core/src/version.rs` | `version.properties` |
| `crates/demar-vpn-core/src/env.rs` | `.env` API bases |
| `crates/demar-vpn-gui/` | Slint shell (`demar-vpn-gui`) |

Синхронизировать TAGS / pipeline с [demar_vpn_android/readme-core.md](../demar_vpn_android/readme-core.md) и C# `demar_vpn_windows`.

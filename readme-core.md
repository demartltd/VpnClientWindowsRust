# Ядро VPN: Sing-box (Hysteria2 + Trojan + VLESS Reality) — Demar VPN Windows (Rust)

Целевая версия core: **sing-box latest**. Фактическая — в `assets/singbox/bundled_version.txt` после `scripts/for_builds/singbox-fetch.ps1`.

Документация: https://sing-box.sagernet.org/

- [Hysteria2 outbound](https://sing-box.sagernet.org/configuration/outbound/hysteria2/)
- [Trojan outbound](https://sing-box.sagernet.org/configuration/outbound/trojan/)
- [VLESS outbound](https://sing-box.sagernet.org/configuration/outbound/vless/)
- [TLS / Reality](https://sing-box.sagernet.org/configuration/shared/tls/)
- [DNS rule action](https://sing-box.sagernet.org/configuration/dns/rule_action/)
- [Dial Fields](https://sing-box.sagernet.org/configuration/shared/dial/) — `domain_resolver`

Платформа: **Windows only**. GUI = Slint `demar-vpn-gui`. Ядро = отдельный процесс `demar-vpn-daemon` (как Throne `ThroneCore`), **не** subprocess внутри UI (в отличие от C# `--core-watch`).

## Process model

```
Demar VPN.exe / DemarVPN.exe (asInvoker; cargo bin DemarVPN)
  └─ named pipe server  ←  demar-vpn-daemon.exe (elevated via Scheduled Task grant)
                              └─ sing-box.exe (JobObject KILL_ON_JOB_CLOSE)
```

- Разовый UAC: `demar-vpn-daemon --elevated-helper grant` → copy to `<installDir>\core\<key>\` + task `HighestAvailable` (не отдельная папка `Program Files\Demar VPN Core`).
- Каждый старт: GUI пишет `core_launch.json`. Park-accept только если `demar-vpn-daemon.exe` уже жив; иначе сразу `schtasks /Run` (без UAC). Daemon на cold start: settle leftover → Wintun preload (`CreateAdapter`/`CloseAdapter`, адаптер не остаётся) → pipe.
- IPC методы: `Hello`, `Start{config_json}`, `Stop`, `QueryStats`, `IsPrivileged`, `Shutdown`.
- Keep-alive: RPC timeout **не** делает `schtasks /End`; неожиданный обрыв pipe/GUI → daemon **park** (`REBIND_MS`) и rebind на новый launch; sing-box babysit при unexpected exit. Явный `Shutdown` / `ensure_stopped` — полный stop.

Стек lib: `SingBoxConnectPlan` → `SingBoxConfigBuilder` → supervisor IPC → daemon engine. Auth / servers / TUN prefs — в GUI-процессе.

Connect pipeline: `UplinkIpv4` (attempts=2) → DNS resolve → config → daemon `Start` → diag `:10808` → `TunnelPathProbe` (CONNECT `1.1.1.1`). `settle()` на Stop — единственный teardown: kill sing-box / `wintun::prepare` / `wait_tun_clear` (diag закрыт, `DemarVPN` снят, default IPv4 не на TUN). `wait_tun_clear` сразу выходит, если uplink уже чистый. Start без leftover не ждёт полный teardown; если uplink не готов к концу `TUN_TEARDOWN_MS`, Start возвращает ошибку. `wintun::prepare` no-op, если адаптера нет. Hostname всех серверов prefetch в DNS-кэш при загрузке списка. Смена сервера — один switch-worker: Stop settle → `SWITCH_SETTLE_MS` → Start к актуальному selected; GUI `wait_tun_clear` только после `force_kill`. Повторные клики только ставят pending. После Connected один `tunnel_probe` через `POST_CONNECT_REPROBE_MS`; fail → один Stop+Start. Health — тот же CONNECT-probe; после `HEALTH_FAIL_LIMIT` снимаем TUN и Error. WARN sing-box `open interface take too much time` не рвёт старт; один внутренний retry. Hysteria2 = QUIC/UDP — **без TCP preflight**; Trojan/VLESS — `preferResolvedDial` → `withResolvedUplink`.

### Таймауты (`ConnectTimeouts`)

| Константа | Значение | Назначение |
|-----------|----------|------------|
| `CONNECT_MS` | 70 000 | единый deadline pipeline (worst-case TUN + retry) |
| `WATCHDOG_MS` | 72 000 | аварийный стоп при зависании в Connecting |
| `STARTUP_MS` | 25 000 | старт sing-box + diag-port 10808 (дольше WARN sing-box на 10 с) |
| `STARTUP_POLL_MS` | 100 | poll diag |
| `PROBE_MS` | 3 000 | budget CONNECT через diag после старта |
| `PROBE_ATTEMPT_MS` | 900 | один attempt внутри ProbeMs |
| `HEALTH_INTERVAL_MS` | 25 000 | post-connect health (CONNECT `1.1.1.1` через diag) |
| `HEALTH_FAIL_LIMIT` | 2 | подряд fail → stop TUN + auto Error |
| `SWITCH_SETTLE_MS` | 100 | пауза stop→connect при смене сервера |
| `POST_CONNECT_REPROBE_MS` | 2 000 | повторный CONNECT probe после Connected |
| `DIAG_PORT_CLOSE_MS` | 1 200 | ожидание закрытия diag при stop |
| `TUN_TEARDOWN_MS` | 5 000 | `wait_tun_clear`: diag, `DemarVPN`, default IPv4 не на TUN |
| `TUN_START_RETRIES` | 1 | внутренний повтор Start при stall TUN |
| `RPC_START_MS` | 55 000 | IPC Start (два STARTUP + teardown) |
| `RPC_SHORT_MS` | 12 000 | Hello / Stop / Stats (покрывает teardown) |
| `DAEMON_MS` | 20 000 | grant + pipe connect |
| `REBIND_MS` | 120 000 | park демона после потери IPC в ожидании нового launch |
| `ACCEPT_PARK_MS` | 3 000 | GUI ждёт rebind parked-демона до `/End`+`/Run` (только если процесс daemon уже есть) |

Реализация: `crates/demar-vpn-core/src/domain/vpn/timeouts.rs`.

---

## Pipeline

```
ServerProfile → SingBoxConnectPlan → [resolveUplinkIpv4s] → SingBoxConfigBuilder → IPC Start → sing-box
```

Список: `POST /vpn/servers` → `hysteria2` / `trojan` / `vless_reality` (остальное skip).

---

## DNS / Route / TUN

- TUN: **Wintun**, `strict_route: true`, `172.19.0.1/30` + ULA `fdfe:dcba:9876::1/126` (keeps `::1` reachable under Windows WFP; global IPv6 rejected in route **before** direct/bypass)
- Diag mixed `127.0.0.1:10808`; Clash API `127.0.0.1:19090` (daemon only)
- Bundled `.srs` local (ads + geosite/geoip RU/IR/CN) — `assets/rule-sets/` via `sync_rulesets.ps1`
- User Routing prefs: `%LOCALAPPDATA%\DemarVpn\tun_settings.json` + `GET /tun` — applied on Connect
- Headers: `X-Demar-Client: demar-vpn`, `User-Agent: DemarVPN/{ver} (windows)`

---

## Сборка ядра (Windows)

```powershell
cargo build --release
.\scripts\for_builds\singbox-fetch.ps1
.\scripts\for_builds\sync_rulesets.ps1
.\scripts\for_builds\build_windows.ps1
```

Runtime в `native/bin/`: `sing-box.exe`, `wintun.dll`, `libcronet.dll`. Build script копирует их + daemon + rule-sets рядом с GUI.

---

## Rust layout

| Путь | Роль |
|------|------|
| `crates/demar-vpn-core/src/domain/vpn/` | timeouts, tags, plan, profiles, reach, tun |
| `crates/demar-vpn-core/src/vpn/` | config_builder, rule_sets, controller, supervisor |
| `crates/demar-vpn-core/src/ipc/` | named-pipe frames |
| `crates/demar-vpn-core/src/elevation/` | grant + schtasks (`IgnoreNew`, wait after `/End`) |
| `crates/demar-vpn-core/src/adapters.rs` | общий `GetAdaptersAddresses` walk |
| `crates/demar-vpn-core/src/wintun.rs` | skip-if-absent teardown `DemarVPN` + cold preload Wintun |
| `crates/demar-vpn-core/src/network/route_snapshot.rs` | default IPv4 NIC + `wait_tun_clear` |
| `crates/demar-vpn-daemon/` | elevated sing-box supervisor |
| `crates/demar-vpn-gui/` | Slint shell |

Синхронизировать TAGS / pipeline с Android `readme-core.md` и C# `demar_vpn_windows` (поведение), процессная модель — Throne.

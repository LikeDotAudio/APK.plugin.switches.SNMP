# PLUGIN.SNMP architecture

Crate `apkaudio-mib` 0.1.0 (`SRC/`), **its own workspace with its own `Cargo.lock`** — not a member
of `DISCOVERY.Engine/SRC` (`plugin-includes.sh` sees the `[workspace]` table and skips it). Three
parts in one process, `switch-gui`: the MIB → UI **switch engine**, the live **SNMP gateway** + JSON
**API**, and the **MQTT ↔ SNMP bridge** with its `incoming/api` document. The **only UI** is the
`NETWORK.Switch` softapp (`PODS/POD.THIN/Softapps/HARDWARE_AND_NETWORK/NETWORK.Switch/SWITCH`, MIB
tab `js/tabs/mib.js`), which reaches it through Portal-Gateway at **`/plugins/snmp/api/`**.

← [Manual and Artifacts](INDEX.md) · [Repo README](../../README.md)

## Use

```sh
cd SRC && cargo test                                   # 30 tests (22 lib, 1 switch-gui, 7 real MIB)
cargo run --bin mib-schema -- tests/fixtures/TEG-240WS-MIB-v1.00.mib --outline
cargo run --bin switch-gui -- --mib tests/fixtures/TEG-240WS-MIB-v1.00.mib --host 44.44.44.155
curl -s http://127.0.0.1:8140/plugins/snmp/api/schema | head
mosquitto_sub -t 'APK.audio/System/Protocols/snmp/#' -v
```

## Files (`SRC/src/`)

| File | Role |
|---|---|
| `lib.rs` | the model: `Mib`, `Object`, `Access` |
| `parse.rs` | `.mib` text → `Mib` |
| `schema.rs` | `Mib` → `UiSchema` (tabs, fields, grids) and the small `Json` writer |
| `snmp.rs` | `Snmp::get` / `walk` / `set` over net-snmp; `set_kind` (widget → SET type, refuses read-only) |
| `http.rs` | std-only HTTP/1.1 server, query and flat-JSON body parsing |
| `mqtt.rs` | std-only MQTT 3.1.1 client |
| `bridge.rs` | poll → publish-on-change, `…/set` → `write::confirmed_write` → republish the read-back; `publish_api` |
| `write.rs` | THE write path: `collect_writables` / `find_writable` (the schema decides), `confirmed_write` (read → SET → read back → log, refused when the log cannot be opened), `PushLog` (JSON Lines, served as `{"entries":[…]}`) |
| `api.rs` | the 12-key `incoming/api` document (`build.contract_version` = `CONTRACT_VERSION`, `config.value.snmp.ui_path` / `api_path` from `ROUTER_PREFIX`; `presence.online_devices` from the last answered walk within `TRUST_WINDOW`); `incoming/api` / `outgoing/api_get` topics |
| `bin/switch-gui.rs` | config (argv → env → default), `local_path`, `route`, the `api_*` handlers |
| `bin/mib-schema.rs` | CLI: a MIB as outline, model or JSON schema |

## The API (bare or under `/plugins/snmp`)

| Route | Does |
|---|---|
| `GET /` | JSON note naming the routes and the softapp (no page) |
| `GET /api/schema` | the MIB-derived UI schema, built once at start |
| `GET /api/config` | default switch, RO community, MIB file name |
| `GET /api/health` | `{"ok":true}` |
| `GET /api/get?oid=&host=` | one scalar (SNMP GET, RO community) |
| `GET /api/walk?oid=&host=` | a subtree (GETNEXT) |
| `POST /api/set {oid,value,host}` | refuse an OID the schema does not make writable (a `widget`, if sent, is checked), add `.0` to a scalar (`scalar_instance`), then `confirmed_write`: read the old value, SET with the RW community, read back, append to the push log; returns `{ok,value,old_value,logged}` — 503 if the log cannot be opened, 502 if the switch refused |
| `GET /api/pushlog` | every write, `{"entries":[…]}` oldest first — OsApi `/pushlog`'s shape, plus `read_back`, `widget`, `via` (`http`/`bus`) |

## On the bus (with `MQTT_HOST` set; prefix `MQTT_PREFIX`, default `APK.audio/System/Protocols/snmp`)

| Topic | Retained | What |
|---|---|---|
| `{host}/{oid}` | yes | a parameter, published when it changed (every `POLL_SECS`) |
| `{host}/_describe` | yes | the switch description |
| `{host}/{oid}/set` | — | write request in |
| `{host}/{oid}/error` | no | a refused or failed write |
| `incoming/api` | yes | the plugin's 12-key self-description, with `build.contract_version` and `config.value.snmp.ui_path` (`/plugins/snmp/ui/`) / `api_path` (`/plugins/snmp/api/`); `GET /plugins` on the node lists it |
| `outgoing/api_get` | — | refresh press for `incoming/api` |

## Runtime

`Docker/Dockerfile` builds `switch-gui` in `rust:1.94-bookworm` and runs it on `debian:bookworm-slim`
with `snmp` installed and the TEG-240WS MIB at `/app/mib/`. `Docker/docker-compose.yml`: service
`snmp`, image `switch-gui:local`, container `Plugin-SNMP`, port 8140 on the compose network only,
profile `switches`, `x-apk-plugin: true`, named volume `snmp-state` at `/var/lib/apkaudio/snmp` holding
the push log (`PUSHLOG_FILE=/var/lib/apkaudio/snmp/pushlog.jsonl`) — `include:`d by `DISCOVERY.Engine/Docker/docker-compose.yml`.
DockTor reads its purpose and its one endpoint (`https://apk.local/plugins/snmp/api/`) from labels.

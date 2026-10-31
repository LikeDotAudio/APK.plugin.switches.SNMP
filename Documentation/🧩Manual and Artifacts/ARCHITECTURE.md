# PLUGIN.SNMP architecture

Crate `apkaudio-mib` 0.2.0 (`SRC/`), **a plugin on `apk-plugin-runner`** like every other: a member of
the `DISCOVERY.Engine/SRC` workspace (`members/PLUGIN.SNMP`), built into the shared plugin image
`apk-plugins:local`, binary `apk-snmp` (`apk_plugin_runner::main!(token = "snmp", run =
[run_bridge_agent, run_http_agent])`). Two agents in one process: the **SNMP → MQTT bridge** and the
live **SNMP gateway** + JSON **API**, both over the MIB → UI **switch engine** (`parse.rs`,
`schema.rs`, crate-free but for LIB.SNMP's `Oid`). The **only UI** is the `NETWORK.Switch` softapp
(`PODS/POD.THIN/Softapps/HARDWARE_AND_NETWORK/NETWORK.Switch/SWITCH`, MIB tab `js/tabs/mib.js`), which
reaches the API through Portal-Gateway at **`/plugins/snmp/api/`**.

← [Manual and Artifacts](INDEX.md) · [Repo README](../../README.md)

## Use

```sh
cd PODS/POD.THICK/DISCOVERY.Engine/SRC && cargo test -p apkaudio-mib    # 34 lib + 7 real MIB
cd PODS/POD.THICK/PLUGINS/PLUGIN.SNMP/SRC && cargo test                 # same, standalone (local [patch] from plugin_standalone.py)
cargo run --bin mib-schema -- tests/fixtures/TEG-240WS-MIB-v1.00.mib --outline
curl -s https://apk.local/plugins/snmp/api/schema | head
mosquitto_sub -t 'APK.audio/System/Protocols/snmp/#' -v
```

## Files (`SRC/src/`)

| File | Role |
|---|---|
| `lib.rs` | the model: `Mib`, `Object`, `Access` |
| `parse.rs` | `.mib` text → `Mib` |
| `schema.rs` | `Mib` → `UiSchema` (tabs, fields, grids; `schemaVersion` first) and the small `Json` writer; OIDs through LIB.SNMP's `apkaudio_snmp::Oid` (git `snmp-v0.2.0`, engine `[patch]` → `members/LIB.SNMP`; test `oids_follow_lib_snmp_s_grammar`) |
| `snmp.rs` | `Snmp::get` / `walk` / `set` over net-snmp; `set_kind` (widget → SET type, refuses read-only) |
| `http.rs` | std-only HTTP/1.1 server, query and flat-JSON body parsing |
| `settings.rs` | `[snmp]` in `config.ini` (or `APK_PLUGIN_CONFIG`) → `Settings`; communities from `SNMP_RO`/`SNMP_RW` only |
| `identity.rs` | who the switch IS: serial or base MAC from the standard MIBs → contract device id |
| `locate.rs` | WHERE it answers: `switch_mac`'s live address from discovery's device records (`switch_seen_on`), then the `switch_host` hint; believed only once the box there names that MAC |
| `bridge.rs` | `run_bridge_agent`: the runner's `Session`, walk → publish-on-change under `Device/<deviceId>/<oid>`, presence, agent state; no write topic |
| `gateway.rs` | `run_http_agent`: the JSON API routes |
| `write.rs` | THE write path: `collect_writables` / `find_writable` (the schema decides), `confirmed_write` (read → SET → read back → log, refused when the log cannot be opened), `PushLog` |
| `self_test.rs` | module `snmp` self test (`outgoing/selftest_run`) |
| `bin/apk-snmp.rs` | the runner entry point |
| `bin/mib-schema.rs` | CLI: a MIB as outline, model or JSON schema |

## The API (bare or under `/plugins/snmp`)

| Route | Does |
|---|---|
| `GET /` | JSON note naming the routes and the softapp (no page) |
| `GET /api/schema` | the MIB-derived UI schema, built once at start |
| `GET /api/config` | default switch (where the bridge last verified `switch_mac`, else the hint) and MIB file name; never the community (a password) |
| `GET /api/health` | `{"ok":true}` |
| `GET /api/get?oid=&host=` | one scalar (SNMP GET, RO community) |
| `GET /api/walk?oid=&host=` | a subtree (GETNEXT) |
| `POST /api/set {oid,value,host}` | refuse an OID the schema does not make writable (a `widget`, if sent, is checked), add `.0` to a scalar (`scalar_instance`), then `confirmed_write`: read the old value, SET with the RW community, read back, append to the push log; returns `{ok,value,old_value,logged}` — 503 if the log cannot be opened, 502 if the switch refused |
| `GET /api/pushlog` | every write, `{"entries":[…]}` oldest first — OsApi `/pushlog`'s shape, plus `read_back`, `widget`, `via` (`http`; older lines may say `bus`) |

## On the bus

| Topic (`APK.audio/System/Protocols/snmp/…`) | Retained | What |
|---|---|---|
| `Device/<deviceId>/<oid>` | yes | a parameter, published when it changed (every `poll_s`); `<deviceId>` from serial/base MAC, never the address |
| `Device/<deviceId>/_describe` | yes | the switch description |
| `incoming/api`, `config`, `incoming/state` (+ will) | yes | the runner's — `build.contract_version` is `apkaudio_contracts::CONTRACT_VERSION`; `config.value.snmp.ui_path` is the NETWORK.Switch softapp page, `api_path` `/plugins/snmp/api/` |
| `Discovery/snmp/<deviceId>` | yes | presence, through the runner's tracker (`presence_protocols = snmp`) |

## Runtime

Built in `DISCOVERY.Engine/Docker/Dockerfile` (plugins stage: `snmp` installed, the TEG-240WS MIB at
`/opt/apk/mib/`). `Docker/docker-compose.yml`: service `snmp`, `extends: plugin-bridge`
(`DISCOVERY.Engine/Docker/plugin-base.yml`), container `Plugin-SNMP`, port 8140 on the compose
network only, profile `switches`, `x-apk-plugin: true`, shared volumes by `include:` of the engine's
`plugin-volumes.yml`, its own volume `snmp-state` at `/var/lib/apkaudio/snmp` (the push log).
DockTor reads its purpose and its one endpoint (`https://apk.local/plugins/snmp/api/`) from labels.

## Beside PLUGIN.TRENDNET — who owns what

| | PLUGIN.SNMP (`apkaudio-mib`) | PLUGIN.TRENDNET |
|---|---|---|
| Job | MIB-driven configuration engine for ANY switch: read **and write** (confirmed, logged) | read-only fixed-OID publisher of one switch's standard tables |
| Topics | `…/snmp/Device/<deviceId>/<oid>` (every MIB object, by OID) | `…/trendnet/Device/<deviceId>/{device,ports,vlans,state}` |
| UI | NETWORK.Switch MIB tab | none of its own |

Each owns its own protocol tree; neither writes the other's. Both key a switch by MAC/serial, so
the same box is the same device id family-wise. The shared piece is the OID grammar, LIB.SNMP's
`Oid`, which both crates import (`snmp-v0.2.0`).

# PLUGIN.SNMP contracts

← [Standards and Protocols](INDEX.md) · [Wiki home](../README.md) · [Repo README](../../README.md)

Every contract that this code keeps. The paths are under `SRC/`.

## HTTP routes (port 8140, compose network only)

Each route also answers under `/plugins/snmp`.

| Route | Does | Kept by |
|---|---|---|
| `GET /`, `GET /api` | names the routes | `SRC/src/gateway.rs:125` |
| `GET /api/schema` | the UI schema | `SRC/src/gateway.rs:129` |
| `GET /api/config` | switch and MIB name, never a community | `SRC/src/gateway.rs:130` |
| `GET /api/health` | `{"ok":true}` | `SRC/src/gateway.rs:148` |
| `GET /api/get?oid=&host=` | one scalar | `SRC/src/gateway.rs:149` |
| `GET /api/walk?oid=&host=` | a subtree | `SRC/src/gateway.rs:150` |
| `POST /api/set {oid,value,host}` | the only write | `SRC/src/gateway.rs:151`, `SRC/src/write.rs:151` |
| `GET /api/pushlog` | `{"entries":[…]}` | `SRC/src/gateway.rs:152` |

## Write rules

The OID must be writable in the schema (`SRC/src/write.rs:74`). The plugin adds `.0` to a scalar (`SRC/src/gateway.rs:240`). It reads the old value, writes, reads back and records one JSON line: `timestamp`, `switch_id`, `switch_host`, `endpoint`, `old_value`, `new_value`, `result`, `read_back`, `widget`, `via`.

## MQTT topics (under `APK.audio/System/Protocols/snmp/`)

| Topic | Direction | Retained | Payload | Kept by |
|---|---|---|---|---|
| `Device/<deviceId>/<oid>` | publish | yes, on change | one value | `SRC/src/bridge.rs:67`, `:249` |
| `Device/<deviceId>/_describe`, `/port_count` | publish | yes | description, port count | `SRC/src/bridge.rs:53` |
| `switch_seen_on`, shipped `APK.audio/System/Protocols/+/Device/+` (an absolute filter) | subscribe | | device records whose `mac` is `switch_mac`, `status` `online`; `ip` gives the address | `SRC/src/bridge.rs:178`, `SRC/config.ini` |

The bridge subscribes to no command topic.

## Configuration (`config.ini`, `[snmp]`)

`switch_mac`, `switch_seen_on`, `switch_host`, `mib_file`, `port_table`, `poll_s` 15, `snmp_timeout_s` 2, `snmp_retries` 1, `http_bind` `0.0.0.0:8140`, `pushlog`, `ui_path`, `api_path`, `presence_protocols`, `presence_inactive_after_s` 300. `APK_PLUGIN_CONFIG` replaces the file (`SRC/src/settings.rs:57`). Communities come from `SNMP_RO` and `SNMP_RW`, default `public` and `private` (`SRC/src/settings.rs:68-72`). The compose file fills them from `APK_SNMP_RO` and `APK_SNMP_RW`. The push log is on the volume `snmp-state` (`/var/lib/apkaudio/snmp`, `Docker/docker-compose.yml`).

## Command line

`mib-schema <file.mib> [--outline|--model|--json]` (`src/bin/mib-schema.rs`). `apk-snmp` runs the bridge and the gateway.

## Library

`apkaudio-mib`: `parse::parse`, `schema::build`, `UiSchema::to_json`, `snmp::Snmp`, `http`. Standards: SMIv1 and SMIv2 MIB text, SNMP v2c.

## Shared runner contracts

The binary is built on `apk-plugin-runner` (the `APK.plugin.SDK` repository). The runner keeps these contracts for this module. The file paths are those of the monorepo engine tree.

| Contract | Value | Kept by |
|---|---|---|
| Broker | `MQTT_HOST`, `MQTT_PORT`, `APK_MQTT_USERNAME`, `APK_MQTT_PASSWORD` | `DISCOVERY.Engine/SRC/RUNNER/src/lib.rs:338`, `DISCOVERY.Engine/SRC/RUNNER/src/session.rs:27` |
| Config, retained | `APK.audio/System/Protocols/snmp/config` (`config.ini` as JSON), `/status` = `online`, `/host` on a broker that the bench owns | `DISCOVERY.Engine/SRC/RUNNER/src/wire.rs:181` |
| Last will, retained | `APK.audio/System/Protocols/snmp/incoming/state` = `unavailable` | `DISCOVERY.Engine/SRC/RUNNER/src/wire.rs:36` |
| Tick | `APK.audio/System/Protocols/snmp/incoming/telemetry` with `uptime_s`, `pid`, `last_tick_age_s` | `DISCOVERY.Engine/SRC/RUNNER/src/wire.rs:68` |
| API description, retained | `APK.audio/System/Protocols/snmp/incoming/api`; `APK.audio/System/Protocols/snmp/outgoing/api_get` asks for it again | `DISCOVERY.Engine/SRC/RUNNER/src/api.rs:5` |
| Self test | `APK.audio/System/Protocols/snmp/outgoing/selftest` and `/outgoing/selftest_run`; the result comes back in `incoming/` | `DISCOVERY.Engine/SRC/RUNNER/src/wire.rs:337` |
| Config override | `APK_PLUGIN_CONFIG` = a `config.ini` file that replaces the compiled-in one | `DISCOVERY.Engine/SRC/RUNNER/src/group.rs:34` |
| Watchdog and stop | `APK_PLUGIN_STALL_SECS` (default 120), `APK_PLUGIN_DRAIN_SECS` (default 8), `APK_POD` | `DISCOVERY.Engine/SRC/RUNNER/src/lib.rs:370` |
| Command line | no argument runs the agent; `--help` and `--version` print and exit | `DISCOVERY.Engine/SRC/RUNNER/src/lib.rs:365` |
| Disable | `enabled = false`: the process idles and reports "disabled in config" | `DISCOVERY.Engine/SRC/RUNNER/src/lib.rs:434` |
| Loopback telemetry | `GET /status` and `GET /telemetry` on `127.0.0.1:8215`; `APK_TELEMETRY_PORT` moves it, `0` turns it off | `agent.toml` `[telemetry]`, `DISCOVERY.Engine/SRC/RUNNER/src/loopback.rs:53` |
| Presence, retained | `APK.audio/Discovery/…/{deviceId}`: the status of each device | `DISCOVERY.Engine/SRC/RUNNER/src/presence/mod.rs:3` |

## HTTP answers

All under `SRC/src/`. There is no authentication on any route. Replies carry `Cache-Control: no-store` and `Connection: close`.

| Route | Reply | Errors | Kept by |
|---|---|---|---|
| `/api/config` | `{host, mib}` (`mib` is the file name) | | `gateway.rs:130` |
| `/api/get` | `{value}` | 400 `{error}` without `oid`; 502 | `gateway.rs:174` |
| `/api/walk` | `[{oid, value}]` | 400; 502 | `gateway.rs:185` |
| `POST /api/set` | body `{oid, value, host?, widget?}` as flat JSON; reply `{ok, value, old_value, logged}` | 400 (missing field, read-only widget, OID not writable); 503 when the push log cannot open; 502 | `gateway.rs:207` |
| any other | | `GET` 404, other methods 405 | `gateway.rs:153` |

The `?host=` query or `host` field overrides the found switch address (`gateway.rs:161`).

## UI schema (`GET /api/schema`, `mib-schema --json`)

`{schemaVersion: 1, module, rootName, rootOid, sections[]}`. A section has `id`, `title`, `oid`, `fields[]`, `grids[]`; a grid has `name`, `oid`, `title`, `help`, `columns[]`. A field has `name`, `oid`, `label`, `widget`, `access`, `writable`, and when present `options[{label, value}]`, `index`, `default`, `help` (`SRC/src/schema.rs:639`). Widgets: `text`, `text-ro`, `number`, `number-ro`, `select`, `badge`, `toggle`, `ip`, `mac`, `counter`, `portlist`, `raw` (`SRC/src/schema.rs:45`).

`_describe` payload: `plugin`, `deviceId`, `module`, `address`, `rootOid`, `writable`, `readTopic`, `portTable` (`SRC/src/bridge.rs:86`).

## SNMP side

| Item | Contract | Kept by |
|---|---|---|
| Tools | `snmpget`, `snmpwalk`, `snmpset` with `-v2c -c <community> -t <s> -r <n>`; the community is an argument of the child process | `SRC/src/snmp.rs:49` |
| Set type letters | `number`, `select`, `toggle` = `i`; `text` = `s`; `ip` = `a`; `portlist` = `x` | `SRC/src/snmp.rs:127` |
| Identity OIDs | `1.3.6.1.2.1.1.1.0`, `…1.5.0`, `1.3.6.1.2.1.47.1.1.1.1.11.1`, `1.3.6.1.2.1.17.1.1.0`, `1.3.6.1.2.1.2.2.1.6` | `SRC/src/identity.rs:28` |
| Presence | protocol `snmp`, class `Network Switch`; a switch with no serial and no base MAC is not published | `SRC/src/identity.rs:79` |

## Configuration rules

`poll_s` and `snmp_timeout_s` must be above 0; `http_bind` must be `address:port`; `switch_seen_on` must start with `APK.audio/` and have no `#`; `ui_path` must be an absolute path and `api_path` must be under `/plugins/snmp/`; `port_table` may be empty (`SRC/src/settings.rs:105`). `raise` is read by the runner.

## Container and build

| Item | Contract | Kept by |
|---|---|---|
| Compose | project `apk-audio`, service `snmp`, container `Plugin-SNMP`, profile `switches`, extends `plugin-bridge`, command `apk-snmp` | `Docker/docker-compose.yml` |
| Labels | `audio.apk.raise` = `compose`, `audio.apk.serves`, `audio.apk.purpose` (`.what`, `.why`), `audio.apk.endpoint.1`, `apk.audio.role` = `switch-console` | `Docker/docker-compose.yml` |
| Environment | `SNMP_RO`, `SNMP_RW` | `Docker/docker-compose.yml` |
| Volume | `snmp-state` | `Docker/docker-compose.yml` |
| CI | reusable workflow `APK.plugin.SDK/.github/workflows/plugin-ci.yml@sdk-v2.5` | `.github/workflows/ci.yml` |

## Self-test checks

Names in the report, kept by `SRC/src/self_test.rs`: `landing_spots_build`, `config_section_still_names_this_module`, `the_compiled_in_config_parses`, `device_topics_build`. The exported entry is `self_test_json(depth_word)`.

## Log lines and problem records (shared runner)

| Topic | Retained | Content | Kept by (engine tree) |
|---|---|---|---|
| `APK.audio/System/Log/snmp/{level}` | no | contract `LogLine` | `DISCOVERY.Engine/SRC/RUNNER/src/report.rs:5`, `:273` |
| `APK.audio/System/Problems/snmp/{key}` | yes, cleared when the fault ends | contract `ProblemRecord` | `DISCOVERY.Engine/SRC/RUNNER/src/report.rs:177`, `:185` |

## Names in the source that are not contracts

The source holds these names. Each one is not a contract, for the reason given.

| Name | File and line | Why |
|---|---|---|
| `APK.audio/System/Protocols/snmp/Device/snmp_00_1b_21_3a_4f_5e` | `SRC/src/bridge.rs:308` | test value in unit test code: instance of pattern `APK.audio/System/Protocols/<protocol>/Device/<device path>` |
| `APK.audio/System/Protocols/snmp/Device/snmp_00_1b_21_3a_4f_5e/1_3_6_1_4_1_28866_2_11_22_1_2_0` | `SRC/src/bridge.rs:312` | test value in unit test code: instance of pattern `APK.audio/System/Protocols/<protocol>/Device/<device path>` |
| `APK.audio/Discovery/ping/ping` | `SRC/src/locate.rs:120` | test value in unit test code: instance of pattern `APK.audio/Discovery/{protocol}/{deviceId}`; full value `APK.audio/Discovery/ping/ping:00:14:D1:1E:A0:5F` |

## Audit coverage

Line-by-line contract audit. Blank lines, punctuation-only lines, comment lines, Rust `use` lines and `#[cfg(test)]` modules were filtered out before reading; their contents are not audited.

Read: `Docker/docker-compose.yml`, `.github/workflows/ci.yml`, `SRC/Cargo.toml`, `agent.toml`, `config.ini`, `src/bin/apk-snmp.rs`, `bin/mib-schema.rs`, `bridge.rs`, `gateway.rs`, `http.rs`, `identity.rs`, `lib.rs`, `locate.rs`, `parse.rs`, `schema.rs`, `self_test.rs`, `settings.rs`, `snmp.rs`, `write.rs`, `tests/real_mib.rs`.

Not read: `README.md` and other `Documentation/` pages, lock files, pictures, binary and MIB fixtures, `.gitignore`.

The runner line references under `DISCOVERY.Engine/SRC/RUNNER/` belong to another repository. Only those lines and their neighbours were checked, not that whole source.

*Part of APK.audio. MIT Licence.*

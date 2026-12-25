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
| `Device/<deviceId>/<oid>` | publish | yes, on change | one value | `SRC/src/bridge.rs:102` |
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

## Names in the source that are not contracts

The source holds these names. Each one is not a contract, for the reason given.

| Name | File and line | Why |
|---|---|---|
| `APK.audio/System/Protocols/snmp/Device/snmp_00_1b_21_3a_4f_5e` | `SRC/src/bridge.rs:308` | test value in unit test code: instance of pattern `APK.audio/System/Protocols/<protocol>/Device/<device path>` |
| `APK.audio/System/Protocols/snmp/Device/snmp_00_1b_21_3a_4f_5e/1_3_6_1_4_1_28866_2_11_22_1_2_0` | `SRC/src/bridge.rs:312` | test value in unit test code: instance of pattern `APK.audio/System/Protocols/<protocol>/Device/<device path>` |
| `APK.audio/Discovery/ping/ping` | `SRC/src/locate.rs:120` | test value in unit test code: instance of pattern `APK.audio/Discovery/{protocol}/{deviceId}`; full value `APK.audio/Discovery/ping/ping:00:14:D1:1E:A0:5F` |

*Part of APK.audio. MIT Licence.*

# PLUGIN.SNMP delivery

← [Publishing](INDEX.md) · [Repo README](../../README.md)

## Built

In the shared plugin image `apk-plugins:local` by `PODS/POD.THICK/DISCOVERY.Engine/Docker/Dockerfile`
(target `plugins`; the crate is workspace member `members/PLUGIN.SNMP`, net-snmp and the TEG-240WS MIB
installed there). No Dockerfile or lockfile of its own any more.

The repo is `LikeDotAudio/APK.plugin.switches.SNMP` (private), a submodule of APK.audio at
`PODS/POD.THICK/PLUGINS/PLUGIN.SNMP`. Its history was carried over from the superproject under
every name the folder has had: `PODS/POD:THICK/LIBRARY/lib:MIB` (2026-09-25),
`PODS/POD:THICK/plugin/plugin:SNMP`, `PODS/POD:THICK/plugin/PLUGIN:SNMP`, and today's path.

## Tested

`cd PODS/POD.THICK/DISCOVERY.Engine/SRC && cargo test -p apkaudio-mib` — 38 lib + 7 real-MIB tests;
`cd SRC && cargo test` runs the same standalone through the local `[patch]` that
`.apk.scripts/plugin_standalone.py --apply` generates (measured 2026-10-31: 38 + 7 pass). CI:
`.github/workflows/ci.yml` calls the SDK's `plugin-ci.yml@sdk-v0.9`, the tag that carries the runner `session`
and `plugin-volumes.yml` a standalone CI run needs.

## Shipped

`x-apk-plugin: true`: `DISCOVERY.Engine/Docker/docker-compose.yml` includes it, and `Plugin-SNMP`
starts on nodes whose roles include `switches`. DockTor's
`PODS/POD.manager/MANAGER.Docktor/K8/up-stack.sh` rebuilds it. Live at
`https://apk.local/plugins/snmp/api/` through Portal-Gateway; documents land on the broker.

## Not automated

* No registry: the image is built on each node.
* No live-switch test; GET/WALK/SET against a real TEG-240WS was proven by hand.

## Delivered from the 2026-10-30 audit

PLUGIN.SNMP is the `snmp` plugin of the shared plugin image (`Plugin-SNMP`, profile `switches`) and the engine behind the NETWORK.Switch softapp's MIB tab. The move onto the runner was the peer SDK session's commit 03d4ed6; this batch finished and verified it.

- **On the runner + contracts (IMPROVEMENTS #1)** — 03d4ed6 dropped `mqtt.rs`, `api.rs` and `switch-gui`; this commit puts the bridge's last hand-built rumqttc block on `apk_plugin_runner::session::Session` (ConnAck flag kept via `spawn_drained_with`). The MIB engine (`parse.rs`, `schema.rs`) stays crate-free. Verified: `cargo test -p apkaudio-mib` 34 + 7 pass, standalone the same.
- **Switch target and communities out of compose/Dockerfile (#2)** — `switch_host`, `mib_file`, `poll_s`, … are `[snmp]` keys in `config.ini` (03d4ed6); the Dockerfile is gone; communities only from `SNMP_RO`/`SNMP_RW` (compose passes `APK_SNMP_RO/RW`, factory defaults). Identity is the switch's serial/base MAC (`identity.rs`). The address is now found from discovery by `switch_mac` (`locate.rs`, LOOSE-snmp-switch-by-mac); `switch_host` is only a fallback hint.
- **Cross-repo shape tests that silently returned (#3)** — gone with `api.rs` (03d4ed6): `incoming/api` is the runner's own document now, so there is no copy to compare; confirmed no `CARGO_MANIFEST_DIR` sibling read remains in `src/` or `tests/`.
- **Overlap with PLUGIN.TRENDNET (#4)** — settled and documented (ARCHITECTURE "Beside PLUGIN.TRENDNET"): this crate is the read+write MIB engine on `…/snmp/Device/…`, TRENDNET the read-only fixed-table publisher on `…/trendnet/Device/…`; TRENDNET's side records the same decision.
- **UI-schema version (#5)** — `UiSchema::to_json` leads with `schemaVersion` (`UI_SCHEMA_VERSION` = 1); test `the_ui_schema_carries_its_version`.
- **Handoff #14 ui_path** — `config.ini` `ui_path` is the NETWORK.Switch softapp page (`/APK:Softapps/HARDWARE_AND_NETWORK/NETWORK.Switch/SWITCH/index.html`), so Portal-Gateway's and Storage-Portal's `/plugins/snmp/ui/` redirect can be dropped (W07's side); `Settings` now requires only an absolute path for it (api_path stays under `/plugins/snmp/`).
- **Handoff #52 OID grammar** — `schema.rs`'s text OID tests (`is_child_of`, `best_section`, the product-root LCP, `oid_key`) are now arc-based with LIB.SNMP's rules — fixing a real mis-filing (`1.3.6.1.40` read as a child of `1.3.6.1.4`); test `oids_follow_lib_snmp_s_grammar` pins LIB.SNMP's vectors. Since 2026-10-31 the seams are `apkaudio_snmp::Oid` itself (below).
- **Handoff #69 CONTRACT_VERSION** — the hard-coded `"0.1.0"` went with `api.rs`; `build.contract_version` is the runner's `apkaudio_contracts::CONTRACT_VERSION` (0.2.0).
- **Compose volumes** — the copied `apk-audio-logs`/`mac-lookup-cache` block is replaced by `include:` of the engine's `plugin-volumes.yml`; `snmp-state` stays. `docker compose config` byte-identical. `extends: plugin-bridge` — Kept by design (house pattern).
- **CI pinned** — `plugin-ci.yml@sdk-v0.5` (now `@sdk-v0.7`, below).
- **SDK/contracts audit RP-01 … RP-17** (fix/sdk/P03-plugins-netdev.json), re-checked against HEAD:
  - **RP-01 not on the runner** — done in 03d4ed6 (`apk_plugin_runner::main!` in `bin/apk-snmp.rs`).
  - **RP-02 no SDK deps, detached [workspace]** — done in 03d4ed6 (runner + contracts at `sdk-v0.5`, no `[workspace]`).
  - **RP-03 hand-written MQTT client** — done in 03d4ed6 (rumqttc 0.24); now through the runner's `Session`.
  - **RP-04 no config.ini / self_test::MODULE** — done in 03d4ed6 (`config.ini [snmp]`, `self_test::MODULE = "snmp"`).
  - **RP-05 no self test** — done in 03d4ed6 (`src/self_test.rs`).
  - **RP-06 hand-written incoming/api** — done in 03d4ed6 (the runner publishes it).
  - **RP-07 hand-concatenated topics, MQTT_PREFIX** — done in 03d4ed6 (`topics::protocols` in `bridge.rs`; no prefix variable).
  - **RP-08 no credentials, fixed reconnect** — done: 03d4ed6 had credentials + `broker_backoff::drain`; now the runner's `Session` (creds, unique id, paced backoff).
  - **RP-09 no tick()** — done in 03d4ed6 (`apk_plugin_runner::tick()` in the bridge loop and the accept loop).
  - **RP-10 no last will** — done in 03d4ed6 (the runner's session carries the `incoming/state` will).
  - **RP-12 keyed by IP** — done in 03d4ed6 (`identity.rs`, `Device/<deviceId>`).
  - **RP-16 compose does not extend plugin-base.yml** — done in 03d4ed6 (`extends: plugin-bridge`).
  - **RP-17 not in the engine workspace** — done: the crate side here (no `[workspace]`), the engine half (`members/PLUGIN.SNMP`, Dockerfile net-snmp + MIB) by W02 in DISCOVERY.Engine 464b00d.
- **LIB.SNMP's `Oid` imported (#52, was waiting on the LIB.SNMP push)** — `apkaudio-snmp = { git = …APK.plugin.protocol.SNMP, tag = "snmp-v0.2.0" }`; `schema.rs`'s `oid`/`starts_with`/`is_child_of`/`oid_key` are `Oid::parse`/`starts_with`/`is_child_of`/`Ord`. The engine resolves it through W02's `[patch."…APK.plugin.protocol.SNMP"] apkaudio-snmp = { path = "members/LIB.SNMP" }`. Verified: `cargo test -p apkaudio-mib` 34 + 7 pass in the workspace and in a standalone clean copy that fetched the tag.
- **SDK pins at `sdk-v0.7`** — runner, contracts and `plugin-ci.yml` (the peer session's re-pin, carried in this commit).

## Delivered after the audit

- **`/api/config` no longer returns the read community** — the community is a password (`config.ini`, `settings.rs`: never on the bus or in a published file), yet `GET /api/config` answered it as `ro`, and Portal-Gateway exposes that route at `/plugins/snmp/api/config`. `SRC/src/gateway.rs` drops the field (nothing read it); test `the_config_answer_never_carries_the_community` (`fae07ec`). Measured 2026-10-31: `cd SRC && cargo test` 38 + 7 pass.
- **SDK `sdk-v0.9`** (PLAN-3432.01) — `SRC/Cargo.toml` takes the SDK at `tag = "sdk-v0.9"`; `.github/workflows/ci.yml` calls `plugin-ci.yml@sdk-v0.9`; LIB.SNMP at `snmp-v0.3.0` (each released on `sdk-v0.9`). Verified 2026-10-31: the tree alone (`git archive`, no `.cargo` patch) against GitHub, `cargo test --workspace --locked` in `SRC` — 45 pass; one `apkaudio-contracts` in the lock.

## Delivered 2026-11-11 – 2026-11-12

From this repository's own commits (the commit message is the record):

- pin sdk-v2.4 and the providers re-released on it (ROAD-3731: contracts 2.4.0 published) (`415ff6d`)
- ROAD-3731: error/warn prints go through apk_plugin_runner::elog! (8 lines) so they reach System/Log/<token>/<level> (`05f6a2b`)
- wiki: lanes, README and smoke result refreshed (wiki.py + smoke.py) (`1adc28c`)

## Releases
- **Released `2.0.0`, tag `v2.0.0`** (2026-11-01, ROAD-3452, the owner's V2) — on `sdk-v2.0` (contracts 2.0.0); every manifest says 2.0.0; GitHub release `v2.0.0`.

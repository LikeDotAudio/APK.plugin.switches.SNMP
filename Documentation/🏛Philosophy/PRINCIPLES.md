# Principles PLUGIN.SNMP keeps

Each rule is pointed at the code that keeps it; where the code bends one, it says so. Ecosystem
rules live in the root: [Doctrine](../../../../../../Documentation/%F0%9F%8F%9BPhilosophy/Doctrine/readme.Doctrine.md),
[Dockers](../../../../../../Documentation/%F0%9F%8F%9BPhilosophy/Dockers/readme.Dockers.md).

← [Philosophy](INDEX.md) · [Repo README](../../README.md)

| Principle | Kept by |
|---|---|
| **The MIB decides the UI; no vendor in code.** A `.mib` is parsed into a schema of tabs, fields and grids by a mechanical mapping; TEG-240WS is only the first fixture. | [`parse.rs`](../../SRC/src/parse.rs), [`schema.rs`](../../SRC/src/schema.rs); tests in [`tests/real_mib.rs`](../../SRC/tests/real_mib.rs). |
| **The plugin is the engine; `NETWORK.Switch` is the only UI.** No page is served; `GET /` answers a JSON note naming the routes and the softapp (PLAN-3416.01). | `route`, [`switch-gui.rs:148`](../../SRC/src/bin/switch-gui.rs). |
| **One gateway path.** Every route answers bare (`/api/…`) and under the router prefix (`/plugins/snmp/api/…`), so Portal-Gateway may proxy with or without stripping. | `local_path`, `switch-gui.rs:140`; test `router_prefix_is_stripped_and_bare_paths_pass`. |
| **A read-only object is never written.** The SCHEMA decides what is writable and its SET type — a caller's `widget` is checked, never trusted; the refusal happens before SNMP on `POST /api/set`, the only write path. | `collect_writables` / `find_writable` / `confirmed_write`, [`write.rs`](../../SRC/src/write.rs); `set_kind`, [`snmp.rs:113`](../../SRC/src/snmp.rs); `api_set`, [`switch-gui.rs`](../../SRC/src/bin/switch-gui.rs); test `only_writable_objects_are_collected`. |
| **No write without a record** (root doctrine *A frame may not write to hardware*). Every SET — `POST /api/set`, the only write path — is read before, read back after and appended to the push log with the same fields as OsApi's `log_push` (`timestamp`, `switch_id`, `switch_host`, `endpoint`, `old_value`, `new_value`, `result`), a failed one with its error; when the log cannot be opened the write is refused (503) before SNMP. `GET /api/pushlog` serves it as `{"entries":[…]}`. | `confirmed_write` / `PushLog`, [`write.rs`](../../SRC/src/write.rs); `PUSHLOG_FILE` on the `snmp-state` volume, [`docker-compose.yml`](../../Docker/docker-compose.yml); tests `a_failed_write_is_logged_and_a_refused_one_is_not`, `an_unwritable_log_refuses_the_write`. |
| **State, not heartbeat.** The bridge walks the subtree every `POLL_SECS` and publishes a parameter retained only when its value changed. | `connect_and_run`, `bridge.rs:86`. |
| **Every plugin describes itself.** The same twelve top-level keys of `incoming/api` the runner publishes, retained, refreshed on `outgoing/api_get`; fields that would need a runner (runner version, stall watchdog, health file) are honest `null`s. `build.contract_version` is the contracts crate's version, spelled (no dependency) and checked; `config.value.snmp.ui_path` / `api_path` name the gateway paths (`/plugins/snmp/ui/` → the NETWORK.Switch softapp, `/plugins/snmp/api/`), AES67's `config.value.aes67.ui_path` shape, so an app finds the UI from the API, never from a port. `presence.online_devices` counts the switch only while it answered a walk within `TRUST_WINDOW` (five minutes) — unreachable is dead, never a constant. | [`api.rs`](../../SRC/src/api.rs) `document`, `CONTRACT_VERSION`, `ui_path`, `api_path`; `publish_api`, `bridge.rs`; tests `the_document_keeps_the_runners_keys` (against the runner's `api.rs`) and `the_contract_version_is_the_contracts_crates` (against `contracts/rust/Cargo.toml`) when the monorepo is around it; `online_only_while_the_switch_answered_within_the_window`. |
| **No secret on the bus.** The RW community is never part of a published document. | test `build_names_this_crate_and_no_secret_is_published`, `api.rs`. |
| **Zero dependencies; own workspace, own lockfile.** No crates.io fetch, std-only HTTP and MQTT 3.1.1, so it builds and tests offline and never skews the discovery workspace's `Cargo.lock`. | `[workspace]` in [`SRC/Cargo.toml`](../../SRC/Cargo.toml); [`http.rs`](../../SRC/src/http.rs), [`mqtt.rs`](../../SRC/src/mqtt.rs). |
| **One process, many switches.** `?host=` or a `host` field overrides the default switch per request. | `target`, `switch-gui.rs:185`. |

## Where the code bends a rule

* **No external binary** is not kept yet: `snmp.rs` shells out to net-snmp's `snmpget` /
  `snmpwalk` / `snmpset` (`snmp.rs:61,75,97`), so the image installs `snmp`. Native BER is on the
  README's roadmap.
* **Tunables in config.ini** is bent: configuration is argv → environment → compiled default
  (`Config::load`, `switch-gui.rs:294`), and the compose file pins the first switch's address
  (`SWITCH_HOST: 44.44.44.155`) and MIB.
* **A frame may not write to hardware** is kept: the bus bridge subscribes to nothing but
  `outgoing/api_get` (`bridge.rs`), so no topic is a write path; the bus `…/set` was removed by
  owner decision 2026-10-30 (LOOSE-snmp-bus-set). The one write, `POST /api/set`, is confirmed
  by the softapp's `confirm()` (`mibSet`, `js/tabs/mib.js`), which the server cannot itself verify.
* The walk uses GETNEXT, not GETBULK — slower on a big subtree, said in `snmp.rs`.

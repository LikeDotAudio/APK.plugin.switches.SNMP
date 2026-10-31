# Principles PLUGIN.SNMP keeps

Each rule is pointed at the code that keeps it; where the code bends one, it says so. Ecosystem
rules live in the root: [Doctrine](../../../../../../Documentation/%F0%9F%8F%9BPhilosophy/Doctrine/readme.Doctrine.md),
[Dockers](../../../../../../Documentation/%F0%9F%8F%9BPhilosophy/Dockers/readme.Dockers.md).

← [Philosophy](INDEX.md) · [Repo README](../../README.md)

| Principle | Kept by |
|---|---|
| **The MIB decides the UI; no vendor in code.** A `.mib` is parsed into a schema of tabs, fields and grids by a mechanical mapping; TEG-240WS is only the first fixture. | [`parse.rs`](../../SRC/src/parse.rs), [`schema.rs`](../../SRC/src/schema.rs); tests in [`tests/real_mib.rs`](../../SRC/tests/real_mib.rs). |
| **OIDs are arcs, not text.** Prefix, child and order are LIB.SNMP's `apkaudio_snmp::Oid` (`snmp-v0.2.0`) — a text prefix took `1.3.6.1.40` for a child of `1.3.6.1.4`. | `oid` / `starts_with` / `is_child_of` / `oid_key` seams, `schema.rs`; test `oids_follow_lib_snmp_s_grammar`. |
| **The schema says its shape.** `UiSchema::to_json` leads with `schemaVersion` (`UI_SCHEMA_VERSION`) because NETWORK.Switch renders it from another repo. | `schema.rs`; test `the_ui_schema_carries_its_version`. |
| **The plugin is the engine; `NETWORK.Switch` is the only UI.** No page is served; `config.value.snmp.ui_path` is the softapp's own page, so an app opens it without a gateway redirect (PLAN-3416.01). | [`gateway.rs`](../../SRC/src/gateway.rs) header; `ui_path` in [`config.ini`](../../SRC/config.ini), validated by `Settings::from_ini`. |
| **One gateway path.** Every route answers bare (`/api/…`) and under the router prefix (`/plugins/snmp/api/…`). | `gateway.rs`; test `router_prefix_is_stripped_and_bare_paths_pass`. |
| **A read-only object is never written.** The SCHEMA decides what is writable and its SET type; the refusal happens before SNMP on `POST /api/set`, the only write path. Read+write is this plugin's reason to exist (the MIB-driven switch UI) and is kept. | `collect_writables` / `find_writable` / `confirmed_write`, [`write.rs`](../../SRC/src/write.rs); `set_kind`, [`snmp.rs`](../../SRC/src/snmp.rs); test `only_writable_objects_are_collected`. |
| **No write without a record** (root doctrine *A frame may not write to hardware*). Every SET is read before, read back after and appended to the push log; when the log cannot be opened the write is refused (503) before SNMP. | `confirmed_write` / `PushLog`, `write.rs`; `pushlog` in `config.ini` on the `snmp-state` volume; tests `a_failed_write_is_logged_and_a_refused_one_is_not`, `an_unwritable_log_refuses_the_write`. |
| **State, not heartbeat.** The bridge walks the subtree every `poll_s` and publishes a parameter retained only when its value changed. | `run_bridge_agent`, [`bridge.rs`](../../SRC/src/bridge.rs). |
| **Identity is the switch, never its address.** The tree is `Device/<deviceId>/…`, the device id from a usable serial else the base MAC (contract D2); a switch naming neither gets no tree and says why. | [`identity.rs`](../../SRC/src/identity.rs); test `every_topic_is_the_protocols_family_under_the_switch_not_its_address`. |
| **The runner owns the bus plumbing.** One `Session` (credentials, unique client id, house backoff); `incoming/api`, `config`, the `incoming/state` will, the self-test door and the stall watchdog are the runner's — nothing here re-builds them, so `build.contract_version` is the contracts crate's own constant. | `bridge.rs`, `bin/apk-snmp.rs`, [`self_test.rs`](../../SRC/src/self_test.rs). |
| **Tunables in `config.ini`; secrets in the environment.** Switch address, MIB, poll, timeouts, bind, push log and paths are `[snmp]` keys (override the file with `APK_PLUGIN_CONFIG`); the communities come only from `SNMP_RO`/`SNMP_RW` and never appear in a published document. | [`settings.rs`](../../SRC/src/settings.rs); tests `a_missing_or_wrong_tunable_is_named_not_guessed`, `no_community_is_in_the_published_file`. |
| **One process, many switches.** `?host=` or a `host` field overrides the default switch per request. | `gateway.rs`. |
| **One base service, one volume declaration.** The compose `extends:` of `DISCOVERY.Engine/Docker/plugin-base.yml` is the house plugin pattern (kept by design); shared volumes by `include:` of the engine's `plugin-volumes.yml`; only `snmp-state` is declared here. | [`Docker/docker-compose.yml`](../../Docker/docker-compose.yml). |

## Where the code bends a rule

* **No external binary** is not kept yet: `snmp.rs` shells out to net-snmp's `snmpget` /
  `snmpwalk` / `snmpset`, so the plugin image installs `snmp`.
* **Identity is serial/MAC, never IP** is kept for the address too (LOOSE-snmp-switch-by-mac): the
  switch is named by its base MAC (`switch_mac` in `config.ini`); `locate.rs` reads where it answers
  from discovery's device records (`switch_seen_on`, dropped after `presence_inactive_after_s`
  unrepeated), with `switch_host` only a fallback hint. No address is believed until the box there
  names that MAC itself. Picking among several switches is still the README's multi-switch item.
* **A frame may not write to hardware** is kept: the bridge subscribes to no command (only to
  discovery's device records, to find the address); the one write,
  `POST /api/set`, is confirmed by the softapp's `confirm()` (`mibSet`), which the server cannot itself verify.
* The walk uses GETNEXT, not GETBULK — slower on a big subtree, said in `snmp.rs`.

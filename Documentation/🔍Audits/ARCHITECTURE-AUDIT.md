# 🔍 Architecture audit — PLUGIN.SNMP (2026-10-30)

Audited against the APK.audio multi-repo architecture standard: coupling, boundaries, duplication, contracts.
← [Audits](INDEX.md) · Improvements: [🛣Roadmap/IMPROVEMENTS.md](../%F0%9F%9B%A3Roadmap/IMPROVEMENTS.md)

## Bounded context
The vendor-neutral MIB → UI-schema engine and live SNMP gateway for switches: parse a `.mib`, emit tabs/fields/grids, proxy GET/WALK/SET to the switch as a JSON API on 8140 (fronted by Portal-Gateway at `/plugins/snmp/`), and publish polled values on the bus. Rust crate `apkaudio-mib` 0.2.0 on `apk-plugin-runner` (DISCOVERY.Engine member), bins `apk-snmp` and `mib-schema`. Audited 2026-10-30 against the pre-runner tree (`switch-gui`, `mqtt.rs`, `api.rs`, own Dockerfile); re-checked against 03d4ed6 and this batch's commit — the scorecard and findings below are the current state.

## Context map
| Talks to | How (topic / endpoint / file / import) | Relationship |
|---|---|---|
| Switch (TEG-240WS first) | `snmpget`/`snmpwalk`/`snmpset` subprocesses (`src/snmp.rs`); MIB file `mib_file` in `config.ini` | Anti-Corruption Layer (`snmp.rs` + `parse.rs`/`schema.rs`) |
| NETWORK.Switch softapp (MIB tab) | HTTP `/plugins/snmp/api/…` same-origin via Traffic-Router / Portal-Gateway | Customer–Supplier (this repo supplies the API; the softapp is the only UI) |
| Portal-Gateway | proxies `snmp:8140` on `apk-audio_default`; `ui_path` names the softapp page directly (no redirect needed) | Customer–Supplier |
| MQTT bus | the runner's `Session`; retained `…/snmp/Device/<deviceId>/<oid>` and `/_describe` via `topics::protocols`; `incoming/api`/`config`/will are the runner's | Published Language |
| apk-plugin-runner / contracts | git deps at `sdk-v0.5` (engine `[patch]` in the monorepo) | Conformist (versioned) |
| PLUGIN.TRENDNET | sibling read-only fixed-table publisher on its own `…/trendnet/` tree | Separate Ways (roles decided, ARCHITECTURE) |

## Scorecard
| Category | Score (0–3) | Finding |
|---|---|---|
| Coupling & Cohesion | 3 | Built in the shared plugin image as an engine member; compose `extends: plugin-bridge` + `plugin-volumes.yml` include (house pattern); no test reads a sibling repo; the switch target is a `config.ini` tunable. |
| Boundary Integrity | 3 | SNMP behind `snmp.rs`; MIB knowledge only in the `.mib`; the bus keyed by serial/base MAC; the RW community never published. |
| Duplication Control | 2 | MQTT client, `incoming/api`, will, self-test and backoff are the runner's; the HTTP server and JSON writer stay local (the engine is crate-free); the OID grammar is a vector-pinned copy of LIB.SNMP's until LIB.SNMP is published. |
| Testing & Contracts | 3 | 34 lib + 7 real-MIB tests incl. topic-contract, identity, OID-grammar vectors and the schema version; nothing returns early. |
| Change management | 2 | Crate 0.2.0, SDK by tag, CI `@sdk-v0.5`, `schemaVersion` on the UI schema; no release tags (owner). |
Score key: 3 meets the standard · 2 minor gaps · 1 significant gaps · 0 absent / violated.

## Findings
1. **Good — device knowledge is data.** README § "The mapping" and `SRC/Cargo.toml` header: "NOTHING HERE NAMES TRENDNET"; the `.mib` drives every tab/field.
2. **Good — vendor CLI behind one adapter.** `src/snmp.rs` wraps net-snmp with GETNEXT walk chosen deliberately.
3. **Good — single write path.** `f0da853`: the bus `…/set` write was removed; `POST /api/set` is the only write, confirmed and logged.
4. **Open — OID grammar still a local copy.** `schema.rs` follows LIB.SNMP's `Oid` rules arc by arc (vectors in `oids_follow_lib_snmp_s_grammar`); importing `apkaudio_snmp::Oid` waits on foundation W03 LIB.SNMP push (this crate takes nothing by path).
5. **Open — engine membership is W02's half.** `members/PLUGIN.SNMP` and the Dockerfile's net-snmp/MIB lines are in DISCOVERY.Engine's working tree, being landed by W02.

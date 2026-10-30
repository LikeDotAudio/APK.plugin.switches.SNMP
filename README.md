# PLUGIN.SNMP — `apkaudio-mib`

The SNMP switch plugin: the MIB engine, the live SNMP gateway, the API and the
container. It turns a switch's **SNMP MIB** into the **UI schema that configures
it**, and reads and writes the switch over SNMP.

**The plugin is the engine; `NETWORK.Switch` is the only UI.** This plugin
serves no page. The one switch UI is the softapp
`PODS/POD.THIN/Softapps/HARDWARE_AND_NETWORK/NETWORK.Switch/SWITCH` (its **MIB
(SNMP)** tab, `js/tabs/mib.js`), which calls this API same-origin at
`/plugins/snmp/` through the Traffic-Router. Owner decision 2026-10-30,
PLAN-3416.01; the old `SRC/web/` page is deleted.

> Sibling, not the same thing: `PLUGIN.TRENDNET` (`trendnet-agent`) is the
> headless SNMP→MQTT publisher for one vendor's switch; THIS plugin is the
> vendor-neutral, MIB-driven configuration engine. The plugin dir is named for the
> protocol (SNMP), not a vendor, because any switch with a MIB plugs in here. The MIB is the
single source of truth: feed this crate a `.mib` file and it produces a
device-agnostic UI schema — tabs, fields and editable grids — that a front-end
renders without ever knowing SNMP or which vendor built the box.

Point it at another switch's MIB and you get that switch's UI. Nothing in the
code names a vendor; TEG-240WS is only the first fixture.

|  |  |
|---|---|
| **Crate** | `apkaudio-mib` (zero dependencies, own workspace) |
| **Library** | `parse::parse(src) -> Mib`, `schema::build(&Mib) -> UiSchema`, `UiSchema::to_json()`, `snmp::Snmp`, `http` |
| **Binaries** | `mib-schema <file.mib> [--outline\|--model\|--json]` · `switch-gui --mib <f> --host <ip>` |
| **Tests** | 22 lib unit + 1 `switch-gui` + 7 against the real `tests/fixtures/TEG-240WS-MIB-v1.00.mib` (30 total, `cargo test --manifest-path SRC/Cargo.toml`) |
| **Proven live** | GET / WALK / SET against TEG-240WS at 44.44.44.155 |

## The mapping (mechanical, so it generalises)

| MIB fact | UI result |
|---|---|
| OID group (`companyIgsGroup`) | a section / tab |
| scalar, `read-only` | display field (`number-ro` / `text-ro` / `badge`) |
| scalar, `read-write` | editable field (`number` / `text` / `select`) |
| `INTEGER { enabled(1), disabled(2) }`, RW | `toggle` |
| `INTEGER { … }` (many), RW | `select` with options |
| `INTEGER { … }`, RO | `badge` (shows the label) |
| `SEQUENCE OF …` (a table) | an editable `grid` |
| a table's `INDEX` column | a read-only key column |
| `IpAddress` / `PhysAddress` / `PortList` | `ip` / `mac` / `portlist` |
| `DESCRIPTION` | the field's help text |

## Try it

```sh
cargo run --bin mib-schema -- tests/fixtures/TEG-240WS-MIB-v1.00.mib --outline
# TEG-240WS-C1-MIB — root teg-240wsc1 (1.3.6.1.4.1.28866.2.11)
#   Config             13 field(s), 2 grid(s)
#   IGMP Snooping      15 field(s), 3 grid(s)
#   802.1X             11 field(s), 1 grid(s)
#   …
cargo run --bin mib-schema -- tests/fixtures/TEG-240WS-MIB-v1.00.mib   # full JSON schema
```

## The gateway + API — `switch-gui`

The `switch-gui` binary is the engine in one process: it parses a MIB into the
schema and proxies live SNMP to the switch as a JSON API. It serves no page
(the name is historical; the image is still `switch-gui:local`).

```sh
switch-gui --mib tests/fixtures/TEG-240WS-MIB-v1.00.mib --host 44.44.44.155
#   → API on http://0.0.0.0:8140/api/…  (the UI is the NETWORK.Switch softapp)
```

Every route answers both bare (`/api/schema`) and under the router prefix
(`/plugins/snmp/api/schema`), so the Traffic-Router may proxy with or without
stripping `/plugins/snmp` (`local_path()` in `src/bin/switch-gui.rs`).

Config is argv → env → default: `--mib`/`MIB_FILE`, `--host`/`SWITCH_HOST`,
`--ro`/`SNMP_RO` (default `public`), `--rw`/`SNMP_RW` (default `private`),
`--bind`/`BIND` (default `0.0.0.0:8140`), `--pushlog`/`PUSHLOG_FILE` (default
`/var/lib/apkaudio/snmp/pushlog.jsonl`, on the `snmp-state` volume in the container). Endpoints:

| route | does |
|---|---|
| `GET /` | a JSON note naming the routes and the UI (no page) |
| `GET /api/schema` | the MIB-derived UI schema |
| `GET /api/config` | the default switch, RO community and MIB file name |
| `GET /api/health` | `{"ok":true}` |
| `GET /api/get?oid=&host=` | one scalar (SNMP GET, RO community) |
| `GET /api/walk?oid=&host=` | a subtree (SNMP GETNEXT — not GETBULK; see `snmp.rs`) |
| `POST /api/set {oid,value,host}` | write one object — confirmed and logged (below) |
| `GET /api/pushlog` | every write, `{"entries":[…]}` — the push log |

An OID the schema does not make writable is refused before it ever reaches the
switch (a `widget` in the body is checked, never trusted); a request may
target a different switch with `?host=`, so one server fronts many switches.

## Every write is confirmed and logged

The root doctrine *A frame may not write to hardware* says a write that reaches
a switch without reaching the push log is a change to hardware with no record of
who made it. So `POST /api/set` and the bus `…/set` share one path,
`write::confirmed_write` (`src/write.rs`): read the value (`old_value`), SET it,
read it back, and append one line to the push log — the same fields as OsApi's
`netgear_switches.log_push()` (`timestamp`, `switch_id`, `switch_host`,
`endpoint`, `old_value`, `new_value`, `result`) plus `read_back`, `widget` and
`via` (`http`/`bus`). A failed SET is logged with its error. If the log cannot be
opened the write is refused with 503 before any SNMP leaves. The page half —
the diff and the "are you sure" — is the softapp's `mibSet` confirm.

## The bus bridge (MQTT ↔ SNMP)

Set `MQTT_HOST` and the plugin also becomes a bus citizen — two directions, one
switch:

- **Broadcast** — every `POLL_SECS` the whole device subtree is walked and each
  parameter is published RETAINED at `APK.audio/System/Protocols/snmp/{host}/{oid}`,
  but only when its value CHANGED (state, not a heartbeat). A `_describe` doc
  sits at `…/{host}/_describe`.
- **Apply** — a message on `…/{host}/{oid}/set` is a write request: the plugin
  looks the OID up in the MIB-derived schema for its type, does the same
  confirmed, logged write as the HTTP API (`via: bus` in the push log) and
  republishes the switch's read-back on the read topic, so the change lands on
  the switch AND on the bus. A write to a read-only object is refused (an error
  on `…/{oid}/error`) before it touches the switch.
- **Self-description** — `APK.audio/System/Protocols/snmp/incoming/api`,
  retained: the same twelve keys every plugin publishes (`src/api.rs`), with
  `build.contract_version` (the contracts crate's version, spelled and checked
  by a test) and the gateway paths at `config.value.snmp.ui_path`
  (`/plugins/snmp/ui/`, redirected to the NETWORK.Switch softapp) and
  `config.value.snmp.api_path` (`/plugins/snmp/api/`) — AES67's shape, so an app
  finds the UI from `GET /plugins`, never from a port. `presence.online_devices`
  is measured: 1 only while the switch answered a walk in the last five minutes
  (`TRUST_WINDOW`), else 0 — the document is republished when it flips.
  `build.image_rev` is the compose's `APK_IMAGE_REV` (`unstamped` by default).

Proven live: publishing `261` to the IGMP purge-interval `…/set` changed the
switch from `260` to `261` (confirmed by direct SNMP) and republished it. Config:
`MQTT_HOST` / `MQTT_PORT` / `MQTT_PREFIX` / `POLL_SECS` (or `--mqtt` / `--mqtt-port`
/ `--prefix` / `--poll`). The MQTT client is a minimal std-only 3.1.1 client
(`src/mqtt.rs`), keeping the zero-dependency, offline-build promise.

## How a request flows

1. The softapp's MIB tab calls `${SNMP_BASE}api/…` (default `/plugins/snmp/`).
2. The Traffic-Router (Caddy) proxies `/plugins/snmp/api/*` to `snmp:8140` with the prefix kept.
3. `http::serve` parses the request; `route()` strips the router prefix
   (`local_path()`) and dispatches.
4. `api/schema` returns the schema built once at start (`parse::parse` →
   `schema::build`). `api/get` / `api/walk` drive `snmp.rs` with the RO
   community. `api/set` refuses an OID the schema does not make
   writable (`write::find_writable`), adds `.0` to a scalar's object OID
   (`scalar_instance`) and hands it to `write::confirmed_write`, which reads,
   SETs with the RW community, reads back and appends to the push log.
5. Separately, with `MQTT_HOST` set, `bridge.rs` polls the subtree and publishes
   changes to the bus and applies `…/set` messages (below).

## The rules it keeps

- No page and no vendor knowledge in code; the MIB decides the UI.
- A read-only object is never written; the refusal happens before SNMP.
- No write without a record: every SET is in the push log, or it is refused.
- One process fronts many switches: `?host=` / a `host` field overrides the
  default per request.
- Zero dependencies; builds and tests offline.

## DockTor

DockTor names no plugin of its own (PLAN-3409.01). This container's purpose and
its one endpoint row — the engine API through Portal-Gateway at
`https://apk.local/plugins/snmp/api/` — are labels on the service in
`Docker/docker-compose.yml` (`audio.apk.purpose*`, `audio.apk.endpoint.1`),
which `K8/purpose.sh` and `K8/endpoints.sh` read with `docker inspect`.

## Where this fits

The reusable core of the MIB-driven switch UI (goal set 2026-09-25: read+write,
Rust engine, live SNMP gateway). Zero dependencies and detached from the
discovery workspace so it builds and tests offline. Status:

1. **MIB → UI schema** — ✅ done, tested, matches the switch's real tabs.
2. **SNMP gateway** — ✅ done, GET/WALK/SET proven live.
3. **UI** — moved: the NETWORK.Switch softapp's MIB tab renders every widget
   and writes back through this API (PLAN-3416.01).

## Roadmap

Engine + gateway + API are built and proven live; the UI is the softapp. What's left, in order:

1. ✅ **Containerised as its own pod-root stack** — `Docker/Dockerfile` +
   `Docker/docker-compose.yml`, image `switch-gui:local`, container
   `Plugin-SNMP` listening on 8140, `net-snmp` in the runtime. Live SNMP
   GET/WALK/SET to `44.44.44.155` proven from inside the container. It is a SEPARATE container from `PLUGIN.TRENDNET`:
   that plugin (`trendnet-agent`) is the headless SNMP→MQTT publisher (one per
   switch, read-only, no web page); this is the config engine (read+write,
   MIB-driven, any switch) behind the NETWORK.Switch UI.
2. **Make the crate workspace member #36** of `discovery/SRC` — add the
   `apkaudio-contracts` dependency and the PLAN-459.01 `self_test.rs` the census
   requires, so it builds in the shared lane.
3. **Native BER SNMP** in `snmp.rs`, replacing the net-snmp shell-out, so the
   container needs no external binary.
4. **`PortList` port-picker** widget (today it renders read-only), and richer
   value formatting (TimeTicks as uptime, Counters with rates).
5. **Multi-switch / multi-MIB** — the softapp picks a switch (and its MIB) from a
   list; the `?host=`/`--mib` plumbing already supports it per request.

---

*© 2026 — Written & Maintained by Anthony P. Kuzub. MIT Licence.*

<!-- wiki:smoke -->
**Smoke test** — ✅ PASS 2/2 since 2026-10-30 18:01 EDT — [results](Documentation/%F0%9F%A7%A9Manual%20and%20Artifacts/SMOKE.md)
<!-- /wiki:smoke -->

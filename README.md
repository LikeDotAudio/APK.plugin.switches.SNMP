# PLUGIN.SNMP — `apkaudio-mib`

**Documentation:** [Manual](Documentation/%F0%9F%A7%A9Manual%20and%20Artifacts/MANUAL.md) · [Contracts](Documentation/%F0%9F%A4%9DStandards%20and%20Protocols/CONTRACTS.md) · [Character](Documentation/%F0%9F%8F%9BPhilosophy/CHARACTER.md) · [Development ideas](Documentation/%F0%9F%92%A1Notes%20and%20Ideas/DEVELOPMENT-IDEAS.md)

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
| **Crate** | `apkaudio-mib` 0.2.0 — a plugin on `apk-plugin-runner` (DISCOVERY.Engine member `members/PLUGIN.SNMP`); the MIB engine needs no crate but LIB.SNMP's `Oid` |
| **Library** | `parse::parse(src) -> Mib`, `schema::build(&Mib) -> UiSchema`, `UiSchema::to_json()`, `snmp::Snmp`, `http` |
| **Binaries** | `mib-schema <file.mib> [--outline\|--model\|--json]` · `apk-snmp` (the container entry: bridge + gateway agents) |
| **Tests** | 37 lib + 7 against the real `tests/fixtures/TEG-240WS-MIB-v1.00.mib` (`cargo test -p apkaudio-mib` in `DISCOVERY.Engine/SRC`, or `cd SRC && cargo test`). The vendor MIB is git-ignored: a fresh clone needs a local copy before those 7 tests compile |
| **Proven live** | GET / WALK / SET against TEG-240WS (MAC 00:14:D1:1E:A0:5F, `switch_mac` in config.ini), a DHCP lease: 44.44.44.155 at first, 44.44.44.161 since 2026-10-31 — found by its MAC in the `ping` sweep's records, `switch_host` only a hint |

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

## The gateway + API — `run_http_agent`

`apk-snmp` runs two agents under the runner: the gateway (`src/gateway.rs`)
parses the MIB into the schema once and proxies live SNMP to the switch as a
JSON API on `http_bind` (8140, compose network only). It serves no page.

Every route answers both bare (`/api/schema`) and under the router prefix
(`/plugins/snmp/api/schema`), so the Traffic-Router may proxy with or without
stripping `/plugins/snmp`.

Config is `[snmp]` in `SRC/config.ini` (`switch_mac` — the switch's identity,
`switch_seen_on` — the discovery records its address is read from, `switch_host`
— only a fallback hint, `mib_file`, `poll_s`,
`snmp_timeout_s`, `snmp_retries`, `http_bind`, `pushlog`, `ui_path`,
`api_path`; replace the file with `APK_PLUGIN_CONFIG`). The communities are NOT
in it: `SNMP_RO` / `SNMP_RW` from the environment (factory defaults
`public` / `private`). Endpoints:

| route | does |
|---|---|
| `GET /` | a JSON note naming the routes and the UI (no page) |
| `GET /api/schema` | the MIB-derived UI schema |
| `GET /api/config` | the default switch and MIB file name (never the community: it is a password) |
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
who made it. So `POST /api/set` is the only write path (the bus is never one —
see below), and it goes through
`write::confirmed_write` (`src/write.rs`): read the value (`old_value`), SET it,
read it back, and append one line to the push log — the same fields as OsApi's
`netgear_switches.log_push()` (`timestamp`, `switch_id`, `switch_host`,
`endpoint`, `old_value`, `new_value`, `result`) plus `read_back`, `widget` and
`via` (`http`; an older log may hold `bus` lines from before the bus `…/set`
was removed). A failed SET is logged with its error. If the log cannot be
opened the write is refused with 503 before any SNMP leaves. The page half —
the diff and the "are you sure" — is the softapp's `mibSet` confirm.

## The bus bridge (SNMP → MQTT, read-only)

`run_bridge_agent` (`src/bridge.rs`) is a bus citizen through the runner's
`Session` — it publishes, it never writes:

- **Broadcast** — every `poll_s` the whole device subtree is walked and each
  parameter is published RETAINED at
  `APK.audio/System/Protocols/snmp/Device/<deviceId>/<oid>`, only when its value
  CHANGED. `<deviceId>` is the switch's serial or base MAC (`src/identity.rs`),
  never its address. A `_describe` doc sits at `…/Device/<deviceId>/_describe`.
- **No write path** — the bridge subscribes to no command topic, only to the discovery records in `switch_seen_on` (owner decision
  2026-10-30, LOOSE-snmp-bus-set). A write is `POST /api/set`, after the
  softapp shows a person the diff; the poll then republishes the new value.
- **Self-description** — the runner's `incoming/api`, `config` and
  `incoming/state` will; `build.contract_version` is the contracts crate's own
  constant. `config.value.snmp.ui_path` is the NETWORK.Switch softapp page
  (`/APK:Softapps/HARDWARE_AND_NETWORK/NETWORK.Switch/SWITCH/index.html`) and
  `api_path` `/plugins/snmp/api/`, so an app finds both from `GET /plugins`.
  Presence (`Discovery/snmp/<deviceId>`) is the runner's tracker: a switch not
  re-verified within five minutes is offline.

## How a request flows

1. The softapp's MIB tab calls `${SNMP_BASE}api/…` (default `/plugins/snmp/`).
2. The Traffic-Router (Caddy) proxies `/plugins/snmp/api/*` to `snmp:8140` with the prefix kept.
3. `http::serve` parses the request; `route()` strips the router prefix
   and dispatches (`src/gateway.rs`).
4. `api/schema` returns the schema built once at start (`parse::parse` →
   `schema::build`). `api/get` / `api/walk` drive `snmp.rs` with the RO
   community. `api/set` refuses an OID the schema does not make
   writable (`write::find_writable`), adds `.0` to a scalar's object OID
   (`scalar_instance`) and hands it to `write::confirmed_write`, which reads,
   SETs with the RW community, reads back and appends to the push log.
5. Separately, `bridge.rs` polls the subtree and publishes
   changes to the bus (below); it never writes.

## The rules it keeps

- No page and no vendor knowledge in code; the MIB decides the UI.
- A read-only object is never written; the refusal happens before SNMP.
- No write without a record: every SET is in the push log, or it is refused.
- One process fronts many switches: `?host=` / a `host` field overrides the
  default per request.
- The bus plumbing is the runner's; the MIB engine needs no crate; builds and tests offline from the locked workspace.

## DockTor

DockTor names no plugin of its own (PLAN-3409.01). This container's purpose and
its one endpoint row — the engine API through Portal-Gateway at
`https://apk.local/plugins/snmp/api/` — are labels on the service in
`Docker/docker-compose.yml` (`audio.apk.purpose*`, `audio.apk.endpoint.1`),
which `K8/purpose.sh` and `K8/endpoints.sh` read with `docker inspect`.

## Where this fits

The reusable core of the MIB-driven switch UI (goal set 2026-09-25: read+write,
Rust engine, live SNMP gateway). Status:

1. **MIB → UI schema** — ✅ done, tested, matches the switch's real tabs.
2. **SNMP gateway** — ✅ done, GET/WALK/SET proven live.
3. **UI** — moved: the NETWORK.Switch softapp's MIB tab renders every widget
   and writes back through this API (PLAN-3416.01).

## Roadmap

Engine + gateway + API are built and proven live; the UI is the softapp. What's left, in order:

1. ✅ **A plugin like the others** — on `apk-plugin-runner`, built in the shared
   plugin image, container `Plugin-SNMP` on 8140 (compose network only). A
   SEPARATE container from `PLUGIN.TRENDNET` (read-only fixed-table publisher);
   this is the read+write, MIB-driven engine behind NETWORK.Switch (see
   ARCHITECTURE "Beside PLUGIN.TRENDNET").
2. ✅ **Workspace member** of `DISCOVERY.Engine/SRC` with `self_test.rs` and
   `config.ini` (03d4ed6; the engine half lands with W02).
3. **Native BER SNMP** in `snmp.rs`, replacing the net-snmp shell-out, so the
   container needs no external binary.
4. **`PortList` port-picker** widget (today it renders read-only), and richer
   value formatting (TimeTicks as uptime, Counters with rates).
5. **Multi-switch / multi-MIB** — the softapp picks a switch (and its MIB) from a
   list; the `?host=`/`--mib` plumbing already supports it per request.

---

*© 2026 — Written & Maintained by Anthony P. Kuzub. MIT Licence.*

<!-- wiki:smoke -->
**Smoke test** — ✅ PASS 2/2 since 2026-11-12 00:15 EST — [results](Documentation/%F0%9F%A7%A9Manual%20and%20Artifacts/SMOKE.md)
<!-- /wiki:smoke -->

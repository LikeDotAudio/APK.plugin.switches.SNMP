# PLUGIN.SNMP — `apkaudio-mib`

The SNMP switch plugin: everything MIB-related under one roof — the engine, the
gateway, the GUI and the container. Turn a switch's **SNMP MIB** into the **UI
that configures it**.

> Sibling, not the same thing: `PLUGIN.TRENDNET` (`trendnet-agent`) is the
> headless SNMP→MQTT publisher for one vendor's switch; THIS plugin is the
> vendor-neutral, MIB-driven configuration GUI. The plugin dir is named for the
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
| **Tests** | 11 unit + 7 against the real `tests/fixtures/TEG-240WS-MIB-v1.00.mib` (18 total) |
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

## The gateway + GUI — `switch-gui`

The `switch-gui` binary is the whole console in one process: it parses a MIB
into the schema, serves the APK-branded page (`web/index.html`, embedded), and
proxies live SNMP to the switch.

```sh
switch-gui --mib tests/fixtures/TEG-240WS-MIB-v1.00.mib --host 44.44.44.155
#   → http://0.0.0.0:8140/    (open it, or reach it from DockTor)
```

Config is argv → env → default: `--mib`/`MIB_FILE`, `--host`/`SWITCH_HOST`,
`--ro`/`SNMP_RO` (default `public`), `--rw`/`SNMP_RW` (default `private`),
`--bind`/`BIND` (default `0.0.0.0:8140`). Endpoints:

| route | does |
|---|---|
| `GET /` | the page |
| `GET /api/schema` | the MIB-derived UI schema |
| `GET /api/get?oid=&host=` | one scalar (SNMP GET, RO community) |
| `GET /api/walk?oid=&host=` | a subtree (SNMP GETNEXT — not GETBULK; see `snmp.rs`) |
| `POST /api/set {oid,widget,value,host}` | write one object (SNMP SET, RW community) |

A read-only widget is refused before it ever reaches the switch; a request may
target a different switch with `?host=`, so one server fronts many switches.

## The bus bridge (MQTT ↔ SNMP)

Set `MQTT_HOST` and the plugin also becomes a bus citizen — two directions, one
switch:

- **Broadcast** — every `POLL_SECS` the whole device subtree is walked and each
  parameter is published RETAINED at `APK.audio/System/Protocols/snmp/{host}/{oid}`,
  but only when its value CHANGED (state, not a heartbeat). A `_describe` doc
  sits at `…/{host}/_describe`.
- **Apply** — a message on `…/{host}/{oid}/set` is a write request: the plugin
  looks the OID up in the MIB-derived schema for its type, does the SNMP SET,
  reads the value back and republishes the read topic, so the change lands on
  the switch AND on the bus. A write to a read-only object is refused (an error
  on `…/{oid}/error`) before it touches the switch.

Proven live: publishing `261` to the IGMP purge-interval `…/set` changed the
switch from `260` to `261` (confirmed by direct SNMP) and republished it. Config:
`MQTT_HOST` / `MQTT_PORT` / `MQTT_PREFIX` / `POLL_SECS` (or `--mqtt` / `--mqtt-port`
/ `--prefix` / `--poll`). The MQTT client is a minimal std-only 3.1.1 client
(`src/mqtt.rs`), keeping the zero-dependency, offline-build promise.

## DockTor

DockTor already holds the URL: `K8/endpoints.sh` declares `Switch-GUI` → port
8140, so the console appears as `🌐 open ↗` the moment the container binds it
(and `down` until then). Editing that script needs a DockTor re-up
(`up-stack.sh docktor`) since DockTor runs the image's baked copy.

## Where this fits

The reusable core of the MIB-driven switch UI (goal set 2026-09-25: read+write,
Rust engine, live SNMP gateway). Zero dependencies and detached from the
discovery workspace so it builds and tests offline. Status:

1. **MIB → UI schema** — ✅ done, tested, matches the switch's real tabs.
2. **SNMP gateway** — ✅ done, GET/WALK/SET proven live.
3. **Web UI** — ✅ done, renders every widget and writes back.

## Roadmap

Engine + gateway + GUI are built and proven live. What's left, in order:

1. ✅ **Containerised as its own pod-root stack** — `Docker/Dockerfile` +
   `Docker/docker-compose.yml`, image `switch-gui:local`, container `Switch-GUI`
   publishing **8140**, `net-snmp` in the runtime. Live SNMP GET/WALK/SET to
   `44.44.44.155` proven from inside the container. It appears in DockTor as its
   own **Switch** pod (`Switch-GUI`, `8140 → 8140/tcp`) and its page is one of
   DockTor's live Web Pages. It is a SEPARATE container from `PLUGIN.TRENDNET`:
   that plugin (`trendnet-agent`) is the headless SNMP→MQTT publisher (one per
   switch, read-only, no web page); this is the human-facing config GUI
   (read+write, MIB-driven, any switch). Plugin feeds the bus; GUI is where a
   person clicks.
   - Remaining nicety: `up-stack.sh docktor` (rebake `endpoints.sh`) upgrades the
     auto-detected "APK Switch Config" page link to the declared
     `🌐 open ↗ Switch Config (MIB-driven)`.
2. **Make the crate workspace member #36** of `discovery/SRC` — add the
   `apkaudio-contracts` dependency and the PLAN-459.01 `self_test.rs` the census
   requires, so it builds in the shared lane.
3. **Native BER SNMP** in `snmp.rs`, replacing the net-snmp shell-out, so the
   container needs no external binary.
4. **`PortList` port-picker** widget (today it renders read-only), and richer
   value formatting (TimeTicks as uptime, Counters with rates).
5. **Multi-switch / multi-MIB** front page — pick a switch (and its MIB) from a
   list; the `?host=`/`--mib` plumbing already supports it per request.

---

*© 2026 — Written & Maintained by Anthony P. Kuzub. MIT Licence.*

// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! `switch-gui` — the MIB-driven switch engine: schema, live SNMP gateway, API.
//!
//! One binary, two things: it PARSES a MIB into a UI schema (via this crate) and
//! PROXIES live SNMP — GET, WALK and SET — to the switch, as a JSON API. It
//! serves NO PAGE. The one switch UI is the softapp
//! `PODS/POD.THIN/Softapps/HARDWARE_AND_NETWORK/NETWORK.Switch/SWITCH` (owner
//! decision 2026-10-30, PLAN-3416.01); it reaches this API same-origin at
//! `/plugins/snmp/` through the Traffic-Router. The API knows no vendor; point
//! `--mib` at another switch's MIB and `--host` at that switch, and the same
//! binary configures it.
//!
//! Routes answer both bare (`/api/schema`) and under the router's prefix
//! (`/plugins/snmp/api/schema`), so a Caddy `handle` that does not strip the
//! prefix and a `handle_path` that does both land.
//!
//! Configuration (argv wins, then env, then a default):
//! ```text
//!   --mib  <file>   MIB_FILE    the MIB that builds the UI (required)
//!   --host <ip>     SWITCH_HOST the switch to talk to        (default 127.0.0.1)
//!   --ro   <comm>   SNMP_RO     read community               (default public)
//!   --rw   <comm>   SNMP_RW     write community              (default private)
//!   --bind <addr>   BIND        listen address               (default 0.0.0.0:8140)
//! ```
//! A request may override the switch with `?host=` (GET) or a `host` field
//! (POST /api/set), so one server can front several switches on one MIB.

use apkaudio_mib::bridge;
use apkaudio_mib::http::{self, Request, Response};
use apkaudio_mib::schema::{self, Json, UiSchema};
use apkaudio_mib::snmp::Snmp;
use std::sync::Arc;

/// The path prefix the Traffic-Router fronts this engine under. Stripped if
/// present, so the routes below are written once.
const ROUTER_PREFIX: &str = "/plugins/snmp";

struct App {
    schema_json: String,
    /// The MIB file this engine was built from, as configured (for /api/config).
    mib: String,
    snmp: Snmp,
    /// Every scalar field's OBJECT OID. A scalar's value lives at `OID.0`;
    /// a SET to the bare object is `noSuchName` (the TEG-240WS said so for
    /// igsStatus, 1.3.6.1.4.1.28866.2.11.22.1.2), so api_set adds the `.0`.
    scalars: std::collections::HashSet<String>,
}

fn main() {
    let cfg = Config::load();
    let src = match std::fs::read_to_string(&cfg.mib) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("switch-gui: cannot read MIB {}: {e}", cfg.mib);
            std::process::exit(1);
        }
    };
    let mib = apkaudio_mib::parse::parse(&src);
    let schema: Arc<UiSchema> = Arc::new(schema::build(&mib));
    eprintln!(
        "switch-gui: {} — {} section(s) from {}",
        schema.module,
        schema.sections.len(),
        cfg.mib
    );
    eprint!("{}", schema.outline());

    let snmp = Snmp {
        host: cfg.host.clone(),
        ro: cfg.ro.clone(),
        rw: cfg.rw.clone(),
        ..Default::default()
    };

    // The bus half: broadcast discovered parameters and apply set requests.
    // Off unless a broker is named, so the GUI runs standalone with no broker.
    if let Some(mqtt_host) = cfg.mqtt_host.clone() {
        bridge::spawn(
            bridge::Config {
                mqtt_host,
                mqtt_port: cfg.mqtt_port,
                prefix: cfg.prefix.clone(),
                host_key: cfg.host.clone(),
                poll_secs: cfg.poll_secs,
                keepalive: 30,
            },
            snmp.clone(),
            schema.clone(),
        );
        eprintln!(
            "switch-gui: bus bridge on {}:{} → {}/{}/",
            cfg.mqtt_host.as_deref().unwrap_or(""),
            cfg.mqtt_port,
            cfg.prefix,
            cfg.host
        );
    }

    let app = Arc::new(App {
        schema_json: schema.to_json().to_pretty(),
        mib: cfg.mib.clone(),
        snmp,
        scalars: schema.sections.iter().flat_map(|s| s.fields.iter().map(|f| f.oid.clone())).collect(),
    });

    eprintln!(
        "switch-gui: API on http://{}  → switch {}  (UI: the NETWORK.Switch softapp, via /plugins/snmp/)",
        cfg.bind, cfg.host
    );
    let a = app.clone();
    if let Err(e) = http::serve(&cfg.bind, move |req| route(&a, req)) {
        eprintln!("switch-gui: bind {} failed: {e}", cfg.bind);
        std::process::exit(1);
    }
}

/// The engine-relative path: the router prefix removed when it is there.
fn local_path(path: &str) -> &str {
    match path.strip_prefix(ROUTER_PREFIX) {
        Some("") => "/",
        Some(rest) if rest.starts_with('/') => rest,
        _ => path,
    }
}

fn route(app: &App, req: &Request) -> Response {
    match (req.method.as_str(), local_path(&req.path)) {
        // No page here any more — say what this is and where the UI lives.
        ("GET", "/") | ("GET", "/api") | ("GET", "/api/") => Response::json(
            200,
            r#"{"engine":"apkaudio-mib switch-gui","ui":"NETWORK.Switch softapp (MIB tab)","routes":["GET /api/schema","GET /api/config","GET /api/health","GET /api/get?oid=&host=","GET /api/walk?oid=&host=","POST /api/set {oid,widget,value,host}"]}"#,
        ),
        ("GET", "/api/schema") => Response::json(200, app.schema_json.clone()),
        ("GET", "/api/config") => Response::json(
            200,
            Json::Obj(vec![
                ("host".into(), Json::Str(app.snmp.host.clone())),
                ("ro".into(), Json::Str(app.snmp.ro.clone())),
                (
                    "mib".into(),
                    Json::Str(
                        std::path::Path::new(&app.mib)
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_default(),
                    ),
                ),
            ])
            .to_pretty(),
        ),
        ("GET", "/api/health") => Response::json(200, r#"{"ok":true}"#),
        ("GET", "/api/get") => api_get(app, req),
        ("GET", "/api/walk") => api_walk(app, req),
        ("POST", "/api/set") => api_set(app, req),
        ("GET", _) => Response::text(404, "not found"),
        _ => Response::text(405, "method not allowed"),
    }
}

/// The switch for THIS request: the configured default, host overridden by a
/// `?host=` query param when present.
fn target(app: &App, host: Option<&String>) -> Snmp {
    let mut s = app.snmp.clone();
    if let Some(h) = host {
        if !h.trim().is_empty() {
            s.host = h.trim().to_string();
        }
    }
    s
}

fn api_get(app: &App, req: &Request) -> Response {
    let Some(oid) = req.query.get("oid") else {
        return Response::json(400, r#"{"error":"oid required"}"#);
    };
    let snmp = target(app, req.query.get("host"));
    match snmp.get(oid) {
        Ok(v) => Response::json(
            200,
            Json::Obj(vec![("value".into(), Json::Str(v))]).to_pretty(),
        ),
        Err(e) => Response::json(502, err_json(&e)),
    }
}

fn api_walk(app: &App, req: &Request) -> Response {
    let Some(oid) = req.query.get("oid") else {
        return Response::json(400, r#"{"error":"oid required"}"#);
    };
    let snmp = target(app, req.query.get("host"));
    match snmp.walk(oid) {
        Ok(vbs) => {
            let arr = Json::Arr(
                vbs.into_iter()
                    .map(|v| {
                        Json::Obj(vec![
                            ("oid".into(), Json::Str(v.oid)),
                            ("value".into(), Json::Str(v.value)),
                        ])
                    })
                    .collect(),
            );
            Response::json(200, arr.to_pretty())
        }
        Err(e) => Response::json(502, err_json(&e)),
    }
}

fn api_set(app: &App, req: &Request) -> Response {
    let body = http::parse_flat_json(&req.body);
    let (Some(oid), Some(widget), Some(value)) =
        (body.get("oid"), body.get("widget"), body.get("value"))
    else {
        return Response::json(400, r#"{"error":"oid, widget and value required"}"#);
    };
    let Some(kind) = apkaudio_mib::snmp::set_kind(widget) else {
        return Response::json(
            400,
            err_json(&format!("widget '{widget}' is not writable")),
        );
    };
    let snmp = target(app, body.get("host"));
    let instance = scalar_instance(&app.scalars, oid);
    match snmp.set(&instance, kind, value) {
        Ok(v) => Response::json(
            200,
            Json::Obj(vec![
                ("ok".into(), Json::Bool(true)),
                ("value".into(), Json::Str(v)),
            ])
            .to_pretty(),
        ),
        Err(e) => Response::json(502, err_json(&e)),
    }
}

/// The instance OID to SET: a scalar named by its object OID gets `.0`;
/// anything already an instance (a table cell, or `….0`) passes as it is.
fn scalar_instance(scalars: &std::collections::HashSet<String>, oid: &str) -> String {
    if scalars.contains(oid) { format!("{oid}.0") } else { oid.to_string() }
}

fn err_json(msg: &str) -> String {
    Json::Obj(vec![("error".into(), Json::Str(msg.to_string()))]).to_pretty()
}

struct Config {
    mib: String,
    host: String,
    ro: String,
    rw: String,
    bind: String,
    /// The MQTT broker to bridge to. `None` (no `--mqtt`/`MQTT_HOST`) leaves the
    /// bus bridge off and the GUI runs standalone.
    mqtt_host: Option<String>,
    mqtt_port: u16,
    prefix: String,
    poll_secs: u64,
}

impl Config {
    fn load() -> Config {
        let args: Vec<String> = std::env::args().skip(1).collect();
        let flag = |name: &str| -> Option<String> {
            args.iter()
                .position(|a| a == name)
                .and_then(|i| args.get(i + 1))
                .cloned()
        };
        let pick = |flag_name: &str, env: &str, default: &str| -> String {
            flag(flag_name)
                .or_else(|| std::env::var(env).ok())
                .unwrap_or_else(|| default.to_string())
        };
        let mqtt_host = flag("--mqtt").or_else(|| std::env::var("MQTT_HOST").ok());
        Config {
            mib: pick("--mib", "MIB_FILE", ""),
            host: pick("--host", "SWITCH_HOST", "127.0.0.1"),
            ro: pick("--ro", "SNMP_RO", "public"),
            rw: pick("--rw", "SNMP_RW", "private"),
            bind: pick("--bind", "BIND", "0.0.0.0:8140"),
            mqtt_host: mqtt_host.filter(|s| !s.trim().is_empty()),
            mqtt_port: pick("--mqtt-port", "MQTT_PORT", "1883").parse().unwrap_or(1883),
            prefix: pick("--prefix", "MQTT_PREFIX", "APK.audio/System/Protocols/snmp"),
            poll_secs: pick("--poll", "POLL_SECS", "15").parse().unwrap_or(15),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::local_path;

    #[test]
    fn router_prefix_is_stripped_and_bare_paths_pass() {
        assert_eq!(local_path("/plugins/snmp/api/schema"), "/api/schema");
        assert_eq!(local_path("/plugins/snmp"), "/");
        assert_eq!(local_path("/plugins/snmp/"), "/");
        assert_eq!(local_path("/api/walk"), "/api/walk");
        // a lookalike prefix is not the router's
        assert_eq!(local_path("/plugins/snmpx/api"), "/plugins/snmpx/api");
    }
}

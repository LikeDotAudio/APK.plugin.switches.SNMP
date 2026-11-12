// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The live SNMP gateway (`run_http_agent`): schema, GET, WALK, SET, push log.
//!
//! It serves NO PAGE. The one switch UI is the softapp
//! `PODS/POD.THIN/Softapps/HARDWARE_AND_NETWORK/NETWORK.Switch/SWITCH` (owner
//! decision 2026-10-30, PLAN-3416.01); it reaches this API same-origin at
//! `/plugins/snmp/` through Portal-Gateway, which dials `snmp:8140`
//! (`http_bind` in config.ini) on the compose network. The API knows no vendor:
//! point `mib_file` at another switch's MIB and `switch_mac` at that switch
//! (`switch_host` is only a hint; the bridge finds where it answers), and the
//! same binary configures it.
//!
//! Routes answer both bare (`/api/schema`) and under the router's prefix
//! (`/plugins/snmp/api/schema`), so a Caddy `handle` that does not strip the
//! prefix and a `handle_path` that does both land.
//!
//! EVERY WRITE IS CONFIRMED AND LOGGED (doctrine "A frame may not write to
//! hardware"). `POST /api/set` is the only write path — the bus bridge only
//! publishes — and it goes through [`crate::write::confirmed_write`]: the
//! schema decides what is writable, the switch is read before and after, and
//! one line lands in the push log — or, when the log cannot be opened, the
//! write is refused before SNMP. `GET /api/pushlog` answers `{"entries":[…]}`,
//! the shape OsApi's `/pushlog` answers for the NETGEAR switches.
//! A request may override the switch with `?host=` (GET) or a `host` field
//! (POST /api/set), so one server can front several switches on one MIB.
//!
//! The accept loop ticks the runner's stall clock while it waits, so a wedged
//! listener is an exit and a restart, not a gateway that quietly stopped.

use crate::http::{self, Request, Response};
use crate::schema::{self, Json, UiSchema};
use crate::self_test::MODULE;
use crate::settings::{ROUTER_PREFIX, Settings};
use crate::snmp::Snmp;
use crate::write::{self, PushLog, Via, Writable};
use std::collections::HashSet;
use std::sync::Arc;

/// Read and parse the MIB, and build its UI schema.
pub fn load_schema(mib_file: &str) -> Result<UiSchema, String> {
    let src = std::fs::read_to_string(mib_file).map_err(|e| format!("cannot read MIB {mib_file}: {e}"))?;
    Ok(schema::build(&crate::parse::parse(&src)))
}

/// Everything a request may need, built once.
pub struct App {
    schema_json: String,
    /// The MIB file this engine was built from, as configured (for /api/config).
    mib: String,
    snmp: Snmp,
    /// Every scalar field's OBJECT OID. A scalar's value lives at `OID.0`;
    /// a SET to the bare object is `noSuchName` (the TEG-240WS said so for
    /// igsStatus, 1.3.6.1.4.1.28866.2.11.22.1.2), so api_set adds the `.0`.
    scalars: HashSet<String>,
    /// Every writable object, from the schema — what api_set may touch.
    writables: Vec<Writable>,
    /// The audit trail every write lands in.
    log: PushLog,
}

impl App {
    pub fn new(settings: &Settings, schema: &UiSchema) -> App {
        App {
            schema_json: schema.to_json().to_pretty(),
            mib: settings.mib_file.clone(),
            snmp: settings.snmp(),
            scalars: schema.sections.iter().flat_map(|s| s.fields.iter().map(|f| f.oid.clone())).collect(),
            writables: write::collect_writables(schema),
            log: PushLog::new(&settings.pushlog),
        }
    }
}

/// The agent: blocking, run on its own thread by the runner. The broker
/// address is the runner's argument shape; the gateway does not use the bus.
pub fn run_http_agent(_mqtt_host: &str, _mqtt_port: u16) {
    let settings = match Settings::load() {
        Ok(s) => s,
        Err(why) => {
            apk_plugin_runner::elog!(error, "🛑 [{MODULE}] {why}");
            apk_plugin_runner::loopback::fatal(format!("gateway: {why}"));
            return;
        }
    };
    let schema = match load_schema(&settings.mib_file) {
        Ok(s) => s,
        Err(why) => {
            apk_plugin_runner::elog!(error, "🛑 [{MODULE}] {why}");
            apk_plugin_runner::loopback::fatal(format!("gateway: {why}"));
            return;
        }
    };
    println!(
        "🧭 [{MODULE}] {} — {} section(s) from {}; push log {}",
        schema.module,
        schema.sections.len(),
        settings.mib_file,
        settings.pushlog
    );
    let app = Arc::new(App::new(&settings, &schema));
    println!(
        "🌐 [{MODULE}] API on http://{} → switch {} (UI: the NETWORK.Switch softapp, via {ROUTER_PREFIX}/)",
        settings.http_bind, app.snmp.host
    );
    let a = app.clone();
    if let Err(e) = http::serve_with_idle(&settings.http_bind, move |req| route(&a, req), apk_plugin_runner::tick) {
        apk_plugin_runner::elog!(error, "🛑 [{MODULE}] bind {} failed: {e}", settings.http_bind);
        apk_plugin_runner::loopback::fatal(format!("gateway: bind {} failed: {e}", settings.http_bind));
    }
}

/// The engine-relative path: the router prefix removed when it is there.
pub fn local_path(path: &str) -> &str {
    match path.strip_prefix(ROUTER_PREFIX) {
        Some("") => "/",
        Some(rest) if rest.starts_with('/') => rest,
        _ => path,
    }
}

pub fn route(app: &App, req: &Request) -> Response {
    match (req.method.as_str(), local_path(&req.path)) {
        // No page here — say what this is and where the UI lives.
        ("GET", "/") | ("GET", "/api") | ("GET", "/api/") => Response::json(
            200,
            r#"{"engine":"apkaudio-mib apk-snmp","ui":"NETWORK.Switch softapp (MIB tab)","routes":["GET /api/schema","GET /api/config","GET /api/health","GET /api/get?oid=&host=","GET /api/walk?oid=&host=","POST /api/set {oid,value,host}","GET /api/pushlog"]}"#,
        ),
        ("GET", "/api/schema") => Response::json(200, app.schema_json.clone()),
        ("GET", "/api/config") => Response::json(
            200,
            Json::Obj(vec![
                ("host".into(), Json::Str(target(app, None).host)),
                // NOT the read community: it is a password (config.ini, settings.rs) and
                // Portal-Gateway exposes this route at /plugins/snmp/api/config.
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
        ("GET", "/api/pushlog") => Response::json(200, app.log.entries_json()),
        ("GET", _) => Response::text(404, "not found"),
        _ => Response::text(405, "method not allowed"),
    }
}

/// The switch for THIS request: where the bridge last found `switch_mac`
/// answering as itself ([`crate::locate::verified`]), else the config.ini hint,
/// host overridden by a `?host=` query param when present.
fn target(app: &App, host: Option<&String>) -> Snmp {
    let mut s = app.snmp.clone();
    if let Some(found) = crate::locate::verified() {
        s.host = found;
    }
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
        Ok(v) => Response::json(200, Json::Obj(vec![("value".into(), Json::Str(v))]).to_pretty()),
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
                    .map(|v| Json::Obj(vec![("oid".into(), Json::Str(v.oid)), ("value".into(), Json::Str(v.value))]))
                    .collect(),
            );
            Response::json(200, arr.to_pretty())
        }
        Err(e) => Response::json(502, err_json(&e)),
    }
}

/// One write, confirmed and logged (`write::confirmed_write`). The SET type is
/// the SCHEMA's widget for this OID; a `widget` in the body is still accepted
/// (the softapp sends it) but it is checked, never trusted: naming a writable
/// widget for a read-only object does not make it writable.
fn api_set(app: &App, req: &Request) -> Response {
    let body = http::parse_flat_json(&req.body);
    let (Some(oid), Some(value)) = (body.get("oid"), body.get("value")) else {
        return Response::json(400, r#"{"error":"oid and value required"}"#);
    };
    if let Some(widget) = body.get("widget") {
        if crate::snmp::set_kind(widget).is_none() {
            return Response::json(400, err_json(&format!("widget '{widget}' is not writable")));
        }
    }
    if write::find_writable(&app.writables, oid).is_none() {
        return Response::json(400, err_json(&format!("{oid} is not a writable parameter of this MIB")));
    }
    let snmp = target(app, body.get("host"));
    let instance = scalar_instance(&app.scalars, oid);
    match write::confirmed_write(&snmp, &app.log, &app.writables, oid, &instance, value, Via::Http) {
        Ok(done) => Response::json(
            200,
            Json::Obj(vec![
                ("ok".into(), Json::Bool(true)),
                ("value".into(), Json::Str(done.read_back)),
                ("old_value".into(), done.old_value.map(Json::Str).unwrap_or(Json::Null)),
                ("logged".into(), Json::Bool(true)),
            ])
            .to_pretty(),
        ),
        Err(e) if e.starts_with("write refused") => Response::json(503, err_json(&e)),
        Err(e) => Response::json(502, err_json(&e)),
    }
}

/// The instance OID to SET: a scalar named by its object OID gets `.0`;
/// anything already an instance (a table cell, or `….0`) passes as it is.
fn scalar_instance(scalars: &HashSet<String>, oid: &str) -> String {
    if scalars.contains(oid) { format!("{oid}.0") } else { oid.to_string() }
}

fn err_json(msg: &str) -> String {
    Json::Obj(vec![("error".into(), Json::Str(msg.to_string()))]).to_pretty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn router_prefix_is_stripped_and_bare_paths_pass() {
        assert_eq!(local_path("/plugins/snmp/api/schema"), "/api/schema");
        assert_eq!(local_path("/plugins/snmp"), "/");
        assert_eq!(local_path("/plugins/snmp/"), "/");
        assert_eq!(local_path("/api/walk"), "/api/walk");
        // a lookalike prefix is not the router's
        assert_eq!(local_path("/plugins/snmpx/api"), "/plugins/snmpx/api");
    }

    /// The read community is a password: /api/config (exposed through the
    /// gateway) must never carry it.
    #[test]
    fn the_config_answer_never_carries_the_community() {
        let mib = crate::parse::parse(include_str!("../tests/fixtures/TEG-240WS-MIB-v1.00.mib"));
        let schema = schema::build(&mib);
        let settings = Settings::from_ini(crate::settings::CONFIG_INI).unwrap();
        let mut app = App::new(&settings, &schema);
        app.snmp.ro = "s3cret-community".into();
        let get = Request { method: "GET".into(), path: "/plugins/snmp/api/config".into(), query: Default::default(), body: String::new() };
        let reply = route(&app, &get);
        assert_eq!(reply.status, 200);
        let body = String::from_utf8_lossy(&reply.body);
        assert!(!body.contains("s3cret-community"), "the community leaked: {body}");
        assert!(!body.contains("\"ro\""), "a ro key is back: {body}");
    }

    /// The API answers the schema of the configured MIB and refuses a write to
    /// an object the MIB does not make writable — before any SNMP is sent.
    #[test]
    fn the_schema_is_served_and_a_read_only_write_is_refused() {
        let mib = crate::parse::parse(include_str!("../tests/fixtures/TEG-240WS-MIB-v1.00.mib"));
        let schema = schema::build(&mib);
        let settings = Settings::from_ini(crate::settings::CONFIG_INI).unwrap();
        let app = App::new(&settings, &schema);
        let get = |path: &str| Request { method: "GET".into(), path: path.into(), query: Default::default(), body: String::new() };
        let schema_reply = route(&app, &get("/plugins/snmp/api/schema"));
        assert_eq!(schema_reply.status, 200);
        assert!(String::from_utf8_lossy(&schema_reply.body).contains(&schema.module));
        let set = Request {
            method: "POST".into(),
            path: "/api/set".into(),
            query: Default::default(),
            body: r#"{"oid":"1.3.6.1.2.1.1.1","value":"x"}"#.into(),
        };
        assert_eq!(route(&app, &set).status, 400);
    }
}

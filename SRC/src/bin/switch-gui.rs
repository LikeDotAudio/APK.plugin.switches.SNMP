// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! `switch-gui` — the MIB-driven switch configuration service.
//!
//! One binary, three things: it PARSES a MIB into a UI schema (via this crate),
//! SERVES an APK-branded page that renders that schema, and PROXIES live SNMP —
//! GET, WALK and SET — to the switch. The page knows no vendor and the server
//! knows no vendor; point `--mib` at another switch's MIB and `--host` at that
//! switch, and the same binary configures it.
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

use apkaudio_mib::http::{self, Request, Response};
use apkaudio_mib::schema::{self, Json, UiSchema};
use apkaudio_mib::snmp::Snmp;
use std::sync::Arc;

const PAGE: &str = include_str!("../../web/index.html");

struct App {
    schema_json: String,
    snmp: Snmp,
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
    let schema: UiSchema = schema::build(&mib);
    eprintln!(
        "switch-gui: {} — {} section(s) from {}",
        schema.module,
        schema.sections.len(),
        cfg.mib
    );
    eprint!("{}", schema.outline());

    let app = Arc::new(App {
        schema_json: schema.to_json().to_pretty(),
        snmp: Snmp {
            host: cfg.host.clone(),
            ro: cfg.ro,
            rw: cfg.rw,
            ..Default::default()
        },
    });

    eprintln!(
        "switch-gui: http://{}  → switch {}  (open ↗ from DockTor)",
        cfg.bind, cfg.host
    );
    let a = app.clone();
    if let Err(e) = http::serve(&cfg.bind, move |req| route(&a, req)) {
        eprintln!("switch-gui: bind {} failed: {e}", cfg.bind);
        std::process::exit(1);
    }
}

fn route(app: &App, req: &Request) -> Response {
    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/") | ("GET", "/index.html") => Response::html(PAGE),
        ("GET", "/api/schema") => Response::json(200, app.schema_json.clone()),
        ("GET", "/api/config") => Response::json(
            200,
            Json::Obj(vec![
                ("host".into(), Json::Str(app.snmp.host.clone())),
                ("ro".into(), Json::Str(app.snmp.ro.clone())),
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
    match snmp.set(oid, kind, value) {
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

fn err_json(msg: &str) -> String {
    Json::Obj(vec![("error".into(), Json::Str(msg.to_string()))]).to_pretty()
}

struct Config {
    mib: String,
    host: String,
    ro: String,
    rw: String,
    bind: String,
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
        Config {
            mib: pick("--mib", "MIB_FILE", ""),
            host: pick("--host", "SWITCH_HOST", "127.0.0.1"),
            ro: pick("--ro", "SNMP_RO", "public"),
            rw: pick("--rw", "SNMP_RW", "private"),
            bind: pick("--bind", "BIND", "0.0.0.0:8140"),
        }
    }
}

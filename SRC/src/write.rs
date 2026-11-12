// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The ONE way this engine changes a switch: confirmed, and logged.
//!
//! THE DOCTRINE. `Documentation/🏛Philosophy/Doctrine/readme.A frame may not
//! write to hardware.md`: *"a write that reaches a switch without reaching
//! that function is a change to hardware with no record of who made it."* The
//! function there is `netgear_switches.log_push()` (WEB.OsApi), and this module
//! is its twin for the MIB engine — the same entry, field for field
//! (`timestamp`, `switch_id`, `switch_host`, `endpoint`, `old_value`,
//! `new_value`, `result`), served the same way (`{"entries":[…]}` at
//! `GET /api/pushlog`, as OsApi serves `/pushlog`), so the NETWORK.Switch
//! softapp's Push Log tab reads either without a second renderer.
//!
//! WHAT "CONFIRMED" MEANS HERE. The page half — the diff and the "are you
//! sure" — is the softapp's (`js/tabs/mib.js`, `mibSet`). The engine half is
//! that every write is bracketed by the switch itself: the value is READ before
//! the SET (`old_value`, what was overwritten, from the switch rather than from
//! the page) and READ AGAIN after it (`read_back`, what the switch now says).
//!
//! WHAT IS WRITABLE IS THE SCHEMA'S CALL, NOT THE CALLER'S. The OID is looked
//! up in the MIB-derived schema and its SET type comes from the schema's
//! widget; a caller cannot name a widget to make a read-only object writable.
//!
//! NO LOG, NO WRITE. The log file is opened for append BEFORE the SET. If it
//! cannot be opened the write is refused, because a write that cannot be
//! recorded is exactly the write the doctrine forbids. A FAILED write is logged
//! too, with the error as its `result` — the entry somebody most wants later.
//!
//! WHY JSON LINES AND NOT ONE `{"entries":[…]}` FILE. OsApi rewrites its whole
//! file through a temporary and a rename; that needs a JSON reader, and this
//! crate's promise is zero dependencies. Appending one line per write with one
//! `write` call gives the same "a reader never sees half a record" property,
//! and `GET /api/pushlog` wraps the lines into the shape OsApi answers.

use crate::schema::{Json, UiSchema};
use crate::snmp::{set_kind, Snmp};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

/// The default log file, inside the container's state volume.
pub const DEFAULT_PUSHLOG: &str = "/var/lib/apkaudio/snmp/pushlog.jsonl";

/// One writable object: its base OID and the widget that names its SET type.
#[derive(Clone, Debug)]
pub struct Writable {
    pub base_oid: String,
    pub widget: String,
}

/// Every writable object in the schema (scalars and grid columns).
pub fn collect_writables(schema: &UiSchema) -> Vec<Writable> {
    let mut out = Vec::new();
    for s in &schema.sections {
        for f in &s.fields {
            if f.access.writable() {
                out.push(Writable { base_oid: f.oid.clone(), widget: f.widget.as_str().to_string() });
            }
        }
        for g in &s.grids {
            for c in &g.columns {
                if c.access.writable() {
                    out.push(Writable { base_oid: c.oid.clone(), widget: c.widget.as_str().to_string() });
                }
            }
        }
    }
    out
}

/// The writable whose base OID is the longest prefix of `oid` (an object OID or
/// one of its instances), or `None` when the schema does not let it be written.
pub fn find_writable<'a>(writables: &'a [Writable], oid: &str) -> Option<&'a Writable> {
    writables
        .iter()
        .filter(|w| !w.base_oid.is_empty())
        .filter(|w| oid == w.base_oid || oid.starts_with(&format!("{}.", w.base_oid)))
        .max_by_key(|w| w.base_oid.len())
}

/// The audit trail. One per process, owned by the HTTP API (the only writer).
pub struct PushLog {
    path: PathBuf,
    lock: Mutex<()>,
}

impl PushLog {
    pub fn new(path: impl Into<PathBuf>) -> PushLog {
        PushLog { path: path.into(), lock: Mutex::new(()) }
    }

    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    fn open(&self) -> Result<std::fs::File, String> {
        if let Some(dir) = self.path.parent() {
            if !dir.as_os_str().is_empty() {
                std::fs::create_dir_all(dir).map_err(|e| format!("push log {}: {e}", self.path.display()))?;
            }
        }
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .map_err(|e| format!("push log {}: {e}", self.path.display()))
    }

    /// Every entry, as OsApi's `/pushlog` answers: `{"entries":[…]}`, oldest
    /// first. A missing file is an empty log, not an error.
    pub fn entries_json(&self) -> String {
        let _guard = self.lock.lock().unwrap_or_else(|p| p.into_inner());
        let text = std::fs::read_to_string(&self.path).unwrap_or_default();
        let lines: Vec<&str> = text
            .lines()
            .map(str::trim)
            .filter(|l| l.starts_with('{') && l.ends_with('}'))
            .collect();
        format!("{{\"entries\":[{}]}}", lines.join(","))
    }
}

/// Who asked. Only the HTTP API (the softapp, after a person confirmed the
/// diff) writes; the bus `…/set` path was removed (LOOSE-snmp-bus-set). The
/// field stays in the log so an older `"via":"bus"` line still reads.
#[derive(Clone, Copy, Debug)]
pub enum Via {
    Http,
}

impl Via {
    fn as_str(self) -> &'static str {
        match self {
            Via::Http => "http",
        }
    }
}

/// What a confirmed write returns: what was there, and what the switch now reads.
#[derive(Debug)]
pub struct Written {
    pub old_value: Option<String>,
    pub read_back: String,
}

/// Read, SET, read again, log — the only path to [`Snmp::set`] in this crate.
///
/// `oid` is the INSTANCE to set (a scalar's `….0`, or a table cell);
/// `object_oid` is what the schema is asked about (the same OID or its object).
pub fn confirmed_write(
    snmp: &Snmp,
    log: &PushLog,
    writables: &[Writable],
    object_oid: &str,
    oid: &str,
    value: &str,
    via: Via,
) -> Result<Written, String> {
    let Some(w) = find_writable(writables, object_oid) else {
        return Err(format!("{object_oid} is not a writable parameter of this MIB"));
    };
    let Some(kind) = set_kind(&w.widget) else {
        return Err(format!("widget '{}' is read-only", w.widget));
    };
    // No log, no write: open it before anything leaves for the switch.
    let _guard = log.lock.lock().unwrap_or_else(|p| p.into_inner());
    let mut file = log.open().map_err(|e| format!("write refused, it could not be logged: {e}"))?;

    let old_value = snmp.get(oid).ok();
    let outcome = snmp.set(oid, kind, value).map(|echo| snmp.get(oid).unwrap_or(echo));

    let entry = Json::Obj(vec![
        ("timestamp".into(), Json::Str(utc_now())),
        // No inventory id here: identity is serial/MAC, never an address, and
        // this engine knows only the address. Null rather than a guess.
        ("switch_id".into(), Json::Null),
        ("switch_host".into(), Json::Str(snmp.host.clone())),
        ("endpoint".into(), Json::Str(oid.to_string())),
        ("old_value".into(), old_value.clone().map(Json::Str).unwrap_or(Json::Null)),
        ("new_value".into(), Json::Str(value.to_string())),
        ("result".into(), Json::Str(match &outcome {
            Ok(_) => "success".to_string(),
            Err(e) => e.clone(),
        })),
        ("read_back".into(), outcome.as_ref().ok().cloned().map(Json::Str).unwrap_or(Json::Null)),
        ("widget".into(), Json::Str(w.widget.clone())),
        ("via".into(), Json::Str(via.as_str().into())),
    ]);
    let line = format!("{}\n", entry.to_line());
    if let Err(e) = file.write_all(line.as_bytes()) {
        // The switch already changed (or refused); say so loudly — the record
        // is the thing that was lost, and that must not be silent.
        apk_plugin_runner::elog!(error, "🛑 [snmp] PUSH LOG WRITE FAILED for {oid} on {}: {e}", snmp.host);
    }
    outcome.map(|read_back| Written { old_value, read_back })
}

/// `YYYY-MM-DDTHH:MM:SSZ`, UTC, from the system clock — no chrono.
pub fn utc_now() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    utc(secs)
}

fn utc(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::parse;
    use crate::schema;

    const MINI: &str = r#"
        T DEFINITIONS ::= BEGIN
        enterprises OBJECT IDENTIFIER ::= { iso 0 }
        trendnet OBJECT IDENTIFIER ::= { enterprises 28866 }
        products OBJECT IDENTIFIER ::= { trendnet 2 }
        teg OBJECT IDENTIFIER ::= { products 11 }
        igs OBJECT IDENTIFIER ::= { teg 22 }
        igsStatus OBJECT-TYPE SYNTAX INTEGER { enabled(1), disabled(2) }
            ACCESS read-write STATUS mandatory DESCRIPTION "onoff" ::= { igs 2 }
        igsVer OBJECT-TYPE SYNTAX INTEGER { enabled(1), disabled(2) }
            ACCESS read-only STATUS mandatory DESCRIPTION "ro" ::= { igs 3 }
        END
    "#;

    #[test]
    fn only_writable_objects_are_collected() {
        let sch = schema::build(&parse(MINI));
        let w = collect_writables(&sch);
        // igsStatus is read-write; igsVer is read-only
        assert_eq!(w.len(), 1);
        assert!(w[0].base_oid.ends_with(".22.2"));
        assert_eq!(w[0].widget, "toggle");
        // an instance of the object finds it; the read-only sibling does not
        let inst = format!("{}.0", w[0].base_oid);
        assert!(find_writable(&w, &inst).is_some());
        assert!(find_writable(&w, &w[0].base_oid.replace(".22.2", ".22.3")).is_none());
        assert!(find_writable(&w, &format!("{}0", w[0].base_oid)).is_none(), "a lookalike prefix is not the object");
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("apk-snmp-pushlog-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("pushlog.jsonl")
    }

    /// A refused write (not writable per the schema) never reaches SNMP and
    /// never becomes a log line; a write that FAILS at the switch is logged
    /// with its error — the same rule as log_push.
    #[test]
    fn a_failed_write_is_logged_and_a_refused_one_is_not() {
        let sch = schema::build(&parse(MINI));
        let w = collect_writables(&sch);
        let path = scratch("failed");
        let log = PushLog::new(&path);
        // An address nothing answers on, with no retries: the SET fails fast
        // (or snmpset is absent) — either way it is a failure to record.
        let snmp = Snmp { host: "127.0.0.1:1".into(), timeout: 1, retries: 0, ..Default::default() };

        let ro = w[0].base_oid.replace(".22.2", ".22.3");
        assert!(confirmed_write(&snmp, &log, &w, &ro, &ro, "1", Via::Http).is_err());
        assert_eq!(log.entries_json(), r#"{"entries":[]}"#, "a refusal is not a push");

        let inst = format!("{}.0", w[0].base_oid);
        assert!(confirmed_write(&snmp, &log, &w, &w[0].base_oid, &inst, "2", Via::Http).is_err());
        let text = log.entries_json();
        assert!(text.starts_with(r#"{"entries":[{"timestamp":""#), "{text}");
        assert!(text.contains(&format!(r#""endpoint":"{inst}""#)));
        assert!(text.contains(r#""new_value":"2""#));
        assert!(text.contains(r#""via":"http""#));
        assert!(!text.contains(r#""result":"success""#));
        assert!(!text.to_lowercase().contains("private"), "the RW community is never logged");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// No log, no write: an unopenable log refuses before SNMP is touched.
    #[test]
    fn an_unwritable_log_refuses_the_write() {
        let sch = schema::build(&parse(MINI));
        let w = collect_writables(&sch);
        let blocker = scratch("blocked");
        std::fs::create_dir_all(blocker.parent().unwrap()).unwrap();
        std::fs::write(blocker.parent().unwrap().join("file"), "x").unwrap();
        // a path UNDER a regular file can never be created
        let log = PushLog::new(blocker.parent().unwrap().join("file").join("pushlog.jsonl"));
        let snmp = Snmp { host: "127.0.0.1:1".into(), timeout: 1, retries: 0, ..Default::default() };
        let err = confirmed_write(&snmp, &log, &w, &w[0].base_oid, &w[0].base_oid, "1", Via::Http).unwrap_err();
        assert!(err.starts_with("write refused, it could not be logged"), "{err}");
        let _ = std::fs::remove_dir_all(blocker.parent().unwrap());
    }

    #[test]
    fn utc_is_iso_8601() {
        assert_eq!(utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc(1_793_318_400), "2026-10-30T00:00:00Z");
        assert_eq!(utc(951_782_400 + 3661), "2000-02-29T01:01:01Z");
    }
}

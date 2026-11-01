// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Live SNMP, for the gateway — GET, WALK and SET against a real switch.
//!
//! IT SHELLS OUT TO net-snmp RATHER THAN SPEAKING BER ITSELF, and that is a
//! deliberate trade for the first cut: `snmpget`/`snmpbulkwalk`/`snmpset` are
//! present on every bench and in the image, they already handle v2c, timeouts
//! and every value type, and — the point — they can WRITE, which the read-only
//! `apkaudio-trendnet` deliberately cannot. Rolling native BER (so the gateway
//! needs no external binary in its container) is a clean later swap behind this
//! same [`Snmp`] surface. Nothing here is device-specific.

use std::process::Command;

/// A switch to talk to: address plus the two communities.
#[derive(Clone, Debug)]
pub struct Snmp {
    pub host: String,
    /// Read community (`public` is the factory default on this range).
    pub ro: String,
    /// Write community (`private`) — required for [`Snmp::set`].
    pub rw: String,
    /// Per-request timeout, seconds.
    pub timeout: u32,
    /// Retries after the first try.
    pub retries: u32,
}

/// One `(oid, value)` pair read back from the wire.
#[derive(Debug, Clone)]
pub struct VarBind {
    pub oid: String,
    pub value: String,
}

impl Default for Snmp {
    fn default() -> Self {
        Snmp {
            host: "127.0.0.1".into(),
            ro: "public".into(),
            rw: "private".into(),
            timeout: 2,
            retries: 1,
        }
    }
}

impl Snmp {
    fn common(&self, cmd: &mut Command, community: &str) {
        cmd.arg("-v2c")
            .arg("-c")
            .arg(community)
            .arg("-t")
            .arg(self.timeout.to_string())
            .arg("-r")
            .arg(self.retries.to_string());
    }

    /// One scalar. `-OvQ`: value only, quiet, so the reply is the bare value.
    pub fn get(&self, oid: &str) -> Result<String, String> {
        let mut cmd = Command::new("snmpget");
        self.common(&mut cmd, &self.ro);
        cmd.arg("-OvQ").arg(&self.host).arg(oid);
        run(cmd).map(|s| s.trim().trim_matches('"').to_string())
    }

    /// One scalar with every OCTET STRING printed as hex (`-Oqvx`), for the
    /// identity reads: a base MAC is six raw octets, and printed as text it is
    /// whatever those bytes happen to spell. `Ok(None)` when the agent says the
    /// object is not there (`noSuchObject` / `noSuchInstance`, which net-snmp
    /// prints with exit status 0).
    pub fn get_hex(&self, oid: &str) -> Result<Option<String>, String> {
        let mut cmd = Command::new("snmpget");
        self.common(&mut cmd, &self.ro);
        cmd.arg("-Oqvx").arg(&self.host).arg(oid);
        let out = run(cmd)?;
        let value = out.trim().trim_matches('"').to_string();
        Ok(if is_absent(&value) { None } else { Some(value) })
    }

    /// Walk a subtree. `-OQn`: numeric OIDs, quiet `oid = value` per line.
    ///
    /// GETNEXT (`snmpwalk`), NOT GETBULK. `snmpbulkwalk` is faster but a real
    /// switch proved why it cannot be the default: the TEG-240WS C1/C2 agent
    /// times out on GETBULK and answers GETNEXT perfectly. Old agents are the
    /// common case for "every switch ever", so the gateway walks the way all of
    /// them answer and pays the round-trips.
    pub fn walk(&self, oid: &str) -> Result<Vec<VarBind>, String> {
        let mut cmd = Command::new("snmpwalk");
        self.common(&mut cmd, &self.ro);
        cmd.arg("-OQn").arg(&self.host).arg(oid);
        let out = run(cmd)?;
        Ok(out
            .lines()
            .filter_map(|line| {
                let (o, v) = line.split_once('=')?;
                Some(VarBind {
                    oid: o.trim().trim_start_matches('.').to_string(),
                    value: v.trim().trim_matches('"').to_string(),
                })
            })
            .collect())
    }

    /// Write one object. `kind` is the net-snmp type letter derived from the
    /// schema widget by [`set_kind`]. Uses the RW community.
    ///
    /// THIS CHANGES A LIVE SWITCH. The caller is the only guard; the gateway
    /// only ever calls it from an explicit POST /api/set.
    pub fn set(&self, oid: &str, kind: char, value: &str) -> Result<String, String> {
        let mut cmd = Command::new("snmpset");
        self.common(&mut cmd, &self.rw);
        cmd.arg("-OvQ")
            .arg(&self.host)
            .arg(oid)
            .arg(kind.to_string())
            .arg(value);
        run(cmd).map(|s| s.trim().trim_matches('"').to_string())
    }
}

/// The net-snmp SET type letter for a schema widget name.
///
/// `i` integer · `s` string · `a` IPv4 · `x` hex-string (the PortList bitmap) ·
/// `u` unsigned. Anything else is refused so the gateway never guesses a type
/// for a write it cannot describe.
pub fn set_kind(widget: &str) -> Option<char> {
    match widget {
        "number" | "select" | "toggle" => Some('i'),
        "text" => Some('s'),
        "ip" => Some('a'),
        "portlist" => Some('x'),
        _ => None,
    }
}

/// net-snmp's words for "this agent has no such object", printed as a value.
pub fn is_absent(value: &str) -> bool {
    let v = value.trim();
    v.is_empty() || v.starts_with("No Such") || v.starts_with("No more variables")
}

fn run(mut cmd: Command) -> Result<String, String> {
    let out = cmd
        .output()
        .map_err(|e| format!("{}: {e}", cmd.get_program().to_string_lossy()))?;
    if out.status.success() {
        // TRAFFIC, counted for the loopback telemetry (ROAD-3478): net-snmp
        // exits 0 only when the agent answered, so this is one SNMP response
        // taken off the wire. A timeout or a refusal lands below, uncounted.
        apk_plugin_runner::loopback::packet_received();
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        let sout = String::from_utf8_lossy(&out.stdout);
        Err(format!("{}{}", err.trim(), sout.trim()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_kind_maps_widgets_and_refuses_unknowns() {
        assert_eq!(set_kind("toggle"), Some('i'));
        assert_eq!(set_kind("select"), Some('i'));
        assert_eq!(set_kind("text"), Some('s'));
        assert_eq!(set_kind("ip"), Some('a'));
        assert_eq!(set_kind("portlist"), Some('x'));
        // read-only widgets and counters are not writable
        assert_eq!(set_kind("badge"), None);
        assert_eq!(set_kind("counter"), None);
        assert_eq!(set_kind("number-ro"), None);
    }

    #[test]
    fn an_absent_object_is_not_a_value() {
        assert!(is_absent("No Such Object available on this agent at this OID"));
        assert!(is_absent("No Such Instance currently exists at this OID"));
        assert!(is_absent(""));
        assert!(!is_absent("00 1B 21 3A 4F 5E"));
    }
}

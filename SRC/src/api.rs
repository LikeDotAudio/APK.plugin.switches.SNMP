// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! `APK.audio/System/Protocols/snmp/incoming/api` — this plugin describing itself.
//!
//! THE SAME TWELVE TOP-LEVEL KEYS every other plugin publishes (PLAN-3402.01).
//! The Rust plugins get the document from apk-plugin-runner's `api.rs`; the
//! Python ones from `apk_plugin_api.py`; the node's one gateway (`GET /plugins`)
//! reads them all. Until this module existed SNMP published only its own
//! `_describe`, so to the gateway it did not exist even while it ran.
//!
//! WHY IT IS BUILT HERE AND NOT TAKEN FROM THE RUNNER. This crate keeps the
//! zero-dependency, offline-building promise its Cargo.toml states — no
//! crates.io fetch, so no `apkaudio-contracts` and no `serde_json`. The topic is
//! the one `apkaudio_contracts::baremetal_io::module_api("snmp")` builds
//! (`<root>/System/Protocols/<token>/incoming/api`, retained) and the refresh
//! press is `outgoing/api_get`, spelled here as the Python mirror spells them.
//! `the_document_keeps_the_runners_keys` reads the runner's `api.rs` from the
//! tree and fails when the two drift.
//!
//! THE CONTRACT VERSION IS SPELLED, AND CHECKED. `CONTRACT_VERSION` below is
//! `apkaudio_contracts::CONTRACT_VERSION` (the contracts crate's package
//! version) written out, the way `apk_plugin_api.py`'s mirror carries it;
//! `the_contract_version_is_the_contracts_crates` reads
//! `contracts/rust/Cargo.toml` off the tree and fails when they drift.
//!
//! WHERE A BROWSER GOES. `config.value.snmp.ui_path` / `api_path` name the
//! gateway paths, the shape AES67 publishes (`config.value.aes67.ui_path`) and
//! `OS.plugins()` tells an app to look for — so the switch UI is found from the
//! API and never from a port. This engine serves no page: Portal-Gateway
//! redirects `ui_path` to the NETWORK.Switch softapp (Caddyfile `@snmp_ui`).
//!
//! PRESENCE IS MEASURED, NOT ASSUMED. `presence.online_devices` is 1 only
//! while the switch has ANSWERED a walk within [`TRUST_WINDOW`] (five minutes,
//! the bench's trust decay); a switch that times out is dead, not "probably
//! there". The bridge stamps each answered walk and republishes this document
//! whenever the count flips (`bridge.rs`).
//!
//! HONEST NULLS. There is no runner here, so no stall watchdog and no health
//! file; those fields are `null` rather than a threshold that governs nothing —
//! the same answer `apk_plugin_api.py` gives.

use crate::schema::Json;
use std::time::{Duration, Instant};

/// The module token on the bus.
pub const TOKEN: &str = "snmp";
/// The modules' root, as `apkaudio_contracts::baremetal_io` spells it.
pub const MODULE_ROOT: &str = "APK.audio/System/Protocols";
/// `apkaudio_contracts::CONTRACT_VERSION`, spelled (see the module note).
pub const CONTRACT_VERSION: &str = "0.1.0";
/// The gateway prefix this plugin lives under on the node's one published port.
pub const ROUTER_PREFIX: &str = "/plugins/snmp";

/// Where a browser opens the switch UI: the gateway redirects it to the
/// NETWORK.Switch softapp.
pub fn ui_path() -> String {
    format!("{ROUTER_PREFIX}/ui/")
}

/// Where a client calls this engine's JSON API.
pub fn api_path() -> String {
    format!("{ROUTER_PREFIX}/api/")
}

/// `…/snmp/incoming/api` — retained (a conclusion).
pub fn api_topic() -> String {
    format!("{MODULE_ROOT}/{TOKEN}/incoming/api")
}

/// `…/snmp/outgoing/api_get` — not retained (a gesture).
pub fn api_get_topic() -> String {
    format!("{MODULE_ROOT}/{TOKEN}/outgoing/api_get")
}

/// How long one answered walk keeps the switch counted online. Unreachable is
/// dead: nothing unverified for five minutes is trusted.
pub const TRUST_WINDOW: Duration = Duration::from_secs(300);

/// Devices this plugin holds online: the one switch, if it answered within
/// [`TRUST_WINDOW`] of `now`; otherwise none.
pub fn online_devices(last_answer: Option<Instant>, now: Instant) -> i64 {
    match last_answer {
        Some(t) if now.saturating_duration_since(t) <= TRUST_WINDOW => 1,
        _ => 0,
    }
}

/// What the bridge knows about itself when it publishes.
pub struct Facts<'a> {
    pub broker_host: &'a str,
    pub broker_port: u16,
    pub prefix: &'a str,
    pub switch: &'a str,
    pub mib_module: &'a str,
    pub poll_secs: u64,
    pub writable: usize,
    pub started: Instant,
    /// When the switch last answered a walk; `None` if it never has.
    pub last_answer: Option<Instant>,
}

fn s(v: &str) -> Json {
    Json::Str(v.to_string())
}

fn env(name: &str) -> Json {
    match std::env::var(name) {
        Ok(v) if !v.is_empty() => Json::Str(v),
        _ => Json::Null,
    }
}

fn spot(leaf: &str, direction: &str, retained: bool) -> Json {
    Json::Obj(vec![
        ("leaf".into(), s(leaf)),
        ("direction".into(), s(direction)),
        ("retained".into(), Json::Bool(retained)),
    ])
}

/// The whole self-description. Keys in the order `api.rs` writes them.
pub fn document(f: &Facts) -> Json {
    Json::Obj(vec![
        ("token".into(), s(TOKEN)),
        ("kind".into(), s("plugin")),
        ("pod".into(), s("POD.THICK")),
        ("siblings".into(), Json::Arr(vec![])),
        (
            "build".into(),
            Json::Obj(vec![
                // No runner is linked, so there is no runner version — null.
                ("runner_version".into(), Json::Null),
                ("plugin_crate".into(), s(env!("CARGO_PKG_NAME"))),
                ("plugin_version".into(), s(env!("CARGO_PKG_VERSION"))),
                ("contract_version".into(), s(CONTRACT_VERSION)),
                ("image_rev".into(), env("APK_IMAGE_REV")),
                ("node".into(), env("APK_NODE")),
            ]),
        ),
        (
            "process".into(),
            Json::Obj(vec![
                ("pid".into(), Json::Num(std::process::id() as i64)),
                ("uptime_s".into(), Json::Num(f.started.elapsed().as_secs() as i64)),
                ("agents".into(), Json::Arr(vec![s("snmp-mqtt-bridge"), s("http")])),
            ]),
        ),
        (
            "liveness".into(),
            Json::Obj(vec![
                ("last_tick_age_s".into(), Json::Null),
                ("stall_after_s".into(), Json::Null),
                ("tick_s".into(), Json::Num(f.poll_secs as i64)),
                ("stall_detection".into(), Json::Bool(false)),
                ("health_file".into(), Json::Null),
            ]),
        ),
        (
            "broker".into(),
            Json::Obj(vec![
                ("host".into(), s(f.broker_host)),
                ("port".into(), Json::Num(f.broker_port as i64)),
                // This client never sends credentials (mqtt.rs CONNECT).
                ("authenticated".into(), Json::Bool(false)),
                ("ours".into(), Json::Null),
            ]),
        ),
        (
            "config".into(),
            Json::Obj(vec![
                ("source".into(), s("environment")),
                (
                    "value".into(),
                    // One section named for the token, as a runner plugin's
                    // config.ini arrives (`config.value.aes67.ui_path`).
                    Json::Obj(vec![(
                        TOKEN.into(),
                        Json::Obj(vec![
                            ("switch".into(), s(f.switch)),
                            ("prefix".into(), s(f.prefix)),
                            ("mib_module".into(), s(f.mib_module)),
                            ("poll_secs".into(), Json::Num(f.poll_secs as i64)),
                            ("writable_objects".into(), Json::Num(f.writable as i64)),
                            ("ui_path".into(), s(&ui_path())),
                            ("api_path".into(), s(&api_path())),
                        ]),
                    )]),
                ),
            ]),
        ),
        (
            "presence".into(),
            Json::Obj(vec![("online_devices".into(), Json::Num(online_devices(f.last_answer, Instant::now())))]),
        ),
        ("selftest".into(), Json::Obj(vec![("engaged".into(), Json::Bool(false))])),
        (
            "topics".into(),
            Json::Obj(vec![
                (api_topic(), spot("api", "incoming", true)),
                (api_get_topic(), spot("api_get", "outgoing", false)),
            ]),
        ),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts() -> Facts<'static> {
        Facts {
            broker_host: "broker",
            broker_port: 1883,
            prefix: "APK.audio/System/Protocols/snmp",
            switch: "44.44.44.155",
            mib_module: "TEG-240WS-MIB",
            poll_secs: 15,
            writable: 3,
            started: Instant::now(),
            last_answer: None,
        }
    }

    fn keys(doc: &Json) -> Vec<String> {
        match doc {
            Json::Obj(fields) => fields.iter().map(|(k, _)| k.clone()).collect(),
            _ => vec![],
        }
    }

    /// A switch that never answered, or last answered longer ago than the
    /// trust window, is not online — the count is no longer a constant.
    #[test]
    fn online_only_while_the_switch_answered_within_the_window() {
        let now = Instant::now();
        assert_eq!(online_devices(None, now), 0);
        assert_eq!(online_devices(Some(now), now), 1);
        if let Some(stale) = now.checked_sub(TRUST_WINDOW + Duration::from_secs(1)) {
            assert_eq!(online_devices(Some(stale), now), 0);
        }
        let never = document(&facts()).to_pretty();
        assert!(never.contains("\"online_devices\": 0"), "{never}");
        let answered = document(&Facts { last_answer: Some(Instant::now()), ..facts() }).to_pretty();
        assert!(answered.contains("\"online_devices\": 1"), "{answered}");
    }

    #[test]
    fn the_topics_are_the_contracts() {
        assert_eq!(api_topic(), "APK.audio/System/Protocols/snmp/incoming/api");
        assert_eq!(api_get_topic(), "APK.audio/System/Protocols/snmp/outgoing/api_get");
    }

    /// The runner's `api.rs` is the reference shape. Read it off the tree, the
    /// way `RUNNER/python/check-api-shape.py` does, so a key added there and
    /// not here fails this crate's own tests.
    #[test]
    fn the_document_keeps_the_runners_keys() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../DISCOVERY.Engine/SRC/RUNNER/src/api.rs");
        let Ok(source) = std::fs::read_to_string(path) else {
            eprintln!("runner api.rs not in this checkout ({path}); shape not compared");
            return;
        };
        let body = source.splitn(2, "json!({").nth(1).unwrap().split("\n}\n").next().unwrap();
        let rust: Vec<String> = body
            .lines()
            .filter(|l| l.starts_with("        \"") && !l.starts_with("         "))
            .filter_map(|l| l.trim().strip_prefix('"').and_then(|l| l.split('"').next()).map(str::to_string))
            .collect();
        assert_eq!(rust.len(), 12, "read {rust:?} out of api.rs");
        let mut ours = keys(&document(&facts()));
        let mut theirs = rust.clone();
        ours.sort();
        theirs.sort();
        assert_eq!(ours, theirs);
    }

    #[test]
    fn build_names_this_crate_and_no_secret_is_published() {
        let text = document(&facts()).to_pretty();
        assert!(text.contains("\"plugin_version\""));
        assert!(text.contains(&format!("\"contract_version\": \"{CONTRACT_VERSION}\"")));
        assert!(text.contains("\"ui_path\": \"/plugins/snmp/ui/\""), "{text}");
        assert!(text.contains("\"api_path\": \"/plugins/snmp/api/\""), "{text}");
        assert!(!text.to_lowercase().contains("private"), "the RW community must never be published");
    }

    /// The spelled `CONTRACT_VERSION` is the contracts crate's version. Read
    /// off the tree like the runner's keys above; skipped outside the monorepo.
    #[test]
    fn the_contract_version_is_the_contracts_crates() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../../contracts/rust/Cargo.toml");
        let Ok(toml) = std::fs::read_to_string(path) else {
            eprintln!("contracts/rust/Cargo.toml not in this checkout ({path}); version not compared");
            return;
        };
        let version = toml
            .lines()
            .skip_while(|l| l.trim() != "[package]")
            .find_map(|l| l.trim().strip_prefix("version").map(|v| v.trim_start_matches([' ', '=']).trim_matches('"').to_string()))
            .expect("[package] version in contracts/rust/Cargo.toml");
        assert_eq!(CONTRACT_VERSION, version);
    }
}

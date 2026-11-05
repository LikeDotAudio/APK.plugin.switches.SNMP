// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! `[snmp]` in config.ini — every tunable both agents read, parsed once.
//!
//! THE FILE, NOT THE ENVIRONMENT. This plugin used to take its switch, poll
//! interval and topic prefix from flags and env (`SWITCH_HOST`, `POLL_SECS`,
//! `MQTT_PREFIX`), so what it was configured with was on no bus at all and the
//! prefix could be moved off the contract's family by a compose line. Now the
//! runner publishes this file retained and the agents read the same text
//! ([`config_text`]), so `config.value.snmp` IS what the agent runs with.
//!
//! The two community strings are the exception, and on purpose: the file is
//! published, a community is a password ([`communities_from_env`]).

use std::time::Duration;

/// The compiled-in config.ini — a self test and the agents read the same text.
pub const CONFIG_INI: &str = include_str!("../config.ini");

/// The gateway prefix this plugin lives under on the node's one published port
/// (`/plugins/<token>`). Portal-Gateway keeps it on the path, so the routes
/// strip it themselves; `api_path` must sit under it. `ui_path` is the
/// NETWORK.Switch softapp's own page (any absolute path).
pub const ROUTER_PREFIX: &str = "/plugins/snmp";

/// Every tunable, from `[snmp]`.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    /// Only a hint: where the switch answered last ([`crate::locate`]).
    pub switch_host: String,
    /// What the switch IS: its base MAC, canonical (`00:14:d1:1e:a0:5f`).
    pub switch_mac: String,
    /// The retained device records the switch's current address is read from.
    pub switch_seen_on: String,
    /// How long discovery's word on the address is believed unrepeated: the
    /// runner's `presence_inactive_after_s`, the house five minutes.
    pub trust: Duration,
    pub mib_file: String,
    pub poll: Duration,
    pub snmp_timeout_s: u32,
    pub snmp_retries: u32,
    pub http_bind: String,
    pub pushlog: String,
    pub ui_path: String,
    pub api_path: String,
    /// The MIB table whose rows are the front-panel ports, when the MIB does
    /// not document one by ifIndex / ifNumber ([`crate::schema::port_table`]).
    /// `None` (the key left empty): the schema decides.
    pub port_table: Option<String>,
}

/// The text the runner published: `APK_PLUGIN_CONFIG`'s file when one is named
/// (the runner publishes that file instead of the compiled-in one), else
/// [`CONFIG_INI`]. One rule in both places, so the bus never describes one
/// switch while the agent polls another.
pub fn config_text() -> Result<String, String> {
    match std::env::var("APK_PLUGIN_CONFIG") {
        Ok(path) if !path.trim().is_empty() => {
            std::fs::read_to_string(&path).map_err(|e| format!("APK_PLUGIN_CONFIG={path}: {e}"))
        }
        _ => Ok(CONFIG_INI.to_string()),
    }
}

/// `(read, write)` communities: `SNMP_RO` / `SNMP_RW`, else the net-snmp
/// factory defaults `public` / `private`. Never in config.ini, never on the bus.
pub fn communities_from_env() -> (String, String) {
    let pick = |name: &str, default: &str| {
        std::env::var(name).ok().filter(|v| !v.trim().is_empty()).unwrap_or_else(|| default.to_string())
    };
    (pick("SNMP_RO", "public"), pick("SNMP_RW", "private"))
}

impl Settings {
    /// Parse `[snmp]` out of an ini text. A missing or malformed key is named,
    /// rather than a value guessed.
    pub fn from_ini(text: &str) -> Result<Settings, String> {
        let mut in_section = false;
        let mut keys: Vec<(String, String)> = Vec::new();
        for line in text.lines().map(str::trim) {
            if line.starts_with('[') {
                in_section = line == format!("[{}]", crate::self_test::MODULE);
                continue;
            }
            if !in_section || line.is_empty() || line.starts_with(';') || line.starts_with('#') {
                continue;
            }
            if let Some((key, value)) = line.split_once('=') {
                keys.push((key.trim().to_string(), value.trim().to_string()));
            }
        }
        let get = |key: &str| -> Result<String, String> {
            keys.iter()
                .rev()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.clone())
                .filter(|v| !v.is_empty())
                .ok_or_else(|| format!("config.ini [snmp] declares no {key}"))
        };
        let whole = |key: &str| -> Result<u64, String> {
            let v = get(key)?;
            v.parse::<u64>().map_err(|_| format!("{key} = {v} is not a whole number"))
        };

        let poll_s = whole("poll_s")?;
        if poll_s == 0 {
            return Err("poll_s = 0 would walk the switch in a busy loop".into());
        }
        let snmp_timeout_s = whole("snmp_timeout_s")?;
        if snmp_timeout_s == 0 {
            return Err("snmp_timeout_s = 0 would time every request out".into());
        }
        let http_bind = get("http_bind")?;
        if http_bind.parse::<std::net::SocketAddr>().is_err() {
            return Err(format!("http_bind = {http_bind} is not an address:port"));
        }
        let under_prefix = |key: &str| -> Result<String, String> {
            let v = get(key)?;
            if v.starts_with(&format!("{ROUTER_PREFIX}/")) {
                Ok(v)
            } else {
                Err(format!("{key} = {v} is not under the gateway prefix {ROUTER_PREFIX}/"))
            }
        };
        let trust = Duration::from_secs(whole("presence_inactive_after_s")?);
        Ok(Settings {
            trust,
            switch_host: get("switch_host")?,
            switch_mac: {
                let v = get("switch_mac")?;
                crate::identity::parse_mac(&v).ok_or_else(|| format!("switch_mac = {v} is not a MAC"))?
            },
            switch_seen_on: {
                let v = get("switch_seen_on")?;
                if !v.starts_with("APK.audio/") || v.contains('#') {
                    return Err(format!("switch_seen_on = {v} is not a single-level filter under APK.audio/"));
                }
                v
            },
            mib_file: get("mib_file")?,
            poll: Duration::from_secs(poll_s),
            snmp_timeout_s: snmp_timeout_s as u32,
            snmp_retries: whole("snmp_retries")? as u32,
            http_bind,
            pushlog: get("pushlog")?,
            ui_path: {
                let v = get("ui_path")?;
                if !v.starts_with('/') || v.contains("://") {
                    return Err(format!("ui_path = {v} is not an absolute path on this node"));
                }
                v
            },
            api_path: under_prefix("api_path")?,
            port_table: keys
                .iter()
                .rev()
                .find(|(k, _)| k == "port_table")
                .map(|(_, v)| v.clone())
                .filter(|v| !v.is_empty()),
        })
    }

    /// The loaded settings, or the reason they are not — said once, loudly, by
    /// the agent that asked.
    pub fn load() -> Result<Settings, String> {
        Settings::from_ini(&config_text()?)
    }

    /// The switch these settings front, with the communities from the
    /// environment.
    pub fn snmp(&self) -> crate::snmp::Snmp {
        let (ro, rw) = communities_from_env();
        crate::snmp::Snmp {
            host: self.switch_host.clone(),
            ro,
            rw,
            timeout: self.snmp_timeout_s,
            retries: self.snmp_retries,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The manifest the binary compiles in parses, declares the loopback port
    /// and lists every key of config.ini's [snmp] as read (ROAD-3478).
    #[test]
    fn the_compiled_in_manifest_parses_and_reads_every_config_key() {
        let manifest = apkaudio_contracts::embedded_manifest!().expect("agent.toml parses");
        assert_eq!(manifest.name, "snmp");
        assert_eq!(manifest.telemetry_port, 8215);
        let config = apk_plugin_runner::ini_to_json(include_str!("../config.ini"));
        let keys: Vec<&str> = config["snmp"].as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(manifest.unread_config_keys(keys), Some(0), "a [snmp] key nothing reads");
    }

    #[test]
    fn the_compiled_in_config_parses() {
        let s = Settings::from_ini(CONFIG_INI).expect("config.ini parses");
        assert_eq!(s.poll, Duration::from_secs(15));
        // W07 #14: the UI is the softapp itself, not a gateway redirect.
        assert_eq!(s.ui_path, "/APK:Softapps/HARDWARE_AND_NETWORK/NETWORK.Switch/SWITCH/index.html");
        assert_eq!(s.api_path, "/plugins/snmp/api/");
        assert!(s.mib_file.ends_with(".mib"));
        // LOOSE-snmp-switch-by-mac: the switch is its MAC; the address a hint.
        assert_eq!(s.switch_mac, "00:14:d1:1e:a0:5f");
        assert_eq!(s.switch_seen_on, "APK.audio/System/Protocols/+/Device/+");
        // ROAD-3518: the TEG-240WS MIB documents its port table, so none is named.
        assert_eq!(s.port_table, None);
        let named = CONFIG_INI.replace("port_table =", "port_table = configPortTable");
        assert_eq!(Settings::from_ini(&named).unwrap().port_table.as_deref(), Some("configPortTable"));
    }

    #[test]
    fn a_missing_or_wrong_tunable_is_named_not_guessed() {
        let without = |key: &str| {
            CONFIG_INI
                .lines()
                .filter(|l| !l.trim_start().starts_with(&format!("{key} ")))
                .collect::<Vec<_>>()
                .join("\n")
        };
        for key in ["switch_host", "switch_mac", "switch_seen_on", "mib_file", "poll_s", "http_bind", "pushlog", "ui_path", "api_path"] {
            let err = Settings::from_ini(&without(key)).unwrap_err();
            assert!(err.contains(key), "{key}: {err}");
        }
        let zero = CONFIG_INI.replace("poll_s = 15", "poll_s = 0");
        assert!(Settings::from_ini(&zero).is_err());
        let relative = CONFIG_INI.replace("ui_path = /APK:Softapps", "ui_path = APK:Softapps");
        assert!(Settings::from_ini(&relative).unwrap_err().contains("ui_path"));
        let not_a_mac = CONFIG_INI.replace("switch_mac = 00:14:D1:1E:A0:5F", "switch_mac = 44.44.44.161");
        assert!(Settings::from_ini(&not_a_mac).unwrap_err().contains("switch_mac"));
        let outside = CONFIG_INI.replace("api_path = /plugins/snmp/api/", "api_path = /api/");
        assert!(Settings::from_ini(&outside).unwrap_err().contains("api_path"));
    }

    #[test]
    fn no_community_is_in_the_published_file() {
        let lower = CONFIG_INI.to_lowercase();
        for line in lower.lines().filter(|l| !l.trim_start().starts_with(';')) {
            assert!(!line.contains("community"), "{line}");
            assert!(!line.contains("private"), "{line}");
            assert!(!line.contains("public"), "{line}");
        }
    }
}

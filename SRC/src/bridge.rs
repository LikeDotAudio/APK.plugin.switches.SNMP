// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The MQTT ↔ SNMP bridge: broadcast what the switch says, apply what the bus asks.
//!
//! TWO DIRECTIONS, ONE SWITCH.
//!
//! *Outbound* — every poll the whole device subtree is walked once and each
//! parameter is published RETAINED at `{prefix}/{host}/{oid}`, but only when its
//! value CHANGED (the Discovery `_event` lesson: the bus carries state, not a
//! heartbeat). So the retained tree is always "what the switch is now", and a
//! subscriber that joins late gets it without waiting for a change.
//!
//! *Inbound* — a retained-free message on `{prefix}/{host}/{oid}/set` is a
//! request to WRITE. The bridge looks the OID up in the MIB-derived schema to
//! learn its type, does the SNMP SET, reads the value back and republishes the
//! read topic — so a change asked over MQTT is reflected on the switch AND back
//! on the bus, and a write to a read-only object is refused (its widget has no
//! SET type) before it touches the switch.
//!
//! Nothing here is vendor-specific: the schema decides which OIDs are writable
//! and how, and the schema came from whatever MIB was loaded.

use crate::mqtt;
use crate::schema::{self, UiSchema};
use crate::snmp::{set_kind, Snmp};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How the bridge is wired.
pub struct Config {
    pub mqtt_host: String,
    pub mqtt_port: u16,
    /// Topic root, e.g. `APK.audio/System/Protocols/snmp`.
    pub prefix: String,
    /// The switch's key in the topic (its host/address).
    pub host_key: String,
    /// Seconds between full walks.
    pub poll_secs: u64,
    /// MQTT keepalive seconds.
    pub keepalive: u16,
}

/// `incoming/api`, retained — see [`crate::api`]. Published on every connect
/// (the broker may have lost its retained store) and again on a live
/// `outgoing/api_get` press.
fn publish_api(client: &mqtt::Client, cfg: &Config, mib_module: &str, writable: usize, started: Instant) {
    let doc = crate::api::document(&crate::api::Facts {
        broker_host: &cfg.mqtt_host,
        broker_port: cfg.mqtt_port,
        prefix: &cfg.prefix,
        switch: &cfg.host_key,
        mib_module,
        poll_secs: cfg.poll_secs,
        writable,
        started,
    });
    client.publish(&crate::api::api_topic(), doc.to_pretty().as_bytes(), true).ok();
}

/// One writable object: its base OID and the widget that names its SET type.
struct Writable {
    base_oid: String,
    widget: String,
}

/// Start the bridge on its own threads and return immediately. It reconnects on
/// its own; a broker that is not up yet is retried, not fatal.
pub fn spawn(cfg: Config, snmp: Snmp, schema: Arc<UiSchema>) {
    let writables = Arc::new(collect_writables(&schema));
    let root = schema.root_oid.clone();
    let started = Instant::now();
    std::thread::Builder::new()
        .name("snmp-mqtt-bridge".into())
        .spawn(move || loop {
            match connect_and_run(&cfg, &snmp, &schema, &writables, &root, started) {
                Ok(()) => {}
                Err(e) => eprintln!("bridge: {e} — retrying in 5s"),
            }
            std::thread::sleep(Duration::from_secs(5));
        })
        .expect("spawn bridge");
}

fn connect_and_run(
    cfg: &Config,
    snmp: &Snmp,
    schema: &UiSchema,
    writables: &Arc<Vec<Writable>>,
    root: &str,
    started: Instant,
) -> Result<(), String> {
    let client_id = format!("apk-snmp-bridge-{}", cfg.host_key);
    let client = mqtt::Client::connect(&cfg.mqtt_host, cfg.mqtt_port, &client_id, cfg.keepalive)?;
    eprintln!(
        "bridge: connected to {}:{} — publishing under {}/{}/",
        cfg.mqtt_host, cfg.mqtt_port, cfg.prefix, cfg.host_key
    );

    // self-description, retained (the plugin-api-over-bus convention).
    let describe = schema::Json::Obj(vec![
        ("plugin".into(), schema::Json::Str("snmp".into())),
        ("module".into(), schema::Json::Str(schema.module.clone())),
        ("switch".into(), schema::Json::Str(cfg.host_key.clone())),
        ("rootOid".into(), schema::Json::Str(schema.root_oid.clone())),
        ("writable".into(), schema::Json::Num(writables.len() as i64)),
        (
            "readTopic".into(),
            schema::Json::Str(format!("{}/{}/<oid>", cfg.prefix, cfg.host_key)),
        ),
        (
            "setTopic".into(),
            schema::Json::Str(format!("{}/{}/<oid>/set", cfg.prefix, cfg.host_key)),
        ),
    ])
    .to_pretty();
    client
        .publish(&format!("{}/{}/_describe", cfg.prefix, cfg.host_key), describe.as_bytes(), true)
        .ok();

    // The plugin's own description, beside `_describe` (which is the switch's).
    publish_api(&client, cfg, &schema.module, writables.len(), started);

    // subscribe to write requests: {prefix}/{host}/+/set
    client.subscribe(&format!("{}/{}/+/set", cfg.prefix, cfg.host_key), 1)?;
    // packet id 2 (the second argument is the SUBSCRIBE packet id, not a QoS).
    client.subscribe(&crate::api::api_get_topic(), 2)?;

    // the incoming (set) handler runs on its own thread
    let cache: Arc<Mutex<HashMap<String, String>>> = Arc::new(Mutex::new(HashMap::new()));
    {
        let client = client.clone();
        let snmp = snmp.clone();
        let cfg_prefix = cfg.prefix.clone();
        let host_key = cfg.host_key.clone();
        let writables = writables.clone();
        let cache = cache.clone();
        let api_cfg = Config {
            mqtt_host: cfg.mqtt_host.clone(),
            mqtt_port: cfg.mqtt_port,
            prefix: cfg.prefix.clone(),
            host_key: cfg.host_key.clone(),
            poll_secs: cfg.poll_secs,
            keepalive: cfg.keepalive,
        };
        let api_module = schema.module.clone();
        std::thread::spawn(move || {
            client.clone().run_incoming(|msg| {
                if msg.topic == crate::api::api_get_topic() {
                    if !msg.retain {
                        publish_api(&client, &api_cfg, &api_module, writables.len(), started);
                    }
                    return;
                }
                handle_set(&client, &snmp, &cfg_prefix, &host_key, &writables, &cache, &msg);
            });
        });
    }

    // poll loop: walk the whole device, publish changes, keepalive with a ping.
    let mut last_ping = Instant::now();
    loop {
        match snmp.walk(root) {
            Ok(vbs) => {
                let mut cache = cache.lock().unwrap();
                for vb in vbs {
                    let changed = cache.get(&vb.oid).map(|v| v != &vb.value).unwrap_or(true);
                    if changed {
                        let topic = format!("{}/{}/{}", cfg.prefix, cfg.host_key, vb.oid);
                        if client.publish(&topic, vb.value.as_bytes(), true).is_err() {
                            return Err("publish failed — connection lost".into());
                        }
                        cache.insert(vb.oid, vb.value);
                    }
                }
            }
            Err(e) => eprintln!("bridge: walk failed: {e}"),
        }
        // keepalive
        if last_ping.elapsed() >= Duration::from_secs(cfg.keepalive as u64 / 2) {
            if client.ping().is_err() {
                return Err("ping failed — connection lost".into());
            }
            last_ping = Instant::now();
        }
        std::thread::sleep(Duration::from_secs(cfg.poll_secs));
    }
}

/// Apply one write request from the bus.
fn handle_set(
    client: &mqtt::Client,
    snmp: &Snmp,
    prefix: &str,
    host_key: &str,
    writables: &[Writable],
    cache: &Arc<Mutex<HashMap<String, String>>>,
    msg: &mqtt::Message,
) {
    // topic: {prefix}/{host}/{oid}/set  → pull out the oid segment
    let want = format!("{prefix}/{host_key}/");
    let Some(rest) = msg.topic.strip_prefix(&want) else { return };
    let Some(oid) = rest.strip_suffix("/set") else { return };
    let value = String::from_utf8_lossy(&msg.payload).trim().to_string();

    // find the writable whose base OID is the longest prefix of this instance
    let widget = writables
        .iter()
        .filter(|w| oid == w.base_oid || oid.starts_with(&format!("{}.", w.base_oid)))
        .max_by_key(|w| w.base_oid.len())
        .map(|w| w.widget.as_str());
    let err_topic = format!("{prefix}/{host_key}/{oid}/error");
    let Some(widget) = widget else {
        client.publish(&err_topic, b"oid is not a writable parameter", false).ok();
        return;
    };
    let Some(kind) = set_kind(widget) else {
        client
            .publish(&err_topic, format!("widget '{widget}' is read-only").as_bytes(), false)
            .ok();
        return;
    };

    match snmp.set(oid, kind, &value) {
        Ok(_) => {
            // read back and republish the truth, so the bus reflects the switch
            if let Ok(now) = snmp.get(oid) {
                let topic = format!("{prefix}/{host_key}/{oid}");
                client.publish(&topic, now.as_bytes(), true).ok();
                cache.lock().unwrap().insert(oid.to_string(), now);
            }
            client.publish(&err_topic, b"", true).ok(); // clear any prior error
        }
        Err(e) => {
            client.publish(&err_topic, format!("set failed: {e}").as_bytes(), false).ok();
        }
    }
}

/// Every writable object in the schema, base OID → widget, for the set lookup.
fn collect_writables(schema: &UiSchema) -> Vec<Writable> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::parse;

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
    }
}

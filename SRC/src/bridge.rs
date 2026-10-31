// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The MQTT ← SNMP bridge: broadcast what the switch says. It never writes.
//!
//! Every poll the whole device subtree is walked once and each parameter is
//! published RETAINED at `{prefix}/{host}/{oid}`, but only when its value
//! CHANGED (the Discovery `_event` lesson: the bus carries state, not a
//! heartbeat). So the retained tree is always "what the switch is now", and a
//! subscriber that joins late gets it without waiting for a change.
//!
//! NO WRITE PATH ON THE BUS. "A frame may not write to hardware": a topic an
//! agent subscribes to is exactly the write path that doctrine forbids, so the
//! bridge subscribes to nothing but `outgoing/api_get`. The only write is
//! `POST /api/set` (`switch-gui.rs`), which the softapp sends after a person
//! confirmed the diff, and which [`crate::write::confirmed_write`] logs. The
//! owner ruled the old `…/set` topic out on 2026-10-30 (LOOSE-snmp-bus-set).
//!
//! Nothing here is vendor-specific: the schema decides which OIDs are writable
//! and how, and the schema came from whatever MIB was loaded.

use crate::mqtt;
use crate::schema::{self, UiSchema};
use crate::snmp::Snmp;
use crate::write::{self, Writable};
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
///
/// `last_answer` is when the switch last answered a walk; it decides
/// `presence.online_devices` (see [`crate::api::TRUST_WINDOW`]).
fn publish_api(
    client: &mqtt::Client,
    cfg: &Config,
    mib_module: &str,
    writable: usize,
    started: Instant,
    last_answer: Option<Instant>,
) {
    let doc = crate::api::document(&crate::api::Facts {
        broker_host: &cfg.mqtt_host,
        broker_port: cfg.mqtt_port,
        prefix: &cfg.prefix,
        switch: &cfg.host_key,
        mib_module,
        poll_secs: cfg.poll_secs,
        writable,
        started,
        last_answer,
    });
    client.publish(&crate::api::api_topic(), doc.to_pretty().as_bytes(), true).ok();
}

/// Start the bridge on its own threads and return immediately. It reconnects on
/// its own; a broker that is not up yet is retried, not fatal.
pub fn spawn(cfg: Config, snmp: Snmp, schema: Arc<UiSchema>) {
    let writables = Arc::new(write::collect_writables(&schema));
    let root = schema.root_oid.clone();
    let started = Instant::now();
    // Outlives a broker reconnect: the switch's reachability is not the bus's.
    let last_answer: Arc<Mutex<Option<Instant>>> = Arc::new(Mutex::new(None));
    std::thread::Builder::new()
        .name("snmp-mqtt-bridge".into())
        .spawn(move || loop {
            match connect_and_run(&cfg, &snmp, &schema, &writables, &root, started, &last_answer) {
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
    last_answer: &Arc<Mutex<Option<Instant>>>,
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
    ])
    .to_pretty();
    client
        .publish(&format!("{}/{}/_describe", cfg.prefix, cfg.host_key), describe.as_bytes(), true)
        .ok();

    // The plugin's own description, beside `_describe` (which is the switch's).
    let answered = *last_answer.lock().unwrap();
    publish_api(&client, cfg, &schema.module, writables.len(), started, answered);
    let mut published_online = crate::api::online_devices(answered, Instant::now());

    // The only subscription: a live `outgoing/api_get` press. No `…/set` —
    // the bus is never a write path (see the module doc).
    client.subscribe(&crate::api::api_get_topic(), 1)?;

    let mut cache: HashMap<String, String> = HashMap::new();
    {
        let client = client.clone();
        let writable = writables.len();
        let api_cfg = Config {
            mqtt_host: cfg.mqtt_host.clone(),
            mqtt_port: cfg.mqtt_port,
            prefix: cfg.prefix.clone(),
            host_key: cfg.host_key.clone(),
            poll_secs: cfg.poll_secs,
            keepalive: cfg.keepalive,
        };
        let api_module = schema.module.clone();
        let last_answer = last_answer.clone();
        std::thread::spawn(move || {
            client.clone().run_incoming(|msg| {
                if msg.topic == crate::api::api_get_topic() && !msg.retain {
                    let answered = *last_answer.lock().unwrap();
                    publish_api(&client, &api_cfg, &api_module, writable, started, answered);
                }
            });
        });
    }

    // poll loop: walk the whole device, publish changes, keepalive with a ping.
    let mut last_ping = Instant::now();
    loop {
        match snmp.walk(root) {
            Ok(vbs) => {
                *last_answer.lock().unwrap() = Some(Instant::now());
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
        // The retained self-description follows the switch: republish it the
        // moment the online count flips (answered, or silent past the window).
        let answered = *last_answer.lock().unwrap();
        let online = crate::api::online_devices(answered, Instant::now());
        if online != published_online {
            publish_api(&client, cfg, &schema.module, writables.len(), started, answered);
            published_online = online;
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

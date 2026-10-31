// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The MQTT ← SNMP bridge (`run_bridge_agent`): broadcast what the switch says.
//! It never writes.
//!
//! Every poll the whole device subtree is walked once and each parameter is
//! published RETAINED at
//! `APK.audio/System/Protocols/snmp/Device/<device>/<oid>`, but only when its
//! value CHANGED (the Discovery `_event` lesson: the bus carries state, not a
//! heartbeat). So the retained tree is always "what the switch is now", and a
//! subscriber that joins late gets it without waiting for a change.
//!
//! `<device>` IS THE SWITCH, NOT ITS ADDRESS ([`crate::identity`]): its serial
//! or base MAC through the contract's D2 rule, made a topic level by the one
//! house sanitiser. `<oid>` is the dotted OID the same way (`1_3_6_1_…`), since
//! a dot is not a legal level. Both are built by
//! `apkaudio_contracts::topics::protocols`, never concatenated here.
//!
//! WHAT THE RUNNER OWNS, AND THIS FILE THEREFORE DOES NOT: the broker address
//! (passed in), `incoming/api`, the config publish, the last will on
//! `incoming/state`, the `outgoing/api_get` answer and the stall watchdog this
//! loop arms with `tick()`. Presence too: each answered walk is
//! `presence::seen`, and a switch not re-verified within
//! `presence_inactive_after_s` (config.ini, 300 s) is offline — unreachable is
//! dead, and `presence.online_devices` in `incoming/api` is that tracker's count.
//!
//! NO WRITE PATH ON THE BUS. "A frame may not write to hardware": a topic an
//! agent subscribes to is exactly the write path that doctrine forbids, so the
//! bridge subscribes to nothing. The only write is `POST /api/set`
//! ([`crate::gateway`]), which the softapp sends after a person confirmed the
//! diff, and which [`crate::write::confirmed_write`] logs. The owner ruled the
//! old `…/set` topic out on 2026-10-30 (LOOSE-snmp-bus-set).

use crate::identity::SwitchIdentity;
use crate::schema::{self, UiSchema};
use crate::self_test::MODULE;
use crate::settings::Settings;
use apkaudio_contracts::agent_state::AgentReport;
use apkaudio_contracts::topics::{self, TopicError};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// The path head under the protocol: a thing on the far end of a wire, the
/// head NETGEAR, TRENDNET, VISA and PTP already use.
pub const DEVICE_HEAD: &str = "Device";
/// The switch's own description beside its parameters.
pub const DESCRIBE_LEAF: &str = "_describe";

/// `APK.audio/System/Protocols/snmp/Device/<device>` — the prefix the runner's
/// presence tracker keeps its link and identity leaves under, and the parent
/// of every parameter.
pub fn device_root(device_id: &str) -> Result<String, TopicError> {
    topics::protocols(MODULE, &[DEVICE_HEAD, &topics::sanitize_segment(device_id)])
}

/// One parameter's retained topic: `…/Device/<device>/<oid as a level>`.
pub fn parameter_topic(device_id: &str, oid: &str) -> Result<String, TopicError> {
    topics::protocols(
        MODULE,
        &[DEVICE_HEAD, &topics::sanitize_segment(device_id), &topics::sanitize_segment(oid)],
    )
}

/// `…/Device/<device>/_describe`.
pub fn describe_topic(device_id: &str) -> Result<String, TopicError> {
    topics::protocols(MODULE, &[DEVICE_HEAD, &topics::sanitize_segment(device_id), DESCRIBE_LEAF])
}

/// The switch's self-description: which MIB, where it answers, what is
/// writable, and where its parameters are.
fn describe(schema: &UiSchema, device_id: &str, answers_at: &str, writable: usize) -> String {
    let read_topic = device_root(device_id).map(|r| format!("{r}/<oid with _ for .>")).unwrap_or_default();
    schema::Json::Obj(vec![
        ("plugin".into(), schema::Json::Str(MODULE.into())),
        ("deviceId".into(), schema::Json::Str(device_id.into())),
        ("module".into(), schema::Json::Str(schema.module.clone())),
        ("address".into(), schema::Json::Str(answers_at.into())),
        ("rootOid".into(), schema::Json::Str(schema.root_oid.clone())),
        ("writable".into(), schema::Json::Num(writable as i64)),
        ("readTopic".into(), schema::Json::Str(read_topic)),
    ])
    .to_pretty()
}

/// The agent: blocking, run on its own thread by the runner.
pub fn run_bridge_agent(mqtt_host: &str, mqtt_port: u16) {
    let settings = match Settings::load() {
        Ok(s) => s,
        Err(why) => {
            eprintln!("🛑 [{MODULE}] {why}");
            return;
        }
    };
    let schema = match crate::gateway::load_schema(&settings.mib_file) {
        Ok(s) => s,
        Err(why) => {
            eprintln!("🛑 [{MODULE}] {why}");
            return;
        }
    };
    let writable = crate::write::collect_writables(&schema).len();
    let snmp = settings.snmp();

    let client_id = format!("apkaudio-snmp-bridge-{}", std::process::id());
    let mut options = rumqttc::MqttOptions::new(client_id, mqtt_host, mqtt_port);
    options.set_keep_alive(Duration::from_secs(30));
    if let Some((username, password)) = apkaudio_contracts::broker_auth::credentials() {
        options.set_credentials(username, password);
    }
    let (client, mut connection) = rumqttc::Client::new(options, 256);
    // A (re)connect may follow a broker that lost its retained store: the
    // loop below restates everything it holds when this flag is raised.
    let connected = Arc::new(AtomicBool::new(false));
    {
        let connected = connected.clone();
        std::thread::spawn(move || {
            apkaudio_contracts::broker_backoff::drain(
                MODULE,
                connection.iter(),
                |e| matches!(e, rumqttc::ConnectionError::ConnectionRefused(_)),
                |event| {
                    if let rumqttc::Event::Incoming(rumqttc::Packet::ConnAck(_)) = event {
                        connected.store(true, Ordering::Relaxed);
                    }
                },
            );
        });
    }
    println!(
        "🔌 [{MODULE}] bridge: {} via {} — walking {} every {}s",
        snmp.host,
        settings.mib_file,
        schema.root_oid,
        settings.poll.as_secs()
    );

    let publish = |topic: &str, payload: Vec<u8>, retain: bool| -> bool {
        client.try_publish(topic, rumqttc::QoS::AtMostOnce, retain, payload).is_ok()
    };

    let mut cache: HashMap<String, String> = HashMap::new();
    let mut identity: Option<(SwitchIdentity, String)> = None;
    let mut described = false;
    let mut said: Option<(String, String)> = None;
    loop {
        apk_plugin_runner::tick();
        if connected.swap(false, Ordering::Relaxed) {
            cache.clear();
            described = false;
            said = None;
        }

        let (word, detail) = match snmp.walk(&schema.root_oid) {
            Ok(vbs) => {
                if identity.is_none() {
                    let read = SwitchIdentity::read(&snmp);
                    identity = read.sighting(&snmp.host).map(|s| (read, s.device_id()));
                    cache.clear();
                    described = false;
                }
                match &identity {
                    Some((who, device_id)) => {
                        if let (Some(sighting), Ok(root)) = (who.sighting(&snmp.host), device_root(device_id)) {
                            apk_plugin_runner::presence::seen(&sighting, Some(&root));
                        }
                        if !described {
                            if let Ok(topic) = describe_topic(device_id) {
                                described = publish(&topic, describe(&schema, device_id, &snmp.host, writable).into_bytes(), true);
                            }
                        }
                        let count = vbs.len();
                        for vb in vbs {
                            if cache.get(&vb.oid) == Some(&vb.value) {
                                continue;
                            }
                            let Ok(topic) = parameter_topic(device_id, &vb.oid) else { continue };
                            // Not cached unless it went out, so a full queue
                            // (broker away) is retried on the next walk.
                            if publish(&topic, vb.value.clone().into_bytes(), true) {
                                cache.insert(vb.oid, vb.value);
                            }
                        }
                        ("listening", format!("switch {device_id} answered at {}: {count} parameters", snmp.host))
                    }
                    None => (
                        "partial",
                        format!(
                            "switch at {} answered but named neither a serial nor a base MAC; nothing is keyed by its address",
                            snmp.host
                        ),
                    ),
                }
            }
            Err(e) => {
                // Silent is dead: re-identify on the next answer, since the box
                // answering at this address then need not be this one.
                identity = None;
                ("partial", format!("switch at {} did not answer a walk: {}", snmp.host, e.lines().next().unwrap_or("")))
            }
        };

        if said.as_ref() != Some(&(word.to_string(), detail.clone())) {
            let report = match word {
                "listening" => AgentReport::listening(MODULE, &detail),
                _ => AgentReport::partial(MODULE, &detail),
            };
            let mut sent = true;
            for (topic, payload, retain) in report.and_then(|r| r.publications()).unwrap_or_default() {
                sent &= publish(&topic, payload, retain);
            }
            if sent {
                said = Some((word.to_string(), detail));
            }
        }

        apk_plugin_runner::tick();
        std::thread::sleep(settings.poll);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The expected wire shapes, spelled out on purpose: this test pins what
    /// the contract's builders produce, it does not build topics itself.
    #[test]
    fn every_topic_is_the_protocols_family_under_the_switch_not_its_address() {
        let id = "snmp:00:1b:21:3a:4f:5e";
        assert_eq!(
            device_root(id).unwrap(),
            "APK.audio/System/Protocols/snmp/Device/snmp_00_1b_21_3a_4f_5e"
        );
        assert_eq!(
            parameter_topic(id, "1.3.6.1.4.1.28866.2.11.22.1.2.0").unwrap(),
            "APK.audio/System/Protocols/snmp/Device/snmp_00_1b_21_3a_4f_5e/1_3_6_1_4_1_28866_2_11_22_1_2_0"
        );
        assert_eq!(
            describe_topic(id).unwrap(),
            "APK.audio/System/Protocols/snmp/Device/snmp_00_1b_21_3a_4f_5e/_describe"
        );
    }

    #[test]
    fn the_description_publishes_no_community() {
        let mib = crate::parse::parse(include_str!("../tests/fixtures/TEG-240WS-MIB-v1.00.mib"));
        let schema = crate::schema::build(&mib);
        let text = describe(&schema, "snmp:00:1b:21:3a:4f:5e", "44.44.44.155", 3);
        assert!(text.contains("\"deviceId\""), "{text}");
        assert!(!text.to_lowercase().contains("private"), "{text}");
    }
}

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
//! bridge subscribes to no command. Its one subscription is discovery's
//! retained device records (`switch_seen_on`), read only to learn WHERE the
//! switch named by `switch_mac` answers ([`crate::locate`]); a walk is believed
//! only when the box at that address names that MAC itself, so a re-leased
//! address is skipped, not adopted. The only write is `POST /api/set`
//! ([`crate::gateway`]), which the softapp sends after a person confirmed the
//! diff, and which [`crate::write::confirmed_write`] logs. The owner ruled the
//! old `…/set` topic out on 2026-10-30 (LOOSE-snmp-bus-set).

use crate::identity::SwitchIdentity;
use crate::schema::{self, UiSchema};
use crate::self_test::MODULE;
use crate::settings::Settings;
use apkaudio_contracts::agent_state::AgentReport;
use apk_plugin_runner::session::Session;
use apkaudio_contracts::topics::{self, TopicError};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// The path head under the protocol: a thing on the far end of a wire, the
/// head NETGEAR, TRENDNET, VISA and PTP already use.
pub const DEVICE_HEAD: &str = "Device";
/// The switch's own description beside its parameters.
pub const DESCRIBE_LEAF: &str = "_describe";
/// How many front-panel ports the switch has, beside `_describe` (ROAD-3518):
/// the rows of the MIB's port table ([`schema::port_table`]) the last walk
/// answered. Not published when the MIB names no port table.
pub const PORT_COUNT_LEAF: &str = "port_count";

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

/// `…/Device/<device>/port_count`.
pub fn port_count_topic(device_id: &str) -> Result<String, TopicError> {
    topics::protocols(MODULE, &[DEVICE_HEAD, &topics::sanitize_segment(device_id), PORT_COUNT_LEAF])
}

/// The switch's self-description: which MIB, where it answers, what is
/// writable, and where its parameters are.
fn describe(schema: &UiSchema, device_id: &str, answers_at: &str, writable: usize, port_table: Option<&str>) -> String {
    let read_topic = device_root(device_id).map(|r| format!("{r}/<oid with _ for .>")).unwrap_or_default();
    schema::Json::Obj(vec![
        ("plugin".into(), schema::Json::Str(MODULE.into())),
        ("deviceId".into(), schema::Json::Str(device_id.into())),
        ("module".into(), schema::Json::Str(schema.module.clone())),
        ("address".into(), schema::Json::Str(answers_at.into())),
        ("rootOid".into(), schema::Json::Str(schema.root_oid.clone())),
        ("writable".into(), schema::Json::Num(writable as i64)),
        ("readTopic".into(), schema::Json::Str(read_topic)),
        ("portTable".into(), port_table.map_or(schema::Json::Null, |t| schema::Json::Str(t.into()))),
    ])
    .to_pretty()
}

/// The agent: blocking, run on its own thread by the runner.
pub fn run_bridge_agent(mqtt_host: &str, mqtt_port: u16) {
    let settings = match Settings::load() {
        Ok(s) => s,
        Err(why) => {
            apk_plugin_runner::elog!(error, "🛑 [{MODULE}] {why}");
            apk_plugin_runner::loopback::fatal(format!("bridge: {why}"));
            return;
        }
    };
    let schema = match crate::gateway::load_schema(&settings.mib_file) {
        Ok(s) => s,
        Err(why) => {
            apk_plugin_runner::elog!(error, "🛑 [{MODULE}] {why}");
            apk_plugin_runner::loopback::fatal(format!("bridge: {why}"));
            return;
        }
    };
    let writable = crate::write::collect_writables(&schema).len();
    // The table whose rows are the ports (ROAD-3518). A `port_table` the MIB
    // does not have is said once and loudly; no count is then published.
    let port_table = match schema::port_table(&schema, settings.port_table.as_deref()) {
        Ok(found) => found.cloned(),
        Err(why) => {
            apk_plugin_runner::elog!(warn, "⚠️ [{MODULE}] {why}; no port_count is published");
            None
        }
    };
    let mut snmp = settings.snmp();
    let wanted = settings.switch_mac.clone();

    // A (re)connect may follow a broker that lost its retained store: the
    // loop below restates everything it holds when this flag is raised, and
    // (clean session) subscribes again to discovery's device records.
    let connected = Arc::new(AtomicBool::new(false));
    // The runner's one session constructor: credentials, keep-alive, a client
    // id unique per node and process, and the paced broker backoff. The one
    // subscription is discovery's retained device records (`switch_seen_on`),
    // read only to learn where the switch answers — never a write path.
    let client = {
        let connected = connected.clone();
        let wanted = wanted.clone();
        Session::new(MODULE, "bridge").to(mqtt_host, mqtt_port).capacity(256).spawn_drained_with(move |event| {
            match event {
                rumqttc::Event::Incoming(rumqttc::Packet::ConnAck(_)) => connected.store(true, Ordering::Relaxed),
                rumqttc::Event::Incoming(rumqttc::Packet::Publish(p)) => {
                    crate::locate::heard(&p.payload, &wanted);
                }
                _ => {}
            }
        })
    };
    println!(
        "🔌 [{MODULE}] bridge: switch {wanted} (hint {}, found on {}) via {} — walking {} every {}s",
        settings.switch_host,
        settings.switch_seen_on,
        settings.mib_file,
        schema.root_oid,
        settings.poll.as_secs()
    );

    let publish = |topic: &str, payload: Vec<u8>, retain: bool| -> bool {
        // Counted (ROAD-3478): a refusal is a publish_failure, not silence.
        apk_plugin_runner::loopback::published(client.try_publish(topic, rumqttc::QoS::AtMostOnce, retain, payload).is_ok())
    };

    let mut cache: HashMap<String, String> = HashMap::new();
    // Who answered, its device id, and the address it answered at.
    let mut identity: Option<(SwitchIdentity, String, String)> = None;
    let mut described = false;
    let mut said: Option<(String, String)> = None;
    loop {
        apk_plugin_runner::tick();
        if connected.swap(false, Ordering::Relaxed) {
            cache.clear();
            described = false;
            said = None;
            if client.try_subscribe(settings.switch_seen_on.as_str(), rumqttc::QoS::AtMostOnce).is_err() {
                // Not sent: raise the flag again so the next poll retries.
                connected.store(true, Ordering::Relaxed);
            }
        }

        // Every address worth a walk, best first ([`crate::locate`]): one is
        // believed only when the box there names `switch_mac` itself.
        let mut answered = None;
        let mut misses: Vec<String> = Vec::new();
        for host in crate::locate::candidates(&settings.switch_host, settings.trust) {
            apk_plugin_runner::tick();
            snmp.host = host.clone();
            match snmp.walk(&schema.root_oid) {
                Ok(vbs) => {
                    if identity.as_ref().map(|(_, _, at)| at != &host).unwrap_or(true) {
                        let read = SwitchIdentity::read(&snmp);
                        if read.mac.as_deref() != Some(wanted.as_str()) {
                            // Not ours (a re-leased address): nothing keyed by it.
                            misses.push(format!(
                                "{host} answered as {}",
                                read.mac.as_deref().unwrap_or("a box naming no MAC")
                            ));
                            identity = None;
                            continue;
                        }
                        identity = read.sighting(&host).map(|s| {
                            let id = s.device_id();
                            (read, id, host.clone())
                        });
                        cache.clear();
                        described = false;
                    }
                    answered = Some(vbs);
                    break;
                }
                Err(e) => {
                    // Silent is dead: re-identify on the next answer, since the
                    // box answering at this address then need not be this one.
                    if identity.as_ref().map(|(_, _, at)| at == &host).unwrap_or(false) {
                        identity = None;
                    }
                    misses.push(format!("{host} did not answer a walk: {}", e.lines().next().unwrap_or("")));
                }
            }
        }

        let (word, detail) = match (answered, &identity) {
            (Some(vbs), Some((who, device_id, at))) => {
                crate::locate::confirm(at);
                if let (Some(sighting), Ok(root)) = (who.sighting(at), device_root(device_id)) {
                    apk_plugin_runner::presence::seen(&sighting, Some(&root));
                }
                if !described {
                    if let Ok(topic) = describe_topic(device_id) {
                        let table = port_table.as_ref().map(|g| g.name.as_str());
                        described = publish(&topic, describe(&schema, device_id, at, writable, table).into_bytes(), true);
                    }
                }
                if let Some(grid) = &port_table {
                    let ports = schema::port_rows(grid, vbs.iter().map(|vb| vb.oid.as_str())).to_string();
                    // Cached under its leaf name, which no OID can collide with.
                    if ports != "0" && cache.get(PORT_COUNT_LEAF) != Some(&ports) {
                        if let Ok(topic) = port_count_topic(device_id) {
                            if publish(&topic, ports.clone().into_bytes(), true) {
                                cache.insert(PORT_COUNT_LEAF.into(), ports);
                            }
                        }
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
                ("listening", format!("switch {device_id} answered at {at}: {count} parameters"))
            }
            (Some(_), None) => {
                crate::locate::forget();
                (
                    "partial",
                    format!(
                        "switch at {} answered but named neither a serial nor a base MAC; nothing is keyed by its address",
                        snmp.host
                    ),
                )
            }
            (None, _) => {
                crate::locate::forget();
                ("partial", format!("switch {wanted} not found: {}", misses.join("; ")))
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
        assert_eq!(
            port_count_topic(id).unwrap(),
            "APK.audio/System/Protocols/snmp/Device/snmp_00_1b_21_3a_4f_5e/port_count"
        );
    }

    #[test]
    fn the_description_publishes_no_community() {
        let mib = crate::parse::parse(include_str!("../tests/fixtures/TEG-240WS-MIB-v1.00.mib"));
        let schema = crate::schema::build(&mib);
        let text = describe(&schema, "snmp:00:1b:21:3a:4f:5e", "44.44.44.155", 3, Some("configPortTable"));
        assert!(text.contains("\"deviceId\""), "{text}");
        assert!(!text.to_lowercase().contains("private"), "{text}");
        assert!(text.contains("\"portTable\": \"configPortTable\""), "{text}");
    }
}

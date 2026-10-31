// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! WHERE the switch answers — found by what it IS (LOOSE-snmp-switch-by-mac).
//!
//! The switch is named in config.ini by its base MAC (`switch_mac`), never by
//! an address: identity is serial or MAC, an address is where it answers today.
//! This plugin used to walk `switch_host` and nothing else, so a DHCP re-lease
//! (44.44.44.155 → .161 on 2026-10-31) left it walking a Google device.
//!
//! THREE SOURCES, IN ORDER OF TRUST, NONE TRUSTED UNTIL THE SWITCH SAYS SO:
//! 1. discovery's word: any device record on `switch_seen_on` (config.ini —
//!    `APK.audio/System/Protocols/+/Device/+`, so whichever protocol saw the
//!    box: today the `ping` sweep's ARP, published live every 30 s) whose `mac`
//!    is ours, whose `ip` is an address and whose `status`, when it has one, is
//!    `online`. A record that says anything else withdraws the word, and a word
//!    not repeated within `presence_inactive_after_s` (300 s) is dropped:
//!    nothing unverified for five minutes is trusted.
//! 2. `switch_host`, kept only as a hint: where it answered last time.
//! 3. neither is believed until a walk at that address answers AND the box
//!    there names `switch_mac` itself ([`crate::identity`]) — the bridge does
//!    that check, and only then records the address here as [`verified`] for
//!    the gateway's writes. A box that answers but is not ours is skipped.
//!
//! No device list: the MAC and the topic filter are config.ini's; the field
//! names `mac` / `ip` / `status` are the discovery record's wire shape
//! (`apkaudio_contracts` device records, schema_version 2).

use crate::http::parse_flat_json;
use crate::identity::parse_mac;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Discovery's latest word on where the switch is (unverified), and when.
static DISCOVERED: Mutex<Option<(String, Instant)>> = Mutex::new(None);
/// The address the switch last answered at AND named itself at.
static VERIFIED: Mutex<Option<String>> = Mutex::new(None);

/// What one retained device record says about the switch `wanted` (a
/// canonical MAC): `Some(Some(ip))` it is online there, `Some(None)` the record
/// is ours but offers no live address (withdraw), `None` not ours.
pub fn read_record(payload: &str, wanted: &str) -> Option<Option<String>> {
    let trimmed = payload.trim_start();
    if !trimmed.starts_with('{') {
        return None;
    }
    let record = parse_flat_json(trimmed);
    let mac = record.get("mac").and_then(|m| parse_mac(m))?;
    if mac != wanted {
        return None;
    }
    let online = record.get("status").map(|s| s == "online").unwrap_or(true);
    let ip = record
        .get("ip")
        .map(|s| s.trim().to_string())
        .filter(|s| s.parse::<std::net::IpAddr>().is_ok());
    Some(if online { ip } else { None })
}

/// One retained message from `switch_seen_on`: remember or withdraw
/// discovery's word when the record is the switch's. Returns whether it was.
pub fn heard(payload: &[u8], wanted: &str) -> bool {
    let Ok(text) = std::str::from_utf8(payload) else { return false };
    match read_record(text, wanted) {
        Some(addr) => {
            if let Ok(mut d) = DISCOVERED.lock() {
                *d = addr.map(|a| (a, Instant::now()));
            }
            true
        }
        None => false,
    }
}

/// The addresses to try this poll, best first and without repeats: the last
/// verified one, discovery's word if heard within `trust`, then the
/// config.ini hint.
pub fn candidates(hint: &str, trust: Duration) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let verified = VERIFIED.lock().ok().and_then(|v| v.clone());
    let discovered = DISCOVERED
        .lock()
        .ok()
        .and_then(|d| d.clone())
        .filter(|(_, at)| at.elapsed() <= trust)
        .map(|(a, _)| a);
    for addr in [verified, discovered, Some(hint.trim().to_string())].into_iter().flatten() {
        if !addr.is_empty() && !out.contains(&addr) {
            out.push(addr);
        }
    }
    out
}

/// The switch answered at `addr` and named itself: the gateway's default.
pub fn confirm(addr: &str) {
    if let Ok(mut v) = VERIFIED.lock() {
        *v = Some(addr.to_string());
    }
}

/// The switch is silent everywhere: unreachable is dead, so no address is
/// vouched for until it answers again.
pub fn forget() {
    if let Ok(mut v) = VERIFIED.lock() {
        *v = None;
    }
}

/// Where the switch answered and named itself last, if it still does.
pub fn verified() -> Option<String> {
    VERIFIED.lock().ok().and_then(|v| v.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAC: &str = "00:14:d1:1e:a0:5f";
    /// The live `ping` record for the bench switch, 2026-10-31.
    const PING: &str = r#"{"answered":"echo+arp","hostname":null,"interface":"enp12s0","ip":"44.44.44.161","last_online":"-1","mac":"00:14:D1:1E:A0:5F","online_since":1793416757,"presence_topic":"APK.audio/Discovery/ping/ping:00:14:D1:1E:A0:5F","rtt_ms":1.35,"schema_version":2,"status":"online","subnet":"44.44.44.0/24","vendor":"TRENDnet, Inc."}"#;

    #[test]
    fn the_switch_is_found_by_its_mac_not_its_old_address() {
        assert_eq!(read_record(PING, MAC), Some(Some("44.44.44.161".into())));
        let other = PING.replace("00:14:D1:1E:A0:5F", "00:07:F5:42:06:A2");
        assert_eq!(read_record(&other, MAC), None);
        assert_eq!(read_record("TRENDnet, Inc.", MAC), None);
    }

    #[test]
    fn an_offline_or_addressless_record_withdraws_the_word() {
        let offline = PING.replace(r#""status":"online""#, r#""status":"offline""#);
        assert_eq!(read_record(&offline, MAC), Some(None));
        let no_ip = PING.replace(r#""ip":"44.44.44.161""#, r#""ip":"-""#);
        assert_eq!(read_record(&no_ip, MAC), Some(None));
    }

    #[test]
    fn discovery_comes_before_the_hint_and_nothing_repeats() {
        assert!(heard(PING.as_bytes(), MAC));
        let trust = Duration::from_secs(300);
        assert_eq!(candidates("44.44.44.155", trust), vec!["44.44.44.161".to_string(), "44.44.44.155".to_string()]);
        assert_eq!(candidates("44.44.44.161", trust), vec!["44.44.44.161".to_string()]);
        // Trust decays: a word older than the window is only the hint again.
        std::thread::sleep(Duration::from_millis(5));
        assert_eq!(candidates("44.44.44.155", Duration::ZERO), vec!["44.44.44.155".to_string()]);
    }
}

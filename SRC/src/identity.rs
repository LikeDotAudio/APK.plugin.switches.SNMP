// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! What the switch IS, as opposed to where it answers.
//!
//! IDENTITY = SERIAL OR BASE MAC, NEVER THE IP. The bridge used to key every
//! retained parameter by the configured address (`…/snmp/44.44.44.155/<oid>`),
//! so a switch that took a new DHCP lease became a second switch on the bus and
//! a different switch given the old address inherited the first one's tree.
//! Now the switch is asked who it is, in the standard MIBs every managed switch
//! carries, and the answer goes through the contract's D2 rule
//! (`apkaudio_contracts::device_publish::Sighting::device_id` →
//! `identity::device_id_for`): a usable serial first, else the base MAC.
//!
//! A SWITCH THAT NAMES NEITHER IS NOT KEYED AT ALL. The D2 rule's last resort
//! hashes make|model|address, which is the address again under another name.
//! So [`SwitchIdentity::sighting`] answers `None`, the bridge publishes no
//! per-device tree and says why in its agent state — an honest gap rather than
//! a key that moves with the lease.
//!
//! The OIDs below are wire constants of the standard MIBs (RFC 3418 SNMPv2-MIB,
//! RFC 4188 BRIDGE-MIB, RFC 6933 ENTITY-MIB, RFC 2863 IF-MIB), not a list of
//! devices: every vendor's agent answers them the same way.

use crate::snmp::Snmp;
use apkaudio_contracts::device_publish::Sighting;

/// SNMPv2-MIB sysDescr.0 — the model line the vendor writes.
pub const SYS_DESCR: &str = "1.3.6.1.2.1.1.1.0";
/// SNMPv2-MIB sysName.0 — the name the operator gave it.
pub const SYS_NAME: &str = "1.3.6.1.2.1.1.5.0";
/// ENTITY-MIB entPhysicalSerialNum for the first physical entity (the chassis).
pub const ENT_SERIAL_CHASSIS: &str = "1.3.6.1.2.1.47.1.1.1.1.11.1";
/// BRIDGE-MIB dot1dBaseBridgeAddress.0 — the switch's own base MAC.
pub const BASE_BRIDGE_ADDRESS: &str = "1.3.6.1.2.1.17.1.1.0";
/// IF-MIB ifPhysAddress, the column — walked when the bridge address is absent;
/// the first non-zero MAC is the box's (port MACs derive from its base).
pub const IF_PHYS_ADDRESS: &str = "1.3.6.1.2.1.2.2.1.6";

/// The protocol the device id is minted under: this plugin's token.
pub const PROTOCOL: &str = crate::self_test::MODULE;

/// What the switch said about itself.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SwitchIdentity {
    pub serial: Option<String>,
    /// Lower-case, colon-separated, never all zeros.
    pub mac: Option<String>,
    pub descr: String,
    pub name: String,
}

impl SwitchIdentity {
    /// Ask the switch. Every read is optional: an agent that lacks ENTITY-MIB
    /// still has a bridge address, and one that answers neither is reported
    /// as such by [`sighting`](Self::sighting) returning `None`.
    pub fn read(snmp: &Snmp) -> SwitchIdentity {
        let text = |oid: &str| snmp.get(oid).ok().filter(|v| !crate::snmp::is_absent(v)).unwrap_or_default();
        let serial = snmp
            .get(ENT_SERIAL_CHASSIS)
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !crate::snmp::is_absent(v));
        let mac = snmp
            .get_hex(BASE_BRIDGE_ADDRESS)
            .ok()
            .flatten()
            .and_then(|v| parse_mac(&v))
            .or_else(|| {
                snmp.walk(IF_PHYS_ADDRESS)
                    .ok()?
                    .into_iter()
                    .find_map(|vb| parse_mac(&vb.value))
            });
        SwitchIdentity { serial, mac, descr: text(SYS_DESCR), name: text(SYS_NAME) }
    }

    /// The contract's sighting for this switch, or `None` when it named
    /// neither a usable serial nor a MAC (see the module note).
    pub fn sighting(&self, answers_at: &str) -> Option<Sighting> {
        let serial = self
            .serial
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && !apkaudio_contracts::identity::is_placeholder_serial(s));
        if serial.is_none() && self.mac.is_none() {
            return None;
        }
        let model = self.descr.lines().next().unwrap_or("").trim();
        let mut sighting = Sighting::new(PROTOCOL, self.mac.as_deref().unwrap_or(""))
            .class("Network Switch")
            .made_by("", model)
            .notes(&format!("answers SNMP at {answers_at}"));
        if let Some(serial) = serial {
            sighting = sighting.serial(serial);
        }
        Some(sighting)
    }
}

/// A MAC in any spelling net-snmp prints it — `00 1B 21 3A 4F 5E` (hex),
/// `0:1b:21:3a:4f:5e` (PhysAddress), `00-1B-…` — as `00:1b:21:3a:4f:5e`.
/// `None` for anything that is not six octets, and for all zeros (an agent's
/// "no address" — a loopback or a down port — is not an identity).
pub fn parse_mac(text: &str) -> Option<String> {
    let t = text.trim().trim_start_matches("Hex-STRING:").trim_start_matches("STRING:").trim();
    let parts: Vec<&str> = t.split([' ', ':', '-']).filter(|p| !p.is_empty()).collect();
    if parts.len() != 6 {
        return None;
    }
    let mut octets = Vec::with_capacity(6);
    for p in parts {
        if p.len() > 2 {
            return None;
        }
        octets.push(u8::from_str_radix(p, 16).ok()?);
    }
    if octets.iter().all(|o| *o == 0) {
        return None;
    }
    Some(octets.iter().map(|o| format!("{o:02x}")).collect::<Vec<_>>().join(":"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mac_is_read_in_every_spelling_and_zero_is_none() {
        assert_eq!(parse_mac("00 1B 21 3A 4F 5E").as_deref(), Some("00:1b:21:3a:4f:5e"));
        assert_eq!(parse_mac("0:1b:21:3a:4f:5e").as_deref(), Some("00:1b:21:3a:4f:5e"));
        assert_eq!(parse_mac("Hex-STRING: 00 1B 21 3A 4F 5E").as_deref(), Some("00:1b:21:3a:4f:5e"));
        assert_eq!(parse_mac("00 00 00 00 00 00"), None);
        assert_eq!(parse_mac("44.44.44.155"), None);
        assert_eq!(parse_mac(""), None);
    }

    /// THE POINT OF THIS FILE: the key is the switch, not its address. The
    /// same box at two addresses is one device; the address appears nowhere
    /// in the id.
    #[test]
    fn the_device_id_follows_the_switch_not_its_address() {
        let id = SwitchIdentity { mac: Some("00:1b:21:3a:4f:5e".into()), ..Default::default() };
        let a = id.sighting("44.44.44.155").unwrap().device_id();
        let b = id.sighting("10.0.0.7").unwrap().device_id();
        assert_eq!(a, b);
        assert!(!a.contains("44.44"), "{a}");
        assert!(a.starts_with("snmp:"), "{a}");
    }

    #[test]
    fn a_usable_serial_wins_and_a_placeholder_does_not() {
        let mac = Some("00:1b:21:3a:4f:5e".to_string());
        let serial = SwitchIdentity { serial: Some("CN12345".into()), mac: mac.clone(), ..Default::default() };
        assert!(serial.sighting("h").unwrap().device_id().contains("CN12345"));
        let placeholder = SwitchIdentity { serial: Some("0".into()), mac, ..Default::default() };
        assert!(placeholder.sighting("h").unwrap().device_id().contains("00"));
        assert!(!placeholder.sighting("h").unwrap().device_id().ends_with(":0"));
    }

    #[test]
    fn a_switch_that_names_neither_is_not_keyed_by_its_address() {
        let nothing = SwitchIdentity { serial: Some("n/a".into()), descr: "TEG-240WS".into(), ..Default::default() };
        assert!(nothing.sighting("44.44.44.155").is_none());
    }
}

// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! A minimal MQTT 3.1.1 client — enough to be a bus citizen, and no dependency.
//!
//! The rest of the bench speaks MQTT through `rumqttc`; this plugin keeps the
//! zero-dependency, offline-building promise its container rests on (the
//! Dockerfile fetches nothing from crates.io), so it rolls the slice of MQTT it
//! needs the same way it rolled its JSON and its HTTP: CONNECT, PUBLISH (QoS 0,
//! retain), SUBSCRIBE (QoS 1), the PING keepalive, and reconnect. Not a general
//! MQTT library — a bridge's two verbs, publish and be-told.
//!
//! One writer thread is not assumed: [`Client`] is cloneable and every publish
//! takes the shared write lock, so the poll loop and the command handler can
//! both publish without stepping on a half-written packet.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// A connected MQTT client. Clone it to publish from several threads.
#[derive(Clone)]
pub struct Client {
    stream: Arc<Mutex<TcpStream>>,
}

/// An incoming message delivered to the subscriber callback.
pub struct Message {
    pub topic: String,
    pub payload: Vec<u8>,
    /// The PUBLISH's retain flag: a retained press is history, not a request.
    pub retain: bool,
}

fn encode_len(mut n: usize, out: &mut Vec<u8>) {
    // MQTT remaining-length varint.
    loop {
        let mut byte = (n % 128) as u8;
        n /= 128;
        if n > 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if n == 0 {
            break;
        }
    }
}

fn put_str(s: &str, out: &mut Vec<u8>) {
    let b = s.as_bytes();
    out.push((b.len() >> 8) as u8);
    out.push((b.len() & 0xff) as u8);
    out.extend_from_slice(b);
}

impl Client {
    /// Connect and log in with a clean session and the given keepalive.
    pub fn connect(host: &str, port: u16, client_id: &str, keepalive: u16) -> Result<Client, String> {
        let stream = TcpStream::connect((host, port)).map_err(|e| format!("connect {host}:{port}: {e}"))?;
        stream
            .set_read_timeout(Some(Duration::from_secs(keepalive as u64 + 5)))
            .ok();

        // CONNECT
        let mut var = Vec::new();
        put_str("MQTT", &mut var); // protocol name
        var.push(0x04); // level 4 (3.1.1)
        var.push(0x02); // connect flags: clean session
        var.push((keepalive >> 8) as u8);
        var.push((keepalive & 0xff) as u8);
        put_str(client_id, &mut var); // payload: client id

        let mut pkt = vec![0x10];
        encode_len(var.len(), &mut pkt);
        pkt.extend_from_slice(&var);
        let mut s = stream;
        s.write_all(&pkt).map_err(|e| format!("send CONNECT: {e}"))?;

        // CONNACK: 0x20, len 2, flags, return code
        let mut hdr = [0u8; 2];
        s.read_exact(&mut hdr).map_err(|e| format!("read CONNACK: {e}"))?;
        if hdr[0] != 0x20 {
            return Err(format!("expected CONNACK, got {:#x}", hdr[0]));
        }
        let mut body = [0u8; 2];
        s.read_exact(&mut body).map_err(|e| format!("read CONNACK body: {e}"))?;
        if body[1] != 0 {
            return Err(format!("broker refused connection (code {})", body[1]));
        }
        Ok(Client { stream: Arc::new(Mutex::new(s)) })
    }

    /// Publish a message (QoS 0). `retain` keeps it as the topic's last value.
    pub fn publish(&self, topic: &str, payload: &[u8], retain: bool) -> Result<(), String> {
        let mut var = Vec::new();
        put_str(topic, &mut var);
        var.extend_from_slice(payload);
        let mut pkt = vec![0x30 | if retain { 0x01 } else { 0x00 }];
        encode_len(var.len(), &mut pkt);
        pkt.extend_from_slice(&var);
        let mut s = self.stream.lock().unwrap();
        s.write_all(&pkt).map_err(|e| format!("publish {topic}: {e}"))
    }

    /// Subscribe to one filter (QoS 1 subscribe, messages arrive at QoS 0).
    pub fn subscribe(&self, filter: &str, packet_id: u16) -> Result<(), String> {
        let mut var = Vec::new();
        var.push((packet_id >> 8) as u8);
        var.push((packet_id & 0xff) as u8);
        put_str(filter, &mut var);
        var.push(0x00); // requested QoS 0
        let mut pkt = vec![0x82]; // SUBSCRIBE, flags 0010
        encode_len(var.len(), &mut pkt);
        pkt.extend_from_slice(&var);
        let mut s = self.stream.lock().unwrap();
        s.write_all(&pkt).map_err(|e| format!("subscribe {filter}: {e}"))
    }

    /// Send a PINGREQ to keep the session alive.
    pub fn ping(&self) -> Result<(), String> {
        let mut s = self.stream.lock().unwrap();
        s.write_all(&[0xC0, 0x00]).map_err(|e| format!("ping: {e}"))
    }

    /// A reader on the same connection, for the incoming loop.
    fn reader(&self) -> TcpStream {
        self.stream.lock().unwrap().try_clone().expect("clone stream")
    }

    /// Run the incoming loop: read packets, hand every PUBLISH to `on_message`,
    /// swallow SUBACK/PINGRESP. Returns on a read error (a dropped connection),
    /// so the caller can reconnect. Blocking; run it on its own thread.
    pub fn run_incoming<F: FnMut(Message)>(&self, mut on_message: F) {
        let mut s = self.reader();
        loop {
            let mut b0 = [0u8; 1];
            if read_exact_timeout_ok(&mut s, &mut b0).is_err() {
                return;
            }
            let ptype = b0[0] >> 4;
            let flags = b0[0] & 0x0f;
            let Some(len) = read_remaining_len(&mut s) else { return };
            let mut body = vec![0u8; len];
            if len > 0 && s.read_exact(&mut body).is_err() {
                return;
            }
            match ptype {
                3 => {
                    // PUBLISH: topic, [packet id if QoS>0], payload
                    if body.len() < 2 {
                        continue;
                    }
                    let tlen = ((body[0] as usize) << 8) | body[1] as usize;
                    if body.len() < 2 + tlen {
                        continue;
                    }
                    let topic = String::from_utf8_lossy(&body[2..2 + tlen]).to_string();
                    let mut off = 2 + tlen;
                    let qos = (flags >> 1) & 0x03;
                    if qos > 0 {
                        off += 2; // packet id
                    }
                    let payload = body.get(off..).unwrap_or(&[]).to_vec();
                    on_message(Message { topic, payload, retain: flags & 0x01 != 0 });
                }
                // SUBACK(9), PINGRESP(13), and anything else: nothing to do.
                _ => {}
            }
        }
    }
}

fn read_remaining_len(s: &mut TcpStream) -> Option<usize> {
    let mut mult = 1usize;
    let mut value = 0usize;
    loop {
        let mut b = [0u8; 1];
        if s.read_exact(&mut b).is_err() {
            return None;
        }
        value += (b[0] & 0x7f) as usize * mult;
        if b[0] & 0x80 == 0 {
            return Some(value);
        }
        mult *= 128;
        if mult > 128 * 128 * 128 * 128 {
            return None;
        }
    }
}

/// A read that treats a timeout (the keepalive window elapsing with no traffic)
/// as a soft miss the caller retries, and any other error as a dead socket.
fn read_exact_timeout_ok(s: &mut TcpStream, buf: &mut [u8]) -> std::io::Result<()> {
    loop {
        match s.read_exact(buf) {
            Ok(()) => return Ok(()),
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut =>
            {
                // no packet within the window; let the loop poll again
                std::thread::sleep(Duration::from_millis(50));
                continue;
            }
            Err(e) => return Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remaining_length_varint_roundtrips() {
        for n in [0usize, 1, 127, 128, 16383, 16384, 2097151] {
            let mut out = Vec::new();
            encode_len(n, &mut out);
            // decode
            let mut mult = 1usize;
            let mut value = 0usize;
            for &b in &out {
                value += (b & 0x7f) as usize * mult;
                if b & 0x80 == 0 {
                    break;
                }
                mult *= 128;
            }
            assert_eq!(value, n, "varint {n}");
        }
    }

    #[test]
    fn publish_packet_has_retain_bit_and_topic() {
        // build a publish by hand the way publish() does and check the header
        let topic = "APK.audio/System/Protocols/snmp/x";
        let mut var = Vec::new();
        put_str(topic, &mut var);
        var.extend_from_slice(b"42");
        let mut pkt = vec![0x30 | 0x01]; // retain
        encode_len(var.len(), &mut pkt);
        pkt.extend_from_slice(&var);
        assert_eq!(pkt[0], 0x31, "PUBLISH type 3 with retain bit");
        // topic length prefix
        assert_eq!(((pkt[2] as usize) << 8) | pkt[3] as usize, topic.len());
    }
}

//! MQTT 3.1.1 packets, as far as the Home Assistant link needs them (OASIS
//! MQTT 3.1.1, chapters 2 and 3): CONNECT with a last will, PUBLISH at QoS 0,
//! SUBSCRIBE, PUBACK, PINGREQ and DISCONNECT going out; CONNACK, PUBLISH (QoS 0
//! and 1), PUBACK, SUBACK and PINGRESP coming in.

/// The largest packet the link reads: commands and Home Assistant's status are a
/// few bytes, so anything near this is a mistake.
pub const MAX_PACKET: usize = 256 * 1024;

/// The message the broker publishes for the link when it goes away without a
/// goodbye.
pub struct Will<'a> {
    pub topic: &'a str,
    pub payload: &'a [u8],
    pub retain: bool,
}

pub struct Connect<'a> {
    pub client_id: &'a str,
    pub keep_alive_s: u16,
    pub username: Option<&'a str>,
    pub password: Option<&'a str>,
    pub will: Option<Will<'a>>,
}

/// A packet from the broker.
#[derive(Debug, PartialEq)]
pub enum Packet {
    /// 0 is accepted; see [`refusal`].
    ConnAck { code: u8 },
    Publish {
        topic: String,
        payload: Vec<u8>,
        qos: u8,
        /// The packet id, for QoS 1 and 2.
        id: Option<u16>,
        retain: bool,
    },
    PubAck { id: u16 },
    /// A code per topic: the QoS granted, or 0x80 for refused.
    SubAck { id: u16, codes: Vec<u8> },
    PingResp,
    /// A kind the link doesn't use (by its number).
    Other(u8),
}

/// Why a broker refused the connection, from CONNACK's code.
pub fn refusal(code: u8) -> String {
    match code {
        1 => "the broker doesn't speak MQTT 3.1.1".into(),
        2 => "the broker refused Candela's client id".into(),
        3 => "the broker is unavailable".into(),
        4 => "the broker refused the user name or password".into(),
        5 => "the broker says Candela isn't allowed to connect (check the user and its rights)".into(),
        c => format!("the broker refused the connection (code {c})"),
    }
}

fn put_len(out: &mut Vec<u8>, mut n: usize) {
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

/// A length-prefixed string or binary field (at most 65,535 bytes; longer ones
/// are cut, which the settings' limits keep from happening).
fn put_field(out: &mut Vec<u8>, bytes: &[u8]) {
    let bytes = &bytes[..bytes.len().min(usize::from(u16::MAX))];
    out.extend((bytes.len() as u16).to_be_bytes());
    out.extend(bytes);
}

fn packet(first: u8, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len() + 5);
    out.push(first);
    put_len(&mut out, body.len());
    out.extend(body);
    out
}

pub fn connect(c: &Connect) -> Vec<u8> {
    let mut body = Vec::new();
    put_field(&mut body, b"MQTT");
    // Protocol level 4: 3.1.1.
    body.push(4);
    // A clean session: nothing is kept for the link while it is away.
    let mut flags = 0x02;
    if let Some(w) = &c.will {
        flags |= 0x04;
        if w.retain {
            flags |= 0x20;
        }
    }
    if c.username.is_some() {
        flags |= 0x80;
        if c.password.is_some() {
            flags |= 0x40;
        }
    }
    body.push(flags);
    body.extend(c.keep_alive_s.to_be_bytes());
    put_field(&mut body, c.client_id.as_bytes());
    if let Some(w) = &c.will {
        put_field(&mut body, w.topic.as_bytes());
        put_field(&mut body, w.payload);
    }
    if let Some(u) = c.username {
        put_field(&mut body, u.as_bytes());
        if let Some(p) = c.password {
            put_field(&mut body, p.as_bytes());
        }
    }
    packet(0x10, &body)
}

/// A PUBLISH at QoS 0.
pub fn publish(topic: &str, payload: &[u8], retain: bool) -> Vec<u8> {
    let mut body = Vec::with_capacity(topic.len() + payload.len() + 2);
    put_field(&mut body, topic.as_bytes());
    body.extend(payload);
    packet(0x30 | u8::from(retain), &body)
}

pub fn puback(id: u16) -> Vec<u8> {
    packet(0x40, &id.to_be_bytes())
}

/// A SUBSCRIBE asking QoS 0 for each topic filter.
pub fn subscribe(id: u16, filters: &[String]) -> Vec<u8> {
    let mut body = id.to_be_bytes().to_vec();
    for f in filters {
        put_field(&mut body, f.as_bytes());
        body.push(0);
    }
    packet(0x82, &body)
}

pub fn pingreq() -> Vec<u8> {
    vec![0xC0, 0]
}

pub fn disconnect() -> Vec<u8> {
    vec![0xE0, 0]
}

/// Takes the first whole packet off the front of `buf`: `Ok(None)` while it
/// isn't complete yet.
pub fn read(buf: &mut Vec<u8>) -> Result<Option<Packet>, String> {
    if buf.is_empty() {
        return Ok(None);
    }
    let mut len = 0usize;
    let mut header = None;
    for k in 0..4 {
        let Some(&b) = buf.get(1 + k) else {
            return Ok(None);
        };
        len |= usize::from(b & 0x7F) << (7 * k);
        if b & 0x80 == 0 {
            header = Some(2 + k);
            break;
        }
    }
    let header = header.ok_or("the broker sent a packet with a broken length")?;
    if len > MAX_PACKET {
        return Err(format!("the broker sent a packet of {len} bytes, too large for Candela"));
    }
    if buf.len() < header + len {
        return Ok(None);
    }
    let first = buf[0];
    let body: Vec<u8> = buf[header..header + len].to_vec();
    buf.drain(..header + len);
    parse(first, &body).map(Some)
}

fn parse(first: u8, body: &[u8]) -> Result<Packet, String> {
    let short = || format!("the broker sent a packet too short for its kind ({})", first >> 4);
    let u16_at = |i: usize| -> Result<u16, String> {
        Ok(u16::from_be_bytes([*body.get(i).ok_or_else(short)?, *body.get(i + 1).ok_or_else(short)?]))
    };
    Ok(match first >> 4 {
        2 => Packet::ConnAck {
            code: *body.get(1).ok_or_else(short)?,
        },
        3 => {
            let qos = (first >> 1) & 3;
            let topic_len = usize::from(u16_at(0)?);
            let topic = body.get(2..2 + topic_len).ok_or_else(short)?;
            let topic = String::from_utf8(topic.to_vec()).map_err(|_| "the broker sent a topic that isn't UTF-8".to_string())?;
            let mut rest = 2 + topic_len;
            let id = if qos > 0 {
                let id = u16_at(rest)?;
                rest += 2;
                Some(id)
            } else {
                None
            };
            Packet::Publish {
                topic,
                payload: body[rest..].to_vec(),
                qos,
                id,
                retain: first & 1 == 1,
            }
        }
        4 => Packet::PubAck { id: u16_at(0)? },
        9 => Packet::SubAck {
            id: u16_at(0)?,
            codes: body[2..].to_vec(),
        },
        13 => Packet::PingResp,
        kind => Packet::Other(kind),
    })
}

/// What the tests' broker reads from the link: the client's own packets.
#[cfg(test)]
pub mod client_side {
    /// A packet the link sent, as a broker sees it.
    #[derive(Debug, PartialEq)]
    pub enum Sent {
        Connect {
            client_id: String,
            keep_alive_s: u16,
            username: Option<String>,
            password: Option<String>,
            /// `(topic, payload, retain)`.
            will: Option<(String, String, bool)>,
        },
        Publish { topic: String, payload: String, retain: bool },
        Subscribe { id: u16, filters: Vec<String> },
        PubAck(u16),
        PingReq,
        Disconnect,
    }

    fn field(body: &[u8], at: &mut usize) -> Vec<u8> {
        let len = usize::from(u16::from_be_bytes([body[*at], body[*at + 1]]));
        let out = body[*at + 2..*at + 2 + len].to_vec();
        *at += 2 + len;
        out
    }

    fn text(bytes: Vec<u8>) -> String {
        String::from_utf8(bytes).unwrap()
    }

    /// Takes the first whole packet the link sent off `buf`.
    pub fn read(buf: &mut Vec<u8>) -> Option<Sent> {
        let mut len = 0usize;
        let mut header = None;
        for k in 0..4 {
            let b = *buf.get(1 + k)?;
            len |= usize::from(b & 0x7F) << (7 * k);
            if b & 0x80 == 0 {
                header = Some(2 + k);
                break;
            }
        }
        let header = header?;
        if buf.len() < header + len {
            return None;
        }
        let first = buf[0];
        let body: Vec<u8> = buf[header..header + len].to_vec();
        buf.drain(..header + len);
        let mut at = 0;
        Some(match first >> 4 {
            1 => {
                assert_eq!(field(&body, &mut at), b"MQTT");
                assert_eq!(body[at], 4, "MQTT 3.1.1");
                let flags = body[at + 1];
                let keep_alive_s = u16::from_be_bytes([body[at + 2], body[at + 3]]);
                at += 4;
                let client_id = text(field(&body, &mut at));
                let will = (flags & 0x04 != 0).then(|| {
                    let topic = text(field(&body, &mut at));
                    (topic, text(field(&body, &mut at)), flags & 0x20 != 0)
                });
                let username = (flags & 0x80 != 0).then(|| text(field(&body, &mut at)));
                let password = (flags & 0x40 != 0).then(|| text(field(&body, &mut at)));
                Sent::Connect { client_id, keep_alive_s, username, password, will }
            }
            3 => {
                assert_eq!((first >> 1) & 3, 0, "the link publishes at QoS 0");
                let topic = text(field(&body, &mut at));
                Sent::Publish { topic, payload: text(body[at..].to_vec()), retain: first & 1 == 1 }
            }
            4 => Sent::PubAck(u16::from_be_bytes([body[0], body[1]])),
            8 => {
                assert_eq!(first & 0x0F, 2, "SUBSCRIBE's flags");
                let id = u16::from_be_bytes([body[0], body[1]]);
                at = 2;
                let mut filters = Vec::new();
                while at < body.len() {
                    filters.push(text(field(&body, &mut at)));
                    at += 1;
                }
                Sent::Subscribe { id, filters }
            }
            12 => Sent::PingReq,
            14 => Sent::Disconnect,
            other => panic!("unexpected packet kind {other}"),
        })
    }

    pub fn connack(code: u8) -> Vec<u8> {
        vec![0x20, 2, 0, code]
    }

    pub fn suback(id: u16, codes: &[u8]) -> Vec<u8> {
        let mut out = vec![0x90, (2 + codes.len()) as u8];
        out.extend(id.to_be_bytes());
        out.extend(codes);
        out
    }

    pub fn pingresp() -> Vec<u8> {
        vec![0xD0, 0]
    }

    /// A PUBLISH to the link, at QoS 1 when `id` is given.
    /// A PUBLISH as the broker passes on a message it kept (the retain flag set).
    pub fn publish_retained(topic: &str, payload: &[u8]) -> Vec<u8> {
        let mut out = publish(topic, payload, None);
        out[0] |= 1;
        out
    }

    pub fn publish(topic: &str, payload: &[u8], id: Option<u16>) -> Vec<u8> {
        let mut body = (topic.len() as u16).to_be_bytes().to_vec();
        body.extend(topic.as_bytes());
        if let Some(id) = id {
            body.extend(id.to_be_bytes());
        }
        body.extend(payload);
        let mut out = vec![if id.is_some() { 0x32 } else { 0x30 }];
        super::put_len(&mut out, body.len());
        out.extend(body);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::client_side::{self, Sent};
    use super::*;

    #[test]
    fn lengths_take_one_to_four_bytes() {
        for (n, bytes) in [
            (0usize, vec![0u8]),
            (127, vec![0x7F]),
            (128, vec![0x80, 0x01]),
            (16_383, vec![0xFF, 0x7F]),
            (16_384, vec![0x80, 0x80, 0x01]),
            (268_435_455, vec![0xFF, 0xFF, 0xFF, 0x7F]),
        ] {
            let mut out = Vec::new();
            put_len(&mut out, n);
            assert_eq!(out, bytes, "{n}");
        }
    }

    #[test]
    fn connect_carries_the_will_and_the_login() {
        let bytes = connect(&Connect {
            client_id: "candela-pc",
            keep_alive_s: 30,
            username: Some("ha"),
            password: Some("secret"),
            will: Some(Will { topic: "candela/pc/status", payload: b"offline", retain: true }),
        });
        let mut buf = bytes.clone();
        assert_eq!(
            client_side::read(&mut buf),
            Some(Sent::Connect {
                client_id: "candela-pc".into(),
                keep_alive_s: 30,
                username: Some("ha".into()),
                password: Some("secret".into()),
                will: Some(("candela/pc/status".into(), "offline".into(), true)),
            })
        );
        assert!(buf.is_empty());
        // Clean session, will, will retain, user name and password.
        assert_eq!(bytes[9], 0x02 | 0x04 | 0x20 | 0x80 | 0x40);
        let bare = connect(&Connect { client_id: "x", keep_alive_s: 5, username: None, password: Some("ignored"), will: None });
        assert_eq!(bare[9], 0x02);
    }

    #[test]
    fn packets_are_read_whole_and_one_at_a_time() {
        let mut buf = client_side::connack(0);
        buf.extend(client_side::publish("candela/pc/lighting/set", br#"{"state":"OFF"}"#, Some(7)));
        buf.extend(client_side::suback(1, &[0, 0x80]));
        buf.extend(client_side::pingresp());
        // Half a packet waits for the rest.
        let tail = buf.split_off(5);
        assert_eq!(read(&mut buf).unwrap(), Some(Packet::ConnAck { code: 0 }));
        assert_eq!(read(&mut buf).unwrap(), None);
        buf.extend(tail);
        assert_eq!(
            read(&mut buf).unwrap(),
            Some(Packet::Publish {
                topic: "candela/pc/lighting/set".into(),
                payload: br#"{"state":"OFF"}"#.to_vec(),
                qos: 1,
                id: Some(7),
                retain: false,
            })
        );
        assert_eq!(read(&mut buf).unwrap(), Some(Packet::SubAck { id: 1, codes: vec![0, 0x80] }));
        assert_eq!(read(&mut buf).unwrap(), Some(Packet::PingResp));
        assert_eq!(read(&mut buf).unwrap(), None);
    }

    #[test]
    fn broken_or_huge_packets_are_refused() {
        let mut buf = vec![0x30, 0xFF, 0xFF, 0xFF, 0xFF, 0x01];
        assert!(read(&mut buf).unwrap_err().contains("broken length"));
        let mut buf = vec![0x30, 0x80, 0x80, 0x80, 0x01];
        assert!(read(&mut buf).unwrap_err().contains("too large"));
        // A PUBLISH whose topic runs past its end.
        let mut buf = vec![0x30, 3, 0, 9, b'a'];
        assert!(read(&mut buf).unwrap_err().contains("too short"));
    }

    #[test]
    fn outgoing_packets_read_back() {
        let mut buf = publish("candela/pc/status", b"online", true);
        buf.extend(subscribe(1, &["homeassistant/status".into(), "candela/pc/+/set".into()]));
        buf.extend(puback(9));
        buf.extend(pingreq());
        buf.extend(disconnect());
        let mut sent = Vec::new();
        while let Some(p) = client_side::read(&mut buf) {
            sent.push(p);
        }
        assert_eq!(
            sent,
            [
                Sent::Publish { topic: "candela/pc/status".into(), payload: "online".into(), retain: true },
                Sent::Subscribe { id: 1, filters: vec!["homeassistant/status".into(), "candela/pc/+/set".into()] },
                Sent::PubAck(9),
                Sent::PingReq,
                Sent::Disconnect,
            ]
        );
        assert!(refusal(4).contains("user name or password"));
    }
}

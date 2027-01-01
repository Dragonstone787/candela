//! A one-shot mDNS search (RFC 6762, DNS-SD RFC 6763) for lights that announce
//! themselves: WLED (`_wled._tcp`), Nanoleaf (`_nanoleafapi._tcp`) and Elgato
//! (`_elg._tcp`). Only run
//! when the user starts a search: one question (asked twice, in case the first
//! is lost) to 224.0.0.251:5353, then the answers that come in a few seconds.
//! Nothing listens before or after.
//!
//! The question asks for unicast answers (the QU bit) from a port of its own, so
//! lights answer straight to it; where port 5353 can be shared, multicast answers
//! are heard too. The parser reads what any host on the LAN may send, so it checks
//! every length and follows at most a few name pointers.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::time::{Duration, Instant};

/// mDNS's group and port.
pub const GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);
pub const PORT: u16 = 5353;

const TYPE_A: u16 = 1;
const TYPE_PTR: u16 = 12;
const TYPE_TXT: u16 = 16;
const TYPE_SRV: u16 = 33;
const CLASS_IN: u16 = 1;
/// In a question: answer by unicast.
const QU: u16 = 0x8000;
/// Name pointers followed at most, against loops.
const MAX_JUMPS: usize = 16;

/// One service instance found.
#[derive(Clone, Debug, PartialEq)]
pub struct Instance {
    /// Its instance name's first label ("WLED-Desk").
    pub name: String,
    pub addr: IpAddr,
    pub port: u16,
    /// Its TXT record as key=value pairs (keys in lower case).
    pub txt: HashMap<String, String>,
}

/// The data of one resource record, as far as a search needs it.
#[derive(Clone, Debug, PartialEq)]
pub enum Data {
    Ptr(String),
    Srv { port: u16, target: String },
    A(Ipv4Addr),
    Txt(Vec<String>),
    Other,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    pub name: String,
    pub data: Data,
}

/// A question for `service` (`_wled._tcp.local`), PTR, asking for unicast answers.
pub fn query(service: &str) -> Vec<u8> {
    let mut q = vec![0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    for label in service.trim_end_matches('.').split('.') {
        let label = &label.as_bytes()[..label.len().min(63)];
        q.push(label.len() as u8);
        q.extend_from_slice(label);
    }
    q.push(0);
    q.extend_from_slice(&TYPE_PTR.to_be_bytes());
    q.extend_from_slice(&(CLASS_IN | QU).to_be_bytes());
    q
}

/// The longest name taken, in bytes with its dots (DNS allows 255): compression
/// lets a small message spell out far longer ones, many times over.
const MAX_NAME: usize = 255;
/// The most records read from one message: real answers hold a handful.
const MAX_RECORDS: u32 = 256;
/// The most records kept from one search, over all the messages heard: anyone on
/// the network can answer, as often as they like.
const MAX_HEARD: usize = 2048;

/// Reads a (possibly compressed) name at `pos`; returns it and where the record
/// goes on after it. `None` for a broken name or one over [`MAX_NAME`].
fn read_name(msg: &[u8], mut pos: usize) -> Option<(String, usize)> {
    let mut labels: Vec<String> = Vec::new();
    let mut after = None;
    let mut jumps = 0;
    let mut total = 0;
    loop {
        let len = *msg.get(pos)?;
        match len {
            0 => {
                return Some((labels.join("."), after.unwrap_or(pos + 1)));
            }
            l if l & 0xC0 == 0xC0 => {
                let target = (usize::from(l & 0x3F) << 8) | usize::from(*msg.get(pos + 1)?);
                after.get_or_insert(pos + 2);
                jumps += 1;
                if jumps > MAX_JUMPS || target >= msg.len() {
                    return None;
                }
                pos = target;
            }
            l if l & 0xC0 == 0 => {
                let l = usize::from(l);
                let bytes = msg.get(pos + 1..pos + 1 + l)?;
                total += l + 1;
                if total > MAX_NAME {
                    return None;
                }
                labels.push(String::from_utf8_lossy(bytes).into_owned());
                pos += 1 + l;
            }
            _ => return None,
        }
    }
}

fn u16_at(msg: &[u8], pos: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*msg.get(pos)?, *msg.get(pos + 1)?]))
}

/// Every answer, authority and additional record of a DNS message, the first
/// [`MAX_RECORDS`] of them (`None`: not a response, or broken).
pub fn parse(msg: &[u8]) -> Option<Vec<Record>> {
    if msg.len() < 12 || msg[2] & 0x80 == 0 {
        return None;
    }
    let questions = u16_at(msg, 4)?;
    let records =
        u32::from(u16_at(msg, 6)?) + u32::from(u16_at(msg, 8)?) + u32::from(u16_at(msg, 10)?);
    let mut pos = 12;
    for _ in 0..questions {
        let (_, p) = read_name(msg, pos)?;
        pos = p + 4;
    }
    let mut out = Vec::new();
    for _ in 0..records.min(MAX_RECORDS) {
        let (name, p) = read_name(msg, pos)?;
        let rtype = u16_at(msg, p)?;
        let len = usize::from(u16_at(msg, p + 8)?);
        let start = p + 10;
        let rdata = msg.get(start..start + len)?;
        let data = match rtype {
            TYPE_PTR => Data::Ptr(read_name(msg, start)?.0),
            TYPE_SRV if len >= 7 => Data::Srv {
                port: u16_at(msg, start + 4)?,
                target: read_name(msg, start + 6)?.0,
            },
            TYPE_A if len == 4 => Data::A(Ipv4Addr::new(rdata[0], rdata[1], rdata[2], rdata[3])),
            TYPE_TXT => {
                let mut strings = Vec::new();
                let mut i = 0;
                while i < rdata.len() {
                    let l = usize::from(rdata[i]);
                    let s = rdata.get(i + 1..i + 1 + l)?;
                    strings.push(String::from_utf8_lossy(s).into_owned());
                    i += 1 + l;
                }
                Data::Txt(strings)
            }
            _ => Data::Other,
        };
        out.push(Record { name, data });
        pos = start + len;
    }
    Some(out)
}

fn same_name(a: &str, b: &str) -> bool {
    a.trim_end_matches('.')
        .eq_ignore_ascii_case(b.trim_end_matches('.'))
}

/// The instances of `service` in the records heard (each with the address it was
/// heard from, used when no A record names the host's address).
pub fn instances(service: &str, heard: &[(Vec<Record>, IpAddr)]) -> Vec<Instance> {
    let all: Vec<(&Record, IpAddr)> = heard
        .iter()
        .flat_map(|(rs, from)| rs.iter().map(move |r| (r, *from)))
        .collect();
    let mut out: Vec<Instance> = Vec::new();
    for (r, from) in &all {
        let Data::Ptr(instance) = &r.data else {
            continue;
        };
        if !same_name(&r.name, service) {
            continue;
        }
        let Some((port, target)) = all.iter().find_map(|(s, _)| match &s.data {
            Data::Srv { port, target } if same_name(&s.name, instance) => {
                Some((*port, target.clone()))
            }
            _ => None,
        }) else {
            continue;
        };
        let addr = all
            .iter()
            .find_map(|(a, _)| match a.data {
                Data::A(ip) if same_name(&a.name, &target) => Some(IpAddr::V4(ip)),
                _ => None,
            })
            .unwrap_or(*from);
        let txt = all
            .iter()
            .find_map(|(t, _)| match &t.data {
                Data::Txt(strings) if same_name(&t.name, instance) => Some(strings.clone()),
                _ => None,
            })
            .unwrap_or_default()
            .into_iter()
            .filter_map(|s| {
                let (k, v) = s.split_once('=').unwrap_or((s.as_str(), ""));
                (!k.is_empty()).then(|| (k.to_ascii_lowercase(), v.to_string()))
            })
            .collect();
        let name = instance.split('.').next().unwrap_or(instance).to_string();
        if !out.iter().any(|i| i.name == name && i.addr == addr) {
            out.push(Instance {
                name,
                addr,
                port,
                txt,
            });
        }
    }
    out
}

/// Where a search asks: the mDNS group, or in tests a fake on 127.0.0.1.
#[derive(Clone, Copy, Debug)]
pub struct Target {
    pub to: SocketAddr,
    /// Also listen on port 5353 for multicast answers (the real search only).
    pub listen_group: bool,
}

impl Default for Target {
    fn default() -> Self {
        Self {
            to: SocketAddr::V4(SocketAddrV4::new(GROUP, PORT)),
            listen_group: true,
        }
    }
}

/// A socket on port 5353 that shares it with the system's own mDNS responder,
/// joined to the group: multicast answers to anyone's question. Best effort.
/// Joined on each of `from`, or on the card the system picks when it is empty.
fn group_listener(from: &[Ipv4Addr]) -> Option<UdpSocket> {
    use socket2::{Domain, Protocol, Socket, Type};
    let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP)).ok()?;
    s.set_reuse_address(true).ok()?;
    #[cfg(unix)]
    let _ = s.set_reuse_port(true);
    s.bind(&SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, PORT)).into())
        .ok()?;
    let s: UdpSocket = s.into();
    if from.is_empty() {
        s.join_multicast_v4(&GROUP, &Ipv4Addr::UNSPECIFIED).ok()?;
    } else if from.iter().filter(|ip| s.join_multicast_v4(&GROUP, ip).is_ok()).count() == 0 {
        return None;
    }
    Some(s)
}

/// Asks for `service` from each of `from` (this PC's own addresses; empty: the one
/// the system picks) and collects the instances that answer within `wait`.
pub fn browse(service: &str, wait: Duration, target: Target, from: &[Ipv4Addr]) -> Vec<Instance> {
    let loopback = [Ipv4Addr::LOCALHOST];
    let from = if target.to.ip().is_loopback() { &loopback[..] } else { from };
    let Ok(socket) = crate::senders::Senders::bind(from) else {
        return Vec::new();
    };
    socket.set_multicast_ttl_v4(255);
    let group = if target.listen_group {
        group_listener(from)
    } else {
        None
    };
    let q = query(service);
    let started = Instant::now();
    let mut asked = 0;
    let mut heard: Vec<(Vec<Record>, IpAddr)> = Vec::new();
    let mut kept = 0;
    let mut buf = vec![0u8; 9000];
    while started.elapsed() < wait {
        // Ask at once and again a third of the way in.
        if asked == 0 || (asked == 1 && started.elapsed() >= wait / 3) {
            socket.send_to(&q, target.to);
            asked += 1;
        }
        let slice = Duration::from_millis(50);
        socket.set_read_timeout(slice);
        for on_group in [false, true] {
            let got = match (on_group, &group) {
                (false, _) => socket.recv_from(&mut buf),
                (true, Some(g)) => {
                    let _ = g.set_read_timeout(Some(slice));
                    g.recv_from(&mut buf)
                }
                (true, None) => continue,
            };
            if let Ok((n, at)) = got
                && let Some(records) = parse(&buf[..n])
                && kept + records.len() <= MAX_HEARD
            {
                kept += records.len();
                heard.push((records, at.ip()));
            }
        }
    }
    instances(service, &heard)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use proptest::prelude::*;

    /// A response announcing `instance` of `service` at `ip:port` with `txt`, with
    /// compressed names as responders send them.
    pub(crate) fn announcement(
        service: &str,
        instance: &str,
        host: &str,
        ip: [u8; 4],
        port: u16,
        txt: &[&str],
    ) -> Vec<u8> {
        let mut m = vec![0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 3];
        let name = |m: &mut Vec<u8>, labels: &str| {
            for l in labels.split('.') {
                m.push(l.len() as u8);
                m.extend_from_slice(l.as_bytes());
            }
            m.push(0);
        };
        let rr = |m: &mut Vec<u8>, rtype: u16, data: &[u8]| {
            m.extend_from_slice(&rtype.to_be_bytes());
            m.extend_from_slice(&0x8001u16.to_be_bytes());
            m.extend_from_slice(&120u32.to_be_bytes());
            m.extend_from_slice(&(data.len() as u16).to_be_bytes());
            m.extend_from_slice(data);
        };
        // PTR service -> instance.service (the instance name points back at the service).
        let service_at = m.len();
        name(&mut m, service);
        let mut ptr = vec![instance.len() as u8];
        ptr.extend_from_slice(instance.as_bytes());
        ptr.extend_from_slice(&[0xC0 | (service_at >> 8) as u8, service_at as u8]);
        rr(&mut m, TYPE_PTR, &ptr);
        // SRV instance.service -> host.local:port.
        let mut inst = vec![instance.len() as u8];
        inst.extend_from_slice(instance.as_bytes());
        inst.extend_from_slice(&[0xC0 | (service_at >> 8) as u8, service_at as u8]);
        m.extend_from_slice(&inst);
        let mut srv = vec![0, 0, 0, 0];
        srv.extend_from_slice(&port.to_be_bytes());
        let mut target = Vec::new();
        name(&mut target, &format!("{host}.local"));
        srv.extend_from_slice(&target);
        rr(&mut m, TYPE_SRV, &srv);
        // TXT for the instance.
        m.extend_from_slice(&inst);
        let mut t = Vec::new();
        for s in txt {
            t.push(s.len() as u8);
            t.extend_from_slice(s.as_bytes());
        }
        rr(&mut m, TYPE_TXT, &t);
        // A for the host.
        name(&mut m, &format!("{host}.local"));
        rr(&mut m, TYPE_A, &ip);
        m
    }

    #[test]
    fn the_question_is_a_unicast_ptr_query() {
        let q = query("_wled._tcp.local");
        assert_eq!(&q[..12], &[0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0]);
        assert_eq!(&q[12..18], b"\x05_wled");
        assert!(q.ends_with(&[0, 0, 12, 0x80, 1]));
    }

    /// A crafted answer can't make the search hold much: a name spelled out
    /// through compression beyond DNS's 255 bytes is refused, and only so many
    /// records of a message are read.
    #[test]
    fn long_names_and_record_floods_are_capped() {
        // Five labels of 63 bytes, each pointing on to the one before: 320 bytes.
        let mut m = vec![0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 0];
        let mut last = None;
        for _ in 0..5 {
            let at = m.len();
            m.push(63);
            m.extend_from_slice(&[b'a'; 63]);
            match last {
                Some(p) => m.extend_from_slice(&[0xC0 | (p >> 8) as u8, p as u8]),
                None => m.push(0),
            }
            last = Some(at);
        }
        let chain = last.unwrap();
        assert!(read_name(&m, chain).is_none(), "320 bytes of name");
        assert!(read_name(&m, 12 + 65 + 66).is_some(), "three labels are fine");
        let at = m.len();
        m.extend_from_slice(&[0xC0 | (chain >> 8) as u8, chain as u8]);
        m.extend_from_slice(&[0, 16, 0x80, 1, 0, 0, 0, 120, 0, 0]);
        assert!(read_name(&m, at).is_none() && parse(&m).is_none());

        // A message that claims and holds 700 small records.
        let mut m = vec![0, 0, 0x84, 0, 0, 0, 700u16.to_be_bytes()[0], 700u16.to_be_bytes()[1], 0, 0, 0, 0];
        for _ in 0..700 {
            m.extend_from_slice(&[1, b'x', 0, 0, 16, 0x80, 1, 0, 0, 0, 120, 0, 0]);
        }
        assert_eq!(parse(&m).unwrap().len(), MAX_RECORDS as usize);
    }

    #[test]
    fn an_announcement_gives_its_instance() {
        let msg = announcement(
            "_wled._tcp.local",
            "WLED-Desk",
            "wled-desk",
            [192, 168, 1, 50],
            80,
            &["mac=aabbccddeeff", "Flag"],
        );
        let records = parse(&msg).unwrap();
        assert_eq!(records.len(), 4);
        let found = instances(
            "_wled._tcp.local",
            &[(records, IpAddr::from([10, 0, 0, 9]))],
        );
        assert_eq!(found.len(), 1);
        let i = &found[0];
        assert_eq!(i.name, "WLED-Desk");
        assert_eq!(i.addr, IpAddr::from([192, 168, 1, 50]));
        assert_eq!(i.port, 80);
        assert_eq!(i.txt.get("mac").map(String::as_str), Some("aabbccddeeff"));
        assert_eq!(i.txt.get("flag").map(String::as_str), Some(""));
        // Another service's records are left out.
        assert!(
            instances(
                "_hue._tcp.local",
                &[(parse(&msg).unwrap(), IpAddr::from([10, 0, 0, 9]))]
            )
            .is_empty()
        );
    }

    #[test]
    fn loops_and_cut_messages_are_refused() {
        // A name pointing at itself.
        let mut m = vec![0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 0];
        m.extend_from_slice(&[0xC0, 12]);
        assert!(parse(&m).is_none());
        // A query, not a response.
        assert!(parse(&query("_hue._tcp.local")).is_none());
        let msg = announcement(
            "_hue._tcp.local",
            "Hue Bridge",
            "bridge",
            [10, 0, 0, 2],
            443,
            &[],
        );
        for cut in 0..msg.len() {
            let _ = parse(&msg[..cut]);
        }
    }

    #[test]
    fn a_search_hears_a_responder_on_loopback() {
        let responder = UdpSocket::bind("127.0.0.1:0").unwrap();
        responder
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let to = responder.local_addr().unwrap();
        let t = std::thread::spawn(move || {
            let mut buf = [0u8; 512];
            let (n, from) = responder.recv_from(&mut buf).unwrap();
            assert_eq!(&buf[..n], &query("_nanoleafapi._tcp.local")[..]);
            let a = announcement(
                "_nanoleafapi._tcp.local",
                "Shapes C3F1",
                "shapes",
                [127, 0, 0, 1],
                16021,
                &["md=NL42"],
            );
            responder.send_to(&a, from).unwrap();
        });
        let found = browse(
            "_nanoleafapi._tcp.local",
            Duration::from_millis(400),
            Target {
                to,
                listen_group: false,
            },
            &[],
        );
        t.join().unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].name.as_str(), found[0].port),
            ("Shapes C3F1", 16021)
        );
    }

    proptest! {
        #[test]
        fn any_bytes_parse_without_panicking(bytes in proptest::collection::vec(any::<u8>(), 0..600)) {
            let _ = parse(&bytes);
        }

        #[test]
        fn changed_bytes_of_an_announcement_parse_without_panicking(at in 0usize..200, byte in any::<u8>()) {
            let mut msg = announcement("_wled._tcp.local", "WLED", "wled", [1, 2, 3, 4], 80, &["mac=00"]);
            let i = at % msg.len();
            msg[i] = byte;
            if let Some(records) = parse(&msg) {
                let _ = instances("_wled._tcp.local", &[(records, IpAddr::from([1, 1, 1, 1]))]);
            }
        }
    }
}

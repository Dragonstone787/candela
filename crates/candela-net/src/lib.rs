//! Lights on the network, as Candela devices: WLED (DDP or E1.31), Govee (LAN
//! API), Nanoleaf (External Control), Philips Hue bridges (an entertainment
//! area streamed over DTLS, other lights over CLIP v2; experimental, see
//! [`hue`]), Elgato's Key Lights, Ring Light and Light Strip (their HTTP API;
//! experimental, see [`elgato`]), LIFX lights (their LAN protocol;
//! experimental, see [`lifx`]), Twinkly lights (their web interface and
//! real-time frames; experimental, see [`twinkly`]), Yeelight lamps (their LAN
//! protocol; experimental, see [`yeelight`]) and WiZ lamps (their LAN protocol;
//! experimental, see [`wiz`]).
//!
//! The user adds each light (by address, or from a search they start); the
//! settings keep it as a [`NetLight`] with what Candela read of it (its LEDs or
//! panels), so [`open`] makes a device of it without asking the network anything. A device talks to its light only while it runs:
//! [`Device::start`](candela_core::device::Device::start) checks that the light
//! answers (with a short timeout) and takes it over, frames go out over UDP and
//! never wait for anything, and a small thread asks the light now and then
//! whether it is still there. Once it stopped answering, the device reports it
//! gone; the service then starts it again with growing pauses (1 to 30 s), so it
//! comes back on its own when the light does, and nothing else waits for it. After
//! several failed starts the network is searched once for the light's id, in case it
//! has another address now.
//! Elgato's lights take only HTTP: their frames hand a change to a thread that
//! sends it, a few a second, and that thread's requests tell whether the light
//! is still there. A WiZ lamp gets so few changes that its device waits for each
//! answer.
//!
//! Every protocol's sources and the choices made are in
//! `docs/research/network-lights.md`; LIFX's is `docs/protocols/lifx.md`,
//! Twinkly's `docs/protocols/twinkly.md`, Yeelight's `docs/protocols/yeelight.md`,
//! WiZ's `docs/protocols/wiz.md`.

pub mod ddp;
pub mod e131;
pub mod elgato;
mod changed;
#[cfg(test)]
mod fake;
pub mod govee;
mod http;
pub mod hue;
pub mod lifx;
mod light;
pub mod mdns;
pub mod nanoleaf;
mod refind;
mod senders;
pub mod twinkly;
mod watch;
pub mod wiz;
pub mod wled;
pub mod yeelight;

pub use light::{Layout, NetKind, NetLight, Panel, check_host, parse_address};

use candela_core::device::Device;
use serde::Serialize;
use std::net::Ipv4Addr;
use std::time::Duration;

pub use changed::when_changed;
pub use senders::searchable;

/// The most lights a search keeps: whatever answers, it can't fill the memory.
pub(crate) const MAX_FOUND: usize = 64;
/// What a lamp says that somebody else changed while Candela had it.
pub(crate) const TAKEN: &str = "Another app or a switch changed this lamp, so Candela leaves it alone. Hand it back and take it back to go on.";

/// Makes a device of a light the settings keep. No network I/O: the device talks
/// to the light when it starts.
pub fn open(light: &NetLight) -> Result<Box<dyn Device>, String> {
    light.check()?;
    Ok(match light.kind {
        NetKind::Wled => Box::new(wled::Wled::open(light)),
        NetKind::Govee => Box::new(govee::Govee::open(light)),
        NetKind::Nanoleaf => Box::new(nanoleaf::Nanoleaf::open(light)?),
        NetKind::Hue => Box::new(hue::Hue::open(light)?),
        NetKind::Elgato => Box::new(elgato::Elgato::open(light)),
        NetKind::Lifx => Box::new(lifx::Lifx::open(light)),
        NetKind::Twinkly => Box::new(twinkly::Twinkly::open(light)),
        NetKind::Yeelight => Box::new(yeelight::Yeelight::open(light)?),
        NetKind::Wiz => Box::new(wiz::Wiz::open(light)),
    })
}

/// Asks the light at `host` what it is and how its LEDs or panels sit, for adding
/// it or reading it again. A Nanoleaf needs the `token` pairing gave; a Hue bridge
/// is read with everything pairing gave ([`reread`]).
pub fn read(
    kind: NetKind,
    host: &str,
    port: Option<u16>,
    token: Option<&str>,
) -> Result<NetLight, String> {
    check_host(host)?;
    let port = port.unwrap_or(kind.default_port());
    let need = || format!("pair the {} first", kind.name());
    let mut light = match kind {
        NetKind::Wled => wled::read(host, port)?,
        NetKind::Govee => govee::read(host)?,
        NetKind::Nanoleaf => nanoleaf::read(host, port, token.ok_or_else(need)?)?,
        NetKind::Hue => return Err(need()),
        NetKind::Elgato => elgato::read(host, port)?,
        NetKind::Lifx => lifx::read(host, port)?,
        NetKind::Twinkly => twinkly::read(host, port)?,
        NetKind::Yeelight => yeelight::read(host, port)?,
        NetKind::Wiz => wiz::read(host, port)?,
    };
    light.check()?;
    light.host = host.trim().to_string();
    Ok(light)
}

/// Reads a light the settings keep again, at its saved address, with what
/// pairing gave it.
pub fn reread(saved: &NetLight) -> Result<NetLight, String> {
    saved.check()?;
    match saved.kind {
        NetKind::Hue => {
            let light = hue::reread(saved)?;
            light.check()?;
            Ok(light)
        }
        NetKind::Yeelight => {
            let light = yeelight::reread(saved)?;
            light.check()?;
            Ok(light)
        }
        kind => read(kind, &saved.host, saved.port, saved.token.as_deref()),
    }
}

/// Pairs with a light that hands out a token only while a button on it is pressed
/// (Nanoleaf, a Hue bridge's link button), then reads it.
pub fn pair(kind: NetKind, host: &str, port: Option<u16>) -> Result<NetLight, String> {
    check_host(host)?;
    let port = port.unwrap_or(kind.default_port());
    match kind {
        NetKind::Nanoleaf => {
            let token = nanoleaf::pair(host, port)?;
            read(kind, host, Some(port), Some(&token))
        }
        NetKind::Hue => {
            let light = hue::pair(host, port)?;
            light.check()?;
            Ok(light)
        }
        NetKind::Wled
        | NetKind::Govee
        | NetKind::Elgato
        | NetKind::Lifx
        | NetKind::Twinkly
        | NetKind::Yeelight
        | NetKind::Wiz => Err(format!("{} lights need no pairing", kind.name())),
    }
}

/// A light a search found.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Found {
    pub kind: NetKind,
    pub host: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub model: String,
    /// Its device id, when the search tells it (`wled:aabbccddeeff`), so the
    /// website can tell which ones are added already.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

/// What a search found, and what kept it from hearing everything.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Search {
    pub found: Vec<Found>,
    pub notes: Vec<String>,
}

/// Searches the network for lights for `wait`: mDNS for WLED, Nanoleaf, Hue
/// bridges and Elgato, and Govee's, LIFX's, Twinkly's, Yeelight's and WiZ's own searches.
/// Only when the user asks for it.
pub fn discover(wait: Duration) -> Search {
    discover_from(wait, &[])
}

/// [`discover`], with every search sent from each of `from` (this PC's own
/// addresses, see [`searchable`]) and the answers joined. Empty: from the one
/// address the system picks.
pub fn discover_from(wait: Duration, from: &[Ipv4Addr]) -> Search {
    let wait = wait.clamp(Duration::from_secs(1), Duration::from_secs(10));
    let from = searchable(from.iter().copied());
    let own = |f: fn(Duration, &[Ipv4Addr]) -> Search| -> Own {
        let from = from.clone();
        Box::new(move |wait| f(wait, &from))
    };
    let at = from.clone();
    let govee = move |wait| match govee::discover(wait, &at) {
        Ok(lights) => Search {
            found: lights.into_iter().map(govee::found).collect(),
            notes: Vec::new(),
        },
        Err(why) => Search {
            found: Vec::new(),
            notes: vec![why],
        },
    };
    search(
        mdns::Target::default(),
        &from,
        wait,
        vec![
            Box::new(govee),
            own(lifx::discover),
            own(twinkly::discover),
            own(yeelight::discover),
            own(wiz::discover),
        ],
    )
}

/// The search of a kind that has its own.
type Own = Box<dyn FnOnce(Duration) -> Search + Send>;

/// The mDNS services of the kinds that announce themselves (the others have their
/// own search).
const SERVICES: [(NetKind, &str); 4] = [
    (NetKind::Wled, "_wled._tcp.local"),
    (NetKind::Nanoleaf, "_nanoleafapi._tcp.local"),
    (NetKind::Hue, "_hue._tcp.local"),
    // The service python-elgato's search looks for (see `elgato`).
    (NetKind::Elgato, elgato::SERVICE),
];

fn search(
    target: mdns::Target,
    from: &[Ipv4Addr],
    wait: Duration,
    own: Vec<Own>,
) -> Search {
    std::thread::scope(|s| {
        let browsing: Vec<_> = SERVICES
            .iter()
            .map(|(kind, service)| (*kind, s.spawn(move || mdns::browse(service, wait, target, from))))
            .collect();
        let own: Vec<_> = own
            .into_iter()
            .map(|f| s.spawn(move || f(wait)))
            .collect();
        let mut out = Search::default();
        for (kind, h) in browsing {
            for i in h.join().unwrap_or_default() {
                out.found.push(found(kind, &i));
            }
        }
        for h in own {
            let r = h.join().unwrap_or_default();
            out.found.extend(r.found);
            out.notes.extend(r.notes);
        }
        out.found
            .sort_by(|a, b| (a.kind, &a.name, &a.host).cmp(&(b.kind, &b.name, &b.host)));
        out.found
            .dedup_by(|a, b| a.kind == b.kind && a.host == b.host);
        out
    })
}

fn found(kind: NetKind, i: &mdns::Instance) -> Found {
    let txt = |k: &str| {
        i.txt
            .get(k)
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    };
    let id = match kind {
        NetKind::Wled => txt("mac").map(|m| format!("wled:{}", light::id_part(&m))),
        // As Hyperion's wizard reads a bridge's id.
        NetKind::Hue => txt("bridgeid").map(|b| format!("hue:{}", light::id_part(&b))),
        // Elgato's id is its serial number, which only the light's API gives.
        NetKind::Nanoleaf
        | NetKind::Govee
        | NetKind::Elgato
        | NetKind::Lifx
        | NetKind::Twinkly
        | NetKind::Yeelight
        | NetKind::Wiz => None,
    };
    Found {
        kind,
        host: i.addr.to_string(),
        port: (i.port != kind.default_port() && i.port != 0).then_some(i.port),
        name: i.name.replace("\\032", " "),
        model: txt("md").unwrap_or_default(),
        id,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::UdpSocket;

    #[test]
    fn a_search_hears_mdns_answers_and_govee() {
        // A responder on 127.0.0.1 that answers every question with a WLED.
        let responder = UdpSocket::bind("127.0.0.1:0").unwrap();
        responder
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let to = responder.local_addr().unwrap();
        std::thread::spawn(move || {
            let mut buf = [0u8; 1500];
            for _ in 0..12 {
                let Ok((n, from)) = responder.recv_from(&mut buf) else {
                    return;
                };
                let q = mdns::parse(&buf[..n]).unwrap_or_default();
                let asks_wled =
                    q.is_empty() && String::from_utf8_lossy(&buf[..n]).contains("_wled");
                if asks_wled {
                    let a = mdns::tests::announcement(
                        "_wled._tcp.local",
                        "WLED-Desk",
                        "wled-desk.local",
                        [127, 0, 0, 1],
                        80,
                        &["mac=aabbccddeeff"],
                    );
                    let _ = responder.send_to(&a, from);
                }
            }
        });
        let target = mdns::Target {
            to,
            listen_group: false,
        };
        let govee = |_| {
            let mut l = govee::light_from(
                &govee::ScanInfo {
                    ip: None,
                    device: "AA:BB".into(),
                    sku: "H6056".into(),
                    firmware: None,
                },
                "127.0.0.2",
            );
            l.name = "Bar".into();
            Search {
                found: vec![govee::found(l)],
                notes: Vec::new(),
            }
        };
        let s = search(target, &[], Duration::from_millis(600), vec![Box::new(govee)]);
        assert_eq!(s.found.len(), 2, "{s:?}");
        assert_eq!(s.found[0].kind, NetKind::Wled);
        assert_eq!(s.found[0].id.as_deref(), Some("wled:aabbccddeeff"));
        assert_eq!(s.found[0].name, "WLED-Desk");
        assert_eq!(s.found[0].port, None);
        assert_eq!(s.found[1].id.as_deref(), Some("govee:aabb"));
        let deaf = search(
            mdns::Target {
                to,
                listen_group: false,
            },
            &[],
            Duration::from_millis(200),
            vec![Box::new(|_| Search {
                found: Vec::new(),
                notes: vec!["port taken".into()],
            })],
        );
        assert_eq!(deaf.notes, vec!["port taken".to_string()]);
    }

    #[test]
    fn an_elgato_light_is_found_by_its_service() {
        // A responder on 127.0.0.1 that answers questions for Elgato's service.
        let responder = UdpSocket::bind("127.0.0.1:0").unwrap();
        responder
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let to = responder.local_addr().unwrap();
        std::thread::spawn(move || {
            let mut buf = [0u8; 1500];
            for _ in 0..12 {
                let Ok((n, from)) = responder.recv_from(&mut buf) else {
                    return;
                };
                let q = mdns::parse(&buf[..n]).unwrap_or_default();
                if q.is_empty() && String::from_utf8_lossy(&buf[..n]).contains("_elg") {
                    let a = mdns::tests::announcement(
                        elgato::SERVICE,
                        "Elgato Key Light 7A2B",
                        "elgato-key-light-7a2b",
                        [127, 0, 0, 1],
                        elgato::PORT,
                        &["md=Elgato Key Light"],
                    );
                    let _ = responder.send_to(&a, from);
                }
            }
        });
        let target = mdns::Target {
            to,
            listen_group: false,
        };
        let s = search(target, &[], Duration::from_millis(600), Vec::new());
        assert_eq!(
            s.found,
            vec![Found {
                kind: NetKind::Elgato,
                host: "127.0.0.1".into(),
                port: None,
                name: "Elgato Key Light 7A2B".into(),
                model: "Elgato Key Light".into(),
                id: None,
            }]
        );
        assert!(pair(NetKind::Elgato, "127.0.0.1", None).is_err());
    }

    #[test]
    fn opening_needs_no_network_and_checks_the_entry() {
        let light = NetLight {
            id: "wled:aabbcc".into(),
            kind: NetKind::Wled,
            host: "192.0.2.10".into(),
            port: None,
            name: "Desk".into(),
            model: String::new(),
            firmware: None,
            token: None,
            layout: Layout {
                leds: 30,
                ..Default::default()
            },
            hue: None,
        };
        let dev = open(&light).unwrap();
        assert_eq!(dev.info().id, "wled:aabbcc");
        assert_eq!(dev.total_leds(), 30);
        assert!(
            open(&NetLight {
                host: "bad host".into(),
                ..light.clone()
            })
            .is_err()
        );
        let nanoleaf = NetLight {
            id: "nanoleaf:s1".into(),
            kind: NetKind::Nanoleaf,
            ..light
        };
        assert!(open(&nanoleaf).err().unwrap().contains("pair"));
        let elgato = NetLight {
            id: "elgato:cn11a1a00001".into(),
            kind: NetKind::Elgato,
            name: "Key Light".into(),
            model: "Elgato Key Light".into(),
            layout: Layout {
                leds: 1,
                ..Default::default()
            },
            ..nanoleaf.clone()
        };
        let dev = open(&elgato).unwrap();
        assert_eq!((dev.info().driver.as_str(), dev.total_leds()), ("elgato", 1));
        assert!(
            read(NetKind::Nanoleaf, "192.0.2.10", None, None)
                .unwrap_err()
                .contains("pair")
        );
        // A Hue bridge opens only with what pairing gave.
        let bridge = NetLight {
            id: "hue:001788fffe23bfc2".into(),
            kind: NetKind::Hue,
            ..nanoleaf
        };
        assert!(open(&bridge).err().unwrap().contains("pair"));
        assert!(
            read(NetKind::Hue, "192.0.2.10", None, Some("key"))
                .unwrap_err()
                .contains("pair")
        );
        assert!(reread(&bridge).unwrap_err().contains("pair"));
    }

    #[test]
    fn a_hue_bridge_is_found_by_its_id() {
        let i = mdns::Instance {
            name: "Hue Bridge - 23BFC2".into(),
            addr: [192, 0, 2, 7].into(),
            port: 443,
            txt: [
                ("bridgeid".to_string(), "001788fffe23bfc2".to_string()),
                ("modelid".to_string(), "BSB002".to_string()),
            ]
            .into_iter()
            .collect(),
        };
        let f = found(NetKind::Hue, &i);
        assert_eq!(f.id.as_deref(), Some("hue:001788fffe23bfc2"));
        assert_eq!(f.port, None);
        assert_eq!(f.host, "192.0.2.7");
    }
}

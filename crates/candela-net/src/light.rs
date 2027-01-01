//! A light on the network as the settings keep it: what it is, where, its pairing
//! token, and what Candela last read of it (its LEDs or panels), so it can be
//! opened, placed and shown without asking it anything.

use serde::{Deserialize, Serialize};

/// The kinds of lights on the network Candela drives.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NetKind {
    /// WLED controllers (DIY strips and matrices), over DDP or E1.31.
    Wled,
    /// Govee lights with LAN Control on.
    Govee,
    /// Nanoleaf panels, through External Control.
    Nanoleaf,
    /// Philips Hue bridges: an entertainment area over the Entertainment API, other
    /// lights over CLIP v2.
    Hue,
    /// Elgato's Key Lights, Ring Light and Light Strip, through their HTTP API.
    Elgato,
    /// LIFX lights, over LIFX's LAN protocol.
    Lifx,
    /// Twinkly lights, through their web interface and real-time frames over UDP.
    Twinkly,
    /// Yeelight lamps with LAN Control on, over the maker's LAN protocol.
    Yeelight,
    /// WiZ lamps with local communication allowed, over the maker's LAN protocol.
    Wiz,
}

impl NetKind {
    pub const ALL: [NetKind; 9] = [
        NetKind::Wled,
        NetKind::Govee,
        NetKind::Nanoleaf,
        NetKind::Hue,
        NetKind::Elgato,
        NetKind::Lifx,
        NetKind::Twinkly,
        NetKind::Yeelight,
        NetKind::Wiz,
    ];

    /// The id in settings and the API, the driver's name and the start of its
    /// devices' ids (`wled:aabbccddeeff`).
    pub fn id(self) -> &'static str {
        match self {
            NetKind::Wled => "wled",
            NetKind::Govee => "govee",
            NetKind::Nanoleaf => "nanoleaf",
            NetKind::Hue => "hue",
            NetKind::Elgato => "elgato",
            NetKind::Lifx => "lifx",
            NetKind::Twinkly => "twinkly",
            NetKind::Yeelight => "yeelight",
            NetKind::Wiz => "wiz",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.id() == id)
    }

    /// What the website calls it.
    pub fn name(self) -> &'static str {
        match self {
            NetKind::Wled => "WLED",
            NetKind::Govee => "Govee",
            NetKind::Nanoleaf => "Nanoleaf",
            NetKind::Hue => "Philips Hue",
            NetKind::Elgato => "Elgato",
            NetKind::Lifx => "LIFX",
            NetKind::Twinkly => "Twinkly",
            NetKind::Yeelight => "Yeelight",
            NetKind::Wiz => "WiZ",
        }
    }

    pub fn vendor(self) -> &'static str {
        match self {
            NetKind::Wled => "WLED",
            NetKind::Govee => "Govee",
            NetKind::Nanoleaf => "Nanoleaf",
            NetKind::Hue => "Signify",
            NetKind::Elgato => "Elgato",
            NetKind::Lifx => "LIFX",
            NetKind::Twinkly => "Twinkly",
            NetKind::Yeelight => "Yeelight",
            NetKind::Wiz => "WiZ",
        }
    }

    /// The port of its HTTP API (Govee's, LIFX's and WiZ's UDP port and Yeelight's TCP
    /// port: they have no HTTP API; a Hue bridge's HTTPS port).
    pub fn default_port(self) -> u16 {
        match self {
            NetKind::Wled => 80,
            NetKind::Govee => crate::govee::CONTROL_PORT,
            NetKind::Nanoleaf => crate::nanoleaf::PORT,
            NetKind::Hue => crate::hue::PORT,
            NetKind::Elgato => crate::elgato::PORT,
            NetKind::Lifx => crate::lifx::PORT,
            NetKind::Twinkly => crate::twinkly::PORT,
            NetKind::Yeelight => crate::yeelight::PORT,
            NetKind::Wiz => crate::wiz::PORT,
        }
    }

    /// The light hands out a token only while a button on it is pressed.
    pub fn pairs(self) -> bool {
        matches!(self, NetKind::Nanoleaf | NetKind::Hue)
    }

    /// Its driver hasn't been tried with real hardware yet: Candela opens these
    /// lights only with experimental drivers turned on.
    pub fn experimental(self) -> bool {
        matches!(
            self,
            NetKind::Hue
                | NetKind::Elgato
                | NetKind::Lifx
                | NetKind::Twinkly
                | NetKind::Yeelight
                | NetKind::Wiz
        )
    }
}

/// One Nanoleaf panel, as its layout gives it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Panel {
    pub id: u16,
    /// Its centre, in the layout's units (about millimetres), y up.
    pub x: f32,
    pub y: f32,
    /// Its rotation in degrees.
    #[serde(default)]
    pub o: f32,
    /// Nanoleaf's shape type.
    pub shape: u16,
}

/// What Candela last read of a light.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Layout {
    /// WLED: its LEDs, every segment of the strip together. Elgato: 1. LIFX: its
    /// zones or pixels.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub leds: usize,
    /// WLED set up as a 2D matrix: its width and height. LIFX: a tile's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matrix: Option<[u16; 2]>,
    /// Nanoleaf: the panels.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub panels: Vec<Panel>,
    /// Nanoleaf: how the whole layout is turned, in degrees.
    #[serde(default, skip_serializing_if = "is_zero_f32")]
    pub rotation: f32,
    /// LIFX: the matrix's last pixel is a Ceiling light's uplight.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub uplight: bool,
    /// Twinkly: where its LEDs are when somebody scanned its shape: x and y from the
    /// top left, in thousandths of the longer side.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<[u16; 2]>,
    /// Twinkly: the frames a second it runs at.
    #[serde(default, skip_serializing_if = "is_zero_u16")]
    pub fps: u16,
    /// Yeelight: the commands it takes, of those Candela uses.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub methods: Vec<String>,
}

fn is_zero_u16(n: &u16) -> bool {
    *n == 0
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

fn is_zero_f32(n: &f32) -> bool {
    *n == 0.0
}

/// A light the user added (`network_lights` in the settings).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NetLight {
    /// Its device id: the kind and the light's own id (`wled:<mac>`,
    /// `govee:<device id>`, `nanoleaf:<serial>`, `hue:<bridge id>`, `elgato:<serial>`,
    /// `lifx:<serial>`, `twinkly:<MAC address>`, `yeelight:<id>`, `wiz:<MAC address>`),
    /// so it keeps its settings and place when its address changes.
    pub id: String,
    pub kind: NetKind,
    /// IP address or host name.
    pub host: String,
    /// The port of its API, when not the kind's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// The name the light gives itself.
    #[serde(default)]
    pub name: String,
    /// Its model ("NL42", "H6199", "Elgato Key Light").
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub firmware: Option<String>,
    /// Nanoleaf: the auth token; Hue: the application key. Secret: the API never
    /// shows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    #[serde(default)]
    pub layout: Layout,
    /// Philips Hue: what pairing gave and what the user chose.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hue: Option<crate::hue::HueSetup>,
}

impl NetLight {
    /// The port of its API.
    pub fn port(&self) -> u16 {
        self.port.unwrap_or(self.kind.default_port())
    }

    /// Checks what the settings (or the API) hand over: a known kind and an id of
    /// that kind, an address, sizes in range.
    pub fn check(&self) -> Result<(), String> {
        let prefix = format!("{}:", self.kind.id());
        if !self.id.starts_with(&prefix) || self.id.len() == prefix.len() || self.id.len() > 128 {
            return Err(format!(
                "the id of a {} light starts with {prefix}",
                self.kind.name()
            ));
        }
        check_host(&self.host)?;
        if self.layout.leds > crate::wled::MAX_LEDS {
            return Err(format!("at most {} LEDs", crate::wled::MAX_LEDS));
        }
        if self.layout.panels.len() > crate::nanoleaf::MAX_PANELS {
            return Err(format!("at most {} panels", crate::nanoleaf::MAX_PANELS));
        }
        if let Some([w, h]) = self.layout.matrix
            && (w == 0 || h == 0 || usize::from(w) * usize::from(h) > crate::wled::MAX_LEDS)
        {
            return Err("the matrix's size doesn't fit".into());
        }
        if !self.layout.points.is_empty()
            && (self.layout.points.len() != self.layout.leds
                || self.layout.points.iter().flatten().any(|v| *v > 1000))
        {
            return Err("the light's shape doesn't fit its LEDs".into());
        }
        match (&self.hue, self.kind) {
            (Some(hue), NetKind::Hue) => hue.check()?,
            (Some(_), _) => return Err("only a Philips Hue bridge has Hue settings".into()),
            (None, _) => {}
        }
        Ok(())
    }
}

/// Checks a light's address: an IP address or a host name, nothing that could
/// carry a path, a port or a user into a URL.
pub fn check_host(host: &str) -> Result<(), String> {
    let host = host.trim();
    if host.is_empty() || host.len() > 253 {
        return Err("enter the light's IP address or host name".into());
    }
    if host.parse::<std::net::IpAddr>().is_ok() {
        return Ok(());
    }
    let ok = host.split('.').all(|l| {
        !l.is_empty() && l.len() <= 63 && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    });
    if ok {
        Ok(())
    } else {
        Err(format!("{host:?} isn't an IP address or host name"))
    }
}

/// What someone typed or pasted as a light's address (`http://192.168.1.50/`,
/// `wled-desk.local:8080`), cut to its host and port: the `http://`, the path and
/// spaces go. A port only where the kind can use one; the kind's own port is
/// `None`. Says which part is wrong.
pub fn parse_address(kind: NetKind, text: &str) -> Result<(String, Option<u16>), String> {
    let mut rest = text.trim();
    for scheme in ["http://", "https://"] {
        if rest.len() >= scheme.len() && rest[..scheme.len()].eq_ignore_ascii_case(scheme) {
            rest = &rest[scheme.len()..];
        }
    }
    let rest = rest.split(['/', '?', '#']).next().unwrap_or_default().trim();
    if rest.contains('@') {
        return Err(format!("{rest:?} has a user name in it: enter only the light's address"));
    }
    let (host, port) = match rest.strip_prefix('[') {
        // `[fe80::1]:8080`
        Some(v6) => match v6.split_once(']') {
            Some((host, "")) => (host, None),
            Some((host, after)) => match after.strip_prefix(':') {
                Some(port) => (host, Some(port)),
                None => return Err(format!("{after:?} after the address isn't a port")),
            },
            None => return Err(format!("{rest:?} misses its closing ]")),
        },
        // An IPv6 address has more than one colon and no port.
        None => match rest.split_once(':') {
            Some((host, port)) if !port.contains(':') => (host, Some(port)),
            _ => (rest, None),
        },
    };
    let port = match port {
        None => None,
        Some(p) => match p.trim().parse::<u16>() {
            Ok(0) | Err(_) => return Err(format!("{p:?} isn't a port (1 to 65535)")),
            Ok(p) if p == kind.default_port() => None,
            Ok(_) if kind == NetKind::Govee => {
                return Err(format!(
                    "a Govee light answers only on its own port: enter {host:?} without :{p}"
                ));
            }
            Ok(p) => Some(p),
        },
    };
    check_host(host)?;
    Ok((host.to_string(), port))
}

/// Makes a light's own id safe for a device id: letters, digits, `-` and `_`.
pub(crate) fn id_part(raw: &str) -> String {
    raw.trim()
        .chars()
        .filter(|c| !matches!(c, ':' | ' '))
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .take(64)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_are_addresses_or_names() {
        for ok in ["192.168.1.50", "fe80::1", "wled-desk.local", "nanoleaf"] {
            assert!(check_host(ok).is_ok(), "{ok}");
        }
        for bad in ["", "http://x", "a/b", "x:80", "a@b", "a..b", "a b"] {
            assert!(check_host(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_pasted_address_is_cut_to_its_host_and_port() {
        let wled = |t: &str| parse_address(NetKind::Wled, t);
        let at = |h: &str, p: Option<u16>| Ok((h.to_string(), p));
        assert_eq!(wled(" http://192.168.1.50/ "), at("192.168.1.50", None));
        assert_eq!(wled("HTTPS://wled-desk.local/settings?x=1"), at("wled-desk.local", None));
        assert_eq!(wled("192.168.1.50:8080"), at("192.168.1.50", Some(8080)));
        assert_eq!(wled("http://192.168.1.50:80/"), at("192.168.1.50", None));
        assert_eq!(wled("[fe80::1]:8080"), at("fe80::1", Some(8080)));
        assert_eq!(wled("fe80::1"), at("fe80::1", None));
        assert_eq!(wled("nanoleaf#x"), at("nanoleaf", None));
        assert!(wled("192.168.1.50:http").unwrap_err().contains("isn't a port"));
        assert!(wled("192.168.1.50:0").unwrap_err().contains("isn't a port"));
        assert!(wled("admin@192.168.1.50").unwrap_err().contains("user name"));
        assert!(wled("[fe80::1").unwrap_err().contains("closing"));
        assert!(wled("a b").is_err());
        assert!(wled("").is_err());
        let govee = parse_address(NetKind::Govee, "192.168.1.60:1234").unwrap_err();
        assert!(govee.contains("own port"), "{govee}");
        assert_eq!(
            parse_address(NetKind::Govee, "http://192.168.1.60/"),
            at("192.168.1.60", None)
        );
    }

    #[test]
    fn ids_take_the_kind_and_a_clean_own_id() {
        assert_eq!(id_part("1F:80:C5:32:32:36:72:4E"), "1f80c5323236724e");
        assert_eq!(id_part(" S19124C8036 "), "s19124c8036");
        let light = NetLight {
            id: "wled:aabbcc".into(),
            kind: NetKind::Wled,
            host: "10.0.0.5".into(),
            port: None,
            name: "Desk".into(),
            model: String::new(),
            firmware: None,
            token: None,
            layout: Layout {
                leds: 60,
                ..Default::default()
            },
            hue: None,
        };
        assert!(light.check().is_ok());
        assert!(
            NetLight {
                id: "nanoleaf:aabbcc".into(),
                ..light.clone()
            }
            .check()
            .is_err()
        );
        assert!(
            NetLight {
                id: "wled:".into(),
                ..light.clone()
            }
            .check()
            .is_err()
        );
        assert!(
            NetLight {
                host: "a/b".into(),
                ..light.clone()
            }
            .check()
            .is_err()
        );
        // A shape names every LED, within its size.
        for (points, ok) in [
            (vec![[0, 1000]; 60], true),
            (vec![[0, 0]; 59], false),
            (vec![[0, 1001]; 60], false),
        ] {
            let mut shaped = light.clone();
            shaped.layout.points = points;
            assert_eq!(shaped.check().is_ok(), ok);
        }
        assert_eq!(light.port(), 80);
        // The settings keep only what is set.
        let v = serde_json::to_value(&light).unwrap();
        assert_eq!(
            v,
            serde_json::json!({"id": "wled:aabbcc", "kind": "wled", "host": "10.0.0.5", "name": "Desk", "layout": {"leds": 60}})
        );
        assert_eq!(serde_json::from_value::<NetLight>(v).unwrap(), light);
    }
}

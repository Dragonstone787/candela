//! WLED: LED strips and matrices on ESP8266 and ESP32 boards running the WLED
//! firmware. Candela reads the light's LEDs from its JSON API (`/json/info`) and
//! streams colours over DDP (port 4048) or, when the user picks it, E1.31. WLED
//! shows them at once ("realtime mode") and goes back to its own effect a moment
//! (its realtime timeout, 2.5 s unless changed) after the stream stops; Candela
//! also tells it so right away (`{"live": false}`) when it lets go. Nothing is
//! ever written to WLED's settings. Sources and details:
//! `docs/research/network-lights.md`.

use crate::http::{self, HttpError};
use crate::light::{Layout, NetKind, NetLight, id_part};
use crate::refind::Refind;
use crate::watch::Watch;
use crate::{ddp, e131};
use candela_core::Rgb;
use candela_core::device::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceOption, DeviceResult,
    OPTION_GROUP_OUTPUT, ZoneInfo, ZoneLayout,
};
use candela_core::products::{Drawing, LedSpec, ModelBuilder, PathRole, ZoneSpec, svg};
use serde_json::{Value, json};
use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};
use std::time::Duration;

/// The most LEDs Candela drives on one WLED (WLED itself stops well before).
pub const MAX_LEDS: usize = 8192;
/// How long a request to the light may take.
const TIMEOUT: Duration = Duration::from_millis(1500);
/// How often a running light is asked whether it is still there.
const CHECK_EVERY: Duration = Duration::from_secs(5);
/// WLED's realtime timeout is 2.5 s unless the user changed it, and E1.31 wants
/// unchanged data again every second: the service refreshes at half of this.
const KEEPALIVE: Duration = Duration::from_millis(2000);
/// The gap between the LEDs of a drawn matrix, in millimetres (16×16 panels are
/// usually 160 mm across).
const MATRIX_PITCH_MM: f32 = 10.0;

const PROTOCOLS: [&str; 2] = ["DDP", "E1.31"];

/// How the colours travel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Protocol {
    Ddp,
    E131,
}

/// What `/json/info` says about a light.
#[derive(Clone, Debug, PartialEq)]
pub struct Info {
    pub name: String,
    /// Its MAC address, lower case without colons (its id).
    pub mac: String,
    pub version: String,
    /// "esp32", "esp8266".
    pub arch: String,
    pub leds: usize,
    pub matrix: Option<[u16; 2]>,
}

/// Reads `/json/info`; `None` when it isn't a WLED's.
pub fn parse_info(v: &Value) -> Option<Info> {
    let leds = v.get("leds")?;
    let count = leds.get("count")?.as_u64()?;
    let version = v.get("ver")?.as_str()?.to_string();
    let matrix = leds.get("matrix").and_then(|m| {
        let w = u16::try_from(m.get("w")?.as_u64()?).ok()?;
        let h = u16::try_from(m.get("h")?.as_u64()?).ok()?;
        (w > 0 && h > 0).then_some([w, h])
    });
    Some(Info {
        name: v
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string(),
        mac: v
            .get("mac")
            .and_then(Value::as_str)
            .map(id_part)
            .unwrap_or_default(),
        version,
        arch: v
            .get("arch")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        leds: usize::try_from(count).unwrap_or(usize::MAX).min(MAX_LEDS),
        matrix,
    })
}

/// The settings entry for the WLED that answered at `host`.
pub fn light_from(info: &Info, host: &str, port: u16) -> NetLight {
    let own = if info.mac.is_empty() {
        id_part(host)
    } else {
        info.mac.clone()
    };
    NetLight {
        id: format!("wled:{own}"),
        kind: NetKind::Wled,
        host: host.trim().to_string(),
        port: (port != NetKind::Wled.default_port()).then_some(port),
        name: if info.name.is_empty() {
            "WLED".into()
        } else {
            info.name.clone()
        },
        model: info.arch.to_ascii_uppercase(),
        firmware: (!info.version.is_empty()).then(|| info.version.clone()),
        token: None,
        layout: Layout {
            leds: info.leds.max(1),
            matrix: info
                .matrix
                .filter(|[w, h]| usize::from(*w) * usize::from(*h) <= info.leds.max(1)),
            ..Default::default()
        },
        hue: None,
    }
}

/// Asks the WLED at `host` what it is.
pub fn read(host: &str, port: u16) -> Result<NetLight, String> {
    let agent = http::agent(TIMEOUT);
    let v = http::get_json(&agent, &format!("{}/json/info", http::base_url(host, port)))
        .map_err(|e| format!("the WLED at {host:?} {e}"))?;
    let info = parse_info(&v).ok_or_else(|| format!("what answers at {host:?} isn't WLED"))?;
    Ok(light_from(&info, host, port))
}

/// A WLED's zones and, for a matrix, its drawing: a matrix row by row from the
/// top left (WLED's own order for a 2D setup), then any LEDs after it as a strip.
fn model(layout: &Layout) -> (Vec<ZoneInfo>, Option<Drawing>) {
    let leds = layout.leds.max(1);
    let Some([w, h]) = layout
        .matrix
        .filter(|[w, h]| usize::from(*w) * usize::from(*h) <= leds)
    else {
        return (vec![ZoneInfo::new("Strip", leds, ZoneLayout::Linear)], None);
    };
    let (wf, hf) = (
        f32::from(w) * MATRIX_PITCH_MM,
        f32::from(h) * MATRIX_PITCH_MM,
    );
    let rest = leds - usize::from(w) * usize::from(h);
    let strip_h = if rest > 0 { 12.0 } else { 0.0 };
    let mut b = ModelBuilder::generic("generic.led_matrix", "LED matrix", [wf, hf + strip_h]);
    b.path(
        PathRole::Body,
        1,
        svg::Path::new().round_rect(0.0, 0.0, wf, hf, 2.0).build(),
    );
    let half = MATRIX_PITCH_MM / 2.0;
    let dots = (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .map(|(x, y)| {
            let (cx, cy) = (
                f32::from(x) * MATRIX_PITCH_MM + half,
                f32::from(y) * MATRIX_PITCH_MM + half,
            );
            LedSpec::rect(cx, cy, 5.0, 5.0)
        })
        .collect();
    b.zone(ZoneSpec::new("Matrix", [0.0, 0.0, wf, hf], dots));
    if rest > 0 {
        let step = wf / rest as f32;
        let leds = (0..rest)
            .map(|i| LedSpec::rect((i as f32 + 0.5) * step, hf + 6.0, step.min(5.0), 3.0))
            .collect();
        b.path(
            PathRole::Body,
            1,
            svg::Path::new()
                .round_rect(0.0, hf + 1.0, wf, 10.0, 1.0)
                .build(),
        );
        b.zone(ZoneSpec::new("Strip", [0.0, hf, wf, strip_h], leds));
    }
    let m = b.build();
    (m.zones, Some(m.drawing))
}

/// Spreads `colors` over `to` LEDs (nearest neighbour), for a light whose LED count
/// changed since its layout was read.
pub(crate) fn stretch(colors: &[Rgb], to: usize) -> Vec<Rgb> {
    if colors.is_empty() {
        return vec![Rgb::BLACK; to];
    }
    (0..to)
        .map(|i| colors[i * colors.len() / to.max(1)])
        .collect()
}

/// A stable id for Candela as an E1.31 source of this light (an RFC 4122 UUID).
fn cid(id: &str) -> [u8; 16] {
    use std::hash::{Hash, Hasher};
    let mut out = [0u8; 16];
    for (i, part) in out.chunks_mut(8).enumerate() {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (i, "candela", id).hash(&mut h);
        part.copy_from_slice(&h.finish().to_be_bytes());
    }
    out[6] = (out[6] & 0x0F) | 0x40;
    out[8] = (out[8] & 0x3F) | 0x80;
    out
}

/// The first address `host` resolves to.
pub(crate) fn resolve(host: &str, port: u16) -> Result<SocketAddr, String> {
    (host.trim(), port)
        .to_socket_addrs()
        .map_err(|e| format!("can't find {host:?}: {e}"))?
        .next()
        .ok_or_else(|| format!("can't find {host:?}"))
}

/// A UDP socket for sending to `to` that never blocks: a frame the network can't
/// take right now is dropped, never waited for.
pub(crate) fn sender(to: &SocketAddr) -> std::io::Result<UdpSocket> {
    let socket = if to.is_ipv4() {
        UdpSocket::bind(("0.0.0.0", 0))?
    } else {
        UdpSocket::bind(("::", 0))?
    };
    socket.set_nonblocking(true)?;
    Ok(socket)
}

/// Sends `packets` to `to`. A full buffer or an error the network reports drops
/// the frame: whether the light is there is the [`Watch`]'s call.
pub(crate) fn send_all(socket: &UdpSocket, to: SocketAddr, packets: &[Vec<u8>], what: &str) {
    for p in packets {
        if let Err(e) = socket.send_to(p, to) {
            if e.kind() != std::io::ErrorKind::WouldBlock {
                tracing::trace!("{what:?}: a frame didn't go out: {e}");
            }
            return;
        }
    }
}

/// A WLED light.
pub struct Wled {
    light: NetLight,
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    drawing: Option<Drawing>,
    agent: ureq::Agent,
    base: String,
    protocol: Protocol,
    universe: u16,
    ddp_port: u16,
    e131_port: u16,
    check_every: Duration,
    socket: Option<UdpSocket>,
    to: Option<SocketAddr>,
    seq: ddp::Sequence,
    e131_seqs: Vec<u8>,
    source: e131::Source,
    watch: Option<Watch>,
    /// The LEDs the light has now, when that isn't the saved layout's count.
    actual: Option<usize>,
    /// What WLED's own brightness is (0–255), which dims the stream.
    brightness: Option<u8>,
    /// The last frame's bytes, sent again as the keepalive.
    last: Vec<u8>,
    refind: Refind,
}

impl Wled {
    /// Opens the light as the settings have it: nothing is sent until it starts.
    pub fn open(light: &NetLight) -> Self {
        let (zones, drawing) = model(&light.layout);
        let location = match light.port {
            Some(p) => format!("{}:{p}", light.host),
            None => light.host.clone(),
        };
        Self {
            info: DeviceInfo {
                id: light.id.clone(),
                name: if light.name.is_empty() {
                    "WLED".into()
                } else {
                    light.name.clone()
                },
                vendor: "WLED".into(),
                kind: DeviceKind::LedStrip,
                driver: "wled".into(),
                location,
                serial: light.id.strip_prefix("wled:").map(str::to_string),
                firmware: light.firmware.clone(),
                product: None,
            },
            zones,
            drawing,
            agent: http::agent(TIMEOUT),
            base: http::base_url(&light.host, light.port()),
            refind: Refind::new(),
            protocol: Protocol::Ddp,
            universe: 1,
            ddp_port: ddp::PORT,
            e131_port: e131::PORT,
            check_every: CHECK_EVERY,
            socket: None,
            to: None,
            seq: ddp::Sequence::default(),
            e131_seqs: Vec::new(),
            source: e131::Source {
                cid: cid(&light.id),
                name: "Candela".into(),
            },
            watch: None,
            actual: None,
            brightness: None,
            last: Vec::new(),
            light: light.clone(),
        }
    }

    fn port(&self) -> u16 {
        match self.protocol {
            Protocol::Ddp => self.ddp_port,
            Protocol::E131 => self.e131_port,
        }
    }

    fn send(&mut self) {
        let (Some(socket), Some(ip)) = (&self.socket, self.to) else {
            return;
        };
        let to = SocketAddr::new(ip.ip(), self.port());
        let packets = match self.protocol {
            Protocol::Ddp => ddp::frame(&self.last, 3, &mut self.seq),
            Protocol::E131 => e131::frame(
                &self.source,
                self.universe,
                &self.last,
                &mut self.e131_seqs,
                0,
            ),
        };
        send_all(socket, to, &packets, &self.info.name);
    }

    /// E1.31 asks a source that stops to say so three times.
    fn terminate_e131(&mut self) {
        if self.protocol != Protocol::E131 || self.last.is_empty() {
            return;
        }
        for _ in 0..3 {
            let packets = e131::frame(
                &self.source,
                self.universe,
                &self.last,
                &mut self.e131_seqs,
                e131::STREAM_TERMINATED,
            );
            if let (Some(socket), Some(ip)) = (&self.socket, self.to) {
                send_all(
                    socket,
                    SocketAddr::new(ip.ip(), self.e131_port),
                    &packets,
                    &self.info.name,
                );
            }
        }
    }
}

impl Device for Wled {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        // About 30 µs per LED on the wire to the strip, plus the board's own work.
        let leds = self.actual.unwrap_or(self.light.layout.leds).max(1) as f32;
        let fps = (1_000_000.0 / (leds * 30.0 + 2_000.0)).clamp(10.0, 60.0);
        let mut caps = Capabilities::live(fps.round()).with_keepalive(KEEPALIVE);
        if let Some(n) = self.actual {
            caps = caps.with_note(format!(
                "The light has {n} LEDs now, {} when Candela last read it: press Read it again (About) to place them all.",
                self.light.layout.leds
            ));
        }
        if let Some(b) = self.brightness.filter(|b| *b < 255) {
            let pct = (f32::from(b) * 100.0 / 255.0).round();
            caps = caps.with_note(format!(
                "WLED's own brightness is at {pct} %, which dims Candela's colours too."
            ));
        }
        if self.protocol == Protocol::E131 {
            caps = caps.with_note(format!(
                "E1.31 from universe {}: WLED's E1.31 start universe must match, with DMX mode Multi RGB.",
                self.universe
            ));
        }
        caps
    }

    fn options(&self) -> Vec<DeviceOption> {
        let protocol = match self.protocol {
            Protocol::Ddp => PROTOCOLS[0],
            Protocol::E131 => PROTOCOLS[1],
        };
        vec![
            DeviceOption::choice(
                "protocol",
                "Stream",
                "DDP works without setting anything up in WLED. Pick E1.31 when WLED is set to listen for it.",
                &PROTOCOLS,
                protocol,
                PROTOCOLS[0],
            )
            .in_group(OPTION_GROUP_OUTPUT),
            DeviceOption::number(
                "universe",
                "E1.31 start universe",
                "For E1.31 only: WLED's start universe (WLED, Sync interfaces, E1.31). 170 LEDs fit in one universe.",
                (1.0, f64::from(e131::MAX_UNIVERSE), 1.0),
                "",
                f64::from(self.universe),
                1.0,
            )
            .in_group(OPTION_GROUP_OUTPUT),
        ]
    }

    fn set_option(&mut self, key: &str, value: &Value) -> DeviceResult<()> {
        let option = self
            .options()
            .into_iter()
            .find(|o| o.key == key)
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
        let value = option.check(value)?;
        match key {
            "protocol" => {
                let next = if value.as_str() == Some(PROTOCOLS[1]) {
                    Protocol::E131
                } else {
                    Protocol::Ddp
                };
                if next != self.protocol {
                    self.terminate_e131();
                    self.protocol = next;
                    self.e131_seqs.clear();
                }
            }
            _ => {
                let u = value.as_f64().unwrap_or(1.0) as u16;
                if u != self.universe {
                    self.terminate_e131();
                    self.universe = u;
                    self.e131_seqs.clear();
                }
            }
        }
        Ok(())
    }

    fn drawing(&self) -> Option<Drawing> {
        self.drawing.clone()
    }

    fn start(&mut self) -> DeviceResult<()> {
        if self.refind.starting(&mut self.light) {
            self.base = http::base_url(&self.light.host, self.light.port());
        }
        let name = self.info.name.clone();
        let v = http::get_json(&self.agent, &format!("{}/json/info", self.base))
            .map_err(|e| DeviceError::Io(format!("{name:?} {e}")))?;
        let info = parse_info(&v).ok_or_else(|| {
            DeviceError::Protocol(format!("what answers at {:?} isn't WLED", self.light.host))
        })?;
        let id = format!("wled:{}", info.mac);
        if !info.mac.is_empty() && self.light.id.starts_with("wled:") && id != self.light.id {
            return Err(DeviceError::Protocol(format!(
                "another WLED ({:?}) answers at {:?} now; add this light again with its new address",
                info.name, self.light.host
            )));
        }
        self.actual = (info.leds != self.light.layout.leds.max(1)).then_some(info.leds.max(1));
        self.brightness = http::get_json(&self.agent, &format!("{}/json/state", self.base))
            .ok()
            .and_then(|s| s.get("bri").and_then(Value::as_u64))
            .map(|b| b.min(255) as u8);
        let to = resolve(&self.light.host, self.ddp_port).map_err(DeviceError::Io)?;
        let socket = sender(&to).map_err(|e| DeviceError::Io(e.to_string()))?;
        self.socket = Some(socket);
        self.to = Some(to);
        self.seq = ddp::Sequence::default();
        self.e131_seqs.clear();
        self.last.clear();
        let (agent, url) = (self.agent.clone(), format!("{}/json/info", self.base));
        self.watch = Some(Watch::start(&self.light.id, self.check_every, move || {
            http::get_json(&agent, &url)
                .map(drop)
                .map_err(|e: HttpError| format!("{name:?} {e}"))
        }));
        self.refind.started();
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if let Some(why) = self.watch.as_ref().and_then(Watch::gone) {
            tracing::info!("{why}");
            return Err(DeviceError::Disconnected);
        }
        let colors = match self.actual {
            Some(n) => stretch(colors, n),
            None => colors.to_vec(),
        };
        self.last.clear();
        self.last
            .extend(colors.iter().flat_map(|c| [c.r, c.g, c.b]));
        self.send();
        Ok(())
    }

    fn sleep_lighting(&self) -> candela_core::SleepLighting {
        // WLED goes back to its own lighting after its realtime timeout, so off or
        // dimmed wouldn't last while the PC sleeps or is off.
        candela_core::SleepLighting::none(candela_core::sleep::NOTE_FALLS_BACK)
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        if let Some(why) = self.watch.as_ref().and_then(Watch::gone) {
            tracing::info!("{why}");
            return Err(DeviceError::Disconnected);
        }
        if !self.last.is_empty() {
            self.send();
        }
        Ok(())
    }

    fn stop(&mut self) -> DeviceResult<()> {
        self.terminate_e131();
        let gone = self.watch.take().is_some_and(|w| w.gone().is_some());
        self.socket = None;
        self.last.clear();
        if !gone {
            // WLED would go back to its effect after its timeout anyway; this makes
            // it do so now. Live state only: nothing is saved on the light.
            let agent = http::agent(Duration::from_millis(800));
            if let Err(e) = http::call(
                &agent,
                "POST",
                &format!("{}/json/state", self.base),
                &[],
                Some(&json!({"live": false})),
            ) {
                tracing::debug!("{:?}: handing back: {e}", self.info.name);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{HttpFake, UdpFake};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Instant;

    /// The `info` sample of WLED's JSON API documentation.
    const DOCS_INFO: &str = r#"{"ver":"0.15.0","vid":1903252,"leds":{"count":20,"rgbw":true,"pwr":0,"maxpwr":65000,"maxseg":16},"name":"WLED Light","udpport":21324,"live":false,"fxcount":80,"palcount":47,"arch":"esp8266","core":"2_4_2","freeheap":13264,"uptime":17985,"opt":127,"brand":"WLED","product":"DIY light","mac":"60019423b441"}"#;

    fn matrix_info() -> Value {
        json!({"ver": "0.14.4", "name": "Panel", "mac": "AA:BB:CC:00:11:22", "arch": "esp32",
               "leds": {"count": 264, "matrix": {"w": 16, "h": 16}, "lc": 1}})
    }

    #[test]
    fn info_from_the_docs_becomes_a_light() {
        let info = parse_info(&serde_json::from_str(DOCS_INFO).unwrap()).unwrap();
        assert_eq!(info.leds, 20);
        assert_eq!(info.mac, "60019423b441");
        let light = light_from(&info, "192.168.1.40", 80);
        assert_eq!(light.id, "wled:60019423b441");
        assert_eq!(light.name, "WLED Light");
        assert_eq!(light.model, "ESP8266");
        assert_eq!(light.firmware.as_deref(), Some("0.15.0"));
        assert_eq!(light.port, None);
        assert_eq!(
            light.layout,
            Layout {
                leds: 20,
                ..Default::default()
            }
        );
        assert!(light.check().is_ok());
        assert_eq!(parse_info(&json!({"name": "not wled"})), None);
        // Odd types are read leniently or left out.
        let odd = parse_info(
            &json!({"ver": "0.13", "leds": {"count": 5, "matrix": {"w": 0, "h": 3}, "wv": 1}}),
        )
        .unwrap();
        assert_eq!((odd.leds, odd.matrix, odd.mac.as_str()), (5, None, ""));
        assert_eq!(light_from(&odd, "wled.local", 8080).id, "wled:wled_local");
    }

    #[test]
    fn a_matrix_is_rows_from_the_top_left_then_the_rest_as_a_strip() {
        let info = parse_info(&matrix_info()).unwrap();
        let light = light_from(&info, "10.0.0.9", 80);
        assert_eq!(light.id, "wled:aabbcc001122");
        assert_eq!(light.layout.matrix, Some([16, 16]));
        let dev = Wled::open(&light);
        assert_eq!(dev.zones().len(), 2);
        assert_eq!(dev.zones()[0].led_count, 256);
        assert_eq!(dev.zones()[1].led_count, 8);
        assert_eq!(dev.total_leds(), 264);
        let ZoneLayout::Points { points } = &dev.zones()[0].layout else {
            panic!("points")
        };
        // LED 1 is right of LED 0, LED 16 below it.
        assert!(points[1][0] > points[0][0] && (points[1][1] - points[0][1]).abs() < 1e-4);
        assert!(points[16][1] > points[0][1] && (points[16][0] - points[0][0]).abs() < 1e-4);
        let d = dev.drawing().unwrap();
        assert_eq!(d.leds.len(), 264);
        assert!(!d.exact);
        // A plain strip has no drawing of its own.
        let strip = Wled::open(&NetLight {
            layout: Layout {
                leds: 60,
                ..Default::default()
            },
            ..light
        });
        assert!(strip.drawing().is_none());
        assert_eq!(strip.zones()[0].layout, ZoneLayout::Linear);
    }

    #[test]
    fn reading_a_light_over_http() {
        let fake = HttpFake::start(|req| match req.path.as_str() {
            "/json/info" => (200, DOCS_INFO.into()),
            _ => (404, String::new()),
        });
        let light = read("127.0.0.1", fake.port()).unwrap();
        assert_eq!(light.id, "wled:60019423b441");
        assert_eq!(light.port, Some(fake.port()));
        let other = HttpFake::start(|_| (200, r#"{"hello": 1}"#.into()));
        assert!(
            read("127.0.0.1", other.port())
                .unwrap_err()
                .contains("isn't WLED")
        );
        let gone = read("127.0.0.1", crate::fake::closed_port()).unwrap_err();
        assert!(gone.contains("doesn't answer"), "{gone}");
    }

    /// A fake WLED: its JSON API, and a UDP port taking its stream.
    struct FakeWled {
        http: HttpFake,
        udp: UdpFake,
        up: Arc<AtomicBool>,
    }

    fn fake_wled(leds: usize) -> FakeWled {
        let up = Arc::new(AtomicBool::new(true));
        let up2 = Arc::clone(&up);
        let http = HttpFake::start(move |req| {
            if !up2.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(400));
                return (503, String::new());
            }
            match (req.method.as_str(), req.path.as_str()) {
                ("GET", "/json/info") => {
                    (200, json!({"ver": "0.15.0", "name": "Desk", "mac": "aabbcc", "leds": {"count": leds}}).to_string())
                }
                ("GET", "/json/state") => (200, json!({"on": true, "bri": 128}).to_string()),
                ("POST", "/json/state") => (200, json!({"success": true}).to_string()),
                _ => (404, String::new()),
            }
        });
        FakeWled {
            http,
            udp: UdpFake::start(),
            up,
        }
    }

    fn device(fake: &FakeWled, leds: usize) -> Wled {
        let light = NetLight {
            id: "wled:aabbcc".into(),
            kind: NetKind::Wled,
            host: "127.0.0.1".into(),
            port: Some(fake.http.port()),
            name: "Desk".into(),
            model: String::new(),
            firmware: None,
            token: None,
            layout: Layout {
                leds,
                ..Default::default()
            },
            hue: None,
        };
        let mut dev = Wled::open(&light);
        dev.ddp_port = fake.udp.port();
        dev.e131_port = fake.udp.port();
        dev.check_every = Duration::from_millis(40);
        dev
    }

    #[test]
    fn frames_go_out_as_ddp_and_the_light_is_handed_back() {
        let fake = fake_wled(600);
        let mut dev = device(&fake, 600);
        dev.start().unwrap();
        let frame: Vec<Rgb> = (0..600).map(|i| Rgb::new(i as u8, 1, 2)).collect();
        dev.write_frame(&frame).unwrap();
        let packets = fake.udp.drain(Duration::from_millis(200));
        assert_eq!(packets.len(), 2);
        let a = ddp::parse(&packets[0]).unwrap();
        let b = ddp::parse(&packets[1]).unwrap();
        assert_eq!((a.offset, a.data.len(), a.push), (0, 1440, false));
        assert_eq!((b.offset, b.data.len(), b.push), (1440, 360, true));
        assert_eq!(&a.data[..6], &[0, 1, 2, 1, 1, 2]);
        // The keepalive sends the frame again.
        dev.keepalive().unwrap();
        assert_eq!(fake.udp.drain(Duration::from_millis(200)).len(), 2);
        assert!(dev.capabilities().notes.iter().any(|n| n.contains("50 %")));
        dev.stop().unwrap();
        assert_eq!(fake.http.count("POST", "/json/state"), 1);
        let hand_back = fake
            .http
            .requests()
            .into_iter()
            .find(|r| r.method == "POST")
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&hand_back.body).unwrap(),
            json!({"live": false})
        );
    }

    #[test]
    fn e131_fills_universes_and_says_when_it_stops() {
        let fake = fake_wled(200);
        let mut dev = device(&fake, 200);
        dev.set_option("protocol", &json!("E1.31")).unwrap();
        dev.set_option("universe", &json!(4)).unwrap();
        dev.start().unwrap();
        dev.write_frame(&vec![Rgb::new(9, 8, 7); 200]).unwrap();
        let packets = fake.udp.drain(Duration::from_millis(200));
        let parsed: Vec<_> = packets.iter().map(|p| e131::parse(p).unwrap()).collect();
        assert_eq!(
            parsed.iter().map(|p| (p.0, p.3.len())).collect::<Vec<_>>(),
            vec![(4, 510), (5, 90)]
        );
        dev.stop().unwrap();
        let last = fake.udp.drain(Duration::from_millis(200));
        assert_eq!(last.len(), 6);
        assert!(
            last.iter()
                .all(|p| e131::parse(p).unwrap().2 == e131::STREAM_TERMINATED)
        );
    }

    #[test]
    fn a_changed_led_count_is_stretched_and_noted() {
        let fake = fake_wled(10);
        let mut dev = device(&fake, 5);
        dev.start().unwrap();
        dev.write_frame(&[
            Rgb::new(1, 1, 1),
            Rgb::new(2, 2, 2),
            Rgb::new(3, 3, 3),
            Rgb::new(4, 4, 4),
            Rgb::new(5, 5, 5),
        ])
        .unwrap();
        let p = ddp::parse(&fake.udp.recv().unwrap()).unwrap();
        assert_eq!(p.data.len(), 30);
        assert_eq!(&p.data[..9], &[1, 1, 1, 1, 1, 1, 2, 2, 2]);
        assert!(
            dev.capabilities()
                .notes
                .iter()
                .any(|n| n.contains("10 LEDs now"))
        );
        dev.stop().unwrap();
    }

    #[test]
    fn a_light_that_stops_answering_is_reported_gone_without_slowing_frames() {
        let fake = fake_wled(30);
        let mut dev = device(&fake, 30);
        dev.start().unwrap();
        fake.up.store(false, Ordering::SeqCst);
        let frame = vec![Rgb::new(1, 2, 3); 30];
        let deadline = Instant::now() + Duration::from_secs(30);
        let gone = loop {
            let t = Instant::now();
            let r = dev.write_frame(&frame);
            // A frame never waits for the light's API.
            assert!(t.elapsed() < Duration::from_millis(50), "{:?}", t.elapsed());
            if r.is_err() || Instant::now() > deadline {
                break r;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        assert!(matches!(gone, Err(DeviceError::Disconnected)));
        dev.stop().unwrap();
        // While it is gone it doesn't start; once it answers again, it does.
        assert!(dev.start().is_err());
        fake.up.store(true, Ordering::SeqCst);
        dev.start().unwrap();
        dev.write_frame(&frame).unwrap();
        assert!(
            fake.udp
                .drain(Duration::from_millis(200))
                .iter()
                .any(|p| ddp::parse(p).is_some())
        );
        dev.stop().unwrap();
    }

    #[test]
    fn another_wled_at_the_address_isnt_streamed_to() {
        let fake = fake_wled(30);
        let mut dev = device(&fake, 30);
        dev.light.id = "wled:ddeeff".into();
        let e = dev.start().unwrap_err();
        assert!(e.to_string().contains("another WLED"), "{e}");
    }

    #[test]
    fn stretching_keeps_the_order() {
        let c = [Rgb::new(1, 0, 0), Rgb::new(2, 0, 0)];
        assert_eq!(
            stretch(&c, 4).iter().map(|c| c.r).collect::<Vec<_>>(),
            vec![1, 1, 2, 2]
        );
        assert_eq!(
            stretch(&c, 1).iter().map(|c| c.r).collect::<Vec<_>>(),
            vec![1]
        );
        assert_eq!(stretch(&[], 2), vec![Rgb::BLACK; 2]);
    }
}

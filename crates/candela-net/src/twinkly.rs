//! Twinkly lights: strings, curtains, trees, Flex, Line, Dots and Squares, through
//! the web interface they serve on the local network and real-time frames over UDP.
//! **Experimental**: written from `docs/protocols/twinkly.md` only (section numbers
//! below are its own) and tried on stand-ins only.
//!
//! - **What is opened** (section 2): a light that describes itself with an LED count,
//!   three or four colours per LED and a firmware whose frames the description
//!   knows. Lights with only the newer web interface, other colour types and
//!   firmware between 2.4.6 and 2.4.14 are left alone, with the reason. A light that
//!   follows another one in a group can't be told apart (question 6 of section 14).
//! - **The session** (sections 3 and 7): a light hands a token to anyone who logs in,
//!   and only the newest one counts. Candela keeps it in memory, never in the
//!   settings, the API or the log, and sends it only to the address that issued it,
//!   after the light's description (which needs no token) showed the right id. It is
//!   renewed before its time runs out.
//! - **Frames** (section 4): whole frames, or pieces of 900 bytes for newer firmware.
//!   They never wait for the web interface. The last one goes out again about once a
//!   second, or the light leaves its real-time mode.
//! - **Other programs** (section 12): a check every five seconds sees when the maker's
//!   app logged Candela out or chose another mode. Candela takes the light back at
//!   most three times in a row, then lets it be and says so.
//! - **Given back** at the end: the mode it had, sent once, then Candela logs out.
//! - **Never** (section 11): only the requests of [`Ask`] can be made, and it names
//!   method and path together, since one of the forbidden requests is a GET. No
//!   stored effects, playlists, colours, brightness, shapes, names or firmware.

use crate::http::{self, HttpError};
use crate::light::{Layout, NetKind, NetLight, id_part};
use crate::refind::Refind;
use crate::watch::Watch;
use crate::wled::{MAX_LEDS, resolve, send_all, sender, stretch};
use crate::{Found, Search};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use candela_core::Rgb;
use candela_core::device::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, ZoneInfo, ZoneLayout,
};
use candela_core::products::{Drawing, LedSpec, ModelBuilder, PathRole, ZoneSpec, svg};
use candela_core::sleep::{SleepLighting, SleepShow};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// The port of its web interface.
pub const PORT: u16 = 80;
/// Where a search is heard.
const SEARCH_PORT: u16 = 5555;
/// Where frames go.
const FRAME_PORT: u16 = 7777;
/// How long the first request after a pause may take: the lights are slow then
/// (section 8).
const FIRST_TIMEOUT: Duration = Duration::from_secs(10);
/// How long any other request may take.
const TIMEOUT: Duration = Duration::from_secs(3);
/// How often a running light's mode is read.
const CHECK_EVERY: Duration = Duration::from_secs(5);
/// The service refreshes at half of this, so a still picture goes out more than once
/// a second.
const KEEPALIVE: Duration = Duration::from_millis(1800);
/// Colour bytes in one datagram of version 3.
const PIECE: usize = 900;
/// How often in a row Candela takes a light back from another program.
const TAKE_BACK: u32 = 3;
/// Undisturbed checks after which the count starts over (a minute).
const CALM: u32 = 12;
/// A token's life when the light doesn't say, in seconds (section 6).
const TOKEN_LIFE: u64 = 14_400;
/// Frames a second while the light's own rate isn't known.
const DEFAULT_FPS: u16 = 20;
/// The long side of a drawn light, in millimetres (the light gives no size).
const DRAWN_MM: f32 = 600.0;

const OFF_EFFECT: &str = "off";
const NOTE_SLEEP: &str = "Dimmed wouldn't last: soon after Candela stops sending, it goes \
    back to its own lighting.";

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What a light can do on its own (section 7, "Modes").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Off,
    Color,
    Demo,
    Effect,
    Movie,
    Playlist,
    Realtime,
}

impl Mode {
    const ALL: [Mode; 7] = [
        Mode::Off,
        Mode::Color,
        Mode::Demo,
        Mode::Effect,
        Mode::Movie,
        Mode::Playlist,
        Mode::Realtime,
    ];

    fn wire(self) -> &'static str {
        match self {
            Mode::Off => "off",
            Mode::Color => "color",
            Mode::Demo => "demo",
            Mode::Effect => "effect",
            Mode::Movie => "movie",
            Mode::Playlist => "playlist",
            Mode::Realtime => "rt",
        }
    }
}

/// Every request Candela can make of a light (section 6). There is no other way to
/// one: [`Api::ask`] takes nothing else.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Ask<'a> {
    Describe,
    Firmware,
    /// With the challenge.
    LogIn(&'a [u8; 32]),
    Confirm,
    LogOut,
    ReadMode,
    SetMode(Mode),
    Shape,
    Brightness,
}

impl Ask<'_> {
    /// Its method and path.
    fn line(self) -> (&'static str, &'static str) {
        match self {
            Ask::Describe => ("GET", "/xled/v1/gestalt"),
            Ask::Firmware => ("GET", "/xled/v1/fw/version"),
            Ask::LogIn(_) => ("POST", "/xled/v1/login"),
            Ask::Confirm => ("POST", "/xled/v1/verify"),
            Ask::LogOut => ("POST", "/xled/v1/logout"),
            Ask::ReadMode => ("GET", "/xled/v1/led/mode"),
            Ask::SetMode(_) => ("POST", "/xled/v1/led/mode"),
            Ask::Shape => ("GET", "/xled/v1/led/layout/full"),
            Ask::Brightness => ("GET", "/xled/v1/led/out/brightness"),
        }
    }

    fn body(self) -> Option<Value> {
        match self {
            Ask::LogIn(challenge) => Some(json!({"challenge": BASE64.encode(challenge)})),
            Ask::SetMode(mode) => Some(json!({"mode": mode.wire()})),
            _ => None,
        }
    }

    /// Whether the light wants the token with it.
    fn needs_token(self) -> bool {
        !matches!(self, Ask::Describe | Ask::Firmware | Ask::LogIn(_))
    }
}

/// Why a request failed.
#[derive(Clone, Debug, PartialEq)]
enum Fault {
    Http(HttpError),
    /// The light's own error code (section 5).
    Code(u64),
    /// An answer without what it should hold.
    Odd(&'static str),
}

impl Fault {
    /// The token is missing or no longer valid.
    fn logged_out(&self) -> bool {
        matches!(self, Fault::Http(HttpError::Status(401, _)))
    }

    fn not_found(&self) -> bool {
        matches!(self, Fault::Http(HttpError::Status(404, _)))
    }

    /// Nothing answered.
    fn silent(&self) -> bool {
        matches!(
            self,
            Fault::Http(HttpError::Timeout | HttpError::Unreachable(_))
        )
    }
}

impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            // Not the body: it could hold what only the light and Candela should know.
            Fault::Http(HttpError::Status(s, _)) => write!(f, "answered HTTP {s}"),
            Fault::Http(e) => e.fmt(f),
            Fault::Code(c) => write!(f, "refused a request (code {c})"),
            Fault::Odd(what) => write!(f, "answered without {what}"),
        }
    }
}

/// A light's token. It has no `Debug`, so it can't end up in a log.
#[derive(Clone)]
struct Token {
    text: String,
    bytes: [u8; 8],
}

impl Token {
    fn parse(text: &str) -> Option<Self> {
        let bytes = BASE64.decode(text).ok()?.try_into().ok()?;
        Some(Self {
            text: text.to_string(),
            bytes,
        })
    }
}

/// The web interface of the light at one address, and the token that address issued.
struct Api {
    base: String,
    agent: ureq::Agent,
    /// Held for the length of a request: one at a time (section 8).
    turn: Mutex<Turn>,
    /// The token frames carry: a lock of its own, so they never wait for a request.
    token: Mutex<Option<Token>>,
}

#[derive(Default)]
struct Turn {
    /// When the token is renewed.
    renew: Option<Instant>,
}

impl Api {
    fn new(ip: IpAddr, port: u16) -> Self {
        Self {
            base: http::base_url(&ip.to_string(), port),
            agent: http::agent(TIMEOUT),
            turn: Mutex::default(),
            token: Mutex::default(),
        }
    }

    fn ask(&self, ask: Ask<'_>) -> Result<Value, Fault> {
        let token = lock(&self.token).clone();
        self.send(&self.agent, ask, token.as_ref())
    }

    /// Sends one request; `token` goes along only where it is wanted.
    fn send(
        &self,
        agent: &ureq::Agent,
        ask: Ask<'_>,
        token: Option<&Token>,
    ) -> Result<Value, Fault> {
        let (method, path) = ask.line();
        let headers: Vec<(&str, &str)> = token
            .filter(|_| ask.needs_token())
            .map(|t| ("X-Auth-Token", t.text.as_str()))
            .into_iter()
            .collect();
        let v = http::call(
            agent,
            method,
            &format!("{}{path}", self.base),
            &headers,
            ask.body().as_ref(),
        )
        .map_err(Fault::Http)?;
        match v.get("code").and_then(Value::as_u64) {
            Some(1000) => Ok(v),
            Some(code) => Err(Fault::Code(code)),
            None => Err(Fault::Odd("a result code")),
        }
    }

    /// What the light says about itself: no token needed. The first request of a
    /// session, so it may take long.
    fn describe(&self, timeout: Duration) -> Result<Gestalt, String> {
        let agent = http::patient_agent(timeout);
        let v = self.send(&agent, Ask::Describe, None).map_err(|e| {
            if e.not_found() {
                NEWER.to_string()
            } else {
                format!("it {e}")
            }
        })?;
        Gestalt::parse(&v)
    }

    fn firmware(&self) -> Result<String, String> {
        let v = self.ask(Ask::Firmware).map_err(|e| format!("it {e}"))?;
        text(&v, "version").ok_or_else(|| "it doesn't tell its firmware version".into())
    }

    /// Logs in and confirms the new token; frames carry it from then on.
    fn log_in(&self, turn: &mut Turn) -> Result<(), Fault> {
        let v = self.send(&self.agent, Ask::LogIn(&challenge()), None)?;
        let token = v
            .get("authentication_token")
            .and_then(Value::as_str)
            .and_then(Token::parse)
            .ok_or(Fault::Odd("a token"))?;
        let life = v
            .get("authentication_token_expires_in")
            .and_then(Value::as_u64)
            .unwrap_or(TOKEN_LIFE)
            .clamp(60, 7 * 24 * 3600);
        self.send(&self.agent, Ask::Confirm, Some(&token))?;
        *lock(&self.token) = Some(token);
        turn.renew = Some(Instant::now() + Duration::from_secs(life) * 9 / 10);
        Ok(())
    }

    /// Ends the session, as far as the light answers.
    fn log_out(&self) {
        if lock(&self.token).is_some() {
            let _ = self.ask(Ask::LogOut);
        }
        *lock(&self.token) = None;
    }

    /// The light's mode; `None`: one the description doesn't name.
    fn mode(&self) -> Result<Option<Mode>, Fault> {
        let v = self.ask(Ask::ReadMode)?;
        let mode = v
            .get("mode")
            .and_then(Value::as_str)
            .ok_or(Fault::Odd("its mode"))?;
        Ok(Mode::ALL.into_iter().find(|m| m.wire() == mode))
    }
}

const NEWER: &str = "it answers only a newer web interface, which Candela doesn't know yet";

/// 32 bytes nobody can foresee. The light answers them with a proof that it is
/// genuine, which Candela doesn't look at.
fn challenge() -> [u8; 32] {
    use std::hash::{BuildHasher, Hasher};
    let mut out = [0; 32];
    for part in out.chunks_mut(8) {
        let n = std::collections::hash_map::RandomState::new()
            .build_hasher()
            .finish();
        part.copy_from_slice(&n.to_be_bytes());
    }
    out
}

/// A field's text, when it has one.
fn text(v: &Value, key: &str) -> Option<String> {
    let t = v.get(key)?.as_str()?.trim();
    (!t.is_empty()).then(|| t.to_string())
}

/// Which colours an LED has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Profile {
    Rgb,
    Rgbw,
}

impl Profile {
    /// Adds an LED's bytes (section 4). With a white LED, white makes the part all
    /// three colours share.
    fn push(self, c: Rgb, out: &mut Vec<u8>) {
        match self {
            Profile::Rgb => out.extend([c.r, c.g, c.b]),
            Profile::Rgbw => {
                let w = c.r.min(c.g).min(c.b);
                out.extend([w, c.r - w, c.g - w, c.b - w]);
            }
        }
    }
}

/// What a light says about itself (section 6).
#[derive(Clone, Debug, PartialEq)]
struct Gestalt {
    /// Candela's id of it.
    id: String,
    name: String,
    product: String,
    leds: usize,
    profile: Profile,
    bytes_per_led: Option<u64>,
    family: Option<String>,
    fps: u16,
}

impl Gestalt {
    fn parse(v: &Value) -> Result<Self, String> {
        let (Some(leds), Some(profile)) = (
            v.get("number_of_led").and_then(Value::as_u64),
            text(v, "led_profile"),
        ) else {
            return Err("what answers there isn't a Twinkly light".into());
        };
        let leds = usize::try_from(leds)
            .ok()
            .filter(|n| (1..=MAX_LEDS).contains(n))
            .ok_or_else(|| format!("it says it has {leds} LEDs"))?;
        let bytes_per_led = v.get("bytes_per_led").and_then(Value::as_u64);
        let (profile, bytes) = match profile.as_str() {
            "RGB" => (Profile::Rgb, 3),
            "RGBW" => (Profile::Rgbw, 4),
            other => {
                return Err(format!(
                    "its LEDs are of a type Candela doesn't know ({other})"
                ));
            }
        };
        if bytes_per_led.is_some_and(|b| b != bytes) {
            return Err("its LED type and its bytes per LED don't fit together".into());
        }
        let own = text(v, "mac")
            .or_else(|| text(v, "hw_id"))
            .map(|t| id_part(&t))
            .filter(|t| !t.is_empty())
            .ok_or("it doesn't tell its id")?;
        let fps = v
            .get("frame_rate")
            .and_then(Value::as_f64)
            .filter(|f| *f >= 1.0)
            .map_or(DEFAULT_FPS, |f| f.min(60.0) as u16);
        Ok(Self {
            id: format!("{}:{own}", NetKind::Twinkly.id()),
            name: text(v, "device_name").unwrap_or_else(|| "Twinkly".into()),
            product: text(v, "product_code").unwrap_or_default(),
            leds,
            profile,
            bytes_per_led,
            family: text(v, "fw_family"),
            fps,
        })
    }

    /// Which datagrams it takes (section 2), from its family and firmware version.
    fn datagrams(&self, firmware: &str) -> Result<Datagram, String> {
        let version = match self.family.as_deref() {
            Some("D") => Datagram::V1,
            // The first generation doesn't always name its family, and never the
            // bytes per LED.
            None if self.bytes_per_led.is_none() => Datagram::V1,
            Some("F" | "G") => {
                let mut parts = firmware.split('.').map(|p| p.parse::<u32>().ok());
                let mut next = || parts.next().flatten();
                match (next(), next(), next()) {
                    (Some(a), Some(b), Some(c)) if (a, b, c) >= (2, 4, 14) => Datagram::V3,
                    (Some(a), Some(b), Some(c)) if (a, b, c) <= (2, 4, 6) => Datagram::V2,
                    _ => {
                        return Err(format!(
                            "Candela doesn't know the frames of its firmware ({firmware}): update it in the Twinkly app"
                        ));
                    }
                }
            }
            _ => return Err("its firmware is of a family Candela doesn't know".into()),
        };
        // Its LED count is one byte there.
        if version == Datagram::V1 && self.leds > 255 {
            return Err(format!(
                "its firmware takes 255 LEDs at most, but it has {}",
                self.leds
            ));
        }
        Ok(version)
    }
}

/// The versions of the frame datagrams (section 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Datagram {
    V1,
    V2,
    V3,
}

impl Datagram {
    /// The datagrams of a frame of `leds` LEDs with these colour bytes.
    fn frame(self, token: &Token, leds: usize, bytes: &[u8]) -> Vec<Vec<u8>> {
        let one = |version: u8, rest: &[u8], bytes: &[u8]| {
            let mut d = Vec::with_capacity(12 + bytes.len());
            d.push(version);
            d.extend(token.bytes);
            d.extend(rest);
            d.extend(bytes);
            d
        };
        match self {
            Datagram::V1 => vec![one(1, &[leds.min(255) as u8], bytes)],
            Datagram::V2 => vec![one(2, &[0], bytes)],
            Datagram::V3 => bytes
                .chunks(PIECE)
                .zip(0u8..=255)
                .map(|(piece, i)| one(3, &[0, 0, i], piece))
                .collect(),
        }
    }
}

/// The light's shape as Candela keeps it: x and y of every LED from the top left, in
/// thousandths of the longer side. Empty: a line, or a shape that doesn't fit the
/// light's LEDs.
fn points(v: &Value, leds: usize) -> Vec<[u16; 2]> {
    if !matches!(
        v.get("source").and_then(Value::as_str),
        Some("2d") | Some("3d")
    ) {
        return Vec::new();
    }
    let raw: Option<Vec<[f64; 2]>> = v.get("coordinates").and_then(Value::as_array).map(|all| {
        all.iter()
            .filter_map(|p| Some([p.get("x")?.as_f64()?, p.get("y")?.as_f64()?]))
            .filter(|[x, y]| x.abs() < 1e6 && y.abs() < 1e6)
            .collect()
    });
    let Some(raw) = raw.filter(|r| r.len() == leds) else {
        return Vec::new();
    };
    let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
    for p in &raw {
        for i in 0..2 {
            lo[i] = lo[i].min(p[i]);
            hi[i] = hi[i].max(p[i]);
        }
    }
    let span = (hi[0] - lo[0]).max(hi[1] - lo[1]);
    if span <= 0.0 {
        return Vec::new();
    }
    // Taken as growing upwards (question 8 of section 14).
    let part = |d: f64| (d / span * 1000.0).round() as u16;
    raw.iter()
        .map(|[x, y]| [part(x - lo[0]), part(hi[1] - y)])
        .collect()
}

/// A light's zone and, when somebody scanned its shape, its drawing.
fn model(name: &str, layout: &Layout) -> (Vec<ZoneInfo>, Option<Drawing>) {
    let leds = layout.leds.max(1);
    if layout.points.len() != leds {
        return (vec![ZoneInfo::new("Strip", leds, ZoneLayout::Linear)], None);
    }
    let margin = 10.0;
    let mm = |v: u16| f32::from(v) / 1000.0 * DRAWN_MM;
    let far = |i: usize| mm(layout.points.iter().map(|p| p[i]).max().unwrap_or(0));
    let (w, h) = (far(0) + 2.0 * margin, far(1) + 2.0 * margin);
    let dot = ((w * h / leds as f32).sqrt() * 0.5).clamp(4.0, 14.0);
    let mut b = ModelBuilder::generic("generic.twinkly", name, [w, h]);
    b.path(
        PathRole::Body,
        1,
        svg::Path::new().round_rect(0.0, 0.0, w, h, 6.0).build(),
    );
    let dots = layout
        .points
        .iter()
        .map(|[x, y]| LedSpec::dot(mm(*x) + margin, mm(*y) + margin, dot))
        .collect();
    b.zone(ZoneSpec::new("Lights", [0.0, 0.0, w, h], dots));
    let m = b.build();
    (m.zones, Some(m.drawing))
}

/// The settings entry of a light that described itself.
fn light_from(g: &Gestalt, host: &str, port: u16) -> NetLight {
    NetLight {
        id: g.id.clone(),
        kind: NetKind::Twinkly,
        host: host.trim().to_string(),
        port: (port != PORT).then_some(port),
        name: g.name.clone(),
        model: g.product.clone(),
        firmware: None,
        token: None,
        layout: Layout {
            leds: g.leds,
            fps: g.fps,
            ..Default::default()
        },
        hue: None,
    }
}

/// Reads the light at `host`: what it is, and its shape, for which it wants a login.
pub fn read(host: &str, port: u16) -> Result<NetLight, String> {
    let api = Api::new(resolve(host, port)?.ip(), port);
    let failed = |e: String| format!("the light at {host:?} can't be used: {e}");
    let g = api.describe(FIRST_TIMEOUT).map_err(failed)?;
    let firmware = api.firmware().map_err(failed)?;
    g.datagrams(&firmware).map_err(failed)?;
    let mut light = light_from(&g, host, port);
    light.firmware = Some(firmware);
    let mut turn = lock(&api.turn);
    api.log_in(&mut turn)
        .map_err(|e| failed(format!("it {e}")))?;
    match api.ask(Ask::Shape) {
        Ok(v) => light.layout.points = points(&v, g.leds),
        // A line then (section 7).
        Err(e) => tracing::debug!("{:?}: its shape: it {e}", light.name),
    }
    api.log_out();
    Ok(light)
}

/// The search: one byte and a word.
const SEARCH: &[u8; 9] = b"\x01discover";

/// The id in a light's answer, when the address in it is the sender's.
fn search_reply(d: &[u8], from: Ipv4Addr) -> Option<String> {
    let mut ip = from.octets();
    ip.reverse();
    let id = d
        .strip_prefix(&ip)?
        .strip_prefix(b"OK")?
        .strip_suffix(&[0])?;
    let id = std::str::from_utf8(id).ok()?.trim();
    (!id.is_empty() && !id.contains(char::is_control)).then(|| id.to_string())
}

/// Looks for lights, then asks each what it is.
pub(crate) fn discover(wait: Duration, from: &[Ipv4Addr]) -> Search {
    search(&[(Ipv4Addr::BROADCAST, SEARCH_PORT).into()], PORT, wait, from)
}

fn search(targets: &[SocketAddr], port: u16, wait: Duration, from: &[Ipv4Addr]) -> Search {
    let mut out = Search::default();
    let socket = match crate::senders::Senders::bind(from) {
        Ok(s) => s,
        Err(e) => {
            out.notes
                .push(format!("Candela can't search for Twinkly lights: {e}"));
            return out;
        }
    };
    socket.set_broadcast(true);
    socket.set_read_timeout(Duration::from_millis(50));
    let mut seen: BTreeMap<Ipv4Addr, String> = BTreeMap::new();
    let started = Instant::now();
    // Three times over about two seconds: datagrams get lost.
    let every = (wait / 4).min(Duration::from_millis(700));
    let mut rounds = 0u32;
    let mut buf = [0u8; 512];
    while started.elapsed() < wait {
        if rounds < 3 && started.elapsed() >= every * rounds {
            for t in targets {
                socket.send_to(SEARCH, *t);
            }
            rounds += 1;
        }
        let Ok((n, SocketAddr::V4(from))) = socket.recv_from(&mut buf) else {
            continue;
        };
        if seen.len() < crate::MAX_FOUND
            && let Some(id) = search_reply(&buf[..n], *from.ip())
        {
            seen.insert(*from.ip(), id);
        }
    }
    let described: Vec<_> = std::thread::scope(|s| {
        let asking: Vec<_> = seen
            .into_iter()
            .map(|(ip, id)| s.spawn(move || (ip, id, Api::new(ip.into(), port).describe(TIMEOUT))))
            .collect();
        asking.into_iter().filter_map(|h| h.join().ok()).collect()
    });
    for (ip, id, described) in described {
        match described {
            Ok(g) => out.found.push(Found {
                kind: NetKind::Twinkly,
                host: ip.to_string(),
                port: None,
                name: g.name,
                model: g.product,
                id: Some(g.id),
            }),
            Err(why) => out.notes.push(format!("{id} ({ip:?}) is left alone: {why}.")),
        }
    }
    out
}

/// Who has the light.
#[derive(Default)]
struct Hold {
    /// Candela sends frames.
    streaming: bool,
    /// Another program wanted it more often than Candela takes it back.
    yielded: bool,
    /// How often in a row it was taken back.
    taken_back: u32,
    /// Checks in a row that found nothing to do.
    calm: u32,
}

/// A light Candela logged in to, shared with the thread that checks on it.
struct Session {
    name: String,
    api: Api,
    hold: Mutex<Hold>,
}

impl Session {
    fn streaming(&self) -> bool {
        lock(&self.hold).streaming
    }

    /// Something took the light away. Whether Candela takes it back; if not, it stops
    /// sending.
    fn disturbed(&self) -> bool {
        let mut hold = lock(&self.hold);
        hold.calm = 0;
        if hold.taken_back >= TAKE_BACK {
            hold.streaming = false;
            hold.yielded = true;
            tracing::info!("{:?}: another program controls it", self.name);
            return false;
        }
        hold.taken_back += 1;
        true
    }

    /// Whether the light is there and still shows Candela's frames; puts right what
    /// isn't.
    fn check(&self) -> Result<(), String> {
        let failed = |e: Fault| format!("{:?} {e}", self.name);
        let mut turn = lock(&self.api.turn);
        if !self.streaming() {
            // Given up, asleep or ending: only whether it is there, without a token.
            return if lock(&self.hold).yielded {
                self.api.ask(Ask::Describe).map(drop).map_err(failed)
            } else {
                Ok(())
            };
        }
        let mut disturbed = false;
        if turn.renew.is_some_and(|t| Instant::now() >= t) {
            self.api.log_in(&mut turn).map_err(failed)?;
        }
        let mode = match self.api.mode() {
            Err(e) if e.logged_out() => {
                if !self.disturbed() {
                    return Ok(());
                }
                disturbed = true;
                self.api.log_in(&mut turn).map_err(failed)?;
                self.api.mode()
            }
            other => other,
        }
        .map_err(failed)?;
        // A sleep or the end may have come while the light answered.
        if !self.streaming() {
            return Ok(());
        }
        if mode != Some(Mode::Realtime) {
            if !disturbed && !self.disturbed() {
                return Ok(());
            }
            return self
                .api
                .ask(Ask::SetMode(Mode::Realtime))
                .map(drop)
                .map_err(failed);
        }
        if !disturbed {
            let mut hold = lock(&self.hold);
            hold.calm += 1;
            if hold.calm >= CALM {
                hold.taken_back = 0;
            }
        }
        Ok(())
    }
}

/// The mode a light goes back to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Before {
    Mode(Mode),
    /// One the description doesn't name: Candela sends none, and the light leaves
    /// its real-time mode by itself.
    Unknown,
}

/// A Twinkly light.
pub struct Twinkly {
    light: NetLight,
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    drawing: Option<Drawing>,
    refind: Refind,
    frame_port: u16,
    check_every: Duration,
    session: Option<Arc<Session>>,
    watch: Option<Watch>,
    socket: Option<(UdpSocket, SocketAddr)>,
    datagram: Datagram,
    profile: Profile,
    /// The LEDs the light has now.
    leds: usize,
    /// Its own brightness in percent, when it limits it.
    brightness: Option<u64>,
    /// Kept until the light got it back.
    before: Option<Before>,
    /// Switched off for a sleep.
    asleep: bool,
    /// The last frame's colour bytes, sent again as the keepalive.
    last: Vec<u8>,
}

impl Twinkly {
    /// Opens the light as the settings have it: nothing is sent until it starts.
    pub fn open(light: &NetLight) -> Self {
        let (zones, drawing) = model(&light.name, &light.layout);
        Self {
            info: DeviceInfo {
                id: light.id.clone(),
                name: if light.name.is_empty() {
                    "Twinkly".into()
                } else {
                    light.name.clone()
                },
                vendor: NetKind::Twinkly.vendor().into(),
                kind: DeviceKind::LedStrip,
                driver: NetKind::Twinkly.id().into(),
                location: match light.port {
                    Some(p) => format!("{}:{p}", light.host),
                    None => light.host.clone(),
                },
                serial: light.id.split_once(':').map(|(_, s)| s.to_string()),
                firmware: light.firmware.clone(),
                product: None,
            },
            zones,
            drawing,
            refind: Refind::new(),
            frame_port: FRAME_PORT,
            check_every: CHECK_EVERY,
            session: None,
            watch: None,
            socket: None,
            datagram: Datagram::V1,
            profile: Profile::Rgb,
            leds: light.layout.leds.max(1),
            brightness: None,
            before: None,
            asleep: false,
            last: Vec::new(),
            light: light.clone(),
        }
    }

    fn send(&self) {
        let (Some(session), Some((socket, to))) = (&self.session, &self.socket) else {
            return;
        };
        if self.last.is_empty() || !session.streaming() {
            return;
        }
        let Some(token) = lock(&session.api.token).clone() else {
            return;
        };
        send_all(
            socket,
            *to,
            &self.datagram.frame(&token, self.leds, &self.last),
            &self.info.name,
        );
    }

    fn there(&self) -> DeviceResult<()> {
        if let Some(why) = self.watch.as_ref().and_then(Watch::gone) {
            tracing::info!("{why}");
            return Err(DeviceError::Disconnected);
        }
        Ok(())
    }

    /// Gives the light its earlier mode back, once.
    fn give_back(&mut self, api: &Api) {
        let Some(Before::Mode(mode)) = self.before else {
            self.before = None;
            return;
        };
        let given = match api.ask(Ask::SetMode(mode)) {
            // Nothing stored that it could show.
            Err(Fault::Code(1104)) => api.ask(Ask::SetMode(Mode::Off)),
            other => other,
        };
        match given {
            Err(e) if e.silent() => {
                tracing::debug!("{:?}: giving back its mode: it {e}", self.info.name);
            }
            // Another program logged in since: the light is that one's now.
            _ => self.before = None,
        }
    }
}

impl Device for Twinkly {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn drawing(&self) -> Option<Drawing> {
        self.drawing.clone()
    }

    fn capabilities(&self) -> Capabilities {
        let fps = match self.light.layout.fps {
            0 => DEFAULT_FPS,
            n => n.min(60),
        };
        let mut caps = Capabilities::live(f32::from(fps))
            .with_keepalive(KEEPALIVE)
            .with_note("Experimental: not yet tried on a real light.");
        if self.leds != self.light.layout.leds.max(1) {
            caps = caps.with_note(format!(
                "The light has {} LEDs now, {} when Candela last read it: press Read it again (About) to place them all.",
                self.leds, self.light.layout.leds
            ));
        }
        if let Some(b) = self.brightness {
            caps = caps.with_note(format!(
                "The light's own brightness is at {b} %, which may dim Candela's colours too."
            ));
        }
        caps
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.watch = None;
        self.session = None;
        self.socket = None;
        self.last.clear();
        self.refind.starting(&mut self.light);
        let name = self.info.name.clone();
        let port = self.light.port();
        // One address for the whole session: the token never goes to another.
        let ip = resolve(&self.light.host, port)
            .map_err(DeviceError::Io)?
            .ip();
        let api = Api::new(ip, port);
        let failed = |e: String| DeviceError::Io(format!("{name:?}: {e}"));
        let g = api.describe(FIRST_TIMEOUT).map_err(failed)?;
        if g.id != self.light.id {
            return Err(DeviceError::Protocol(format!(
                "another Twinkly light ({:?}) answers at {:?} now; add this light again with its new address",
                g.name, self.light.host
            )));
        }
        let firmware = api.firmware().map_err(failed)?;
        self.datagram = g
            .datagrams(&firmware)
            .map_err(|e| DeviceError::Unsupported(format!("{name:?}: {e}")))?;
        self.profile = g.profile;
        self.leds = g.leds;
        let failed = |e: Fault| DeviceError::Io(format!("{name:?} {e}"));
        let session = Arc::new(Session {
            name: name.clone(),
            api,
            hold: Mutex::default(),
        });
        let mut turn = lock(&session.api.turn);
        session.api.log_in(&mut turn).map_err(failed)?;
        // From here on `stop` ends the session, also when the rest fails.
        self.session = Some(Arc::clone(&session));
        let mode = session.api.mode().map_err(failed)?;
        self.asleep = false;
        if self.before.is_none() {
            self.before = Some(match mode {
                // Another program streams, or an earlier run didn't give it back.
                Some(Mode::Realtime) => Before::Mode(Mode::Movie),
                Some(mode) => Before::Mode(mode),
                None => Before::Unknown,
            });
        }
        self.brightness = session
            .api
            .ask(Ask::Brightness)
            .ok()
            .filter(|v| v.get("mode").and_then(Value::as_str) == Some("enabled"))
            .and_then(|v| v.get("value")?.as_u64())
            .filter(|b| *b < 100);
        session
            .api
            .ask(Ask::SetMode(Mode::Realtime))
            .map_err(failed)?;
        let to = SocketAddr::new(ip, self.frame_port);
        let socket = sender(&to).map_err(|e| DeviceError::Io(e.to_string()))?;
        self.socket = Some((socket, to));
        lock(&session.hold).streaming = true;
        drop(turn);
        self.watch = Some(Watch::start(&self.light.id, self.check_every, move || {
            session.check()
        }));
        self.refind.started();
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        self.there()?;
        self.last.clear();
        if colors.len() == self.leds {
            for c in colors {
                self.profile.push(*c, &mut self.last);
            }
        } else {
            for c in stretch(colors, self.leds) {
                self.profile.push(c, &mut self.last);
            }
        }
        self.send();
        Ok(())
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        self.there()?;
        self.send();
        Ok(())
    }

    fn warning(&self) -> Option<String> {
        let yielded = self.session.as_ref().is_some_and(|s| lock(&s.hold).yielded);
        yielded.then(|| {
            "Another app controls this light, so Candela stopped sending to it. Close that app, then turn the light off and on again in Candela.".into()
        })
    }

    fn sleep_lighting(&self) -> SleepLighting {
        SleepLighting::none(NOTE_SLEEP).with_effect(OFF_EFFECT, "Off")
    }

    fn show_sleep(&mut self, show: &SleepShow<'_>) -> DeviceResult<()> {
        match (show, &self.session) {
            (SleepShow::Effect(OFF_EFFECT), Some(session)) => {
                {
                    let mut hold = lock(&session.hold);
                    if hold.yielded {
                        return Ok(());
                    }
                    // The check leaves the mode alone from here on.
                    hold.streaming = false;
                }
                let _turn = lock(&session.api.turn);
                session
                    .api
                    .ask(Ask::SetMode(Mode::Off))
                    .map_err(|e| DeviceError::Io(format!("{:?} {e}", self.info.name)))?;
                self.asleep = true;
                Ok(())
            }
            _ => Err(DeviceError::Unsupported(
                "only off lasts on this light".into(),
            )),
        }
    }

    fn stop(&mut self) -> DeviceResult<()> {
        let gone = self.watch.take().is_some_and(|w| w.gone().is_some());
        self.socket = None;
        self.last.clear();
        let Some(session) = self.session.take() else {
            return Ok(());
        };
        let yielded = {
            let mut hold = lock(&session.hold);
            hold.streaming = false;
            hold.yielded
        };
        // Gone: it gets its mode back once it answers again and Candela lets go then.
        if gone {
            return Ok(());
        }
        let _turn = lock(&session.api.turn);
        if yielded {
            // Another program chose what it shows.
            self.before = None;
        } else if !self.asleep {
            // After a sleep it stays off, and keeps its earlier mode for the end of
            // the next session.
            self.give_back(&session.api);
        }
        session.api.log_out();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{HttpFake, UdpFake};
    use std::sync::atomic::{AtomicBool, Ordering};

    const TOKEN: &str = "5jPe+ONhwUY=";
    const RED: Rgb = Rgb::new(255, 0, 0);
    const GREEN: Rgb = Rgb::new(0, 255, 0);
    const BLUE: Rgb = Rgb::new(0, 0, 255);

    /// Everything that may ever go to a light over HTTP (section 6).
    const ALLOWED: [(&str, &str); 9] = [
        ("GET", "/xled/v1/gestalt"),
        ("GET", "/xled/v1/fw/version"),
        ("POST", "/xled/v1/login"),
        ("POST", "/xled/v1/verify"),
        ("POST", "/xled/v1/logout"),
        ("GET", "/xled/v1/led/mode"),
        ("POST", "/xled/v1/led/mode"),
        ("GET", "/xled/v1/led/layout/full"),
        ("GET", "/xled/v1/led/out/brightness"),
    ];

    fn hex(s: &str) -> Vec<u8> {
        s.split_whitespace()
            .map(|b| u8::from_str_radix(b, 16).unwrap())
            .collect()
    }

    fn token() -> Token {
        Token::parse(TOKEN).unwrap()
    }

    fn bytes(profile: Profile, colors: &[Rgb]) -> Vec<u8> {
        let mut out = Vec::new();
        for c in colors {
            profile.push(*c, &mut out);
        }
        out
    }

    fn gestalt() -> Value {
        json!({"product_code": "TWI190SPP", "device_name": "Tree", "hw_id": "00aa11",
               "mac": "AA:BB:CC:00:11:22", "uuid": "0", "number_of_led": 3,
               "led_profile": "RGB", "bytes_per_led": 3, "fw_family": "G",
               "frame_rate": 28.57, "max_supported_led": 600, "code": 1000})
    }

    /// A light that keeps its session as the description says.
    struct Fake {
        gestalt: Value,
        mode: String,
        /// The token in force and whether it was confirmed.
        token: Option<(String, bool)>,
        logins: u32,
        /// Modes it has nothing stored for.
        nothing_for: Vec<&'static str>,
    }

    fn token_text(n: u32) -> String {
        BASE64.encode(u64::from(n).to_be_bytes())
    }

    fn fake(gestalt: Value, mode: &str) -> (HttpFake, Arc<Mutex<Fake>>, Arc<AtomicBool>) {
        let state = Arc::new(Mutex::new(Fake {
            gestalt,
            mode: mode.into(),
            token: None,
            logins: 0,
            nothing_for: Vec::new(),
        }));
        let dead = Arc::new(AtomicBool::new(false));
        let (s, d) = (Arc::clone(&state), Arc::clone(&dead));
        let http = HttpFake::start(move |r| {
            if d.load(Ordering::SeqCst) {
                return (500, String::new());
            }
            let mut f = s.lock().unwrap();
            let ok = |v: Value| (200, v.to_string());
            let sent: Value = serde_json::from_str(&r.body).unwrap_or(Value::Null);
            match (r.method.as_str(), r.path.as_str()) {
                ("GET", "/xled/v1/gestalt") => {
                    assert_eq!(r.header("x-auth-token"), None);
                    return ok(f.gestalt.clone());
                }
                ("GET", "/xled/v1/fw/version") => {
                    return ok(json!({"version": "2.8.3", "code": 1000}));
                }
                ("POST", "/xled/v1/login") => {
                    let c = BASE64.decode(sent["challenge"].as_str().unwrap()).unwrap();
                    assert_eq!(c.len(), 32);
                    f.logins += 1;
                    let t = token_text(f.logins);
                    f.token = Some((t.clone(), false));
                    return ok(json!({"authentication_token": t,
                        "authentication_token_expires_in": 14400, "code": 1000}));
                }
                _ => {}
            }
            // The rest needs the token, and first of all its confirmation.
            let given = r.header("x-auth-token").unwrap_or("").to_string();
            let verify = r.path == "/xled/v1/verify";
            match &mut f.token {
                Some((t, confirmed)) if *t == given && (*confirmed || verify) => *confirmed = true,
                _ => return (401, "Invalid Token".into()),
            }
            match (r.method.as_str(), r.path.as_str()) {
                ("POST", "/xled/v1/verify") => {}
                ("POST", "/xled/v1/logout") => f.token = None,
                ("GET", "/xled/v1/led/mode") => {
                    return ok(json!({"mode": f.mode, "code": 1000}));
                }
                ("POST", "/xled/v1/led/mode") => {
                    let mode = sent["mode"].as_str().unwrap().to_string();
                    if f.nothing_for.iter().any(|m| *m == mode) {
                        return ok(json!({"code": 1104}));
                    }
                    f.mode = mode;
                }
                ("GET", "/xled/v1/led/layout/full") => {
                    return ok(json!({"source": "2d", "synthesized": false, "uuid": "0",
                        "coordinates": [{"x": -1.0, "y": 0.0, "z": 0.0}, {"x": 0.0, "y": 1.0, "z": 0.0},
                                        {"x": 1.0, "y": 0.5, "z": 0.0}], "code": 1000}));
                }
                ("GET", "/xled/v1/led/out/brightness") => {
                    return ok(json!({"mode": "enabled", "value": 40, "code": 1000}));
                }
                _ => return (404, "Not Found".into()),
            }
            ok(json!({"code": 1000}))
        });
        (http, state, dead)
    }

    fn device(http: &HttpFake, udp: &UdpFake) -> Twinkly {
        let light = read("127.0.0.1", http.port()).unwrap();
        light.check().unwrap();
        let mut dev = Twinkly::open(&light);
        dev.frame_port = udp.port();
        dev
    }

    /// Every request a stand-in heard was one of [`ALLOWED`], and the modes set.
    fn modes_set(http: &HttpFake) -> Vec<String> {
        let mut modes = Vec::new();
        for r in http.requests() {
            let line = (r.method.as_str(), r.path.as_str());
            assert!(ALLOWED.contains(&line), "{line:?}");
            if line == ("POST", "/xled/v1/led/mode") {
                let v: Value = serde_json::from_str(&r.body).unwrap();
                modes.push(v["mode"].as_str().unwrap().to_string());
            }
        }
        modes
    }

    #[test]
    fn datagrams_are_the_golden_packets_byte_for_byte() {
        let rgb = bytes(Profile::Rgb, &[RED, GREEN, BLUE]);
        assert_eq!(
            Datagram::V1.frame(&token(), 3, &rgb),
            [hex(
                "01 e6 33 de f8 e3 61 c1 46 03 ff 00 00 00 ff 00 00 00 ff"
            )]
        );
        assert_eq!(
            Datagram::V2.frame(&token(), 3, &rgb),
            [hex(
                "02 e6 33 de f8 e3 61 c1 46 00 ff 00 00 00 ff 00 00 00 ff"
            )]
        );
        assert_eq!(
            Datagram::V3.frame(&token(), 3, &rgb),
            [hex(
                "03 e6 33 de f8 e3 61 c1 46 00 00 00 ff 00 00 00 ff 00 00 00 ff"
            )]
        );
        let rgbw = bytes(Profile::Rgbw, &[RED, Rgb::WHITE]);
        assert_eq!(
            Datagram::V3.frame(&token(), 2, &rgbw),
            [hex(
                "03 e6 33 de f8 e3 61 c1 46 00 00 00 00 ff 00 00 ff 00 00 00"
            )]
        );
        let long = Datagram::V3.frame(&token(), 750, &bytes(Profile::Rgb, &[RED; 750]));
        assert_eq!(
            long.iter().map(Vec::len).collect::<Vec<_>>(),
            [912, 912, 462]
        );
        assert_eq!(long.iter().map(|d| d[11]).collect::<Vec<_>>(), [0, 1, 2]);
        // The most LEDs Candela drives still have a number for every piece.
        let most = Datagram::V3.frame(&token(), MAX_LEDS, &vec![1; MAX_LEDS * 4]);
        assert_eq!(
            most.iter().map(|d| d.len() - 12).sum::<usize>(),
            MAX_LEDS * 4
        );
    }

    #[test]
    fn the_search_is_the_golden_packet_and_replies_must_name_their_sender() {
        assert_eq!(SEARCH.to_vec(), hex("01 64 69 73 63 6f 76 65 72"));
        let reply = hex("01 04 a8 c0 4f 4b 54 77 69 6e 6b 6c 79 5f 33 33 41 41 46 46 00");
        let at = Ipv4Addr::new(192, 168, 4, 1);
        assert_eq!(search_reply(&reply, at).as_deref(), Some("Twinkly_33AAFF"));
        assert_eq!(search_reply(&reply, Ipv4Addr::new(192, 168, 4, 2)), None);
        assert_eq!(search_reply(&reply[..20], at), None);
        assert_eq!(search_reply(&reply[..6], at), None);
        assert_eq!(search_reply(&[], at), None);
    }

    #[test]
    fn requests_are_the_golden_ones_and_no_other_can_be_made() {
        let challenge: [u8; 32] = std::array::from_fn(|i| 0x20 + i as u8);
        let log_in = Ask::LogIn(&challenge);
        assert_eq!(
            log_in.body().unwrap().to_string(),
            r#"{"challenge":"ICEiIyQlJicoKSorLC0uLzAxMjM0NTY3ODk6Ozw9Pj8="}"#
        );
        assert_eq!(
            Ask::SetMode(Mode::Realtime).body().unwrap().to_string(),
            r#"{"mode":"rt"}"#
        );
        // The match makes a new request fail to build until it is listed here.
        let known = |a: Ask<'_>| match a {
            Ask::Describe
            | Ask::Firmware
            | Ask::LogIn(_)
            | Ask::Confirm
            | Ask::LogOut
            | Ask::ReadMode
            | Ask::SetMode(_)
            | Ask::Shape
            | Ask::Brightness => a.line(),
        };
        let all = [
            Ask::Describe,
            Ask::Firmware,
            log_in,
            Ask::Confirm,
            Ask::LogOut,
            Ask::ReadMode,
            Ask::SetMode(Mode::Off),
            Ask::Shape,
            Ask::Brightness,
        ];
        assert_eq!(all.map(known), ALLOWED);
        // Section 11's paths, and the GET among them that resets.
        for forbidden in [
            "movie",
            "movies",
            "playlist",
            "color",
            "saturation",
            "effects",
            "config",
            "driver_params",
            "reset",
            "device_name",
            "timer",
            "network",
            "mqtt",
            "mic",
            "update",
        ] {
            assert!(
                all.iter().all(|a| !a.line().1.contains(forbidden)),
                "{forbidden}"
            );
        }
        let posts = |path: &str| all.iter().any(|a| a.line() == ("POST", path));
        assert!(!posts("/xled/v1/led/layout/full") && !posts("/xled/v1/led/out/brightness"));
        assert!(all.iter().all(|a| ["GET", "POST"].contains(&a.line().0)));
        assert_ne!(super::challenge(), super::challenge());
    }

    #[test]
    fn the_description_decides_the_datagrams_or_leaves_the_light_alone() {
        let with = |change: &[(&str, Value)]| {
            let mut v = gestalt();
            for (k, x) in change {
                if x.is_null() {
                    v.as_object_mut().unwrap().remove(*k);
                } else {
                    v[*k] = x.clone();
                }
            }
            Gestalt::parse(&v)
        };
        let g = with(&[]).unwrap();
        assert_eq!(
            (g.id.as_str(), g.leds, g.fps),
            ("twinkly:aabbcc001122", 3, 28)
        );
        assert_eq!(g.datagrams("2.8.3"), Ok(Datagram::V3));
        assert_eq!(g.datagrams("2.4.14"), Ok(Datagram::V3));
        assert_eq!(g.datagrams("2.4.6"), Ok(Datagram::V2));
        for unknown in ["2.4.7", "2.4.13", "2.5", "", "x.y.z"] {
            assert!(
                g.datagrams(unknown).unwrap_err().contains("update"),
                "{unknown}"
            );
        }
        let first = with(&[("fw_family", "D".into())]).unwrap();
        assert_eq!(first.datagrams("2.3.8"), Ok(Datagram::V1));
        let silent = [("fw_family", Value::Null), ("bytes_per_led", Value::Null)];
        assert_eq!(
            with(&silent).unwrap().datagrams("1.99.24"),
            Ok(Datagram::V1)
        );
        let big = with(&[("fw_family", "D".into()), ("number_of_led", 256.into())]).unwrap();
        assert!(big.datagrams("2.3.8").is_err());
        assert!(with(&silent[..1]).unwrap().datagrams("2.8.3").is_err());
        assert!(
            with(&[("fw_family", "H".into())])
                .unwrap()
                .datagrams("2.8.3")
                .is_err()
        );
        assert!(
            with(&[("led_profile", "AWW".into())])
                .unwrap_err()
                .contains("AWW")
        );
        assert!(with(&[("bytes_per_led", 4.into())]).is_err());
        assert!(with(&[("number_of_led", 0.into())]).is_err());
        assert!(with(&[("number_of_led", 1_000_000.into())]).is_err());
        assert!(with(&[("led_profile", Value::Null)]).is_err());
        let hw = with(&[("mac", Value::Null)]).unwrap();
        assert_eq!(hw.id, "twinkly:00aa11");
        assert!(with(&[("mac", Value::Null), ("hw_id", Value::Null)]).is_err());
    }

    #[test]
    fn a_shape_becomes_places_and_anything_else_a_line() {
        let shape = |source: &str| json!({"source": source, "coordinates": [{"x": -1, "y": 0, "z": 0}, {"x": 1, "y": 1, "z": 1}]});
        let flat = points(&shape("2d"), 2);
        assert_eq!(flat, [[0, 500], [1000, 0]]);
        assert_eq!(points(&shape("3d"), 2), flat);
        assert_eq!(points(&shape("linear"), 2), Vec::<[u16; 2]>::new());
        assert_eq!(points(&shape("2d"), 3), Vec::<[u16; 2]>::new());
        let same = json!({"source": "2d", "coordinates": [{"x": 1, "y": 1}, {"x": 1, "y": 1}]});
        assert_eq!(points(&same, 2), Vec::<[u16; 2]>::new());
        let layout = Layout {
            leds: 2,
            points: flat,
            ..Default::default()
        };
        let (zones, drawing) = model("Tree", &layout);
        assert_eq!((zones.len(), zones[0].led_count), (1, 2));
        assert!(drawing.is_some());
        assert!(
            model(
                "Tree",
                &Layout {
                    points: Vec::new(),
                    ..layout
                }
            )
            .1
            .is_none()
        );
    }

    #[test]
    fn reading_a_light_keeps_no_token() {
        let (http, state, _) = fake(gestalt(), "movie");
        let light = read("127.0.0.1", http.port()).unwrap();
        assert_eq!(light.id, "twinkly:aabbcc001122");
        assert_eq!(
            (light.name.as_str(), light.model.as_str()),
            ("Tree", "TWI190SPP")
        );
        assert_eq!(light.firmware.as_deref(), Some("2.8.3"));
        assert_eq!(light.layout.points, [[0, 500], [500, 0], [1000, 250]]);
        assert_eq!((light.layout.leds, light.layout.fps), (3, 28));
        assert_eq!(light.token, None);
        assert!(
            !serde_json::to_string(&light)
                .unwrap()
                .contains(&token_text(1))
        );
        assert!(state.lock().unwrap().token.is_none());
        // Its mode stays as it is.
        assert!(modes_set(&http).is_empty());
    }

    #[test]
    fn a_light_with_only_the_newer_interface_is_named_and_left_alone() {
        let http = HttpFake::start(|_| (404, "Not Found".into()));
        let why = read("127.0.0.1", http.port()).unwrap_err();
        assert!(why.contains("newer web interface"), "{why}");
        assert_eq!(http.requests().len(), 1);
    }

    #[test]
    fn a_session_streams_and_gives_the_earlier_mode_back() {
        let (http, state, _) = fake(gestalt(), "effect");
        let udp = UdpFake::start();
        let mut dev = device(&http, &udp);
        dev.start().unwrap();
        assert_eq!(state.lock().unwrap().mode, "rt");
        assert_eq!(dev.capabilities().output.max_fps(), Some(28.0));
        dev.write_frame(&[RED, GREEN, BLUE]).unwrap();
        let mut want = vec![3];
        want.extend(2u64.to_be_bytes());
        want.extend(hex("00 00 00 ff 00 00 00 ff 00 00 00 ff"));
        assert_eq!(udp.recv().unwrap(), want);
        dev.keepalive().unwrap();
        assert_eq!(udp.recv().unwrap(), want);
        dev.stop().unwrap();
        assert_eq!(state.lock().unwrap().mode, "effect");
        assert!(state.lock().unwrap().token.is_none());
        assert_eq!(modes_set(&http), ["rt", "effect"]);
        // Nothing goes out after the end.
        dev.keepalive().unwrap();
        assert!(udp.drain(Duration::from_millis(50)).is_empty());
        // The confirmation is the first request with a token, every time.
        let requests = http.requests();
        for (i, r) in requests.iter().enumerate() {
            if r.path == "/xled/v1/login" {
                assert_eq!(requests[i + 1].path, "/xled/v1/verify");
            }
        }
    }

    #[test]
    fn a_light_left_in_real_time_goes_to_its_stored_effect_or_off() {
        let (http, state, _) = fake(gestalt(), "rt");
        state.lock().unwrap().nothing_for = vec!["movie"];
        let udp = UdpFake::start();
        let mut dev = device(&http, &udp);
        dev.start().unwrap();
        dev.stop().unwrap();
        assert_eq!(modes_set(&http), ["rt", "movie", "off"]);
        // A mode the description doesn't name is never sent.
        state.lock().unwrap().mode = "something".into();
        dev.start().unwrap();
        dev.stop().unwrap();
        assert_eq!(modes_set(&http), ["rt", "movie", "off", "rt"]);
    }

    #[test]
    fn off_for_a_sleep_holds_and_the_earlier_mode_is_kept() {
        let (http, state, _) = fake(gestalt(), "playlist");
        let udp = UdpFake::start();
        let mut dev = device(&http, &udp);
        dev.start().unwrap();
        let sleep = dev.sleep_lighting();
        assert!(!sleep.off_and_dim && sleep.effect("off").is_some());
        assert!(dev.show_sleep(&SleepShow::Off).is_err());
        dev.show_sleep(&SleepShow::Effect("off")).unwrap();
        assert_eq!(state.lock().unwrap().mode, "off");
        // The check leaves it off, and no frame goes out.
        dev.session.as_ref().unwrap().check().unwrap();
        dev.write_frame(&[RED; 3]).unwrap();
        assert!(udp.drain(Duration::from_millis(50)).is_empty());
        // Awake again.
        dev.stop().unwrap();
        assert_eq!(state.lock().unwrap().mode, "off");
        dev.start().unwrap();
        dev.write_frame(&[RED; 3]).unwrap();
        assert!(udp.recv().is_some());
        dev.stop().unwrap();
        assert_eq!(modes_set(&http), ["rt", "off", "rt", "playlist"]);
    }

    #[test]
    fn another_program_is_overruled_three_times_then_left_alone() {
        let (http, state, _) = fake(gestalt(), "movie");
        let udp = UdpFake::start();
        let mut dev = device(&http, &udp);
        dev.start().unwrap();
        let session = Arc::clone(dev.session.as_ref().unwrap());
        // It logs in, which ends Candela's token, and picks another mode.
        let take = || {
            let mut f = state.lock().unwrap();
            f.token = Some(("theirs".into(), true));
            f.mode = "demo".into();
        };
        for _ in 0..TAKE_BACK {
            take();
            session.check().unwrap();
            assert_eq!(state.lock().unwrap().mode, "rt");
            assert_eq!(dev.warning(), None);
        }
        // Frames carry the newest token.
        dev.write_frame(&[RED; 3]).unwrap();
        let logins = state.lock().unwrap().logins;
        assert_eq!(udp.recv().unwrap()[1..9], u64::from(logins).to_be_bytes());
        take();
        session.check().unwrap();
        assert!(dev.warning().is_some());
        dev.write_frame(&[RED; 3]).unwrap();
        assert!(udp.drain(Duration::from_millis(50)).is_empty());
        session.check().unwrap();
        dev.stop().unwrap();
        assert_eq!(state.lock().unwrap().mode, "demo");
        assert_eq!(state.lock().unwrap().logins, logins);
        assert_eq!(modes_set(&http), ["rt"; 4]);
    }

    #[test]
    fn calm_checks_start_the_count_over_and_a_token_is_renewed_in_time() {
        let (http, state, _) = fake(gestalt(), "movie");
        let udp = UdpFake::start();
        let mut dev = device(&http, &udp);
        dev.start().unwrap();
        let session = Arc::clone(dev.session.as_ref().unwrap());
        for _ in 0..TAKE_BACK {
            state.lock().unwrap().mode = "movie".into();
            session.check().unwrap();
        }
        for _ in 0..CALM {
            session.check().unwrap();
        }
        state.lock().unwrap().mode = "movie".into();
        session.check().unwrap();
        assert_eq!(state.lock().unwrap().mode, "rt");
        let logins = state.lock().unwrap().logins;
        lock(&session.api.turn).renew = Some(Instant::now());
        session.check().unwrap();
        session.check().unwrap();
        assert_eq!(state.lock().unwrap().logins, logins + 1);
        assert_eq!(dev.warning(), None);
        dev.stop().unwrap();
    }

    #[test]
    fn another_light_at_the_address_gets_no_login() {
        let (http, state, _) = fake(gestalt(), "movie");
        let udp = UdpFake::start();
        let mut dev = device(&http, &udp);
        state.lock().unwrap().gestalt["mac"] = "AA:BB:CC:00:11:33".into();
        let why = dev.start().unwrap_err().to_string();
        assert!(why.contains("another Twinkly light"), "{why}");
        assert_eq!(state.lock().unwrap().logins, 1);
        dev.stop().unwrap();
        assert!(modes_set(&http).is_empty());
    }

    #[test]
    fn a_light_that_stops_answering_is_gone_and_gets_its_mode_back_later() {
        let (http, state, dead) = fake(gestalt(), "demo");
        let udp = UdpFake::start();
        let mut dev = device(&http, &udp);
        dev.check_every = Duration::from_millis(10);
        dev.start().unwrap();
        dead.store(true, Ordering::SeqCst);
        let deadline = Instant::now() + Duration::from_secs(30);
        while dev.keepalive().is_ok() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(matches!(dev.keepalive(), Err(DeviceError::Disconnected)));
        dev.stop().unwrap();
        assert!(dev.start().is_err());
        dead.store(false, Ordering::SeqCst);
        dev.start().unwrap();
        dev.stop().unwrap();
        assert_eq!(state.lock().unwrap().mode, "demo");
    }

    #[test]
    fn other_led_counts_are_filled_and_said() {
        let (http, state, _) = fake(gestalt(), "movie");
        let udp = UdpFake::start();
        let mut dev = device(&http, &udp);
        state.lock().unwrap().gestalt["number_of_led"] = 6.into();
        dev.start().unwrap();
        dev.write_frame(&[RED, GREEN, BLUE]).unwrap();
        let d = udp.recv().unwrap();
        assert_eq!(
            d[12..],
            bytes(Profile::Rgb, &[RED, RED, GREEN, GREEN, BLUE, BLUE])
        );
        let notes = format!("{:?}", dev.capabilities());
        assert!(
            notes.contains("6 LEDs now") && notes.contains("40 %"),
            "{notes}"
        );
        dev.stop().unwrap();
    }

    #[test]
    fn a_search_asks_each_light_what_it_is() {
        let (http, state, _) = fake(gestalt(), "movie");
        let light = UdpFake::start();
        let to = light.socket.local_addr().unwrap();
        let answering = std::thread::spawn(move || {
            let mut buf = [0; 64];
            let (n, from) = light.socket.recv_from(&mut buf).unwrap();
            assert_eq!(&buf[..n], SEARCH);
            // One that names another address is ignored.
            for ip in [[1, 0, 0, 10], [1, 0, 0, 127]] {
                let mut reply = ip.to_vec();
                reply.extend(b"OKTwinkly_33AAFF\0");
                light.socket.send_to(&reply, from).unwrap();
            }
        });
        let s = search(&[to], http.port(), Duration::from_millis(300), &[]);
        answering.join().unwrap();
        assert_eq!(s.notes, Vec::<String>::new());
        assert_eq!(s.found.len(), 1);
        assert_eq!(s.found[0].id.as_deref(), Some("twinkly:aabbcc001122"));
        assert_eq!(
            (s.found[0].host.as_str(), s.found[0].name.as_str()),
            ("127.0.0.1", "Tree")
        );
        // No login for a search.
        assert_eq!(state.lock().unwrap().logins, 0);
    }
}

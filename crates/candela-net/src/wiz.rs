//! WiZ lamps, also sold as Philips Smart LED "WiZ Connected": one colour for the whole
//! lamp, over the maker's LAN protocol. **Experimental**: written from
//! `docs/protocols/wiz.md` only (section numbers below are its own) and tried on
//! stand-ins only.
//!
//! - **What is opened** (section 2): a lamp whose module name says that it has colours
//!   ([`check_module`]). White-only lamps, sockets, fans and names the description
//!   doesn't have are left alone and named.
//! - **Saving** (section 8, and question 1 of section 14): a lamp may keep every change
//!   in its memory. So it only takes lighting that stands still: one request for a
//!   change, none for what it shows already, nothing at start or stop.
//! - **Its own effects** (section 6): the two scenes that come close to one of
//!   Candela's ([`SCENES`]), with the brightness in the same request. Their speed stays
//!   as it is: setting it would be a second change.
//! - **Lost messages** (section 7): when nothing answers a change, the lamp is asked
//!   what it shows, and gets the change again only if it hasn't taken it.
//! - **Someone else** (section 12): the lamp is asked what it shows before each change
//!   and every ten seconds. If that isn't what Candela left there, somebody else has the
//!   lamp until the user takes it back.
//! - **Signed commands** (section 5): a lamp that answers questions but refuses a change
//!   wants a signature Candela can't make. It is left alone and says so.
//! - **Never** (section 11): [`message`] makes only the questions and changes used here.
//!   No settings, schedules, restarts or other scenes; the search registers nobody.

use crate::light::{Layout, NetKind, NetLight, id_part};
use crate::refind::Refind;
use crate::wled::resolve;
use crate::{Found, Search, TAKEN};
use candela_core::device::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, ZoneInfo, ZoneLayout,
};
use candela_core::{OwnEffect, OwnKind, OwnPlay, Rgb};
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

/// Where lamps listen.
pub const PORT: u16 = 38899;
/// The search: it registers nobody, with a made-up address.
const SEARCH: &str = r#"{"params":{"register":false,"id":"1","phoneIp":"192.0.2.1","phoneMac":"020000000001"},"method":"registration"}"#;
/// Between two rounds of the search (section 7).
const SEARCH_EVERY: Duration = Duration::from_secs(1);

/// How long an answer may take, each time a question is asked (section 8).
type Tries = [Duration; 3];
const TRIES: Tries = [
    Duration::from_millis(750),
    Duration::from_millis(1250),
    Duration::from_millis(2000),
];
/// The least time between two changes; the service allows far fewer over time.
const EVERY: Duration = Duration::from_secs(2);
/// How often the lamp is asked what it shows while nothing changes.
const LOOK_EVERY: Duration = Duration::from_secs(10);

/// The scenes that stand in for an effect of Candela's (section 6): the maker's name,
/// the number, and what it looks like. All in colours of their own.
const SCENES: [(&str, u8, OwnKind); 2] = [
    ("Fireplace", 5, OwnKind::Fire),
    ("Party", 4, OwnKind::Cycle),
];
/// The darkest a lamp goes, in percent (section 9).
const DIMMEST: u8 = 10;

const SIGNED: &str =
    "This lamp only takes signed commands, which Candela can't make, so it is left alone.";
const SILENT: &str = "it doesn't answer";
const ODD: &str = "it answered something unexpected";

/// Whether section 6 has this request, in the form Candela uses it.
fn allowed(method: &str, params: &[(&str, Value)]) -> bool {
    let within =
        |v: &Value, min: u64, max: u64| v.as_u64().is_some_and(|n| (min..=max).contains(&n));
    match (method, params) {
        ("getSystemConfig" | "getPilot", []) => true,
        ("setPilot", [("state", on)]) => *on == false,
        ("setPilot", [("state", on), ("sceneId", id), ("dimming", percent)]) => {
            *on == true
                && SCENES.iter().any(|(_, scene, _)| *id == *scene)
                && within(percent, DIMMEST.into(), 100)
        }
        ("setPilot", [("state", on), colour @ .., ("dimming", percent)]) => {
            let names = colour.iter().map(|(name, _)| *name);
            *on == true
                && names.eq(["r", "g", "b", "c", "w"])
                && colour.iter().all(|(_, v)| within(v, 0, 255))
                // Black is the lamp switched off (section 9).
                && colour.iter().any(|(_, v)| *v != 0)
                && *percent == 100
        }
        _ => false,
    }
}

/// The one place a message is made, but for [`SEARCH`]. `None`: not one Candela sends.
fn message(method: &str, params: &[(&str, Value)]) -> Option<String> {
    allowed(method, params).then(|| {
        let params: Vec<String> = params.iter().map(|(k, v)| format!("\"{k}\":{v}")).collect();
        let params = params.join(",");
        format!("{{\"method\":\"{method}\",\"params\":{{{params}}}}}")
    })
}

/// What a lamp answered: the result, or the number of its error (section 5).
type Answer = Result<Value, i64>;

/// Reads a datagram as the answer to `method`.
fn parse(datagram: &[u8], method: &str) -> Option<Answer> {
    let m: Value = serde_json::from_slice(datagram).ok()?;
    if m["method"] != method {
        return None;
    }
    match m.get("result") {
        Some(result) => Some(Ok(result.clone())),
        None => m["error"]["code"].as_i64().map(Err),
    }
}

/// Asks once, from a port of its own: a late answer to an earlier question can't pass
/// for this one's. `None`: no answer.
fn ask_once(
    to: SocketAddr,
    method: &str,
    params: &[(&str, Value)],
    wait: Duration,
) -> Result<Option<Answer>, String> {
    let m = message(method, params).ok_or_else(|| format!("{method} isn't one Candela sends"))?;
    let any: IpAddr = if to.is_ipv4() {
        Ipv4Addr::UNSPECIFIED.into()
    } else {
        Ipv6Addr::UNSPECIFIED.into()
    };
    let socket = UdpSocket::bind((any, 0))
        .and_then(|s| s.connect(to).map(|()| s))
        .map_err(|e| e.to_string())?;
    // Nobody there may come back as "refused": whether the lamp is, its answers tell.
    let _ = socket.send(m.as_bytes());
    let until = Instant::now() + wait;
    let mut buf = [0u8; 4096];
    while let Some(left) = until.checked_duration_since(Instant::now()) {
        let _ = socket.set_read_timeout(Some(left.max(Duration::from_millis(1))));
        match socket.recv(&mut buf) {
            Ok(n) => {
                if let Some(answer) = parse(&buf[..n], method) {
                    return Ok(Some(answer));
                }
            }
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            // "Refused" comes back at once: don't spin until the time is over.
            Err(_) => std::thread::sleep(Duration::from_millis(5)),
        }
    }
    Ok(None)
}

/// Asks a question until it is answered, three times at most. `None`: it wasn't.
fn ask(to: SocketAddr, method: &str, tries: &Tries) -> Result<Option<Value>, String> {
    for wait in tries {
        match ask_once(to, method, &[], *wait)? {
            Some(Ok(result)) => return Ok(Some(result)),
            Some(Err(code)) => return Err(format!("it refuses {method} (error {code})")),
            None => {}
        }
    }
    Ok(None)
}

/// The lamp's own id (section 7).
fn mac_of(result: &Value) -> Option<String> {
    let mac = id_part(result["mac"].as_str()?);
    (!mac.is_empty()).then_some(mac)
}

/// What a lamp is.
#[derive(Clone, Debug, PartialEq)]
struct Who {
    mac: String,
    module: String,
    firmware: Option<String>,
}

impl Who {
    /// Reads the answer to `getSystemConfig`.
    fn parse(result: &Value) -> Option<Self> {
        let text = |key: &str| -> String {
            let text = result[key].as_str().unwrap_or_default();
            text.trim().chars().take(64).collect()
        };
        Some(Self {
            mac: mac_of(result)?,
            module: text("moduleName"),
            firmware: Some(text("fwVersion")).filter(|f| !f.is_empty()),
        })
    }

    fn id(&self) -> String {
        format!("wiz:{}", self.mac)
    }
}

/// Whether a lamp of this module name has colours (section 2), or why Candela leaves it
/// alone.
fn check_module(module: &str) -> Result<(), String> {
    let name = module.to_ascii_uppercase();
    let kind = name.split('_').nth(1).unwrap_or_default();
    // Neither the mains nor a motor, whatever else the name says.
    if name.contains("SOCKET") {
        Err("a WiZ socket, not a lamp".into())
    } else if name.contains("FAN") {
        Err("a WiZ fan, which Candela leaves alone".into())
    } else if kind.contains("RGB") {
        Ok(())
    } else if ["TW", "DW", "DIM"].iter().any(|white| kind.contains(white)) {
        Err("a WiZ lamp without colours".into())
    } else if module.is_empty() {
        Err("a WiZ device that doesn't say what it is".into())
    } else {
        Err(format!("a WiZ device Candela doesn't know ({module})"))
    }
}

/// Lamps have no names of their own here: the end of the id tells two apart.
fn name_of(mac: &str) -> String {
    let end: Vec<char> = mac.chars().rev().take(4).collect();
    format!("WiZ lamp {}", end.iter().rev().collect::<String>())
}

/// What the lamp is to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Show {
    Off,
    /// Red, green, blue, cool white and warm white.
    Colour([u8; 5]),
    /// One of its scenes, and the brightness in percent.
    Scene(u8, u8),
}

impl Show {
    /// The part the three colours have in common goes to the white LEDs, which are much
    /// brighter (section 9). Which of them, and how much, is a matter of taste: all of
    /// it to the cool ones, the nearest to a screen's white. No lamp gets three colours
    /// and a white at once that way, which not every one can show.
    fn of(c: Rgb) -> Self {
        if c == Rgb::BLACK {
            return Show::Off;
        }
        let white = c.r.min(c.g).min(c.b);
        Show::Colour([c.r - white, c.g - white, c.b - white, white, 0])
    }

    fn params(self) -> Vec<(&'static str, Value)> {
        match self {
            Show::Off => vec![("state", false.into())],
            Show::Colour([r, g, b, c, w]) => vec![
                ("state", true.into()),
                ("r", r.into()),
                ("g", g.into()),
                ("b", b.into()),
                ("c", c.into()),
                ("w", w.into()),
                ("dimming", 100.into()),
            ],
            Show::Scene(id, percent) => vec![
                ("state", true.into()),
                ("sceneId", id.into()),
                ("dimming", percent.into()),
            ],
        }
    }
}

/// What a lamp says it shows. A scene's speed isn't Candela's to choose, so whoever
/// changes it hasn't taken the lamp.
#[derive(Clone, Debug, PartialEq, Eq)]
struct State {
    on: bool,
    /// 0 for a colour or a white.
    scene: u64,
    percent: u64,
    /// As in [`Show::Colour`].
    colour: [u64; 5],
    kelvin: u64,
}

impl State {
    /// Reads the answer to `getPilot`.
    fn parse(result: &Value) -> Option<Self> {
        let number = |key: &str| result[key].as_u64().unwrap_or(0);
        let scene = number("sceneId");
        // A scene's colours change all the time, should a lamp tell them.
        let still = |key: &str| if scene == 0 { number(key) } else { 0 };
        Some(Self {
            on: result["state"].as_bool()?,
            scene,
            percent: number("dimming"),
            colour: ["r", "g", "b", "c", "w"].map(still),
            kelvin: still("temp"),
        })
    }

    /// Whether that is `show`, but for rounding.
    fn shows(&self, show: Show) -> bool {
        let near = |a: u64, b: u8, by: u64| a.abs_diff(b.into()) <= by;
        match show {
            Show::Off => !self.on,
            Show::Colour(colour) => {
                let mut pairs = self.colour.iter().zip(colour);
                self.could_be(show)
                    && self.kelvin == 0
                    && near(self.percent, 100, 1)
                    && pairs.all(|(a, b)| near(*a, b, 3))
            }
            Show::Scene(_, percent) => self.could_be(show) && near(self.percent, percent, 1),
        }
    }

    /// Whether `show` may have led to that, however the lamp rounds and tells it.
    fn could_be(&self, show: Show) -> bool {
        match show {
            Show::Off => !self.on,
            Show::Colour(_) => self.on && self.scene == 0,
            Show::Scene(id, _) => self.on && self.scene == u64::from(id),
        }
    }
}

/// Asks the lamp at `host` what it is.
pub fn read(host: &str, port: u16) -> Result<NetLight, String> {
    read_with(host, port, &TRIES)
}

fn read_with(host: &str, port: u16, tries: &Tries) -> Result<NetLight, String> {
    let at = |e: String| format!("the WiZ lamp at {host:?}: {e}");
    let result = ask(resolve(host, port)?, "getSystemConfig", tries)
        .map_err(at)?
        .ok_or_else(|| {
            format!(
                "no WiZ lamp answers at {host:?}; if it is on, turn on \"Allow local communication\" in the WiZ app"
            )
        })?;
    let who = Who::parse(&result).ok_or_else(|| at(ODD.into()))?;
    check_module(&who.module).map_err(|why| at(format!("it is {why}")))?;
    Ok(NetLight {
        id: who.id(),
        kind: NetKind::Wiz,
        host: host.trim().to_string(),
        port: (port != PORT).then_some(port),
        name: name_of(&who.mac),
        model: who.module,
        firmware: who.firmware,
        token: None,
        layout: Layout {
            leds: 1,
            ..Default::default()
        },
        hue: None,
    })
}

/// Searches the network for WiZ lamps for `wait`.
pub(crate) fn discover(wait: Duration, from: &[Ipv4Addr]) -> Search {
    search(&[(Ipv4Addr::BROADCAST, PORT).into()], wait, from)
}

fn search(targets: &[SocketAddr], wait: Duration, from: &[Ipv4Addr]) -> Search {
    let mut out = Search::default();
    let socket = match crate::senders::Senders::bind(from) {
        Ok(s) => s,
        Err(e) => {
            out.notes
                .push(format!("Candela can't search for WiZ lamps: {e}"));
            return out;
        }
    };
    socket.set_broadcast(true);
    socket.set_read_timeout(Duration::from_millis(50));
    // Where each one is, and what it is once it has said so.
    let mut seen: BTreeMap<String, (IpAddr, Option<Who>)> = BTreeMap::new();
    let started = Instant::now();
    let mut rounds = 0;
    let mut buf = [0u8; 4096];
    while started.elapsed() < wait {
        if started.elapsed() >= SEARCH_EVERY * rounds {
            rounds += 1;
            for t in targets {
                socket.send_to(SEARCH.as_bytes(), *t);
            }
        }
        let Ok((n, from)) = socket.recv_from(&mut buf) else {
            continue;
        };
        if let Some(Ok(result)) = parse(&buf[..n], "registration") {
            let Some(mac) = mac_of(&result) else { continue };
            if seen.len() >= crate::MAX_FOUND && !seen.contains_key(&mac) {
                continue;
            }
            let (_, who) = seen.entry(mac).or_insert((from.ip(), None));
            if who.is_none()
                && let Some(m) = message("getSystemConfig", &[])
            {
                socket.reply(m.as_bytes(), from);
            }
        } else if let Some(Ok(result)) = parse(&buf[..n], "getSystemConfig")
            && let Some(who) = Who::parse(&result)
            && let Some((at, known)) = seen.get_mut(&who.mac)
            && *at == from.ip()
        {
            *known = Some(who);
        }
    }
    for (mac, (at, who)) in seen {
        // One that didn't say what it is in time is asked again when it is added.
        if let Some(why) = who.as_ref().and_then(|w| check_module(&w.module).err()) {
            out.notes.push(format!("{at:?} is {why}."));
            continue;
        }
        out.found.push(Found {
            kind: NetKind::Wiz,
            host: at.to_string(),
            port: None,
            name: name_of(&mac),
            model: who.map(|w| w.module).unwrap_or_default(),
            id: Some(format!("wiz:{mac}")),
        });
    }
    out
}

/// A WiZ lamp.
pub struct Wiz {
    light: NetLight,
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    tries: Tries,
    refind: Refind,
    /// Where it is, while it runs.
    to: Option<SocketAddr>,
    /// What Candela left on it.
    set: Option<Show>,
    /// What it said it shows, since then.
    said: Option<State>,
    /// Why nothing more is sent until the user takes it back.
    left_alone: Option<&'static str>,
    /// It didn't answer any more, so Candela didn't let go of it.
    lost: bool,
}

impl Wiz {
    /// Opens the lamp as the settings have it: it is asked nothing until it starts.
    pub fn open(light: &NetLight) -> Self {
        Self {
            info: DeviceInfo {
                id: light.id.clone(),
                name: if light.name.is_empty() {
                    "WiZ lamp".into()
                } else {
                    light.name.clone()
                },
                vendor: "WiZ".into(),
                kind: DeviceKind::Other,
                driver: "wiz".into(),
                location: match light.port {
                    Some(p) => format!("{}:{p}", light.host),
                    None => light.host.clone(),
                },
                serial: light.id.strip_prefix("wiz:").map(str::to_string),
                firmware: light.firmware.clone(),
                product: None,
            },
            zones: vec![ZoneInfo::new("Light", 1, ZoneLayout::Single)],
            tries: TRIES,
            refind: Refind::new(),
            to: None,
            set: None,
            said: None,
            left_alone: None,
            lost: false,
            light: light.clone(),
        }
    }

    fn state(&self, to: SocketAddr) -> Result<State, String> {
        let result = ask(to, "getPilot", &self.tries)?.ok_or(SILENT)?;
        if mac_of(&result).is_some_and(|mac| format!("wiz:{mac}") != self.light.id) {
            return Err("another lamp answers at its address".into());
        }
        State::parse(&result).ok_or_else(|| ODD.into())
    }

    /// Ends the session: the service starts the lamp again, with growing pauses.
    fn gone(&mut self, why: &str) -> DeviceError {
        tracing::info!("{:?}: {why}", self.info.name);
        self.lost = true;
        DeviceError::Disconnected
    }

    /// Asks the lamp what it shows. If that isn't what Candela left there, somebody else
    /// has it now.
    fn look(&mut self, to: SocketAddr) -> DeviceResult<State> {
        let now = self.state(to).map_err(|why| self.gone(&why))?;
        let ours = match (self.set, &self.said) {
            (None, _) => true,
            (Some(_), Some(said)) => *said == now,
            (Some(set), None) => now.could_be(set),
        };
        if !ours {
            // Taken back, it gets Candela's lighting even if that hasn't changed.
            self.set = None;
            self.left_alone = Some(TAKEN);
        }
        self.said = Some(now.clone());
        Ok(now)
    }

    fn show(&mut self, show: Show) -> DeviceResult<()> {
        let Some(to) = self.to else { return Ok(()) };
        if self.left_alone.is_some() || self.set == Some(show) {
            return Ok(());
        }
        let before = self.look(to)?;
        if self.left_alone.is_some() {
            return Ok(());
        }
        if !before.shows(show) {
            // What it shows from here on isn't known until it is asked again.
            (self.set, self.said) = (None, None);
            if !self.change(to, show, &before)? {
                self.left_alone = Some(SIGNED);
                return Ok(());
            }
        }
        self.set = Some(show);
        Ok(())
    }

    /// Sends a change until the lamp has taken it; false: it refuses it.
    fn change(&mut self, to: SocketAddr, show: Show, before: &State) -> DeviceResult<bool> {
        for wait in self.tries {
            let answer = ask_once(to, "setPilot", &show.params(), wait);
            match answer.map_err(|why| self.gone(&why))? {
                Some(Ok(result)) if result["success"] == true => return Ok(true),
                Some(Err(code)) => {
                    tracing::info!("{:?}: it refuses a change (error {code})", self.info.name);
                    return Ok(false);
                }
                _ => {}
            }
            // The change may have arrived and be stored already, and only its answer got
            // lost.
            let now = self.state(to).map_err(|why| self.gone(&why))?;
            if now != *before || now.shows(show) {
                return Ok(true);
            }
        }
        Err(self.gone("it doesn't take a change"))
    }
}

impl Device for Wiz {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        // The service comes round twice in the time given here.
        Capabilities::still(EVERY)
            .with_keepalive(LOOK_EVERY * 2)
            .with_note("Experimental: not yet tried on a real lamp.")
            .with_note("Still colours or an effect of its own: it may store every change.")
    }

    fn own_effects(&self) -> Vec<OwnEffect> {
        SCENES
            .iter()
            .map(|(name, _, kind)| OwnEffect::new(*name, *kind, 0))
            .collect()
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.to = None;
        self.refind.starting(&mut self.light);
        let name = self.info.name.clone();
        let failed = |e: String| DeviceError::Io(format!("{name:?}: {e}"));
        let to = resolve(&self.light.host, self.light.port()).map_err(DeviceError::Io)?;
        let who = ask(to, "getSystemConfig", &self.tries)
            .and_then(|result| Who::parse(&result.ok_or(SILENT)?).ok_or_else(|| ODD.into()))
            .map_err(failed)?;
        if who.id() != self.light.id {
            return Err(DeviceError::Protocol(format!(
                "another WiZ lamp ({:?}) answers at {:?} now",
                who.mac, self.light.host
            )));
        }
        check_module(&who.module)
            .map_err(|why| DeviceError::Protocol(format!("{name:?}: it is {why}")))?;
        let now = self.state(to).map_err(failed)?;
        // Unchanged since Candela asked last, it still shows what Candela set, and a lost
        // one is still somebody else's.
        if self.said.as_ref() != Some(&now) {
            (self.set, self.left_alone) = (None, None);
        }
        self.said = Some(now);
        (self.to, self.lost) = (Some(to), false);
        self.refind.started();
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        self.show(Show::of(colors.first().copied().unwrap_or(Rgb::BLACK)))
    }

    fn play_own(&mut self, play: &OwnPlay) -> DeviceResult<()> {
        let mut scenes = self.own_effects().into_iter().zip(SCENES);
        let Some((_, (_, scene, _))) = scenes.find(|(effect, _)| effect.id == play.id) else {
            return Err(DeviceError::Unsupported(format!("no effect {}", play.id)));
        };
        let percent = (play.brightness * 100.0).round();
        let percent = percent.clamp(DIMMEST.into(), 100.0) as u8;
        self.show(Show::Scene(scene, percent))
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        // Nothing else tells that it is gone, or somebody else's, while the lighting
        // stands still.
        self.to.map_or(Ok(()), |to| self.look(to).map(|_| ()))
    }

    fn warning(&self) -> Option<String> {
        self.left_alone.map(str::to_string)
    }

    fn stop(&mut self) -> DeviceResult<()> {
        // It keeps what it shows: bringing back what it showed before would be one more
        // change in its memory.
        self.to = None;
        if !self.lost {
            self.left_alone = None;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use candela_core::SleepShow;
    use serde_json::{Map, json};
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, MutexGuard};

    const RED: Rgb = Rgb::new(255, 0, 0);
    const BLUE: Rgb = Rgb::new(0, 0, 255);
    const MAC: &str = "a8bb50112233";
    const NOTHING: [Value; 0] = [];
    const FAST: Tries = [
        Duration::from_millis(150),
        Duration::from_millis(300),
        Duration::from_millis(750),
    ];

    fn change(show: Show) -> String {
        message("setPilot", &show.params()).unwrap()
    }

    #[test]
    fn messages_are_the_golden_packets_byte_for_byte() {
        assert_eq!(
            SEARCH,
            "{\"params\":{\"register\":false,\"id\":\"1\",\"phoneIp\":\"192.0.2.1\",\"phoneMac\":\"020000000001\"},\"method\":\"registration\"}"
        );
        assert_eq!(
            message("getSystemConfig", &[]).unwrap(),
            "{\"method\":\"getSystemConfig\",\"params\":{}}"
        );
        assert_eq!(
            message("getPilot", &[]).unwrap(),
            "{\"method\":\"getPilot\",\"params\":{}}"
        );
        assert_eq!(
            change(Show::of(RED)),
            "{\"method\":\"setPilot\",\"params\":{\"state\":true,\"r\":255,\"g\":0,\"b\":0,\"c\":0,\"w\":0,\"dimming\":100}}"
        );
        assert_eq!(
            change(Show::of(Rgb::BLACK)),
            "{\"method\":\"setPilot\",\"params\":{\"state\":false}}"
        );
        assert_eq!(
            change(Show::Scene(5, 80)),
            "{\"method\":\"setPilot\",\"params\":{\"state\":true,\"sceneId\":5,\"dimming\":80}}"
        );
    }

    #[test]
    fn answers_are_read_as_the_golden_packets_have_them() {
        let read = |text: &str, method| parse(text.as_bytes(), method);
        let found = "{\"method\":\"registration\",\"env\":\"pro\",\"result\":{\"mac\":\"a8bb50112233\",\"success\":true}}";
        let found = read(found, "registration").unwrap().unwrap();
        assert_eq!(mac_of(&found).as_deref(), Some(MAC));
        let who = "{\"method\":\"getSystemConfig\",\"env\":\"pro\",\"result\":{\"mac\":\"a8bb50112233\",\"moduleName\":\"ESP01_SHRGB_03\",\"fwVersion\":\"1.25.0\"}}";
        let who = Who::parse(&read(who, "getSystemConfig").unwrap().unwrap()).unwrap();
        assert_eq!(
            (who.id().as_str(), who.module.as_str()),
            ("wiz:a8bb50112233", "ESP01_SHRGB_03")
        );
        assert_eq!(who.firmware.as_deref(), Some("1.25.0"));
        let done = "{\"method\":\"setPilot\",\"env\":\"pro\",\"result\":{\"success\":true}}";
        assert_eq!(read(done, "setPilot"), Some(Ok(json!({"success": true}))));
        let runs = "{\"method\":\"getPilot\",\"env\":\"pro\",\"result\":{\"mac\":\"a8bb50112233\",\"dimming\":80,\"sceneId\":5,\"speed\":150,\"state\":true}}";
        let runs = State::parse(&read(runs, "getPilot").unwrap().unwrap()).unwrap();
        assert!(runs.shows(Show::Scene(5, 80)));
        assert!(!runs.shows(Show::Scene(5, 60)) && !runs.shows(Show::Scene(4, 80)));
        assert!(runs.on);
        let unknown = "{\"error\":{\"code\":-32601,\"message\":\"…\"},\"method\":\"getModelConfig\",\"env\":\"pro\"}";
        assert_eq!(read(unknown, "getModelConfig"), Some(Err(-32601)));
        // The answer to another question, and what isn't an answer.
        assert_eq!(read(done, "getPilot"), None);
        for junk in ["", "[]", "7", "{", "{\"method\":\"getPilot\"}"] {
            assert_eq!(read(junk, "getPilot"), None, "{junk}");
        }
    }

    #[test]
    fn nothing_but_section_6_can_be_made() {
        let on = || ("state", json!(true));
        let all: Vec<Vec<(&str, Value)>> = vec![
            vec![],
            vec![on()],
            vec![("state", json!(false))],
            vec![("register", json!(true))],
            vec![on(), ("sceneId", json!(5)), ("dimming", json!(80))],
        ];
        // The forbidden names of section 11, and the questions Candela has no use for.
        for name in [
            "setSystemConfig",
            "setUserConfig",
            "setModelConfig",
            "setDevInfo",
            "setWifiConfig",
            "setSchd",
            "setSchdPset",
            "setFavs",
            "reboot",
            "reset",
            "registration",
            "setState",
            "pulse",
            "getModelConfig",
            "getUserConfig",
            "",
        ] {
            for params in &all {
                assert_eq!(message(name, params), None, "{name} {params:?}");
            }
        }
        // Of the scenes only the two, at a brightness a lamp takes.
        for id in 0..=1000 {
            for percent in [0, 9, 10, 100, 101] {
                let params = [on(), ("sceneId", json!(id)), ("dimming", json!(percent))];
                let made = message("setPilot", &params).is_some();
                assert_eq!(
                    made,
                    [4, 5].contains(&id) && [10, 100].contains(&percent),
                    "{id} at {percent}"
                );
            }
        }
        let colour = |[r, g, b, c, w]: [i32; 5], percent: i32| {
            vec![
                on(),
                ("r", json!(r)),
                ("g", json!(g)),
                ("b", json!(b)),
                ("c", json!(c)),
                ("w", json!(w)),
                ("dimming", json!(percent)),
            ]
        };
        assert!(message("setPilot", &colour([0, 0, 1, 0, 0], 100)).is_some());
        let mut other_order = colour([1, 0, 0, 0, 0], 100);
        other_order.swap(1, 2);
        for params in [
            vec![],
            vec![on()],
            // A second change of the lamp's memory, so the speed stays as it is.
            vec![("speed", json!(150))],
            vec![on(), ("speed", json!(150))],
            vec![on(), ("temp", json!(2700)), ("dimming", json!(80))],
            vec![on(), ("sceneId", json!(5))],
            colour([0; 5], 100),
            colour([256, 0, 0, 0, 0], 100),
            colour([-1, 0, 0, 0, 0], 100),
            colour([255, 0, 0, 0, 0], 50),
            other_order,
        ] {
            assert_eq!(message("setPilot", &params), None, "{params:?}");
        }
        assert_eq!(message("getPilot", &[on()]), None);
        // Every datagram is made by it or is the search: nothing else in this file sends.
        let source = include_str!("wiz.rs");
        let code = &source[..source.find("#[cfg(test)]").unwrap()];
        let count = |text: &str| code.matches(text).count();
        assert_eq!(count("socket.send"), 2);
        assert_eq!(count(".send(") + count(".send_to(") + count(".reply("), 3);
        assert_eq!(count("socket.send(m.as_bytes())"), 1);
        assert_eq!(count("socket.reply(m.as_bytes(), from)"), 1);
        assert_eq!(count("socket.send_to(SEARCH.as_bytes(), *t)"), 1);
    }

    #[test]
    fn a_lamp_is_told_by_its_module_name() {
        for name in [
            "ESP01_SHRGB_03",
            "ESP01_SHRGB1C_31",
            "ESP03_SHRGB3_01ABI",
            "ESP20_SHRGB_01ABI",
            "ESP20_SHRGBC_01",
            "ESP20_DHRGB_01B",
            "ESP25_SHORGB_01",
            "ESP27_MHORGB_01",
        ] {
            assert_eq!(check_module(name), Ok(()), "{name}");
        }
        for (name, why) in [
            ("ESP01_SHTW_01", "without colours"),
            ("ESP01_SHDW_01", "without colours"),
            ("ESP01_DIM_01", "without colours"),
            ("ESP10_SOCKET_06", "socket"),
            ("ESP10_RGBSOCKET_06", "socket"),
            ("ESP03_FAN_31", "fan"),
            ("ESP03_FANRGB_31", "fan"),
            ("ESP01_SOMETHING_01", "doesn't know (ESP01_SOMETHING_01)"),
            // Only the part between the underscores counts for a colour.
            ("RGB", "doesn't know"),
            ("RGB_X_RGB", "doesn't know"),
            ("", "doesn't say"),
        ] {
            let said = check_module(name).unwrap_err();
            assert!(said.contains(why), "{name}: {said}");
        }
    }

    #[test]
    fn what_the_colours_have_in_common_goes_to_the_white_leds() {
        assert_eq!(Show::of(Rgb::WHITE), Show::Colour([0, 0, 0, 255, 0]));
        assert_eq!(
            Show::of(Rgb::new(200, 120, 20)),
            Show::Colour([180, 100, 0, 20, 0])
        );
        for r in (0..=255u8).step_by(15) {
            for g in (0..=255u8).step_by(15) {
                for b in (0..=255u8).step_by(15) {
                    let show = Show::of(Rgb::new(r, g, b));
                    assert!(message("setPilot", &show.params()).is_some());
                    let Show::Colour([red, green, blue, cool, warm]) = show else {
                        assert_eq!([r, g, b], [0; 3]);
                        continue;
                    };
                    // Not three colours and a white: not every lamp can show that.
                    assert!([red, green, blue].contains(&0) && warm == 0);
                    assert_eq!([red + cool, green + cool, blue + cool], [r, g, b]);
                }
            }
        }
    }

    /// What becomes of a request and its answer on their way.
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Way {
        Fine,
        RequestLost,
        AnswerLost,
    }

    /// A lamp on 127.0.0.1 that keeps what it is told.
    struct Lamp {
        at: SocketAddr,
        told: Arc<Mutex<Told>>,
        stop: Arc<AtomicBool>,
    }

    struct Told {
        mac: String,
        module: String,
        /// What it shows, as it says it.
        shows: Map<String, Value>,
        /// What becomes of the next requests, one after the other.
        ways: VecDeque<Way>,
        silent: bool,
        /// The error it answers a change with.
        refuses: Option<i64>,
        /// It keeps colours in steps of this many.
        step: u64,
        log: Vec<(String, Value, Way)>,
    }

    impl Drop for Lamp {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
        }
    }

    impl Lamp {
        /// One that shows its own warm white.
        fn new() -> Self {
            Self::at("127.0.0.1:0", MAC, "ESP01_SHRGB_03")
        }

        fn at(at: &str, mac: &str, module: &str) -> Self {
            let socket = UdpSocket::bind(at).unwrap();
            socket
                .set_read_timeout(Some(Duration::from_millis(50)))
                .unwrap();
            let at = socket.local_addr().unwrap();
            let shows = json!({"state": true, "sceneId": 0, "temp": 2700, "dimming": 80});
            let told = Arc::new(Mutex::new(Told {
                mac: mac.into(),
                module: module.into(),
                shows: shows.as_object().unwrap().clone(),
                ways: VecDeque::new(),
                silent: false,
                refuses: None,
                step: 1,
                log: Vec::new(),
            }));
            let stop = Arc::new(AtomicBool::new(false));
            let (keeps, ends) = (Arc::clone(&told), Arc::clone(&stop));
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                while !ends.load(Ordering::SeqCst) {
                    let Ok((n, from)) = socket.recv_from(&mut buf) else {
                        continue;
                    };
                    let mut told = keeps.lock().unwrap();
                    if let Some(answer) = told.hear(&buf[..n]) {
                        let _ = socket.send_to(answer.to_string().as_bytes(), from);
                    }
                }
            });
            Self { at, told, stop }
        }

        fn told(&self) -> MutexGuard<'_, Told> {
            self.told.lock().unwrap()
        }

        /// The changes that arrived since the last look.
        fn changes(&self) -> Vec<Value> {
            let log = std::mem::take(&mut self.told().log);
            log.into_iter()
                .filter(|(method, _, way)| method == "setPilot" && *way != Way::RequestLost)
                .map(|(_, params, _)| params)
                .collect()
        }

        /// Somebody else sets something.
        fn set(&self, shows: Value) {
            self.told().shows = shows.as_object().unwrap().clone();
        }

        fn device(&self) -> Wiz {
            let light = read_with("127.0.0.1", self.at.port(), &FAST).unwrap();
            assert!(light.check().is_ok(), "{light:?}");
            let mut dev = Wiz::open(&light);
            dev.tries = FAST;
            self.told().log.clear();
            dev
        }

        /// Its device, started.
        fn started(&self) -> Wiz {
            let mut dev = self.device();
            dev.start().unwrap();
            assert_eq!(self.changes(), NOTHING, "nothing at the start");
            dev
        }
    }

    impl Told {
        fn hear(&mut self, datagram: &[u8]) -> Option<Value> {
            let m: Value = serde_json::from_slice(datagram).unwrap();
            let method = m["method"].as_str().unwrap().to_string();
            let way = match self.silent {
                true => Way::RequestLost,
                false => self.ways.pop_front().unwrap_or(Way::Fine),
            };
            self.log.push((method.clone(), m["params"].clone(), way));
            if way == Way::RequestLost {
                return None;
            }
            let answer = match method.as_str() {
                "registration" => json!({"mac": self.mac, "success": true}),
                "getSystemConfig" => {
                    json!({"mac": self.mac, "moduleName": self.module, "fwVersion": "1.25.0"})
                }
                "getPilot" => {
                    let mut all = self.shows.clone();
                    all.insert("mac".into(), self.mac.clone().into());
                    // The signal goes up and down.
                    all.insert("rssi".into(), (-50 - self.log.len() as i64 % 9).into());
                    all.into()
                }
                _ => match self.refuses {
                    None => self.take(&m["params"]),
                    Some(code) => {
                        return Some(
                            json!({"method": method, "env": "pro", "error": {"code": code, "message": "no"}}),
                        );
                    }
                },
            };
            let answer = json!({"method": method, "env": "pro", "result": answer});
            (way == Way::Fine).then_some(answer)
        }

        fn take(&mut self, params: &Value) -> Value {
            let mut new = params.as_object().unwrap().clone();
            if params["state"] == false {
                self.shows.insert("state".into(), false.into());
                return json!({"success": true});
            }
            if params.get("sceneId").is_some() {
                new.insert("speed".into(), 100.into());
            } else {
                new.insert("sceneId".into(), 0.into());
                for channel in ["r", "g", "b", "c", "w"] {
                    let kept = params[channel].as_u64().unwrap() / self.step * self.step;
                    new.insert(channel.into(), kept.into());
                }
            }
            self.shows = new;
            json!({"success": true})
        }
    }

    fn colour([r, g, b, c]: [u8; 4]) -> Value {
        json!({"state": true, "r": r, "g": g, "b": b, "c": c, "w": 0, "dimming": 100})
    }

    fn scene(id: u8, percent: u8) -> Value {
        json!({"state": true, "sceneId": id, "dimming": percent})
    }

    fn off() -> Value {
        json!({"state": false})
    }

    fn play(id: &str, round: f32, brightness: f32) -> OwnPlay {
        OwnPlay {
            id: id.into(),
            colours: Vec::new(),
            round,
            reverse: false,
            brightness,
        }
    }

    #[test]
    fn it_only_takes_lighting_that_stands_still() {
        let lamp = Lamp::new();
        let dev = lamp.device();
        assert_eq!(dev.capabilities().output.still(), Some(EVERY));
        assert_eq!(
            (dev.info().id.as_str(), dev.total_leds()),
            ("wiz:a8bb50112233", 1)
        );
        assert_eq!(dev.info().name, "WiZ lamp 2233");
        assert_eq!(dev.info().firmware.as_deref(), Some("1.25.0"));
        // Its two scenes, in colours of their own.
        let own: Vec<_> = dev
            .own_effects()
            .into_iter()
            .map(|e| (e.id, e.kind, e.colours))
            .collect();
        assert_eq!(
            own,
            [
                ("fireplace".to_string(), OwnKind::Fire, 0),
                ("party".to_string(), OwnKind::Cycle, 0)
            ]
        );
        assert!(crate::open(&dev.light).unwrap().capabilities().output.lit());
    }

    #[test]
    fn each_change_goes_out_once_and_what_it_shows_already_never() {
        let lamp = Lamp::new();
        lamp.set(json!({"state": true, "sceneId": 0, "r": 255, "g": 0, "b": 0, "c": 0, "w": 0, "dimming": 100}));
        let mut dev = lamp.started();
        dev.write_frame(&[RED]).unwrap();
        assert_eq!(lamp.changes(), NOTHING, "it was red");
        for frame in [BLUE, BLUE, Rgb::BLACK, Rgb::BLACK, Rgb::WHITE, RED] {
            dev.write_frame(&[frame]).unwrap();
            dev.keepalive().unwrap();
        }
        let changes = [
            colour([0, 0, 255, 0]),
            off(),
            colour([0, 0, 0, 255]),
            colour([255, 0, 0, 0]),
        ];
        assert_eq!(lamp.changes(), changes);
        dev.stop().unwrap();
        // Taken over again, and by a service that started afresh.
        dev.start().unwrap();
        dev.write_frame(&[RED]).unwrap();
        let mut dev = lamp.started();
        dev.write_frame(&[RED]).unwrap();
        dev.stop().unwrap();
        dev.write_frame(&[BLUE]).unwrap();
        assert_eq!(lamp.changes(), NOTHING, "nothing at start or stop");
        assert_eq!(dev.warning(), None);
    }

    #[test]
    fn a_lamp_that_is_off_stays_off_until_there_is_light_for_it() {
        let lamp = Lamp::new();
        lamp.set(json!({"state": false, "sceneId": 0, "temp": 2700, "dimming": 80}));
        let mut dev = lamp.started();
        dev.write_frame(&[Rgb::BLACK]).unwrap();
        dev.keepalive().unwrap();
        assert_eq!(lamp.changes(), NOTHING);
        dev.play_own(&play("party", 4.0, 1.0)).unwrap();
        dev.write_frame(&[Rgb::BLACK]).unwrap();
        dev.write_frame(&[Rgb::new(1, 0, 0)]).unwrap();
        assert_eq!(lamp.changes(), [scene(4, 100), off(), colour([1, 0, 0, 0])]);
    }

    #[test]
    fn its_scenes_play_from_a_colour_from_each_other_and_back() {
        let lamp = Lamp::new();
        let mut dev = lamp.started();
        dev.write_frame(&[RED]).unwrap();
        for show in [
            play("fireplace", 2.5, 0.8),
            // The same again, and what makes no difference on it.
            play("fireplace", 2.5, 0.8),
            play("fireplace", 9.0, 0.802),
            play("party", 4.0, 0.8),
            // Darker than it can be.
            play("party", 4.0, 0.03),
            play("party", 4.0, 0.05),
            play("fireplace", 4.0, 1.0),
        ] {
            dev.play_own(&show).unwrap();
            dev.keepalive().unwrap();
        }
        dev.write_frame(&[RED]).unwrap();
        let red = colour([255, 0, 0, 0]);
        let changes = [
            red.clone(),
            scene(5, 80),
            scene(4, 80),
            scene(4, 10),
            scene(5, 100),
            red.clone(),
        ];
        assert_eq!(lamp.changes(), changes);
        for _ in 0..2 {
            dev.play_own(&play("party", 4.0, 0.8)).unwrap();
        }
        for _ in 0..2 {
            dev.write_frame(&[RED]).unwrap();
        }
        assert_eq!(lamp.changes(), [scene(4, 80), red]);
        // Started again while a scene runs.
        dev.play_own(&play("party", 4.0, 0.5)).unwrap();
        dev.stop().unwrap();
        dev.start().unwrap();
        dev.play_own(&play("party", 4.0, 0.5)).unwrap();
        assert_eq!(lamp.changes(), [scene(4, 50)]);
        assert!(dev.play_own(&play("pulse", 4.0, 1.0)).is_err());
        assert_eq!(dev.warning(), None);
    }

    #[test]
    fn a_lost_message_is_made_up_for_without_a_second_change() {
        use Way::{AnswerLost, Fine, RequestLost};
        let lamp = Lamp::new();
        let mut dev = lamp.started();
        type Does = fn(&mut Wiz) -> DeviceResult<()>;
        let shows: [(Does, Value); 3] = [
            (|dev| dev.write_frame(&[RED]), colour([255, 0, 0, 0])),
            (
                |dev| dev.play_own(&play("fireplace", 2.5, 0.8)),
                scene(5, 80),
            ),
            (|dev| dev.write_frame(&[Rgb::BLACK]), off()),
        ];
        // First comes the question what it shows, then the change, then that question
        // again.
        for ways in [
            vec![RequestLost, AnswerLost],
            vec![Fine, AnswerLost],
            vec![Fine, RequestLost],
            vec![Fine, RequestLost, AnswerLost, Fine, AnswerLost, RequestLost],
            vec![Fine, RequestLost, Fine, RequestLost],
        ] {
            for (show, change) in &shows {
                lamp.told().ways = ways.clone().into();
                show(&mut dev).unwrap();
                assert_eq!(lamp.changes(), std::slice::from_ref(change), "{ways:?}");
            }
        }
        // The answer to every try is lost, or it takes none.
        lamp.told().ways = [Fine, RequestLost, Fine, RequestLost, Fine, RequestLost].into();
        assert!(matches!(
            dev.write_frame(&[RED]),
            Err(DeviceError::Disconnected)
        ));
        assert_eq!(lamp.changes(), NOTHING);
    }

    #[test]
    fn a_whole_session_with_lost_messages_has_one_change_for_each() {
        let lamp = Lamp::new();
        let mut dev = lamp.started();
        // Three in ten messages get lost, either way.
        let mut n = 7u32;
        lamp.told().ways = (0..5000)
            .map(|_| {
                n = n.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                match (n >> 16) % 10 {
                    0 | 1 => Way::RequestLost,
                    2 => Way::AnswerLost,
                    _ => Way::Fine,
                }
            })
            .collect();
        let mut expected = Vec::new();
        for i in 0..40u8 {
            let show = match i % 4 {
                0 => Show::of(Rgb::new(255, i * 5, 0)),
                1 => Show::Scene(4 + i / 4 % 2, 50 + i),
                2 => Show::of(Rgb::new(0, 100, i * 5)),
                _ => Show::Off,
            };
            // As the service does it: a lamp that seems gone is started again.
            while dev.show(show).is_err() {
                dev.stop().unwrap();
                while dev.start().is_err() {}
            }
            expected.push(Value::Object(
                show.params()
                    .into_iter()
                    .map(|(k, v)| (k.into(), v))
                    .collect(),
            ));
        }
        let lost = {
            let told = lamp.told();
            let sent = told
                .log
                .iter()
                .filter(|(method, ..)| method == "setPilot")
                .count();
            sent - expected.len()
        };
        assert!(lost > 3, "{lost}");
        assert_eq!(lamp.changes(), expected);
        assert_eq!(dev.warning(), None);
    }

    #[test]
    fn a_lamp_that_was_away_gets_only_what_it_doesnt_show() {
        let lamp = Lamp::new();
        let mut dev = lamp.started();
        dev.play_own(&play("fireplace", 2.5, 1.0)).unwrap();
        dev.keepalive().unwrap();
        lamp.changes();
        for kept in [true, false] {
            // Asked now and then, it is missed while the lighting stands still.
            lamp.told().silent = true;
            assert!(matches!(dev.keepalive(), Err(DeviceError::Disconnected)));
            dev.stop().unwrap();
            assert!(dev.start().unwrap_err().to_string().contains(SILENT));
            // Nothing goes to a lamp that isn't there.
            dev.write_frame(&[RED]).unwrap();
            lamp.told().silent = false;
            if !kept {
                // It had no power, and shows its own white.
                lamp.set(json!({"state": true, "sceneId": 0, "temp": 2700, "dimming": 100}));
            }
            assert_eq!(lamp.changes(), NOTHING);
            dev.start().unwrap();
            dev.play_own(&play("fireplace", 2.5, 1.0)).unwrap();
            let changes = if kept { vec![] } else { vec![scene(5, 100)] };
            assert_eq!(lamp.changes(), changes);
            assert_eq!(dev.warning(), None, "a lost lamp isn't somebody else's");
        }
    }

    #[test]
    fn somebody_elses_change_stops_candela_until_the_lamp_is_taken_back() {
        let theirs = [
            json!({"state": true, "sceneId": 0, "temp": 2700, "dimming": 80}),
            json!({"state": true, "sceneId": 5, "speed": 100, "dimming": 40}),
            json!({"state": true, "sceneId": 11, "dimming": 80}),
            json!({"state": false, "sceneId": 5, "speed": 100, "dimming": 80}),
        ];
        for asked_before in [true, false] {
            for theirs in &theirs {
                let lamp = Lamp::new();
                let mut dev = lamp.started();
                dev.play_own(&play("fireplace", 2.5, 0.8)).unwrap();
                if asked_before {
                    dev.keepalive().unwrap();
                }
                lamp.changes();
                lamp.set(theirs.clone());
                dev.keepalive().unwrap();
                if !asked_before && theirs["sceneId"] == 5 && theirs["state"] == true {
                    // So soon after the start of the scene it may be Candela's own.
                    assert_eq!(dev.warning(), None);
                    continue;
                }
                assert_eq!(dev.warning().as_deref(), Some(TAKEN), "{theirs}");
                dev.write_frame(&[BLUE]).unwrap();
                dev.play_own(&play("fireplace", 2.5, 0.8)).unwrap();
                dev.keepalive().unwrap();
                assert_eq!(lamp.changes(), NOTHING, "theirs stays");
                dev.stop().unwrap();
                dev.start().unwrap();
                assert_eq!(dev.warning(), None);
                dev.play_own(&play("fireplace", 2.5, 0.8)).unwrap();
                assert_eq!(lamp.changes(), [scene(5, 80)], "{theirs}");
            }
        }
        // A calmer fire is still Candela's.
        let lamp = Lamp::new();
        let mut dev = lamp.started();
        dev.play_own(&play("fireplace", 2.5, 0.8)).unwrap();
        dev.keepalive().unwrap();
        lamp.set(json!({"state": true, "sceneId": 5, "speed": 40, "dimming": 80}));
        dev.keepalive().unwrap();
        assert_eq!(dev.warning(), None);
        // One that comes just before a change of Candela's is seen as well.
        let lamp = Lamp::new();
        let mut dev = lamp.started();
        dev.write_frame(&[RED]).unwrap();
        lamp.changes();
        lamp.set(off());
        dev.write_frame(&[BLUE]).unwrap();
        assert_eq!(lamp.changes(), NOTHING);
        assert!(dev.warning().is_some());
        // Before Candela showed anything the lamp is nobody's.
        let mut dev = lamp.started();
        lamp.set(json!({"state": true, "sceneId": 11, "dimming": 80}));
        dev.keepalive().unwrap();
        dev.write_frame(&[BLUE]).unwrap();
        assert_eq!(lamp.changes(), [colour([0, 0, 255, 0])]);
    }

    #[test]
    fn a_lost_lamp_is_still_somebody_elses_unless_it_lost_its_power() {
        for power_cut in [false, true] {
            let lamp = Lamp::new();
            let mut dev = lamp.started();
            dev.write_frame(&[RED]).unwrap();
            lamp.set(off());
            dev.keepalive().unwrap();
            assert_eq!(dev.warning().as_deref(), Some(TAKEN));
            lamp.changes();
            // As the service does it, which tries more than once.
            lamp.told().silent = true;
            assert!(matches!(dev.keepalive(), Err(DeviceError::Disconnected)));
            dev.stop().unwrap();
            for _ in 0..2 {
                assert!(dev.start().is_err());
                dev.stop().unwrap();
            }
            lamp.told().silent = false;
            if power_cut {
                lamp.set(json!({"state": true, "sceneId": 0, "temp": 2700, "dimming": 100}));
            }
            dev.start().unwrap();
            dev.write_frame(&[RED]).unwrap();
            if !power_cut {
                assert_eq!(lamp.changes(), NOTHING, "it stays off");
                assert_eq!(dev.warning().as_deref(), Some(TAKEN));
                // The user takes it back.
                dev.stop().unwrap();
                dev.start().unwrap();
                dev.write_frame(&[RED]).unwrap();
            }
            assert_eq!(lamp.changes(), [colour([255, 0, 0, 0])]);
            assert_eq!(dev.warning(), None);
        }
    }

    #[test]
    fn a_lamp_that_rounds_isnt_taken_for_somebody_elses() {
        let lamp = Lamp::new();
        lamp.told().step = 16;
        let mut dev = lamp.started();
        let odd = Rgb::new(250, 101, 0);
        dev.write_frame(&[odd]).unwrap();
        for _ in 0..3 {
            dev.keepalive().unwrap();
            dev.write_frame(&[odd]).unwrap();
        }
        dev.stop().unwrap();
        dev.start().unwrap();
        dev.write_frame(&[odd]).unwrap();
        // The answer to a change gets lost, and it says something near.
        lamp.told().ways = [Way::Fine, Way::AnswerLost].into();
        dev.write_frame(&[Rgb::new(90, 101, 0)]).unwrap();
        assert_eq!(dev.warning(), None);
        assert_eq!(
            lamp.changes(),
            [colour([250, 101, 0, 0]), colour([90, 101, 0, 0])]
        );
    }

    #[test]
    fn a_lamp_that_wants_signed_commands_is_left_alone() {
        for code in [-32602, -32605] {
            let lamp = Lamp::new();
            lamp.told().refuses = Some(code);
            let mut dev = lamp.started();
            dev.write_frame(&[RED]).unwrap();
            assert_eq!(dev.warning().as_deref(), Some(SIGNED));
            dev.write_frame(&[BLUE]).unwrap();
            dev.play_own(&play("party", 4.0, 1.0)).unwrap();
            dev.keepalive().unwrap();
            assert_eq!(lamp.changes().len(), 1, "asked once");
            assert_eq!(dev.warning().as_deref(), Some(SIGNED));
        }
    }

    #[test]
    fn another_lamp_at_the_address_is_refused_and_the_right_one_found() {
        let lamp = Lamp::new();
        let mut dev = lamp.device();
        lamp.told().mac = "a8bb50999999".into();
        let there = format!("127.0.0.2:{}", lamp.at.port());
        let moved = Lamp::at(&there, MAC, "ESP01_SHRGB_03");
        dev.refind = Refind::with(|kind| {
            vec![Found {
                kind,
                host: "127.0.0.2".into(),
                port: None,
                name: "Desk".into(),
                model: String::new(),
                id: Some(format!("wiz:{MAC}")),
            }]
        });
        for _ in 0..5 {
            let why = dev.start().unwrap_err().to_string();
            assert!(why.contains("another WiZ lamp (\"a8bb50999999\")"), "{why}");
            dev.write_frame(&[RED]).unwrap();
        }
        assert_eq!(lamp.changes(), NOTHING, "the other lamp gets nothing");
        dev.start().unwrap();
        dev.write_frame(&[RED]).unwrap();
        assert_eq!(moved.changes(), [colour([255, 0, 0, 0])]);
        // Another one that comes to the address while it runs is noticed before it gets
        // anything.
        moved.told().mac = "a8bb50999999".into();
        assert!(matches!(
            dev.write_frame(&[BLUE]),
            Err(DeviceError::Disconnected)
        ));
        assert_eq!(moved.changes(), NOTHING);
    }

    #[test]
    fn a_search_finds_lamps_and_names_what_it_leaves_alone() {
        let lamp = Lamp::new();
        let others = [
            Lamp::at("127.0.0.1:0", "a8bb50000001", "ESP01_SHTW_01"),
            Lamp::at("127.0.0.1:0", "a8bb50000002", "ESP10_SOCKET_06"),
            Lamp::at("127.0.0.1:0", "a8bb50000003", "ESP03_FAN_31"),
            Lamp::at("127.0.0.1:0", "a8bb50000004", ""),
        ];
        // What one of them is asked first gets lost: the next round asks again.
        lamp.told().ways = [Way::Fine, Way::RequestLost].into();
        let targets: Vec<SocketAddr> = others.iter().chain([&lamp]).map(|l| l.at).collect();
        let s = search(&targets, SEARCH_EVERY * 2 + Duration::from_millis(400), &[]);
        assert_eq!(
            s.found,
            [Found {
                kind: NetKind::Wiz,
                host: "127.0.0.1".into(),
                port: None,
                name: "WiZ lamp 2233".into(),
                model: "ESP01_SHRGB_03".into(),
                id: Some(format!("wiz:{MAC}")),
            }]
        );
        assert_eq!(
            s.notes,
            [
                "127.0.0.1 is a WiZ lamp without colours.",
                "127.0.0.1 is a WiZ socket, not a lamp.",
                "127.0.0.1 is a WiZ fan, which Candela leaves alone.",
                "127.0.0.1 is a WiZ device that doesn't say what it is.",
            ]
        );
        for other in &others {
            let why = read_with("127.0.0.1", other.at.port(), &FAST).unwrap_err();
            assert!(why.contains("it is a WiZ"), "{why}");
            assert_eq!(other.changes(), NOTHING);
        }
        lamp.told().silent = true;
        let why = read_with("127.0.0.1", lamp.at.port(), &FAST).unwrap_err();
        assert!(why.contains("Allow local communication"), "{why}");
        assert_eq!(lamp.changes(), NOTHING, "reading changes nothing");
    }

    #[test]
    fn a_search_keeps_only_so_many_answers() {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        let to = socket.local_addr().unwrap();
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            loop {
                // What asked may be gone: Windows says so in the next read.
                let Ok((n, from)) = socket.recv_from(&mut buf) else {
                    continue;
                };
                if &buf[..n] != SEARCH.as_bytes() {
                    continue;
                }
                for i in 0..crate::MAX_FOUND + 20 {
                    let mac = format!("a8bb5011{i:04x}");
                    let answer =
                        json!({"method": "registration", "result": {"mac": mac, "success": true}});
                    let _ = socket.send_to(answer.to_string().as_bytes(), from);
                }
            }
        });
        let s = search(&[to], Duration::from_millis(400), &[]);
        assert_eq!(s.found.len(), crate::MAX_FOUND);
    }

    #[test]
    fn off_and_dimmed_hold_for_the_sleep() {
        let lamp = Lamp::new();
        let mut dev = lamp.started();
        assert!(dev.sleep_lighting().off_and_dim);
        dev.write_frame(&[RED]).unwrap();
        let last = [RED];
        let dim = SleepShow::Dim {
            level: 0.4,
            last: &last,
        };
        dev.show_sleep(&dim).unwrap();
        dev.show_sleep(&SleepShow::Off).unwrap();
        // Awake, it is started again and gets its lighting back.
        dev.stop().unwrap();
        dev.start().unwrap();
        dev.write_frame(&[RED]).unwrap();
        let red = colour([255, 0, 0, 0]);
        assert_eq!(
            lamp.changes(),
            [red.clone(), colour([102, 0, 0, 0]), off(), red]
        );
        assert_eq!(dev.warning(), None);
    }
}

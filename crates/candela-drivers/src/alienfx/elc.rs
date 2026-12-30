//! The AW-ELC controller: what it is, and frames as unsaved programs.

use super::maps::{self, Map, Model};
use super::messages::{self, ELC_LEN, Elc as Report, Gate, MAX_PAIRS, MAX_ZONES, Speaks};
use super::{Port, Route, device_info, frame_of, pause};
use crate::hid_util::HidIo;
use crate::laptop_usb::Meta;
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceOption, DeviceResult,
    OPTION_GROUP_LAYOUT, Resend, Rgb, ZoneInfo,
};
use std::time::{Duration, Instant};

/// How long the controller gets.
#[derive(Clone, Copy, Debug)]
pub(super) struct Timing {
    /// Between a request and each look at the reply.
    pub poll: Duration,
    /// For the reply to stop being a copy of the request. Some firmware never
    /// changes it, so a copy after this time isn't an error.
    pub reply: Duration,
    /// After a program was finished: a refusal shows up within it, and the next
    /// program starts after it. Other drivers of these controllers wait as long.
    pub settle: Duration,
    /// Between two looks for a refusal.
    pub settle_poll: Duration,
}

pub(super) const TIMING: Timing = Timing {
    poll: Duration::from_millis(3),
    reply: Duration::from_millis(60),
    settle: Duration::from_secs(1),
    settle_poll: Duration::from_millis(50),
};

/// A frame ends with the pause of [`Timing::settle`].
const MAX_FPS: f32 = 1.0;
/// Tries at reading what the controller is.
const READS: usize = 3;

const OPTION_MODEL: &str = "model";
const NOT_LISTED: &str = "Not listed";

const NOTE: &str = "Candela stores nothing in the lighting controller. It takes about a second \
    per change, so animated effects look choppy. When Candela stops, the last colours stay until \
    the computer restarts. Alienware Command Center must not run at the same time.";
const UNMAPPED: &str = "Which light is which isn't known for this model: pick it under Model if \
    it is listed. One of the numbered lights may be the power button, which the computer colours \
    itself.";
const REFUSED: &str = "The lighting controller refused the last colours and still shows the ones \
    before. Check that Model is right.";

/// What the controller says it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Config {
    platform: u16,
    zones: u8,
}

pub(super) struct Elc<I> {
    port: Port<I>,
    timing: Timing,
    info: DeviceInfo,
    config: Config,
    /// Its model by platform id; otherwise what the user picked.
    known: Option<&'static Model>,
    picked: Option<&'static Model>,
    map: Map,
    /// The colours last sent, by LED; `None`: unknown.
    shown: Option<Vec<Rgb>>,
    refused: bool,
    lost: Option<String>,
}

/// Whether a reply is an answer at all. Newer firmware sets the marker's top bit.
fn answered(reply: &Report) -> bool {
    reply[1] & 0x7F == 0x03
}

/// Whether a reply is (still) a copy of the request.
fn copy_of(reply: &Report, request: &Report) -> bool {
    reply[2..] == request[2..]
}

impl<I: HidIo> Port<I> {
    /// Sends `request` and reads its reply, for at most `reply` until it is no
    /// longer a copy. A reply that stays a copy, or is still an earlier request's,
    /// is given back as it is.
    fn exchange(&mut self, request: &Report, timing: Timing) -> DeviceResult<Report> {
        self.send(request)?;
        let asked = Instant::now();
        let mut last = Err(DeviceError::Timeout);
        loop {
            pause(timing.poll);
            let mut reply = [0u8; ELC_LEN];
            match self.reply(&mut reply) {
                Ok(_) if answered(&reply) => {
                    if reply[2] == request[2] && !copy_of(&reply, request) {
                        return Ok(reply);
                    }
                    last = Ok(reply);
                }
                Ok(_) if last.is_err() => last = Err(DeviceError::Timeout),
                Err(e) if last.is_err() => last = Err(e),
                _ => {}
            }
            if asked.elapsed() >= timing.reply {
                return last;
            }
        }
    }

    /// Reads one of the controller's facts; a copy of the request, or another
    /// request's late reply, isn't one.
    fn read(&mut self, what: u8, timing: Timing) -> DeviceResult<Report> {
        let request = messages::read(what);
        let mut failed = DeviceError::Timeout;
        for _ in 0..READS {
            match self.exchange(&request, timing) {
                Ok(r) if r[2..4] == request[2..4] && !copy_of(&r, &request) => return Ok(r),
                Ok(_) => {}
                Err(e) => failed = e,
            }
        }
        Err(failed)
    }
}

impl<I: HidIo> Elc<I> {
    /// Reads what the controller is; without that nothing else is sent to it.
    pub(super) fn connect(io: I, route: Route, meta: Meta, timing: Timing) -> Result<Self, String> {
        let mut port = Port {
            io,
            route,
            gate: Gate::new(Speaks::Elc { zones: Vec::new() }),
        };
        let firmware = port
            .read(messages::FIRMWARE, timing)
            .ok()
            .map(|r| format!("{}.{}.{}", r[4], r[5], r[6]));
        let config = port
            .read(messages::PLATFORM, timing)
            .map(|r| Config {
                platform: u16::from_be_bytes([r[4], r[5]]),
                zones: r[6],
            })
            .map_err(|e| format!("the lighting controller doesn't say what it is: {e}"))?;
        let known = maps::platform(config.platform);
        if known.is_none() && config.zones == 0 {
            return Err(format!(
                "the lighting controller (platform {:04X}) reports no lights",
                config.platform
            ));
        }
        let (name, kind) = match known {
            Some(m) => (m.name, m.kind),
            None => ("Alienware AW-ELC lighting", DeviceKind::Controller),
        };
        let mut elc = Self {
            port,
            timing,
            info: device_info(meta, name, kind, firmware),
            config,
            known,
            picked: None,
            map: Map::numbered(0),
            shown: None,
            refused: false,
            lost: None,
        };
        elc.remap();
        Ok(elc)
    }

    /// Takes the zones of the model, and lets only those out.
    fn remap(&mut self) {
        self.map = match (self.known, self.picked) {
            // Some platforms report too few zones, so their own tables count.
            (Some(m), _) => Map::of(m, None),
            // A desktop's controller refuses every frame with a zone id beyond its
            // count. Dell's laptops use ids beyond the count they report.
            (None, Some(m)) if m.kind == DeviceKind::Controller => {
                Map::of(m, Some(self.config.zones))
            }
            (None, Some(m)) => Map::of(m, None),
            (None, None) => Map::numbered(self.config.zones),
        };
        self.port.gate.set_zones(self.map.lights());
        self.shown = None;
        self.refused = false;
    }

    fn model_option(&self) -> DeviceOption {
        let names: Vec<&str> = std::iter::once(NOT_LISTED)
            .chain(maps::MODELS.iter().map(|m| m.name))
            .collect();
        DeviceOption::choice(
            OPTION_MODEL,
            "Model",
            "Names the lights. The controller doesn't say which computer it is in.",
            &names,
            self.picked.map_or(NOT_LISTED, |m| m.name),
            NOT_LISTED,
        )
        .in_group(OPTION_GROUP_LAYOUT)
    }

    /// The controller stopped answering: closed, and opened again later.
    fn gone(&mut self, e: DeviceError) -> DeviceError {
        self.shown = None;
        match e {
            DeviceError::Protocol(_) => e,
            e => {
                self.lost = Some(format!("the lighting controller stopped answering ({e})"));
                DeviceError::Disconnected
            }
        }
    }

    /// Sends one program. Returns whether the controller took it.
    fn run(&mut self, pairs: &[(Vec<u8>, Rgb)]) -> DeviceResult<bool> {
        let timing = self.timing;
        let mut failed = self.port.exchange(&messages::begin(), timing).err();
        for (zones, colour) in pairs {
            if failed.is_some() {
                break;
            }
            failed = self
                .port
                .exchange(&messages::select(zones), timing)
                .and_then(|_| self.port.exchange(&messages::steady(*colour), timing))
                .err();
        }
        // Also after an error: a program left open keeps the lights dark.
        let finished = self.port.send(&messages::play());
        if let Some(e) = failed {
            return Err(e);
        }
        finished?;
        let since = Instant::now();
        let mut heard = Err(DeviceError::Timeout);
        loop {
            pause(timing.settle_poll);
            let mut reply = [0u8; ELC_LEN];
            match self.port.reply(&mut reply) {
                Ok(_) if answered(&reply) && messages::rejected(&reply) => heard = Ok(false),
                Ok(_) if answered(&reply) && heard.is_err() => heard = Ok(true),
                Err(e) if heard.is_err() => heard = Err(e),
                _ => {}
            }
            if since.elapsed() >= timing.settle {
                return heard;
            }
        }
    }
}

/// The program for a frame: which zones get which colour, in at most
/// [`MAX_PAIRS`] pairs. The colours nearest to each other are merged until it fits.
pub(super) fn program(leds: &[Vec<u8>], colors: &[Rgb]) -> Vec<(Vec<u8>, Rgb)> {
    let mut groups: Vec<(Vec<u8>, Rgb)> = Vec::new();
    for (lights, &c) in leds.iter().zip(colors) {
        let c = visible(c);
        match groups.iter_mut().find(|g| g.1 == c) {
            Some(g) => g.0.extend(lights),
            None => groups.push((lights.clone(), c)),
        }
    }
    let pairs = |groups: &[(Vec<u8>, Rgb)]| -> usize {
        groups.iter().map(|g| g.0.len().div_ceil(MAX_ZONES)).sum()
    };
    while pairs(&groups) > MAX_PAIRS && groups.len() > 1 {
        let (mut best, mut at) = (f32::INFINITY, (0, 1));
        for i in 0..groups.len() {
            for j in i + 1..groups.len() {
                let cost = merge_cost(&groups[i], &groups[j]);
                if cost < best {
                    (best, at) = (cost, (i, j));
                }
            }
        }
        let (zones, c) = groups.remove(at.1);
        let into = &mut groups[at.0];
        into.1 = mean(into.1, into.0.len(), c, zones.len());
        into.0.extend(zones);
    }
    groups
        .into_iter()
        .flat_map(|(zones, c)| {
            zones
                .chunks(MAX_ZONES)
                .map(|z| (z.to_vec(), c))
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Black lets an older stored animation through on some models.
fn visible(c: Rgb) -> Rgb {
    if c == Rgb::new(0, 0, 0) {
        Rgb::new(1, 1, 1)
    } else {
        c
    }
}

/// How much merging two groups changes the picture: the squared distance of their
/// colours, weighted by how many lights move.
fn merge_cost(a: &(Vec<u8>, Rgb), b: &(Vec<u8>, Rgb)) -> f32 {
    let (n, m) = (a.0.len() as f32, b.0.len() as f32);
    let d = |x: u8, y: u8| (f32::from(x) - f32::from(y)).powi(2);
    (d(a.1.r, b.1.r) + d(a.1.g, b.1.g) + d(a.1.b, b.1.b)) * n * m / (n + m)
}

fn mean(a: Rgb, n: usize, b: Rgb, m: usize) -> Rgb {
    let mix = |x: u8, y: u8| {
        let sum = usize::from(x) * n + usize::from(y) * m;
        ((sum + (n + m) / 2) / (n + m)) as u8
    };
    visible(Rgb::new(mix(a.r, b.r), mix(a.g, b.g), mix(a.b, b.b)))
}

impl<I: HidIo> Device for Elc<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.map.zones
    }

    fn capabilities(&self) -> Capabilities {
        let caps = Capabilities::live(MAX_FPS).with_note(NOTE);
        if self.known.is_none() && self.picked.is_none() {
            caps.with_note(UNMAPPED)
        } else {
            caps
        }
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.shown = None;
        self.port.gate.open();
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        frame_of(colors.len(), self.map.leds.len())?;
        if self.shown.as_deref() == Some(colors) {
            return Ok(());
        }
        match self.run(&program(&self.map.leds, colors)) {
            Ok(taken) => {
                // A refused program isn't sent again at once: the next change is.
                self.refused = !taken;
                self.shown = Some(colors.to_vec());
                Ok(())
            }
            Err(e) => Err(self.gone(e)),
        }
    }

    /// The program plays on by itself, and every write is a second of work.
    fn resend(&self) -> Resend {
        Resend::NEVER
    }

    fn forget_shown(&mut self) {
        self.shown = None;
    }

    fn lost_because(&self) -> Option<String> {
        self.lost.clone()
    }

    fn warning(&self) -> Option<String> {
        self.refused.then(|| REFUSED.to_string())
    }

    fn options(&self) -> Vec<DeviceOption> {
        if self.known.is_some() {
            Vec::new()
        } else {
            vec![self.model_option()]
        }
    }

    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        if key != OPTION_MODEL || self.known.is_some() {
            return Err(DeviceError::Unsupported(format!("no option {key}")));
        }
        let value = self.model_option().check(value)?;
        let picked = maps::MODELS.iter().find(|m| Some(m.name) == value.as_str());
        if picked.map(|m| m.name) != self.picked.map(|m| m.name) {
            self.picked = picked;
            self.remap();
        }
        Ok(())
    }

    fn stop(&mut self) -> DeviceResult<()> {
        self.port.gate.close();
        self.shown = None;
        Ok(())
    }
}

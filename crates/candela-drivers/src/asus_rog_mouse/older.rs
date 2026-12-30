//! The mice before the Harpe II ([`models`]): live colours by zone, or by LED on the
//! Chakram X and the Spatha X, and the battery level. Built from
//! `docs/protocols/asus-rog-mice.md` (section numbers in comments are its) and
//! `docs/protocols/asus-save-semantics.md` alone; untested on real mice.
//!
//! They speak the Harpe II's protocol with other zones, another brightness scale and,
//! the first ones, another reply about the lighting. None of their settings is
//! touched, so nothing is ever saved: [`allowed`] has no `50` at all.
//!
//! - No colour goes out before the mouse told its own lighting, which a stop writes
//!   back and reads again. It is kept on disk meanwhile ([`Kept`]), as after a crash
//!   the mouse may still show Candela's colour.
//! - A mouse that doesn't answer over the air is asleep or off: Candela looks again
//!   after 1 to 8 seconds and then sends every colour. By cable it ends the session.

use super::models::{self, ENTRIES, Level, Model};
use super::{
    CMD_GET, CMD_SET, Clock, DRIVER, FIRST_BACKOFF, GET_BATTERY, GET_LED, GET_VERSION, Lighting,
    MAX_BACKOFF, MIN_GAP_RECEIVER, MIN_GAP_WIRED, MISSED_ACKS_BEFORE_SLEEP, MODE_STATIC,
    RECEIVER_FPS, RECEIVER_KEEPALIVE, SET_LED, WIRED_FPS, ZONE_ALL, hex, same_lighting,
};
use crate::asus_omni;
use crate::asus_port::{Gate, Port, Said, Way};
use crate::hid_util::{self, HidIo};
use crate::own_lighting::OwnLighting;
use crate::read_only::describe;
use candela_core::device::Battery;
use candela_core::sleep::{self, SleepLighting, SleepShow};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, Resend, Rgb, ZoneInfo,
    ZoneLayout,
};
use hidapi::HidApi;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

const SET_LEDS: u8 = 0x29;
/// LEDs in one message at most.
const LEDS_EACH: usize = 5;
/// The highest effect number of section 4.1.
const EFFECTS: u8 = 6;
/// For the echo of a zone's colour, and of LED colours, which may have none.
const ECHO: Duration = Duration::from_millis(50);
const LED_ECHO: Duration = Duration::from_millis(10);
/// Colours without an echo in a row before a mouse on its cable is given up.
const CABLE_MISSES: u8 = 10;
const BATTERY_EVERY: Duration = Duration::from_secs(60);
/// How long the answer about the battery may take.
const BATTERY_WAIT: Duration = Duration::from_millis(300);
/// How often a mouse on the air whose colours may go without an echo is asked whether
/// it is there.
const LOOK_EVERY: Duration = Duration::from_secs(10);

/// Kept on disk while Candela's colour may be on a mouse, one per model.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Kept {
    /// The device it was read from.
    id: String,
    /// The own lighting of each zone, where it was known.
    own: Vec<Option<Lighting>>,
    /// Each zone's colour that the last stop left on the mouse; `None` while Candela
    /// runs, so also after a crash.
    left: Option<Vec<Lighting>>,
}

struct Asleep {
    until: Instant,
    wait: Duration,
}

/// What a mouse may be sent ([`allowed`]).
struct Mouse {
    model: &'static Model,
    /// The own lighting of each zone of the model; `None`: not read yet.
    own: Option<Vec<Option<Lighting>>>,
}

impl Gate for Mouse {
    fn allows(&self, payload: &[u8; 64]) -> bool {
        allowed(
            payload,
            self.model,
            self.own.as_deref().unwrap_or_default(),
        )
    }
}

pub(super) struct Older<I> {
    port: Port<I, Mouse>,
    info: DeviceInfo,
    model: &'static Model,
    zones: Vec<ZoneInfo>,
    /// The latest frame.
    colours: Option<Vec<Rgb>>,
    /// What each LED or zone shows from Candela, where it was taken.
    shown: Vec<Option<Rgb>>,
    /// Candela's colour may be on the mouse.
    coloured: bool,
    kept: OwnLighting,
    kept_now: bool,
    asleep: Option<Asleep>,
    missed: u8,
    battery: Option<Battery>,
    next_battery: Option<Instant>,
    next_look: Option<Instant>,
    clock: Clock,
}

impl<I: HidIo> Older<I> {
    /// Asks for the version: by cable the mouse must answer; over the air it may sleep.
    fn open(io: I, model: &'static Model, way: Way, info: DeviceInfo) -> DeviceResult<Self> {
        let gap = if way.by_air() {
            MIN_GAP_RECEIVER
        } else {
            MIN_GAP_WIRED
        };
        let mut d = Self {
            port: Port::new(io, way, Mouse { model, own: None }, gap),
            info,
            model,
            zones: zones(model),
            colours: None,
            shown: vec![None; model.led_count()],
            coloured: false,
            kept: OwnLighting::default(),
            kept_now: false,
            asleep: None,
            missed: 0,
            battery: None,
            next_battery: None,
            next_look: None,
            clock: Clock::default(),
        };
        match d.port.question(&[CMD_GET, GET_VERSION])? {
            Some(Said::Data(p)) => d.info.firmware = firmware(&p, way),
            _ if way.by_air() => {}
            _ => {
                return Err(DeviceError::Protocol(
                    "no answer to the version request (12 00)".into(),
                ));
            }
        }
        Ok(d)
    }

    fn by_air(&self) -> bool {
        self.port.way.by_air()
    }

    /// The lighting of every zone now (section 4.3); `None`: the mouse sleeps.
    fn read(&mut self) -> DeviceResult<Option<Vec<Lighting>>> {
        let old = self.model.brightest == 4;
        let mut out = Vec::new();
        let mut all = None;
        for &z in self.model.zones {
            let p = match all {
                Some(p) => p,
                None => match self
                    .port
                    .question(&[CMD_GET, GET_LED, if old { 0 } else { z }])?
                {
                    Some(Said::Data(p)) => p,
                    _ if self.by_air() => return Ok(None),
                    Some(Said::No) => {
                        return Err(DeviceError::Protocol(
                            "the mouse doesn't tell its own lighting (FF AA)".into(),
                        ));
                    }
                    None => return Err(DeviceError::Disconnected),
                },
            };
            let l = if old {
                all = Some(p);
                let at = 4 + 5 * usize::from(z);
                // Where a mouse has the last three isn't sure (question 3): 0 then.
                let rest = if p[21] <= 1 {
                    [p[20], p[21], p[22]]
                } else {
                    [0; 3]
                };
                [
                    p[at],
                    p[at + 1],
                    p[at + 2],
                    p[at + 3],
                    p[at + 4],
                    rest[0],
                    rest[1],
                    rest[2],
                ]
            } else {
                [p[4], p[5], p[6], p[7], p[8], p[10], p[11], p[12]]
            };
            if !plausible(l, self.model) {
                return Err(DeviceError::Protocol(format!(
                    "the mouse tells its lighting in a form Candela doesn't know: {}",
                    hex(&p[..24])
                )));
            }
            out.push(l);
        }
        Ok(Some(out))
    }

    fn kept_key(&self) -> String {
        format!("{DRIVER}/{}", self.model.name)
    }

    /// Takes what the mouse shows before the first colour as its own lighting, except
    /// where it may be Candela's from a session that didn't hand it back: there what
    /// was kept then counts, if it is this mouse's.
    fn judge(&mut self, read: Vec<Lighting>) {
        let Some(kept) = self.kept.kept::<Kept>(&self.kept_key()) else {
            self.port.gate.own = Some(read.into_iter().map(Some).collect());
            return;
        };
        let own = read
            .into_iter()
            .enumerate()
            .map(|(i, l)| {
                let before = kept.own.get(i).copied().flatten();
                let left = kept.left.as_ref().and_then(|v| v.get(i).copied());
                let its = l[0] != MODE_STATIC
                    || before.is_some_and(|b| same_lighting(b, l))
                    || left.is_some_and(|c| !same_lighting(c, l));
                if its {
                    return Some(l);
                }
                self.coloured = true;
                before.filter(|_| kept.id == self.info.id)
            })
            .collect();
        self.port.gate.own = Some(own);
    }

    /// Reads the own lighting unless it is known. `false`: the mouse sleeps.
    fn know_own(&mut self) -> DeviceResult<bool> {
        if self.port.gate.own.is_none() {
            match self.read()? {
                Some(read) => self.judge(read),
                None => {
                    self.sleeping("no answer about its lighting");
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }

    /// Keeps the own lighting on disk before the first colour.
    fn keep_own(&mut self) {
        if std::mem::replace(&mut self.kept_now, true) {
            return;
        }
        let own = self.port.gate.own.clone().unwrap_or_default();
        let key = self.kept_key();
        let kept = match self.kept.kept::<Kept>(&key) {
            // Unknown here: what is known through another connection stays.
            Some(k) if own.iter().all(Option::is_none) => Kept { left: None, ..k },
            _ => Kept {
                id: self.info.id.clone(),
                own,
                left: None,
            },
        };
        self.kept.keep(&key, &kept);
    }

    /// After a stop: nothing to keep any more, or `left` is what the mouse shows.
    fn keep_stopped(&mut self, left: Option<Vec<Rgb>>) {
        self.kept_now = false;
        let key = self.kept_key();
        let Some(kept) = self.kept.kept::<Kept>(&key) else {
            return;
        };
        if !self.coloured {
            if kept.id == self.info.id {
                self.kept.put_back(&key);
            }
        } else if let Some(left) = left.filter(|_| self.model.leds.is_empty()) {
            let lit = |c: &Rgb| [MODE_STATIC, self.model.brightest, c.r, c.g, c.b, 0, 0, 0];
            let left = Some(left.iter().map(lit).collect());
            self.kept.keep(&key, &Kept { left, ..kept });
        }
    }

    fn sleeping(&mut self, why: &str) {
        let wait = match &self.asleep {
            Some(a) => (a.wait * 2).min(MAX_BACKOFF),
            None => {
                tracing::info!("{}: {why}; it is probably asleep or off", self.info.name);
                FIRST_BACKOFF
            }
        };
        self.asleep = Some(Asleep {
            until: self.clock.now() + wait,
            wait,
        });
        // It wakes with its own lighting.
        self.shown.fill(None);
        self.missed = 0;
    }

    /// The messages that bring the mouse from what it shows to `frame`, each with the
    /// LEDs or zones of the frame it sets.
    fn messages(&self, frame: &[Rgb]) -> Vec<(Vec<u8>, std::ops::Range<usize>)> {
        let m = self.model;
        let changed = |i: usize| self.shown[i] != Some(frame[i]);
        if !(0..frame.len()).any(changed) {
            return Vec::new();
        }
        if !m.leds.is_empty() {
            return (0..frame.len())
                .step_by(LEDS_EACH)
                .map(|at| {
                    let end = frame.len().min(at + LEDS_EACH);
                    let mut p = vec![CMD_SET, SET_LEDS, (end - at) as u8, 0, at as u8];
                    p.extend(frame[at..end].iter().flat_map(|c| [c.r, c.g, c.b]));
                    (p, at..end)
                })
                .collect();
        }
        if m.together && frame.iter().all(|c| *c == frame[0]) {
            return vec![(live(ZONE_ALL, m, frame[0]).to_vec(), 0..frame.len())];
        }
        (0..frame.len())
            .filter(|&i| changed(i))
            .map(|i| (live(m.zones[i], m, frame[i]).to_vec(), i..i + 1))
            .collect()
    }

    /// Sends what changed of the latest frame, and asks for the battery when it is due.
    fn push(&mut self) -> DeviceResult<()> {
        let Some(frame) = self.colours.clone() else {
            return Ok(());
        };
        if self
            .asleep
            .as_ref()
            .is_some_and(|a| self.clock.now() < a.until)
        {
            return Ok(());
        }
        if !self.know_own()? {
            return Ok(());
        }
        let by_led = !self.model.leds.is_empty();
        let now = self.clock.now();
        let look = self.asleep.is_some() || self.next_look.is_none_or(|t| now >= t);
        if by_led && self.by_air() && look {
            self.next_look = Some(now + LOOK_EVERY);
            match self.port.question(&[CMD_GET, GET_VERSION])? {
                Some(Said::Data(_)) => self.asleep = None,
                _ => {
                    self.sleeping("no answer");
                    return Ok(());
                }
            }
        }
        let messages = self.messages(&frame);
        if !messages.is_empty() {
            self.keep_own();
        }
        for (message, set) in messages {
            self.coloured = true;
            self.shown[set.clone()].fill(None);
            match self
                .port
                .ask(&message, if by_led { LED_ECHO } else { ECHO })?
            {
                Some(Said::Data(_)) => {
                    self.missed = 0;
                    if self.asleep.take().is_some() {
                        tracing::info!("{}: it answers again", self.info.name);
                    }
                }
                Some(Said::No) if self.by_air() => {
                    self.sleeping("the receiver doesn't reach the mouse");
                    return Ok(());
                }
                Some(Said::No) => {
                    return Err(DeviceError::Protocol(
                        "the mouse refused a colour (FF AA)".into(),
                    ));
                }
                // One source doesn't look for this message's echo.
                None if by_led => {}
                None => {
                    self.missed += 1;
                    if self.by_air() && self.missed >= MISSED_ACKS_BEFORE_SLEEP {
                        self.sleeping("no answer to its colours");
                        return Ok(());
                    }
                    if self.missed >= CABLE_MISSES {
                        return Err(DeviceError::Disconnected);
                    }
                    // Not counted as shown: the next frame sends it again.
                    continue;
                }
            }
            for i in set {
                self.shown[i] = Some(frame[i]);
            }
        }
        if self.model.battery.is_some() && self.next_battery.is_none_or(|t| self.clock.now() >= t) {
            self.read_battery()?;
        }
        Ok(())
    }

    /// A mouse that says nothing about it keeps the last level.
    fn read_battery(&mut self) -> DeviceResult<()> {
        let Some(level) = self.model.battery else {
            return Ok(());
        };
        self.next_battery = Some(self.clock.now() + BATTERY_EVERY);
        if let Some(Said::Data(p)) = self.port.ask(&[CMD_GET, GET_BATTERY], BATTERY_WAIT)? {
            let percent = match level {
                Level::Quarters if p[4] <= 4 => p[4] * 25,
                Level::Percent if p[4] <= 100 => p[4],
                _ => return Ok(()),
            };
            self.battery = Some(Battery {
                percent,
                charging: p[9] == 1,
            });
        }
        Ok(())
    }

    /// Writes the own lighting back zone by zone and reads it again (section 7).
    fn hand_back(&mut self) -> DeviceResult<()> {
        let own = self.port.gate.own.clone().unwrap_or_default();
        for (&z, l) in self.model.zones.iter().zip(&own) {
            let Some(l) = l else { continue };
            match self.port.question(&back(z, *l))? {
                Some(Said::Data(_)) => {}
                _ => return Err(DeviceError::Protocol("the mouse doesn't answer".into())),
            }
        }
        let now = self.read()?;
        let same = |(o, n): (&Option<Lighting>, &Lighting)| o.is_some_and(|o| same_lighting(o, *n));
        if now.is_some_and(|n| own.iter().zip(&n).all(same)) {
            self.coloured = false;
            return Ok(());
        }
        Err(DeviceError::Protocol(
            "the mouse doesn't show all of its own lighting".into(),
        ))
    }
}

/// The zones as the user sees them, in the order of the frame's colours.
fn zones(model: &Model) -> Vec<ZoneInfo> {
    let zone = |z: u8, leds: usize| {
        let (name, rect) = match z {
            0 => ("Logo", [0.3, 0.62, 0.4, 0.16]),
            1 => ("Scroll wheel", [0.42, 0.12, 0.16, 0.14]),
            _ => ("Underglow", [0.05, 0.86, 0.9, 0.1]),
        };
        let layout = if leds == 1 {
            ZoneLayout::Single
        } else {
            ZoneLayout::Linear
        };
        ZoneInfo::new(name, leds, layout).with_rect(rect)
    };
    if model.leds.is_empty() {
        model.zones.iter().map(|&z| zone(z, 1)).collect()
    } else {
        model.leds.iter().map(|&(z, n)| zone(z, n)).collect()
    }
}

/// Whether this can be a zone's lighting on this mouse.
fn plausible(l: Lighting, model: &Model) -> bool {
    l[0] <= EFFECTS && l[1] <= model.brightest && l[6] <= 1
}

/// One zone's colour, or with [`ZONE_ALL`] everyone's.
fn live(zone: u8, model: &Model, c: Rgb) -> [u8; 12] {
    back(zone, [MODE_STATIC, model.brightest, c.r, c.g, c.b, 0, 0, 0])
}

/// A zone's lighting, as section 4.1 writes it.
fn back(zone: u8, l: Lighting) -> [u8; 12] {
    [
        CMD_SET, SET_LED, zone, 0, l[0], l[1], l[2], l[3], l[4], l[5], l[6], l[7],
    ]
}

/// The allow-list: the questions for the version, the lighting and the battery, live
/// colours, and exactly the lighting of its own that the mouse told. No `50` (save,
/// profiles), no settings, and no effect Candela chose.
fn allowed(p: &[u8; 64], model: &Model, own: &[Option<Lighting>]) -> bool {
    let zeros = |from: usize| p[from..].iter().all(|&b| b == 0);
    match (p[0], p[1]) {
        (CMD_GET, GET_VERSION) => zeros(2),
        (CMD_GET, GET_BATTERY) => model.battery.is_some() && zeros(2),
        (CMD_GET, GET_LED) => {
            (p[2] == 0 || model.brightest == 100 && model.zones.contains(&p[2])) && zeros(3)
        }
        (CMD_SET, SET_LED) if zeros(12) => {
            let head: [u8; 12] = std::array::from_fn(|i| p[i]);
            let c = Rgb {
                r: p[6],
                g: p[7],
                b: p[8],
            };
            let zone = model.zones.contains(&p[2]) || model.together && p[2] == ZONE_ALL;
            let its = model
                .zones
                .iter()
                .zip(own)
                .any(|(&z, l)| l.is_some_and(|l| plausible(l, model) && head == back(z, l)));
            zone && head == live(p[2], model, c) || its
        }
        (CMD_SET, SET_LEDS) => {
            let (n, first) = (usize::from(p[2]), usize::from(p[4]));
            !model.leds.is_empty()
                && (1..=LEDS_EACH).contains(&n)
                && p[3] == 0
                && first + n <= model.led_count()
                && zeros(5 + 3 * n)
        }
        _ => false,
    }
}

/// The version in the answer to `12 00` (section 5): four digits as text, or three
/// decimal bytes, the lowest first.
fn firmware(p: &[u8; 64], way: Way) -> Option<String> {
    let places: &[usize] = if way == Way::Cable { &[4] } else { &[13, 14] };
    let text = places.iter().find_map(|&at| {
        let v = &p[at..at + 4];
        v.iter()
            .all(u8::is_ascii_digit)
            .then(|| v.iter().map(|&b| char::from(b)).collect())
    });
    text.or_else(|| {
        let v = &p[places[0]..places[0] + 3];
        let decimal = v.iter().all(|b| b >> 4 <= 9 && b & 15 <= 9);
        (decimal && v[2] != 0).then(|| format!("{:X}.{:02X}.{:02X}", v[2], v[1], v[0]))
    })
}

impl<I: HidIo> Device for Older<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        let n = self.model.led_count();
        let messages = if self.model.leds.is_empty() {
            n
        } else {
            n.div_ceil(LEDS_EACH)
        };
        let mut caps = if self.by_air() {
            let round = MIN_GAP_RECEIVER.as_secs_f32() * messages as f32;
            Capabilities::live(RECEIVER_FPS.min(1.0 / round)).with_keepalive(RECEIVER_KEEPALIVE)
        } else {
            Capabilities::live(WIRED_FPS)
        }
        .with_note("Untested. Nothing is saved on the mouse.");
        if !self.model.leds.is_empty() {
            caps = caps.with_note("The underglow's direction is a guess.");
        }
        caps
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.colours = None;
        self.shown.fill(None);
        self.asleep = None;
        self.missed = 0;
        self.kept_now = false;
        self.next_look = Some(self.clock.now() + LOOK_EVERY);
        if !self.coloured {
            // Else a read could return the colour that the last stop left.
            self.port.gate.own = None;
        }
        self.know_own().map(|_| ())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        let n = self.model.led_count();
        if colors.len() != n {
            return Err(DeviceError::Protocol(format!(
                "expected {n} colours, got {}",
                colors.len()
            )));
        }
        self.colours = Some(colors.to_vec());
        self.push()
    }

    /// Everything again: a mouse that slept, or whose profile was switched, shows its
    /// own lighting.
    fn keepalive(&mut self) -> DeviceResult<()> {
        self.forget_shown();
        self.push()
    }

    fn resend(&self) -> Resend {
        if self.by_air() {
            Resend::SLOW
        } else {
            Resend::DEFAULT
        }
    }

    fn forget_shown(&mut self) {
        self.shown.fill(None);
    }

    fn refresh(&mut self) -> DeviceResult<()> {
        self.read_battery()
    }

    fn battery(&self) -> Option<Battery> {
        self.battery
    }

    fn sleep_lighting(&self) -> SleepLighting {
        SleepLighting::off_and_dim().with_effect("own", "Its own lighting")
    }

    fn show_sleep(&mut self, show: &SleepShow<'_>) -> DeviceResult<()> {
        match *show {
            SleepShow::Effect("own") => self.stop(),
            _ => sleep::show_as_frames(self, show),
        }
    }

    fn stop(&mut self) -> DeviceResult<()> {
        let left = self.colours.take();
        self.shown.fill(None);
        if !self.coloured {
            return Ok(());
        }
        let result = match self.hand_back() {
            Err(DeviceError::Disconnected) => Err(DeviceError::Disconnected),
            Err(e) => {
                tracing::info!("{}: its own lighting isn't back: {e}", self.info.name);
                Ok(())
            }
            ok => ok,
        };
        self.keep_stopped(left);
        result
    }
}

/// The Omni receiver's mouse half.
const OMNI: crate::SupportedDevice = asus_omni::entry(
    DRIVER,
    "Mouse on a ROG Omni receiver",
    asus_omni::MOUSE_PAGE,
    3,
);

/// Every entry of these mice.
pub(super) const SUPPORTED: [crate::SupportedDevice; ENTRIES.len() + 1] = {
    let mut out = [OMNI; ENTRIES.len() + 1];
    let mut i = 0;
    while i < ENTRIES.len() {
        out[i] = ENTRIES[i];
        i += 1;
    }
    out
};

/// Whether `pid` is an entry of these mice.
pub(super) fn drives(pid: u16) -> bool {
    pid == asus_omni::PID || models::find(pid).is_some()
}

/// Opens the mouse that `pid`, an entry's id, stands for.
pub(super) fn open(
    api: &HidApi,
    found: &hidapi::DeviceInfo,
    pid: u16,
) -> Result<Box<dyn Device>, String> {
    let (model, way) = if pid == asus_omni::PID {
        let model = models::paired(&asus_omni::pairs_of(api, found)?)
            .ok_or("no mouse that Candela knows is paired with this receiver")?;
        (model, Way::Omni(asus_omni::MOUSE_REPORT))
    } else {
        models::find(pid).ok_or("not one of these mice")?
    };
    let io = hid_util::open_device(api, found)?;
    let id = hid_util::device_id(DRIVER, found);
    let suffix = if way == Way::Cable {
        "wired"
    } else {
        "wireless"
    };
    let name = match model.battery {
        Some(_) => format!("{} ({suffix})", model.name),
        None => model.name.to_string(),
    };
    let info = describe(found, id, ("ASUS", &name), DeviceKind::Mouse, DRIVER);
    let mut d = Older::open(io, model, way, info).map_err(|e| format!("ASUS {name}: {e}"))?;
    d.kept = OwnLighting::service();
    Ok(Box::new(d))
}

#[cfg(test)]
#[path = "older_tests.rs"]
mod tests;

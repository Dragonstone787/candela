//! ASUS ROG and TUF keyboards (Strix Scope and Flare, Claymore, Falchion, Azoth, TUF K
//! series): live colours per key, and the battery level. By cable, through the
//! keyboard's own 2.4 GHz dongle or a ROG Omni receiver. Built from
//! `docs/protocols/asus-rog-keyboards.md` (section numbers in comments are its) alone;
//! untested on real keyboards.
//!
//! # Protocol
//!
//! Vendor collection FF00, 64-byte messages that the keyboard answers by repeating
//! their first two bytes ([`crate::asus_port`]). `C0 81` sets the colours of up to 15
//! LEDs by number and is never stored; `12 xx` asks for the state, the key layout and
//! the battery.
//!
//! # Quirks
//!
//! - **No way back.** The keyboard's own lighting can't be read or called back: the
//!   last colours stay until the keyboard sleeps, loses power or its profile is
//!   switched. As an option it gets one live colour when Candela stops. Only the first
//!   Claymore has a switch back (`41 00`).
//! - **Nothing is saved**: [`allowed`] has no `50` and no setting at all.
//! - Several collections can look alike; the right one answers the state question
//!   without `FA`. Only that question goes to the others.
//! - The keyboard may drop Candela's colours by itself (sleep, a profile key). Its
//!   state byte tells, asked every [`LOOK_EVERY`], but perhaps not on older boards
//!   (question 3): it counts only once it was seen to say that Candela drives.
//! - On an ISO Azoth the LEDs of Enter and the key beside it aren't known (question 2):
//!   they get no colour.

mod layout;
mod models;

use crate::SupportedDevice;
use crate::asus_omni;
use crate::asus_port::{Gate, Port, Said, Way};
use crate::hid_util::{self, HidIo};
use crate::read_only::describe;
use candela_core::device::{Battery, OPTION_GROUP_LAYOUT, OPTION_GROUP_LIGHTING};
use candela_core::sleep::{self, SleepLighting, SleepShow};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceOption, DeviceResult, Resend,
    Rgb, ZoneInfo, ZoneLayout,
};
use hidapi::HidApi;
use layout::{Block, Extras, Iso};
use models::{Lights, Model};
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

pub const DRIVER: &str = "asus_rog_keyboard";

pub const SUPPORTED: &[SupportedDevice] = &models::ENTRIES;

const STATE: [u8; 2] = [0x12, 0x00];
const LAYOUT: [u8; 2] = [0x12, 0x12];
const BATTERY: [u8; 2] = [0x12, 0x01];
const COLOURS: [u8; 2] = [0xC0, 0x81];
/// The first Claymore's: where its number block is, and who drives its LEDs.
const BLOCK: [u8; 2] = [0x40, 0x60];
const TAKE: [[u8; 2]; 2] = [[0x41, 0x01], [0x41, 0x03]];
const GIVE_BACK: [u8; 2] = [0x41, 0x00];

/// In the answer to [`STATE`]: at offset 4 of a collection that only pretends, and at
/// offset 9 while a host drives the LEDs.
const PRETENDS: u8 = 0xFA;
const HOST_DRIVES: u8 = 0xF1;
/// The countries with ISO keys (section 5).
const ISO_COUNTRIES: [u8; 13] = [3, 4, 5, 7, 8, 11, 12, 15, 18, 19, 20, 23, 25];

/// LEDs in one message.
const LEDS_EACH: usize = 15;
const LEDS_EACH_OMNI: usize = 14;
const FIVE_ZONES: usize = 5;

/// How long colours wait for their echo.
const ECHO_CABLE: Duration = Duration::from_millis(20);
const ECHO_AIR: Duration = Duration::from_millis(50);
/// Colours without an echo in a row before the keyboard is asked whether it is there.
const MISSES: u8 = 3;
/// How long a sleeping keyboard gets to answer.
const WAKE_WAIT: Duration = Duration::from_millis(300);
const LOOK_EVERY: Duration = Duration::from_secs(5);
const BATTERY_EVERY: Duration = Duration::from_secs(60);
const FIRST_BACKOFF: Duration = Duration::from_secs(1);
const MAX_BACKOFF: Duration = Duration::from_secs(8);
/// How many frames a second a dongle takes isn't known (question 6).
const FPS_CABLE: f32 = 30.0;
const FPS_AIR: f32 = 10.0;
const KEEPALIVE_AIR: Duration = Duration::from_secs(10);

const OPTION_KEYS: &str = "key_layout";
const DETECTED: &str = "Detected";
const ANSI: &str = "ANSI";
const ISO: &str = "ISO";
const OPTION_ON_EXIT: &str = "on_exit";
const KEEP: &str = "Keep the last colours";
const ONE_COLOUR: &str = "One colour";
const OPTION_EXIT_COLOUR: &str = "exit_colour";
const WHITE: Rgb = Rgb::new(0xFF, 0xFF, 0xFF);

/// What a keyboard may be sent ([`allowed`]).
struct Keyboard {
    model: &'static Model,
    /// The LEDs of its layout.
    leds: BTreeSet<u8>,
    most: usize,
    /// Set only while Candela stops: the colour that stays.
    last: Option<Rgb>,
}

impl Gate for Keyboard {
    fn allows(&self, p: &[u8; 64]) -> bool {
        allowed(p, self)
    }
}

/// The allow-list. No `50` (save), no other `51` than one static colour at the stop, no
/// key bindings, settings, display or receiver messages.
fn allowed(p: &[u8; 64], k: &Keyboard) -> bool {
    let zeros = |from: usize| p[from..].iter().all(|&b| b == 0);
    let claymore = k.model.lights == Lights::Claymore;
    match [p[0], p[1]] {
        STATE => zeros(2),
        LAYOUT => matches!(k.model.lights, Lights::Keys(..)) && zeros(2),
        BATTERY => k.model.battery.is_some() && zeros(2),
        BLOCK | GIVE_BACK | [0x41, 0x01 | 0x03] => claymore && zeros(2),
        COLOURS => {
            let n = usize::from(p[2]);
            let mut ids = p[4..].iter().step_by(4).take(n);
            let known = match k.model.lights {
                Lights::Zones => n == FIVE_ZONES && ids.all(|&id| id == 0),
                _ => (1..=k.most).contains(&n) && ids.all(|id| k.leds.contains(id)),
            };
            known && p[3] == 0 && zeros(4 + 4 * n)
        }
        [0x51, 0x2C] => {
            !claymore
                && k.last.is_some_and(|c| {
                    let one = static_colour(k.model, c);
                    p.starts_with(&one) && zeros(one.len())
                })
        }
        _ => false,
    }
}

/// One live colour on every LED, full brightness (section 4.2).
fn static_colour(model: &Model, c: Rgb) -> Vec<u8> {
    let mut p = vec![0x51, 0x2C, 0, 0, 0, 100, 0, 0];
    if model.lights != Lights::Zones {
        p.push(0x02);
    }
    p.extend([c.r, c.g, c.b]);
    p
}

struct Asleep {
    until: Instant,
    wait: Duration,
}

struct RogKeyboard<I> {
    port: Port<I, Keyboard>,
    info: DeviceInfo,
    /// Whether it says it has ISO keys; `None`: not asked yet, as it slept.
    detected: Option<bool>,
    /// The user's choice.
    iso: Option<bool>,
    block: Block,
    zones: Vec<ZoneInfo>,
    /// The LED of each colour of a frame.
    numbers: Vec<u8>,
    /// The latest frame.
    colours: Option<Vec<Rgb>>,
    /// What each LED shows from Candela, where it was taken.
    shown: Vec<Option<Rgb>>,
    /// Candela's colour may be on the keyboard.
    coloured: bool,
    /// The Claymore is in Candela's hands.
    taken: bool,
    /// It said once that Candela drives its LEDs.
    knows_host: bool,
    /// It takes colours without an echo.
    no_echo: bool,
    missed: u8,
    asleep: Option<Asleep>,
    next_look: Option<Instant>,
    battery: Option<Battery>,
    next_battery: Option<Instant>,
    /// The colour that stays when Candela stops, if the user wants one.
    exit: bool,
    exit_colour: Rgb,
    /// Tests move the clock on.
    ahead: Duration,
}

/// What an open collection answered to [`STATE`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Found {
    Keyboard,
    /// Another collection of the keyboard.
    Pretends,
    Silent,
}

fn port_for<I: HidIo>(io: I, model: &'static Model, way: Way) -> Port<I, Keyboard> {
    let most = if matches!(way, Way::Omni(_)) {
        LEDS_EACH_OMNI
    } else {
        LEDS_EACH
    };
    let gate = Keyboard {
        model,
        leds: BTreeSet::new(),
        most,
        last: None,
    };
    Port::new(io, way, gate, Duration::ZERO)
}

fn try_collection<I: HidIo>(port: &mut Port<I, Keyboard>) -> DeviceResult<Found> {
    Ok(match port.question(&STATE)? {
        Some(Said::Data(p)) if p[4] == PRETENDS => Found::Pretends,
        Some(Said::Data(_)) => Found::Keyboard,
        _ => Found::Silent,
    })
}

impl<I: HidIo> RogKeyboard<I> {
    /// A keyboard whose collection answered as `found`; `release` is its USB release
    /// number, which tells the Claymore's keys.
    fn open(
        port: Port<I, Keyboard>,
        found: Found,
        release: u16,
        info: DeviceInfo,
    ) -> DeviceResult<Self> {
        if found == Found::Pretends || found == Found::Silent && !port.way.by_air() {
            tracing::info!("ASUS ROG keyboard: no answer to the state request (12 00)");
            return Err(DeviceError::Protocol(
                "it doesn't answer when Candela asks for its state".into(),
            ));
        }
        let mut d = Self {
            port,
            info,
            detected: None,
            iso: None,
            block: Block::None,
            zones: Vec::new(),
            numbers: Vec::new(),
            colours: None,
            shown: Vec::new(),
            coloured: false,
            taken: false,
            knows_host: false,
            no_echo: false,
            missed: 0,
            asleep: None,
            next_look: None,
            battery: None,
            next_battery: None,
            exit: false,
            exit_colour: WHITE,
            ahead: Duration::ZERO,
        };
        match d.model().lights {
            Lights::Zones => d.detected = Some(false),
            Lights::Claymore => {
                d.detected = Some(release >> 12 == 2);
                if let Some(Said::Data(p)) = d.port.question(&BLOCK)? {
                    d.block = match u16::from(p[5]) * 2 + u16::from(p[4]) {
                        2 => Block::Right,
                        3 => Block::Left,
                        _ => Block::None,
                    };
                }
            }
            Lights::Keys(..) if found == Found::Keyboard => {
                d.detected = Some(d.ask_iso()?);
            }
            Lights::Keys(..) => {}
        }
        d.lay_out();
        Ok(d)
    }

    fn model(&self) -> &'static Model {
        self.port.gate.model
    }

    fn by_air(&self) -> bool {
        self.port.way.by_air()
    }

    fn now(&self) -> Instant {
        Instant::now() + self.ahead
    }

    /// Whether the keyboard has ISO keys; one that doesn't say is taken for ANSI.
    fn ask_iso(&mut self) -> DeviceResult<bool> {
        Ok(match self.port.question(&LAYOUT)? {
            Some(Said::Data(p)) => ISO_COUNTRIES.contains(&p[5]),
            _ => false,
        })
    }

    fn is_iso(&self) -> bool {
        self.iso.or(self.detected).unwrap_or(false)
    }

    /// The zones for the layout in use.
    fn lay_out(&mut self) {
        let model = self.model();
        let extras = Extras {
            no_strip: model.no_strip,
            wide_space: model.wide_space,
            block: self.block,
        };
        let (map, iso) = match model.lights {
            Lights::Keys(map, iso) => (map, iso),
            Lights::Claymore => (layout::M13, Iso::Claymore),
            Lights::Zones => {
                self.zones = vec![ZoneInfo::new("Keys", FIVE_ZONES, ZoneLayout::Linear)];
                self.numbers = vec![0; FIVE_ZONES];
                self.shown = vec![None; FIVE_ZONES];
                return;
            }
        };
        (self.zones, self.numbers) = layout::zones(map, self.is_iso().then_some(iso), extras);
        self.port.gate.leds = self.numbers.iter().copied().collect();
        self.colours = None;
        self.shown = vec![None; self.numbers.len()];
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
            until: self.now() + wait,
            wait,
        });
        // It wakes with its own lighting.
        self.shown.fill(None);
        self.missed = 0;
    }

    /// Asks whether the keyboard is there and still shows Candela's colours. `false`:
    /// it sleeps.
    fn look(&mut self) -> DeviceResult<bool> {
        self.next_look = Some(self.now() + LOOK_EVERY);
        let said = if self.asleep.is_some() {
            self.port.ask(&STATE, WAKE_WAIT)?
        } else {
            self.port.question(&STATE)?
        };
        let state = match said {
            Some(Said::Data(p)) => p,
            _ if self.by_air() => {
                self.sleeping("no answer");
                return Ok(false);
            }
            Some(Said::No) => {
                return Err(DeviceError::Protocol(
                    "the keyboard refused the state request (FF AA)".into(),
                ));
            }
            None => return Err(DeviceError::Disconnected),
        };
        if state[4] == PRETENDS {
            // It slept while Candela looked for the right collection.
            return Err(DeviceError::Disconnected);
        }
        if self.asleep.take().is_some() {
            tracing::info!("{}: it answers again", self.info.name);
        }
        if self.detected.is_none() {
            let iso = self.ask_iso()?;
            if iso && self.iso.is_none() {
                // Opened afresh, it gets its real keys.
                return Err(DeviceError::Disconnected);
            }
            self.detected = Some(iso);
        }
        if state[9] == HOST_DRIVES {
            self.knows_host = true;
        } else if self.knows_host {
            self.shown.fill(None);
            self.taken = false;
        }
        Ok(true)
    }

    /// The first Claymore needs its LEDs switched to the host.
    fn take_over(&mut self) -> DeviceResult<()> {
        if self.taken || self.model().lights != Lights::Claymore {
            return Ok(());
        }
        self.coloured = true;
        for m in TAKE {
            match self.port.question(&m)? {
                Some(Said::Data(_)) => {}
                Some(Said::No) => {
                    return Err(DeviceError::Protocol(
                        "the keyboard refused live colours (FF AA)".into(),
                    ));
                }
                None => return Err(DeviceError::Disconnected),
            }
        }
        self.taken = true;
        Ok(())
    }

    /// The LEDs to set for `frame`, one list for each message.
    fn messages(&self, frame: &[Rgb]) -> Vec<Vec<usize>> {
        let changed: Vec<usize> = (0..frame.len())
            .filter(|&i| self.shown[i] != Some(frame[i]))
            .collect();
        if self.model().lights == Lights::Zones && !changed.is_empty() {
            // The place in the message is the zone: always all five.
            return vec![(0..frame.len()).collect()];
        }
        changed
            .chunks(self.port.gate.most)
            .map(<[usize]>::to_vec)
            .collect()
    }

    /// Sends what changed of the latest frame, and asks for the state and the battery
    /// when they are due.
    fn push(&mut self) -> DeviceResult<()> {
        let Some(frame) = self.colours.clone() else {
            return Ok(());
        };
        let now = self.now();
        if self.asleep.as_ref().is_some_and(|a| now < a.until) {
            return Ok(());
        }
        let due = self.asleep.is_some() || self.next_look.is_none_or(|t| now >= t);
        if due && !self.look()? {
            return Ok(());
        }
        self.take_over()?;
        for set in self.messages(&frame) {
            let mut p = vec![COLOURS[0], COLOURS[1], set.len() as u8, 0];
            for &i in &set {
                let c = frame[i];
                p.extend([self.numbers[i], c.r, c.g, c.b]);
                self.shown[i] = None;
            }
            self.coloured = true;
            let wait = if self.by_air() { ECHO_AIR } else { ECHO_CABLE };
            match self.port.ask(&p, wait)? {
                Some(Said::Data(_)) => self.missed = 0,
                Some(Said::No) if self.by_air() => {
                    self.sleeping("the receiver doesn't reach it");
                    return Ok(());
                }
                Some(Said::No) => {
                    return Err(DeviceError::Protocol(
                        "the keyboard refused colours (FF AA)".into(),
                    ));
                }
                None if self.no_echo => {}
                None => {
                    self.missed += 1;
                    if self.missed >= MISSES {
                        if !self.look()? {
                            return Ok(());
                        }
                        // It is there, but doesn't echo colours in time.
                        self.no_echo = true;
                        self.missed = 0;
                    }
                    // Not counted as shown: the next frame sends them again.
                    continue;
                }
            }
            for i in set {
                self.shown[i] = Some(frame[i]);
            }
        }
        if self.next_battery.is_none_or(|t| self.now() >= t) {
            self.read_battery()?;
        }
        Ok(())
    }

    /// A keyboard that says nothing about it keeps the last level.
    fn read_battery(&mut self) -> DeviceResult<()> {
        let Some(at) = self.model().battery else {
            return Ok(());
        };
        self.next_battery = Some(self.now() + BATTERY_EVERY);
        if let Some(Said::Data(p)) = self.port.ask(&BATTERY, WAKE_WAIT)?
            && p[at] <= 100
        {
            self.battery = Some(Battery {
                percent: p[at],
                charging: p[8] == 1,
            });
        }
        Ok(())
    }
}

impl<I: HidIo> Device for RogKeyboard<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        let mut caps = if self.by_air() {
            Capabilities::live(FPS_AIR).with_keepalive(KEEPALIVE_AIR)
        } else {
            Capabilities::live(FPS_CABLE)
        }
        .with_note("Untested. Nothing is saved on the keyboard.");
        let lights = self.model().lights;
        if lights != Lights::Claymore {
            caps = caps.with_note(
                "Its own lighting returns when it is switched off and on or its profile is changed.",
            );
        }
        if self.is_iso() && matches!(lights, Lights::Keys(_, Iso::WithoutEnter)) {
            caps = caps.with_note("Enter and the # key aren't lit on ISO keyboards yet.");
        }
        caps
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.colours = None;
        self.shown.fill(None);
        self.asleep = None;
        self.next_look = None;
        self.missed = 0;
        self.taken = false;
        self.take_over()
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        let n = self.numbers.len();
        if colors.len() != n {
            return Err(DeviceError::Protocol(format!(
                "expected {n} colours, got {}",
                colors.len()
            )));
        }
        self.colours = Some(colors.to_vec());
        self.push()
    }

    /// Looks whether a wireless keyboard slept, and sends what it lacks.
    fn keepalive(&mut self) -> DeviceResult<()> {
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

    fn options(&self) -> Vec<DeviceOption> {
        let mut out = Vec::new();
        if self.model().lights != Lights::Zones {
            let value = match self.iso {
                None => DETECTED,
                Some(false) => ANSI,
                Some(true) => ISO,
            };
            out.push(
                DeviceOption::choice(
                    OPTION_KEYS,
                    "Keyboard layout",
                    "Which keys the keyboard has, if it was detected wrong.",
                    &[DETECTED, ANSI, ISO],
                    value,
                    DETECTED,
                )
                .in_group(OPTION_GROUP_LAYOUT),
            );
        }
        if self.model().lights != Lights::Claymore {
            out.push(
                DeviceOption::choice(
                    OPTION_ON_EXIT,
                    "When Candela stops",
                    "What the keyboard shows until it is switched off and on or its profile is \
                     changed.",
                    &[KEEP, ONE_COLOUR],
                    if self.exit { ONE_COLOUR } else { KEEP },
                    KEEP,
                )
                .in_group(OPTION_GROUP_LIGHTING),
            );
            if self.exit {
                out.push(
                    DeviceOption::color(
                        OPTION_EXIT_COLOUR,
                        "Colour",
                        "The colour that stays when Candela stops.",
                        self.exit_colour,
                        WHITE,
                    )
                    .in_group(OPTION_GROUP_LIGHTING),
                );
            }
        }
        out
    }

    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        if key == OPTION_EXIT_COLOUR && self.model().lights != Lights::Claymore {
            // Also while it isn't offered: saved settings come in any order.
            self.exit_colour = serde_json::from_value(value.clone())
                .map_err(|_| DeviceError::Unsupported("not a colour".into()))?;
            return Ok(());
        }
        let checked = self
            .options()
            .iter()
            .find(|o| o.key == key)
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?
            .check(value)?;
        let text = checked.as_str().unwrap_or_default();
        if key == OPTION_ON_EXIT {
            self.exit = text == ONE_COLOUR;
            return Ok(());
        }
        self.iso = match text {
            ANSI => Some(false),
            ISO => Some(true),
            _ => None,
        };
        self.lay_out();
        Ok(())
    }

    fn sleep_lighting(&self) -> SleepLighting {
        let show = SleepLighting::off_and_dim();
        if self.model().lights == Lights::Claymore {
            show.with_effect("own", "Its own lighting")
        } else {
            show
        }
    }

    fn show_sleep(&mut self, show: &SleepShow<'_>) -> DeviceResult<()> {
        match *show {
            SleepShow::Effect("own") => self.stop(),
            _ => sleep::show_as_frames(self, show),
        }
    }

    fn stop(&mut self) -> DeviceResult<()> {
        self.colours = None;
        self.shown.fill(None);
        self.taken = false;
        if !std::mem::take(&mut self.coloured) || self.asleep.is_some() {
            return Ok(());
        }
        let message = if self.model().lights == Lights::Claymore {
            GIVE_BACK.to_vec()
        } else if self.exit {
            self.port.gate.last = Some(self.exit_colour);
            static_colour(self.model(), self.exit_colour)
        } else {
            return Ok(());
        };
        let said = self.port.question(&message);
        self.port.gate.last = None;
        if !matches!(said?, Some(Said::Data(_))) {
            tracing::info!("{}: no answer to the last message", self.info.name);
        }
        Ok(())
    }
}

/// Opens the keyboard that the entry `supported` stands for.
pub fn open(
    api: &HidApi,
    found: &hidapi::DeviceInfo,
    supported: &SupportedDevice,
) -> Result<Box<dyn Device>, String> {
    let pid = supported.pid.unwrap_or(found.product_id());
    let (model, way) = if pid == asus_omni::PID {
        let model = models::paired(&asus_omni::pairs_of(api, found)?)
            .ok_or("no keyboard that Candela knows is paired with this receiver")?;
        (model, Way::Omni(asus_omni::KEYBOARD_REPORT))
    } else {
        models::find(pid).ok_or("not one of these keyboards")?
    };
    let name = match (model.battery, way) {
        (None, _) => model.name.to_string(),
        (Some(_), Way::Cable) => format!("{} (wired)", model.name),
        (Some(_), _) => format!("{} (wireless)", model.name),
    };
    let failed = |e: DeviceError| format!("ASUS {name}: {e}");
    let mut port = port_for(hid_util::open_device(api, found)?, model, way);
    let mut state = try_collection(&mut port).map_err(failed)?;
    if state != Found::Keyboard {
        // Another collection of the same interface may be the right one.
        for other in twins(api, found, way) {
            let Ok(io) = hid_util::open_device(api, other) else {
                continue;
            };
            let mut p = port_for(io, model, way);
            match try_collection(&mut p) {
                Ok(Found::Keyboard) => {
                    (port, state) = (p, Found::Keyboard);
                    break;
                }
                Ok(Found::Silent) if state == Found::Pretends => {
                    (port, state) = (p, Found::Silent);
                }
                _ => {}
            }
        }
    }
    let id = hid_util::device_id(DRIVER, found);
    let info = describe(found, id, ("ASUS", &name), DeviceKind::Keyboard, DRIVER);
    let d = RogKeyboard::open(port, state, found.release_number(), info).map_err(failed)?;
    Ok(Box::new(d))
}

/// The other vendor collections on `found`'s interface of the same keyboard. The Omni
/// receiver's halves have one each.
fn twins<'a>(api: &'a HidApi, found: &hidapi::DeviceInfo, way: Way) -> Vec<&'a hidapi::DeviceInfo> {
    let mut seen = BTreeSet::from([found.path().to_owned()]);
    let same = |i: &hidapi::DeviceInfo| {
        (i.vendor_id(), i.product_id()) == (found.vendor_id(), found.product_id())
            && (i.interface_number(), i.usage_page()) == (found.interface_number(), 0xFF00)
            && hid_util::physical_key(i) == hid_util::physical_key(found)
    };
    api.device_list()
        .filter(|i| !matches!(way, Way::Omni(_)) && same(i))
        .filter(|i| seen.insert(i.path().to_owned()))
        .collect()
}

#[cfg(test)]
mod tests;

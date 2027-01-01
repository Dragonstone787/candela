//! Lian Li Galahad II LCD (`0416:7391`) and Galahad II Vision (`7395`) lighting: the
//! pump head's two light bars and the AIO's fan-lighting channel, as a Candela
//! lighting device (a [`candela_core::Device`]).
//!
//! **Experimental**, untested on real hardware. Adapted from lian-li-linux
//! `crates/lianli-devices/src/hydroshift_lcd/rgb.rs` and `crates/lianli-shared/src/rgb.rs`
//! (Copyright (c) 2026 sgtaziz, MIT licence): the command layouts; the mode, speed,
//! brightness and direction bytes; the Vision's shorter effect list; the
//! motherboard-sync command and the pump-scope table. Its licence is in the NOTICE file
//! of this crate.
//!
//! # The hardware
//!
//! The pump head is a cube with the square screen in front; its 12 LEDs are two
//! vertical bars on the left and right front edges. On the standard version the fans
//! (8 LEDs each, LED 0 at the top, clockwise) are daisy-chained on the AIO's
//! fan-lighting channel; on the SL-INF version they run off a UNI HUB SL-INF and the
//! channel is empty (the `variant` option). The device's zones, `Pump head` and
//! `Fans`, are laid out like the product (see
//! [`candela_core::products::lianli::galahad_ii`]), with the fans in a row above the
//! pump head, and its drawing places the AIO's LCD picture on the pump head.
//!
//! # Commands
//!
//! Lighting goes out as A-commands (report 1, `01 cmd 00 00 00 len data..`) on the
//! HID interface of the screen:
//! - set pump light `83`, 19 bytes: scope, mode, brightness 0-4, speed 0-4, four RGB
//!   colours, direction, off flag, source (0 the AIO, 1 the motherboard's ARGB
//!   header). L-Connect always sends scope 0 on this AIO;
//!   lian-li-linux's inner/outer/all table (0/1/2) belongs to the Galahad
//!   II Trinity's two rings. Candela sends 0, with 2 as an option;
//! - set fan light `85`, 20 bytes: mode, brightness, speed, four colours, direction,
//!   off flag, source, follow the pump (never set here), fan LEDs (8-50, 24 by
//!   default). The fans get the still colour (mode 3) only: the public drivers number
//!   the fans' other effects differently, and 3 is the one they agree on (third check,
//!   `docs/research/lianli.md` T.4). While the AIO runs one of its own effects the fans
//!   show its first colour, still.
//!
//! No live fan frames (the B-command `14`): no public driver sends them to these AIOs
//! (third check, T.6 and T.7), and the connection's allow-list refuses them. Neither
//! the pump head nor the fans take per-LED colours here.
//!
//! # Nothing is streamed unless asked
//!
//! Nobody knows whether the AIO writes each `83`/`85` command to its flash memory,
//! which wears out. So the default mode, "AIO's own lighting", sends nothing at all
//! (the AIO isn't even opened for it). The AIO's own effects, "Motherboard ARGB" and
//! "Off" are sent when chosen, once after each start, and when one of their options
//! changes (a command identical to the last one on the connection is skipped), never
//! per frame. "Candela colours" sends the pump head's and the fans' colour only when it
//! visibly changes, at most `max_rate` updates a second (one at most: that is
//! FanControl.LianLi's rate, the only one any source gives, third check), and only
//! lighting that stands still ([`OutputMode::Still`]): a moving effect is one colour
//! that fits. The device notes say so in plain words, with the chosen rate. The protocol has no save,
//! flash or EEPROM command, and Candela sends none; `stop` sends nothing at all, so
//! the AIO keeps its last setting. Whether the AIO stores `83`/`85` in flash by
//! itself is open; `docs/research/lianli.md` has the owner's test that would settle
//! it, and until then neither the default rate nor the maximum goes up.
//!
//! # Sharing the AIO with its screen
//!
//! The device uses the AIO's shared connection ([`super::lianli_aio`]) while a mode
//! other than "AIO's own lighting" is chosen, whether or not the screen runs in
//! Candela. Exchanges on it take turns first come, first served, so a colour
//! command or live fan frame waits at most for the one screen frame being sent,
//! never for several, however fast the screen streams (the screen's own thread
//! queues one frame at a time). A small thread of its own (the pacer) runs the AIO's start-up when nobody
//! has (about 12 s; commands chosen meanwhile wait and go out when it is done), then
//! sends throttled colour changes when their turn comes (so the last colour of a fade
//! arrives even when the effect stops changing).
//!
//! # Pump and fan speed
//!
//! The device also has fan channels ([`super::lianli_aio_fans`]): the pump, and the
//! radiator fans unless the SL-INF version is chosen (its fans run off a UNI HUB
//! SL-INF), as the product model says. They use the same connection whatever the
//! lighting mode, and only once the service sets one of them.

use super::lianli_aio::{self, AioConn, CMD_SET_FAN_LIGHT, CMD_SET_PUMP_LIGHT, MODE_STATIC};
use super::lianli_aio_fans::{AioFans, Peek};
use super::lianli_hid_lcd::HOLDERS;
use crate::clock::{Clock, SystemClock};
use crate::transport::hid::{HidapiIo, physical_key, stable_id};
use crate::transport::{HidIo, stable_tail};
use candela_core::products::catalog::ARGB_CHAIN;
use candela_core::with_parts::{Ports, WithParts};
use candela_core::device::OPTION_GROUP_OUTPUT;
use candela_core::products::catalog::GALAHAD2_LCD;
use candela_core::products::lianli::galahad_ii::{self, GalahadIi};
use candela_core::products::{Drawing, Model as BuiltModel, ProductModel};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceOption, DeviceResult,
    FanChannel, FanReading, FanSet, OPTION_GROUP_LIGHTING, OutputMode, Rgb, SensorReading,
    ZoneInfo,
};
use candela_core::Resend;
use serde_json::Value;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub use galahad_ii::{FAN_LEDS, FAN_LEDS_MAX, FAN_LEDS_MIN, PUMP_LEDS};

/// Driver name used in [`SupportedLighting::driver`] and in device ids.
pub const DRIVER: &str = "lianli_aio";

/// How to recognise one device whose lighting (and cooling) Candela drives over
/// its screen's connection, or as a USB device of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SupportedLighting {
    pub driver: &'static str,
    pub vendor: &'static str,
    /// Name of the lighting device.
    pub name: &'static str,
    pub vid: u16,
    pub pid: u16,
    /// Opened as a raw USB device (WinUSB on Windows) rather than as HID.
    pub usb_bulk: bool,
    /// HID: only this interface number, if set (the XC7 ELITE LCD's LEDs are on its
    /// screen's interface 0).
    pub hid_interface: Option<i32>,
    /// Untested on real hardware: only used when experimental drivers are enabled.
    pub experimental: bool,
}

impl SupportedLighting {
    /// Whether this HID entry matches an enumerated HID interface (-1, an unknown
    /// interface number, matches any), as `SupportedLcd::matches_hid`.
    pub fn matches_hid(&self, info: &hidapi::DeviceInfo) -> bool {
        !self.usb_bulk
            && info.vendor_id() == self.vid
            && info.product_id() == self.pid
            && self
                .hid_interface
                .is_none_or(|i| info.interface_number() == i || info.interface_number() == -1)
    }
}

const fn lighting(pid: u16, name: &'static str) -> SupportedLighting {
    SupportedLighting {
        driver: DRIVER,
        vendor: "Lian Li",
        name,
        vid: 0x0416,
        pid,
        usb_bulk: false,
        hid_interface: None,
        experimental: true,
    }
}

/// The AIOs with pump-head lighting (the HydroShift LCD models have none).
pub const SUPPORTED: &[SupportedLighting] = &[
    lighting(0x7391, "Galahad II LCD lighting"),
    lighting(0x7395, "Galahad II Vision lighting"),
];

/// "once", "twice" or "N times" for a rate a second.
fn rate_text(rate: f64) -> String {
    match rate {
        r if (r - 1.0).abs() < 0.01 => "once".into(),
        r if (r - 2.0).abs() < 0.01 => "twice".into(),
        r => format!("{} times", (r * 10.0).round() / 10.0),
    }
}

/// After a failed send, the pacer waits this long before trying again.
const RETRY_AFTER: Duration = Duration::from_millis(250);
/// After this many failed sends in a row (2 s of them) the failure is lasting:
/// frames report it, so the service counts it and starts the device again.
const LASTING_FAILURES: u32 = 8;
/// While sends keep failing, the log says so at most this often.
const WARN_EVERY: Duration = Duration::from_secs(30);

const DEFAULT_RATE: f64 = 1.0;
const MIN_RATE: f64 = 0.2;
/// Once a second at most (third check): no source for a faster one.
const MAX_RATE: f64 = 1.0;
/// Options that are gone (third check). A saved setup that still has them loads: the
/// fans then get the one throttled colour, and the still colour while the AIO runs one
/// of its own effects.
const GONE_OPTIONS: [&str; 2] = ["fan_direct", "fan_effect"];

const OWN: &str = "AIO's own lighting";
const CANDELA: &str = "Candela colours";
const MOTHERBOARD: &str = "Motherboard ARGB";
const OFF: &str = "Off";

/// The AIO's own effects: option label, mode byte, and whether the Vision has it
/// (lian-li-linux's lists). "Voice" (12) is left out: it is a music effect that
/// probably needs audio levels from L-Connect, which Candela doesn't send.
const EFFECTS: [(&str, u8, bool); 15] = [
    ("Static colour", MODE_STATIC, true),
    ("Rainbow", 1, true),
    ("Rainbow morph", 2, true),
    ("Breathing", 4, true),
    ("Runway", 5, true),
    ("Meteor", 6, true),
    ("Ticker tape", 7, false),
    ("Fluctuation", 8, false),
    ("Transmit", 9, false),
    ("Colourful starry night", 10, false),
    ("Static starry night", 11, false),
    ("Big bang", 13, false),
    ("Burst", 14, false),
    ("Colours morph", 15, false),
    ("Bounce", 16, false),
];

/// The pump-light scope byte: L-Connect's 0, or lian-li-linux's 2.
const SCOPES: [(&str, u8); 2] = [("0 (as L-Connect)", 0), ("2 (as lian-li-linux)", 2)];

const SPEEDS: [&str; 5] = ["Slowest", "Slow", "Medium", "Fast", "Fastest"];
const LEVELS: [&str; 5] = ["Lowest", "Low", "Medium", "High", "Highest"];
const DIRECTIONS: [&str; 2] = ["Clockwise", "Counter-clockwise"];
const DEFAULT_COLORS: [Rgb; 4] = [
    Rgb::new(255, 0, 0),
    Rgb::new(0, 255, 0),
    Rgb::new(0, 0, 255),
    Rgb::new(255, 255, 255),
];

const MODE_HELP: &str = "What the pump head and fan lights show. \"AIO's own lighting\" \
    (the default) sends nothing: the AIO keeps whatever it shows now. Nobody knows whether \
    the AIO writes every lighting command to its flash memory, which wears out, so Candela \
    streams nothing unless you choose \"Candela colours\": your effects, with the pump head's \
    and the fans' colour sent only when it visibly changes and at most \"updates per second\" \
    times a second. The AIO's own effects, \"Motherboard ARGB\" (the motherboard's ARGB \
    header drives the lights) and \"Off\" are sent once when chosen.";
const RATE_HELP: &str = "Candela colours only: the most colour updates sent to the AIO per \
    second (one command per zone that changed), once a second at most: each takes one colour, \
    sent as a command the AIO may write to its flash memory, which wears out.";
const COLOR_HELP: &str = "Used by the AIO's own effects (Static colour uses colour 1; not \
    every effect uses all four). Sent once when changed, never per frame.";
const SPEED_HELP: &str = "Speed of the AIO's own effects.";
const BRIGHTNESS_HELP: &str = "Brightness of the AIO's own effects. Candela colours are \
    sent at full brightness; dim them with Candela's brightness.";
const DIRECTION_HELP: &str = "Direction of the AIO's moving effects.";
const SCOPE_HELP: &str = "The first byte of every pump-light command. L-Connect always sends \
    0 on this AIO; lian-li-linux sends 2, from the Galahad II Trinity's two light rings. Try 2 \
    if the pump head ignores Candela.";

/// Which AIO.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Model {
    Lcd,
    Vision,
}

impl Model {
    fn from_pid(pid: u16) -> Option<Self> {
        match pid {
            0x7391 => Some(Model::Lcd),
            0x7395 => Some(Model::Vision),
            _ => None,
        }
    }

    /// The AIO's own name (the connection's name in logs).
    fn aio_name(self) -> &'static str {
        match self {
            Model::Lcd => "Galahad II LCD",
            Model::Vision => "Galahad II Vision",
        }
    }

    fn effects(self) -> impl Iterator<Item = &'static (&'static str, u8, bool)> {
        EFFECTS.iter().filter(move |e| self == Model::Lcd || e.2)
    }

    /// The `mode` option's choices.
    fn mode_labels(self) -> Vec<&'static str> {
        let mut out = vec![OWN, CANDELA];
        out.extend(self.effects().map(|e| e.0));
        out.extend([MOTHERBOARD, OFF]);
        out
    }

    fn mode(self, label: &str) -> Option<Mode> {
        match label {
            OWN => Some(Mode::Own),
            CANDELA => Some(Mode::Candela),
            MOTHERBOARD => Some(Mode::Motherboard),
            OFF => Some(Mode::Off),
            _ => self.effects().find(|e| e.0 == label).map(|e| Mode::Effect(e.1)),
        }
    }
}

/// What the device makes the AIO show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// Send nothing.
    Own,
    /// Candela's effects: the pump head's colour throttled, the fans live or throttled.
    Candela,
    /// One of the AIO's own effects (its mode byte).
    Effect(u8),
    /// The motherboard's ARGB header drives the LEDs.
    Motherboard,
    Off,
}

impl Mode {
    fn label(self) -> &'static str {
        match self {
            Mode::Own => OWN,
            Mode::Candela => CANDELA,
            Mode::Motherboard => MOTHERBOARD,
            Mode::Off => OFF,
            Mode::Effect(b) => EFFECTS.iter().find(|e| e.1 == b).map_or(OWN, |e| e.0),
        }
    }

    /// The device talks to the AIO in this mode.
    fn active(self) -> bool {
        self != Mode::Own
    }
}

/// What one pump or fan command sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Light {
    /// Mode byte: 1 rainbow, 2 rainbow morph, 3 static, 4 breathing, ...
    pub mode: u8,
    /// 0 (lowest) to 4 (highest).
    pub brightness: u8,
    /// 0 (slowest) to 4 (fastest).
    pub speed: u8,
    pub colors: [Rgb; 4],
    /// 0 clockwise, 1 counter-clockwise.
    pub direction: u8,
    pub off: bool,
    /// The motherboard's ARGB header drives the LEDs (source byte 1).
    pub motherboard: bool,
}

impl Light {
    /// A static colour at full brightness.
    pub fn color(c: Rgb) -> Self {
        Self {
            mode: MODE_STATIC,
            brightness: 4,
            speed: 2,
            colors: [c, Rgb::BLACK, Rgb::BLACK, Rgb::BLACK],
            direction: 0,
            off: false,
            motherboard: false,
        }
    }

    /// lian-li-linux's motherboard-sync command: its default effect (static white,
    /// speed 2, brightness 4) with the motherboard as the source.
    pub fn motherboard() -> Self {
        Self {
            motherboard: true,
            ..Self::color(Rgb::WHITE)
        }
    }

    /// LEDs off (the off flag, on a static black).
    pub fn off() -> Self {
        Self {
            off: true,
            ..Self::color(Rgb::BLACK)
        }
    }

    fn put_colors(&self, out: &mut [u8]) {
        for (chunk, c) in out.chunks_exact_mut(3).zip(self.colors) {
            chunk.copy_from_slice(&[c.r, c.g, c.b]);
        }
    }

    /// The 19-byte set-pump-light payload for `scope`.
    pub fn pump_payload(&self, scope: u8) -> [u8; 19] {
        let mut p = [0u8; 19];
        p[0] = scope;
        p[1] = self.mode;
        p[2] = self.brightness.min(4);
        p[3] = self.speed.min(4);
        self.put_colors(&mut p[4..16]);
        p[16] = self.direction;
        p[17] = u8::from(self.off);
        p[18] = u8::from(self.motherboard);
        p
    }

    /// The 20-byte set-fan-light payload for a chain of `leds` fan LEDs.
    pub fn fan_payload(&self, leds: u8) -> [u8; 20] {
        let mut p = [0u8; 20];
        p[0] = self.mode;
        p[1] = self.brightness.min(4);
        p[2] = self.speed.min(4);
        self.put_colors(&mut p[3..15]);
        p[15] = self.direction;
        p[16] = u8::from(self.off);
        p[17] = u8::from(self.motherboard);
        p[18] = 0; // Fans follow the pump: no, both get their own command.
        p[19] = leds;
        p
    }
}

/// Whether the AIO would show `a` and `b` visibly differently: a channel moves by
/// more than 3 steps and more than 6 %, or one is black and the other isn't.
fn visibly_different(a: Rgb, b: Rgb) -> bool {
    if (a == Rgb::BLACK) != (b == Rgb::BLACK) {
        return true;
    }
    [(a.r, b.r), (a.g, b.g), (a.b, b.b)].iter().any(|&(x, y)| {
        let d = x.abs_diff(y);
        d > 3 && f32::from(d) > 0.06 * f32::from(x.max(y))
    })
}

fn average(leds: &[Rgb]) -> Option<Rgb> {
    if leds.is_empty() {
        return None;
    }
    let n = leds.len() as u32;
    let sum = leds.iter().fold([0u32; 3], |s, c| {
        [s[0] + c.r as u32, s[1] + c.g as u32, s[2] + c.b as u32]
    });
    let avg = |v: u32| ((v + n / 2) / n) as u8;
    Some(Rgb::new(avg(sum[0]), avg(sum[1]), avg(sum[2])))
}

/// The user's settings.
#[derive(Clone, Debug, PartialEq)]
struct Settings {
    mode: Mode,
    max_rate: f64,
    colors: [Rgb; 4],
    speed: u8,
    brightness: u8,
    direction: u8,
    /// The pump-light scope byte.
    scope: u8,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            mode: Mode::Own,
            max_rate: DEFAULT_RATE,
            colors: DEFAULT_COLORS,
            speed: 2,
            brightness: 4,
            direction: 0,
            scope: SCOPES[0].1,
        }
    }
}

/// State shared by the device (on its worker thread) and its pacer.
struct State {
    settings: Settings,
    fan_leds: u8,
    /// Something is on the fan channel (not the SL-INF version).
    has_fans: bool,
    /// The AIO connection while the mode is active.
    conn: Option<AioConn>,
    /// The pacer must end.
    stop: bool,
    /// The AIO's start-up is done; colours and frames wait for it.
    ready: bool,
    /// The AIO went away (seen by the pacer); the next frame reports it.
    gone: bool,
    /// Throttled colours per zone (pump head, fans): last sent, latest from the engine.
    sent: [Option<Rgb>; 2],
    wanted: [Option<Rgb>; 2],
    /// When throttled colours were last sent.
    last_send: Option<Instant>,
    /// After a failed send, nothing is retried before this.
    retry_at: Option<Instant>,
    /// Sends that failed in a row, and what the last one said.
    failed: u32,
    failure: Option<String>,
    /// When the log last said that sends fail.
    warned: Option<Instant>,
}

impl State {
    fn interval(&self) -> Duration {
        Duration::from_secs_f64(1.0 / self.settings.max_rate.clamp(MIN_RATE, MAX_RATE))
    }

    /// Ready to send Candela colours.
    fn live(&self) -> bool {
        self.settings.mode == Mode::Candela && self.ready && self.conn.is_some()
    }

    /// Zones whose throttled colour visibly differs from the one last sent.
    fn changed(&self) -> [bool; 2] {
        std::array::from_fn(|z| match (self.sent[z], self.wanted[z]) {
            (_, None) => false,
            (None, Some(_)) => true,
            (Some(s), Some(w)) => visibly_different(s, w),
        })
    }

    /// A visible colour change waits to be sent.
    fn pending(&self) -> bool {
        self.live() && self.changed().contains(&true)
    }

    /// The earliest time the next colour update may go out (`None`: now).
    fn next_slot(&self) -> Option<Instant> {
        self.last_send.map(|t| t + self.interval())
    }

    /// When the pacer has something to send next (`None`: nothing scheduled).
    fn next_due(&self, now: Instant) -> Option<Instant> {
        let due = self.pending().then(|| self.next_slot().unwrap_or(now));
        due.map(|t| self.retry_at.map_or(t, |r| t.max(r)))
    }

    /// Sends whatever is due at `now`: the throttled colours.
    fn flush(&mut self, now: Instant) -> DeviceResult<()> {
        if self.retry_at.is_some_and(|r| now < r) {
            // Waiting to try again. A failure that lasts is said meanwhile too.
            return match &self.failure {
                Some(e) if self.failed >= LASTING_FAILURES => {
                    Err(DeviceError::Io(format!("lighting updates keep failing ({e})")))
                }
                _ => Ok(()),
            };
        }
        let result = self.flush_colours(now);
        self.retry_at = result.is_err().then_some(now + RETRY_AFTER);
        match &result {
            Ok(()) => {
                self.failed = 0;
                self.failure = None;
                self.warned = None;
            }
            Err(e) => {
                self.failed += 1;
                self.failure = Some(e.to_string());
            }
        }
        result
    }

    /// Whether the log should say now that a send failed: the first failure of a
    /// row, then every [`WARN_EVERY`].
    fn warn_due(&mut self, now: Instant) -> bool {
        let due = self.warned.is_none_or(|t| now.saturating_duration_since(t) >= WARN_EVERY);
        if due {
            self.warned = Some(now);
        }
        due
    }

    /// Sends the zones whose colour visibly changed, if the rate allows it at `now`.
    fn flush_colours(&mut self, now: Instant) -> DeviceResult<()> {
        if !self.pending() || self.next_slot().is_some_and(|t| now < t) {
            return Ok(());
        }
        let changed = self.changed();
        let conn = self.conn.clone().expect("pending() checked the connection");
        for (zone, _) in changed.iter().enumerate().filter(|(_, c)| **c) {
            let Some(c) = self.wanted[zone] else { continue };
            let light = Light::color(c);
            if zone == 0 {
                conn.send_rgb(CMD_SET_PUMP_LIGHT, &light.pump_payload(self.settings.scope))?;
            } else {
                conn.send_rgb(CMD_SET_FAN_LIGHT, &light.fan_payload(self.fan_leds))?;
            }
            self.sent[zone] = Some(c);
        }
        self.last_send = Some(now);
        Ok(())
    }

    /// Forgets when a failed send may be tried again: settings changed.
    fn reset_retry(&mut self) {
        self.retry_at = None;
    }

    /// The command for a mode that the AIO runs on its own, if it is one.
    fn hardware_light(&self) -> Option<Light> {
        let s = &self.settings;
        match s.mode {
            Mode::Own | Mode::Candela => None,
            Mode::Motherboard => Some(Light::motherboard()),
            Mode::Off => Some(Light::off()),
            Mode::Effect(mode) => Some(Light {
                mode,
                brightness: s.brightness,
                speed: s.speed,
                colors: if mode == MODE_STATIC {
                    [s.colors[0], Rgb::BLACK, Rgb::BLACK, Rgb::BLACK]
                } else {
                    s.colors
                },
                direction: s.direction,
                off: false,
                motherboard: false,
            }),
        }
    }

    /// The fan channel's command for a mode the AIO runs on its own: the pump
    /// head's, but always the still colour (the first effect colour): the fans' other
    /// effect numbers are not certain (third check).
    fn fan_light(&self) -> Option<Light> {
        let pump = self.hardware_light()?;
        let s = &self.settings;
        Some(Light {
            mode: MODE_STATIC,
            colors: match s.mode {
                Mode::Effect(_) => [s.colors[0], Rgb::BLACK, Rgb::BLACK, Rgb::BLACK],
                _ => pump.colors, // Motherboard or off: the same for both.
            },
            ..pump
        })
    }

    /// Sends the current effect, motherboard or off mode to both zones (held back
    /// until the start-up is done; skipped when the AIO already has it). Nothing
    /// goes to an empty fan channel.
    fn send_hardware_mode(&self) -> DeviceResult<()> {
        let (Some(light), Some(conn)) = (self.hardware_light(), self.conn.as_ref()) else {
            return Ok(());
        };
        conn.send_rgb(CMD_SET_PUMP_LIGHT, &light.pump_payload(self.settings.scope))?;
        if let Some(fans) = self.fan_light().filter(|_| self.has_fans) {
            conn.send_rgb(CMD_SET_FAN_LIGHT, &fans.fan_payload(self.fan_leds))?;
        }
        Ok(())
    }
}

struct Core {
    state: Mutex<State>,
    wake: Condvar,
}

impl Core {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn stopped(&self) -> bool {
        self.lock().stop
    }
}

/// Opens or joins the AIO's shared connection.
type Connector = Arc<dyn Fn() -> DeviceResult<AioConn> + Send + Sync>;

/// The pacer: the AIO's start-up when nobody has run it, then throttled colour
/// changes whose turn has come.
fn pace(core: Arc<Core>, conn: AioConn, clock: Arc<dyn Clock>, name: String) {
    let stopped = || core.stopped();
    if let Err(e) = conn.initialize(&stopped) {
        if !stopped() {
            tracing::warn!("{name}: AIO start-up failed: {e}");
            core.lock().gone = matches!(e, DeviceError::Disconnected);
        }
        return;
    }
    let mut st = core.lock();
    st.ready = true;
    loop {
        if st.stop {
            return;
        }
        let now = clock.now();
        match st.next_due(now) {
            Some(t) if t > now => {
                st = core.wake.wait_timeout(st, t - now).unwrap_or_else(|e| e.into_inner()).0;
            }
            Some(_) => {
                if let Err(e) = st.flush(now) {
                    if matches!(e, DeviceError::Disconnected) {
                        st.gone = true;
                        return;
                    }
                    if st.warn_due(now) {
                        let n = st.failed;
                        tracing::warn!("{name}: lighting update failed ({n} in a row): {e}");
                    }
                }
            }
            None => st = core.wake.wait(st).unwrap_or_else(|e| e.into_inner()),
        }
    }
}

/// A Galahad II LCD or Vision's pump-head and fan lighting.
pub struct AioLighting {
    info: DeviceInfo,
    model: Model,
    /// The AIO's version and pump order, and the zones and drawing they make.
    aio: GalahadIi,
    built: BuiltModel,
    clock: Arc<dyn Clock>,
    connect: Connector,
    core: Arc<Core>,
    pacer: Option<JoinHandle<()>>,
    /// Run the pacer on its own thread (tests may step it with `tick` instead).
    threaded: bool,
    started: bool,
    /// Pump and fan speed, independent of the lighting mode.
    fans: AioFans,
}

impl AioLighting {
    fn new(
        mut info: DeviceInfo,
        model: Model,
        clock: Arc<dyn Clock>,
        connect: Connector,
        peek: Peek,
    ) -> Self {
        let aio = GalahadIi::default();
        if model == Model::Lcd {
            info.product = Some(GALAHAD2_LCD.to_string());
        }
        let fans = AioFans::new(model.aio_name(), &info.id, Arc::clone(&clock), Arc::clone(&connect), peek);
        Self {
            fans,
            info,
            model,
            built: aio.model(),
            aio,
            clock,
            connect,
            core: Arc::new(Core {
                state: Mutex::new(State {
                    settings: Settings::default(),
                    fan_leds: FAN_LEDS as u8,
                    has_fans: true,
                    conn: None,
                    stop: false,
                    ready: false,
                    gone: false,
                    sent: [None; 2],
                    wanted: [None; 2],
                    last_send: None,
                    retry_at: None,
                    failed: 0,
                    failure: None,
                    warned: None,
                }),
                wake: Condvar::new(),
            }),
            pacer: None,
            threaded: true,
            started: false,
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.core.lock()
    }

    /// Ties the drawing to the AIO's LCD: its id, and an id prefix to look for when
    /// that one isn't running.
    fn with_lcd(mut self, lcd: String, lcd_match: String) -> Self {
        self.aio.lcd = Some(lcd);
        self.aio.lcd_match = Some(lcd_match);
        self.built = self.aio.model();
        self
    }

    /// Rebuilds the zones and drawing after the AIO's setup changed.
    fn rebuild(&mut self) {
        self.built = self.aio.model();
        // Nothing goes to the fan-lighting channel when nothing lit is on it.
        let has_fans = self.aio.lit_fans();
        self.lock().has_fans = has_fans;
    }

    /// Opens or joins the AIO's connection, queues the current mode and starts the
    /// pacer. Undone again on failure.
    fn activate(&mut self) -> DeviceResult<()> {
        let conn = (self.connect)()?;
        {
            let mut st = self.lock();
            st.conn = Some(conn.clone());
            st.stop = false;
            st.gone = false;
            st.ready = conn.is_ready();
            st.sent = [None; 2];
            st.wanted = [None; 2];
            st.last_send = None;
            st.reset_retry();
            let queued = st.send_hardware_mode();
            drop(st);
            if let Err(e) = queued {
                self.deactivate();
                return Err(e);
            }
        }
        if self.threaded {
            let (core, clock) = (Arc::clone(&self.core), Arc::clone(&self.clock));
            let name = self.info.name.clone();
            let spawned = std::thread::Builder::new()
                .name(format!("aio-lighting-{}", self.model.aio_name()))
                .spawn(move || pace(core, conn, clock, name));
            match spawned {
                Ok(t) => self.pacer = Some(t),
                Err(e) => {
                    self.deactivate();
                    return Err(DeviceError::Io(format!("cannot start the lighting thread: {e}")));
                }
            }
        }
        Ok(())
    }

    /// Ends the pacer, drops commands still held back and lets go of the connection
    /// (the AIO closes unless its screen holds it). Sends nothing.
    fn deactivate(&mut self) {
        self.lock().stop = true;
        self.core.wake.notify_all();
        if let Some(t) = self.pacer.take() {
            let _ = t.join();
        }
        let mut st = self.lock();
        if let Some(conn) = st.conn.take() {
            conn.forget_pending_rgb();
        }
        st.stop = false;
        st.ready = false;
        st.sent = [None; 2];
        st.wanted = [None; 2];
        st.last_send = None;
        st.reset_retry();
    }

    /// Applies new settings; while running, opens or lets go of the AIO and sends
    /// what changed. On failure the old settings stay.
    fn apply(&mut self, new: Settings) -> DeviceResult<()> {
        let old = std::mem::replace(&mut self.lock().settings, new.clone());
        if !self.started {
            return Ok(());
        }
        let result = match (old.mode.active(), new.mode.active()) {
            (false, true) => self.activate(),
            (true, false) => {
                self.deactivate();
                Ok(())
            }
            (true, true) => {
                let mut st = self.lock();
                if new.mode != old.mode {
                    // The next frame's colours go out afresh.
                    st.sent = [None; 2];
                    st.reset_retry();
                }
                st.send_hardware_mode()
            }
            (false, false) => Ok(()),
        };
        self.core.wake.notify_all();
        if let Err(e) = &result {
            let mut st = self.lock();
            st.settings = old;
            // Frames do no I/O in the AIO's own modes, so report it with the next one.
            st.gone |= matches!(e, DeviceError::Disconnected);
        }
        result
    }

    /// One step of the pacer, for tests that don't run its thread: the start-up if
    /// it isn't done, then the throttled colours that are due.
    #[cfg(test)]
    fn tick(&mut self) -> DeviceResult<()> {
        let conn = self.lock().conn.clone();
        let Some(conn) = conn else {
            return Ok(());
        };
        conn.initialize(&|| false)?;
        let now = self.clock.now();
        let mut st = self.lock();
        st.ready = true;
        st.flush(now)
    }
}

impl Drop for AioLighting {
    fn drop(&mut self) {
        self.deactivate();
    }
}

impl Device for AioLighting {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.built.zones
    }

    fn drawing(&self) -> Option<Drawing> {
        let mut drawing = self.built.drawing.clone();
        if self.model == Model::Vision {
            // Drawn as the LCD's pump head: the Vision's isn't modelled yet.
            drawing.product.id = "lianli.galahad2_vision".into();
            drawing.product.name = "Galahad II Vision".into();
            drawing.exact = false;
        }
        Some(drawing)
    }

    fn capabilities(&self) -> Capabilities {
        let st = self.lock();
        let (rate, has_fans) = (st.settings.max_rate, st.has_fans);
        drop(st);
        let fans = if !has_fans {
            "Fans: on the SL-INF version they run off their own UNI HUB SL-INF, which is a \
             device of its own here, so their lighting and its smoothness are that hub's."
                .to_string()
        } else {
            format!(
                "Fans: one colour for all their LEDs, throttled like the pump head's (at most {} \
                 a second). With one of the AIO's own effects they show its first colour, still.",
                rate_text(rate)
            )
        };
        Capabilities {
            // Frames (all LEDs) only once the lighting stands still, of which each
            // zone's mean goes out throttled.
            output: OutputMode::Still { min_interval_ms: (1000.0 / rate.clamp(MIN_RATE, MAX_RATE)).round() as u32 },
            keepalive_ms: None,
            notes: vec![
                "Experimental: not yet tested on real hardware.".into(),
                "Sends nothing until you choose a lighting mode in its options; by default the \
                 AIO keeps its own lighting."
                    .into(),
                format!(
                    "Pump head: it can only show one colour at a time (its LEDs can't be set one \
                     by one), and every colour is a command the AIO may write to its flash \
                     memory, which wears out; nobody knows whether it does. So with Candela \
                     colours it gets still colours only, at most {} a second (Updates per \
                     second) and only when its colour visibly changes: a moving effect shows as \
                     one colour that stands still. The AIO's own effects run smoothly on the AIO \
                     and are sent once when chosen.",
                    rate_text(rate)
                ),
                fans,
                "Shares the USB connection with the AIO's screen: they take turns, first come \
                 first served, so a lighting update waits at most for the one screen frame \
                 being sent, never for several. The first command waits \
                 until the AIO has started, about 12 s after Candela opens it."
                    .into(),
                "Fans: set the number of LEDs on the AIO's fan chain, 8 per fan (24 for three \
                 fans, 16 for two); it goes out with the fan lighting. On the SL-INF version the \
                 fans run off their own UNI HUB: choose that version in LED layout and nothing \
                 goes to the fan channel."
                    .into(),
                "Pump and fan speed are fan-control channels (Pump, and Fans unless the \
                 SL-INF version's fans run off a UNI HUB). Nothing is sent to them, and the \
                 AIO isn't opened for them, until you choose a mode in Fan control, and no \
                 speed before the AIO has answered. The pump never runs below 50 %; a speed is \
                 sent when it changes and again every 15 s. The fans can't be handed to the \
                 motherboard. Whether the AIO keeps a speed without power is known for the \
                 Trinity only."
                    .into(),
            ],
        }
    }

    /// It isn't known which of its lighting commands the AIO writes to its memory.
    fn lend_ports(&self) -> Result<usize, String> {
        Err("the AIO may keep a changed LED count in its memory; set the count here and look at the lights instead".into())
    }

    fn set_zone_size(&mut self, zone: usize, led_count: usize) -> DeviceResult<()> {
        // Checks the zone and the count (8-50 LEDs, only with something on the
        // channel); the rings follow the count.
        self.aio.resize(zone, led_count)?;
        self.rebuild();
        let mut st = self.lock();
        st.fan_leds = led_count as u8;
        let result = if st.settings.mode == Mode::Candela {
            // Sent again with the new count when its turn comes.
            st.sent[1] = None;
            Ok(())
        } else {
            // The pump command is unchanged and skipped.
            st.send_hardware_mode()
        };
        if let Err(e) = &result {
            st.gone |= matches!(e, DeviceError::Disconnected);
        }
        drop(st);
        self.core.wake.notify_all();
        result
    }

    fn start(&mut self) -> DeviceResult<()> {
        if self.started {
            return Ok(());
        }
        if self.lock().settings.mode.active() {
            self.activate()?;
        }
        self.started = true;
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        let mut st = self.lock();
        // Also when the screen or fan control found the connection dead.
        if st.gone || st.conn.as_ref().is_some_and(AioConn::is_gone) {
            return Err(DeviceError::Disconnected);
        }
        if st.settings.mode != Mode::Candela || st.conn.is_none() {
            return Ok(());
        }
        let (pump, fans) = colors.split_at(PUMP_LEDS.min(colors.len()));
        st.wanted = [average(pump), average(fans)];
        st.flush(self.clock.now())?;
        drop(st);
        // The pacer works out when the next throttled change is due.
        self.core.wake.notify_all();
        Ok(())
    }

    /// None from the service: the pacer sends the colours itself, which may go to the
    /// AIO's flash, only when they change.
    fn resend(&self) -> Resend {
        Resend::NEVER
    }

    fn options(&self) -> Vec<DeviceOption> {
        let s = self.lock().settings.clone();
        let lighting = |o: DeviceOption| o.in_group(OPTION_GROUP_LIGHTING);
        let mut out = vec![
            lighting(DeviceOption::choice(
                "mode",
                "Lighting",
                MODE_HELP,
                &self.model.mode_labels(),
                s.mode.label(),
                OWN,
            )),
            DeviceOption::number(
                "max_rate",
                "Candela colours: updates per second",
                RATE_HELP,
                (MIN_RATE, MAX_RATE, 0.1),
                "/s",
                s.max_rate,
                DEFAULT_RATE,
            )
            .in_group(OPTION_GROUP_OUTPUT),
        ];
        for (i, (c, d)) in s.colors.iter().zip(DEFAULT_COLORS).enumerate() {
            out.push(lighting(DeviceOption::color(
                format!("color_{}", i + 1),
                format!("Effect colour {}", i + 1),
                COLOR_HELP,
                *c,
                d,
            )));
        }
        let scopes: Vec<&str> = SCOPES.iter().map(|e| e.0).collect();
        let scope = SCOPES.iter().find(|e| e.1 == s.scope).map_or(SCOPES[0].0, |e| e.0);
        out.extend([
            lighting(DeviceOption::choice(
                "speed",
                "Effect speed",
                SPEED_HELP,
                &SPEEDS,
                SPEEDS[s.speed as usize],
                SPEEDS[2],
            )),
            lighting(DeviceOption::choice(
                "brightness",
                "Effect brightness",
                BRIGHTNESS_HELP,
                &LEVELS,
                LEVELS[s.brightness as usize],
                LEVELS[4],
            )),
            lighting(DeviceOption::choice(
                "direction",
                "Effect direction",
                DIRECTION_HELP,
                &DIRECTIONS,
                DIRECTIONS[s.direction as usize],
                DIRECTIONS[0],
            )),
            DeviceOption::choice("pump_scope", "Pump light scope byte", SCOPE_HELP, &scopes, scope, SCOPES[0].0),
        ]);
        // The physical setup: version (what is on the fan channel), pump LED order.
        out.extend(self.aio.options());
        out
    }

    fn set_option(&mut self, key: &str, value: &Value) -> DeviceResult<()> {
        if self.aio.has_option(key) {
            self.aio.set_option(key, value)?;
            self.rebuild();
            // The fan channel may have gained or lost its fans.
            let mut st = self.lock();
            st.sent[1] = None;
            st.reset_retry();
            let result = st.send_hardware_mode();
            st.gone |= matches!(&result, Err(DeviceError::Disconnected));
            drop(st);
            self.core.wake.notify_all();
            return result;
        }
        if GONE_OPTIONS.contains(&key) {
            // From a saved setup older than the third check: nothing to set.
            return Ok(());
        }
        let opt = self
            .options()
            .into_iter()
            .find(|o| o.key == key)
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
        let v = opt.check(value)?;
        let text = v.as_str().unwrap_or_default();
        let index = |list: &[&str]| list.iter().position(|l| *l == text).unwrap_or(0) as u8;
        let mut new = self.lock().settings.clone();
        match key {
            "mode" => new.mode = self.model.mode(text).unwrap_or(Mode::Own),
            "max_rate" => new.max_rate = v.as_f64().unwrap_or(DEFAULT_RATE),
            "speed" => new.speed = index(&SPEEDS),
            "brightness" => new.brightness = index(&LEVELS),
            "direction" => new.direction = index(&DIRECTIONS),
            "pump_scope" => new.scope = SCOPES.iter().find(|e| e.0 == text).map_or(SCOPES[0].1, |e| e.1),
            color => {
                let i = color
                    .strip_prefix("color_")
                    .and_then(|n| n.parse::<usize>().ok())
                    .filter(|n| (1..=4).contains(n))
                    .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
                new.colors[i - 1] = Rgb::from_hex(text).unwrap_or(DEFAULT_COLORS[i - 1]);
            }
        }
        self.apply(new)
    }

    fn fan_channels(&self) -> Vec<FanChannel> {
        // The pump, and the radiator fans unless the SL-INF version's run off a UNI
        // HUB (commands to `fans` are still taken, for its exit setting). The
        // emergency service rescues them with one set: fan control opens the AIO for
        // it and sends it once the AIO has started, and the release waits for that
        // (`the_emergency_service_rescues_both_channels_with_one_set`).
        self.aio.fan_channels().into_iter().map(FanChannel::rescued_by_one_set).collect()
    }

    fn set_fan(&mut self, channel: &str, set: FanSet) -> DeviceResult<()> {
        self.fans.set(channel, set)
    }

    fn fan_readings(&mut self) -> Vec<FanReading> {
        let lighting = self.lock().conn.clone();
        self.fans.readings(lighting)
    }

    fn sensor_readings(&mut self) -> Vec<SensorReading> {
        let lighting = self.lock().conn.clone();
        self.fans.sensors(lighting)
    }

    fn sleep_lighting(&self) -> candela_core::SleepLighting {
        // Any command may be written to flash (see the module docs): none before a sleep.
        candela_core::SleepLighting::none(candela_core::sleep::NOTE_SAVES_EVERY_COMMAND)
    }

    fn stop(&mut self) -> DeviceResult<()> {
        // Nothing is sent: the AIO keeps the last setting. Fan control is not the
        // lighting's to stop: the service releases its channels itself.
        self.deactivate();
        self.started = false;
        Ok(())
    }
}

/// The lighting device for one matched HID interface. Nothing is opened here: the
/// device opens (or joins) the AIO's connection only once its mode asks for it.
pub fn open(info: &hidapi::DeviceInfo, entry: &'static SupportedLighting) -> DeviceResult<Box<dyn Device>> {
    let model = Model::from_pid(entry.pid)
        .ok_or_else(|| DeviceError::Unsupported(format!("no lighting on {:04x}:{:04x}", entry.vid, entry.pid)))?;
    let serial = info
        .serial_number()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let path = info.path().to_owned();
    let device_info = DeviceInfo {
        id: stable_id(DRIVER, info),
        name: entry.name.to_string(),
        vendor: entry.vendor.to_string(),
        kind: DeviceKind::Cooler,
        driver: DRIVER.to_string(),
        location: path.to_string_lossy().into_owned(),
        serial: serial.clone(),
        firmware: None,
        product: None,
    };
    // The AIO's screen has the id its driver gives it from the same interface
    // (`lianli_hid_lcd::open`); the prefix finds it if it came from another one.
    let lcd_prefix = format!("{}:{:04x}:{:04x}:", super::lianli_hid_lcd::DRIVER, entry.vid, entry.pid);
    let lcd = format!("{lcd_prefix}{}", stable_tail(serial.as_deref(), &path.to_string_lossy()));
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let key = physical_key(info);
    let peek_key = key.clone();
    let peek: Peek = Arc::new(move || lianli_aio::existing(&peek_key));
    let aio_clock = Arc::clone(&clock);
    let connect: Connector = Arc::new(move || {
        lianli_aio::connect(&key, model.aio_name(), entry.pid, Arc::clone(&aio_clock), || {
            HidapiIo::open_path(&path, HOLDERS).map(|h| Box::new(h) as Box<dyn HidIo>)
        })
    });
    let lighting =
        AioLighting::new(device_info, model, clock, connect, peek).with_lcd(lcd, lcd_prefix);
    Ok(with_parts(lighting))
}

/// The AIO with the shared parts setup on its fan channel while it is set to
/// "Custom" fans (other ARGB fans on the AIO's fan lighting cable: a plain run,
/// `generic.argb_chain`); with its own fans, no setup. The fan LED count goes
/// through [`Device::set_zone_size`] with its limits (8 to 50), as before.
fn with_parts(lighting: AioLighting) -> Box<dyn Device> {
    Box::new(WithParts::new(Box::new(lighting), Ports::resizable().only_product(ARGB_CHAIN)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::{LcdDevice, LcdInfo, LcdShape};
    use crate::drivers::lianli_aio::testing::{answering, connect_mock, rgb_writes};
    use crate::drivers::lianli_aio::{
        A_HEADER, CMD_GET_FIRMWARE, CMD_HANDSHAKE, REPORT_A, REPORT_B,
    };
    use candela_core::ZoneLayout;
    use candela_core::layout::device_space_points;
    use crate::drivers::lianli_hid_lcd::{LianLiHidLcd, SIZE};
    use crate::frame::Frame;
    use crate::transport::mock::{Event, MockBus};
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;

    const RED: Rgb = Rgb::new(255, 0, 0);
    const GREEN: Rgb = Rgb::new(0, 255, 0);
    const BLUE: Rgb = Rgb::new(0, 0, 255);

    struct Rig {
        bus: MockBus,
        opens: Arc<AtomicUsize>,
        key: String,
    }

    impl Rig {
        fn new(key: &str) -> Self {
            let bus = MockBus::new();
            answering(&bus);
            Self {
                bus,
                opens: Arc::new(AtomicUsize::new(0)),
                key: format!("test:{key}"),
            }
        }

        fn connector(&self) -> Connector {
            let (bus, key, opens) = (self.bus.clone(), self.key.clone(), Arc::clone(&self.opens));
            Arc::new(move || connect_mock(&key, &bus, &opens))
        }

        /// A lighting device whose pacer the test steps with `tick`.
        fn lighting(&self, model: Model) -> AioLighting {
            let mut d = self.threaded(model, self.bus.clock());
            d.threaded = false;
            d.fans.threaded = false;
            d
        }

        fn threaded(&self, model: Model, clock: Arc<dyn Clock>) -> AioLighting {
            let entry = SUPPORTED.iter().find(|e| Model::from_pid(e.pid) == Some(model)).unwrap();
            let info = DeviceInfo {
                id: format!("{DRIVER}:0416:{:04x}:test", entry.pid),
                name: entry.name.into(),
                vendor: entry.vendor.into(),
                kind: DeviceKind::Cooler,
                driver: DRIVER.into(),
                location: "mock".into(),
                serial: None,
                firmware: None,
                product: None,
            };
            let key = self.key.clone();
            let peek: Peek = Arc::new(move || lianli_aio::existing(&key));
            AioLighting::new(info, model, clock, self.connector(), peek)
        }

        fn screen(&self) -> LianLiHidLcd {
            let conn = connect_mock(&self.key, &self.bus, &self.opens).unwrap();
            let info = LcdInfo {
                id: "lianli_hid_lcd:test".into(),
                name: "Galahad II LCD".into(),
                vendor: "Lian Li".into(),
                driver: "lianli_hid_lcd".into(),
                location: "mock".into(),
                serial: None,
                firmware: None,
                width: SIZE,
                height: SIZE,
                shape: LcdShape::Rectangle,
            };
            LianLiHidLcd::with_connection(info, conn, self.bus.clock())
        }

        fn opens(&self) -> usize {
            self.opens.load(Ordering::SeqCst)
        }

        fn rgb(&self) -> Vec<(u8, Vec<u8>)> {
            rgb_writes(&self.bus)
        }

        /// How many live fan frames (B-command `14`) were written: none since the third
        /// check.
        fn live_frames(&self) -> usize {
            self.bus.hid_writes().iter().filter(|w| w[0] == REPORT_B && w[1] == 0x14).count()
        }

        /// The static fan commands (`85`) written.
        fn fan_commands(&self) -> Vec<Vec<u8>> {
            self.rgb().into_iter().filter(|(c, _)| *c == CMD_SET_FAN_LIGHT).map(|(_, p)| p).collect()
        }
    }

    fn opt(d: &AioLighting, key: &str) -> DeviceOption {
        d.options().into_iter().find(|o| o.key == key).unwrap()
    }

    fn frame(pump: Rgb, fans: Rgb, fan_leds: usize) -> Vec<Rgb> {
        let mut f = vec![pump; PUMP_LEDS];
        f.extend(std::iter::repeat_n(fans, fan_leds));
        f
    }

    /// A pump command with L-Connect's scope byte 0 (the default).
    fn pump(light: Light) -> (u8, Vec<u8>) {
        (CMD_SET_PUMP_LIGHT, light.pump_payload(0).to_vec())
    }

    fn fans(light: Light, leds: u8) -> (u8, Vec<u8>) {
        (CMD_SET_FAN_LIGHT, light.fan_payload(leds).to_vec())
    }

    fn wait_until(what: &str, mut ok: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while !ok() {
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn pump_and_fan_payloads_are_byte_exact() {
        let light = Light {
            mode: 4,
            brightness: 3,
            speed: 1,
            colors: [Rgb::new(1, 2, 3), Rgb::new(4, 5, 6), Rgb::new(7, 8, 9), Rgb::new(10, 11, 12)],
            direction: 1,
            off: false,
            motherboard: false,
        };
        assert_eq!(
            light.pump_payload(2),
            [2, 4, 3, 1, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 1, 0, 0]
        );
        assert_eq!(
            light.fan_payload(24),
            [4, 3, 1, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 1, 0, 0, 0, 24]
        );
        // lian-li-linux's motherboard sync: its default effect, motherboard as the source.
        assert_eq!(
            Light::motherboard().pump_payload(2),
            [2, 3, 4, 2, 255, 255, 255, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]
        );
        assert_eq!(
            Light::motherboard().fan_payload(50),
            [3, 4, 2, 255, 255, 255, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 50]
        );
        assert_eq!(Light::off().pump_payload(2), [2, 3, 4, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0]);
        assert_eq!(Light::off().fan_payload(8), [3, 4, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 8]);
        assert_eq!(
            Light::color(Rgb::new(9, 8, 7)).pump_payload(2),
            [2, 3, 4, 2, 9, 8, 7, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
        );
        let loud = Light { brightness: 9, speed: 200, ..light };
        assert_eq!(&loud.pump_payload(2)[2..4], &[4, 4], "capped at the protocol's 0-4");
        assert_eq!(&loud.fan_payload(24)[1..3], &[4, 4]);
        // Bounce only runs on the pump head's outer ring.
    }

    #[test]
    fn the_default_mode_sends_nothing_and_opens_nothing() {
        let rig = Rig::new("default_sends_nothing");
        let mut d = rig.lighting(Model::Lcd);
        let mode = &d.options()[0];
        assert_eq!((mode.value.as_str(), mode.default.as_str()), (Some(OWN), Some(OWN)));
        d.set_option("color_1", &json!("#00ff00")).unwrap();
        d.start().unwrap();
        d.set_option("speed", &json!("Fast")).unwrap();
        d.set_option("max_rate", &json!(4)).unwrap();
        for i in 0..50u8 {
            d.write_frame(&frame(Rgb::new(i, 0, 0), BLUE, FAN_LEDS)).unwrap();
            d.tick().unwrap();
            rig.bus.clock().sleep(Duration::from_millis(500));
        }
        d.set_zone_size(1, 30).unwrap();
        d.stop().unwrap();
        drop(d);
        assert_eq!(rig.opens(), 0, "the AIO isn't even opened");
        assert!(rig.bus.hid_writes().is_empty());
    }

    #[test]
    fn an_effect_goes_out_once_after_the_start_up_and_again_only_when_changed() {
        let rig = Rig::new("effect_once");
        let mut d = rig.lighting(Model::Lcd);
        d.set_option("mode", &json!("Breathing")).unwrap();
        d.set_option("speed", &json!("Fast")).unwrap();
        d.set_option("color_2", &json!("#102030")).unwrap();
        d.start().unwrap();
        assert_eq!(rig.opens(), 1);
        assert!(rig.bus.hid_writes().is_empty(), "held back until the AIO has started");

        d.tick().unwrap(); // The start-up, then the held-back commands.
        let breathing = Light {
            mode: 4,
            brightness: 4,
            speed: 3,
            colors: [RED, Rgb::new(0x10, 0x20, 0x30), BLUE, Rgb::WHITE],
            direction: 0,
            off: false,
            motherboard: false,
        };
        // The fans get the still colour only, in colour 1 (third check: the fans' other
        // effect numbers aren't certain).
        let still = |l: Light| Light { mode: 3, colors: [RED, Rgb::BLACK, Rgb::BLACK, Rgb::BLACK], ..l };
        let cmds: Vec<u8> = rig.bus.hid_writes().iter().map(|w| w[1]).collect();
        assert_eq!(cmds, vec![CMD_GET_FIRMWARE, CMD_HANDSHAKE, CMD_SET_PUMP_LIGHT, CMD_SET_FAN_LIGHT]);
        assert_eq!(rig.rgb(), vec![pump(breathing), fans(still(breathing), 24)]);
        // The whole report: report 1, the command, the payload length, the payload.
        let report = &rig.bus.hid_writes()[2];
        assert_eq!(report.len(), 64);
        assert_eq!(&report[..A_HEADER], &[REPORT_A, CMD_SET_PUMP_LIGHT, 0, 0, 0, 19]);
        assert_eq!(&report[A_HEADER..A_HEADER + 19], &breathing.pump_payload(0), "scope 0, as L-Connect");
        assert!(report[A_HEADER + 19..].iter().all(|b| *b == 0));

        // Frames never send anything in this mode.
        rig.bus.clear_events();
        for i in 0..20u8 {
            d.write_frame(&frame(Rgb::new(i * 10, 0, 0), GREEN, FAN_LEDS)).unwrap();
            d.tick().unwrap();
            rig.bus.clock().sleep(Duration::from_secs(1));
        }
        assert!(rig.bus.hid_writes().is_empty());

        // An option change sends the effect again; the same value again sends nothing.
        d.set_option("direction", &json!("Counter-clockwise")).unwrap();
        let ccw = Light { direction: 1, ..breathing };
        assert_eq!(rig.rgb(), vec![pump(ccw), fans(still(ccw), 24)]);
        d.set_option("direction", &json!("Counter-clockwise")).unwrap();
        assert_eq!(rig.rgb().len(), 2);

        // Stop sends nothing, and the AIO closes (no screen holds it).
        rig.bus.clear_events();
        d.stop().unwrap();
        assert!(rig.bus.hid_writes().is_empty());
        // A new start opens it again and sends the effect once more after the start-up.
        d.start().unwrap();
        assert_eq!(rig.opens(), 2);
        d.tick().unwrap();
        assert_eq!(rig.rgb(), vec![pump(ccw), fans(still(ccw), 24)]);
    }

    #[test]
    fn candela_colours_are_throttled_and_only_sent_when_visibly_changed() {
        let rig = Rig::new("candela_colours");
        let mut d = rig.lighting(Model::Lcd);
        d.set_option("mode", &json!(CANDELA)).unwrap();
        d.start().unwrap();
        d.write_frame(&frame(RED, BLUE, FAN_LEDS)).unwrap();
        assert!(rig.rgb().is_empty(), "not before the start-up");
        d.tick().unwrap();
        assert_eq!(rig.rgb(), vec![pump(Light::color(RED)), fans(Light::color(BLUE), 24)]);

        // Too small to see: nothing.
        rig.bus.clear_events();
        d.write_frame(&frame(Rgb::new(252, 2, 0), Rgb::new(0, 3, 250), FAN_LEDS)).unwrap();
        d.tick().unwrap();
        assert!(rig.rgb().is_empty());
        // Visible, but within a second of the last update: it waits for its turn.
        d.write_frame(&frame(GREEN, BLUE, FAN_LEDS)).unwrap();
        assert!(rig.rgb().is_empty());
        rig.bus.clock().sleep(Duration::from_millis(500));
        d.tick().unwrap();
        assert!(rig.rgb().is_empty());
        rig.bus.clock().sleep(Duration::from_millis(500));
        d.tick().unwrap();
        assert_eq!(rig.rgb(), vec![pump(Light::color(GREEN))], "only the zone that changed");

        // Within one window the newest colour wins.
        rig.bus.clear_events();
        d.write_frame(&frame(GREEN, Rgb::WHITE, FAN_LEDS)).unwrap();
        d.write_frame(&frame(GREEN, Rgb::new(255, 128, 0), FAN_LEDS)).unwrap();
        rig.bus.clock().sleep(Duration::from_secs(1));
        d.tick().unwrap();
        assert_eq!(rig.rgb(), vec![fans(Light::color(Rgb::new(255, 128, 0)), 24)]);

        // A changing effect at 30 fps for 10 s: about one update a second, never two
        // within a second, at either rate. (Up to the third check 4 a second was the
        // most; now it is one: no source names a faster rate.)
        for (rate, gap) in [(1.0, Duration::from_secs(1)), (0.5, Duration::from_secs(2))] {
            d.set_option("max_rate", &json!(rate)).unwrap();
            rig.bus.clock().sleep(Duration::from_secs(1));
            rig.bus.clear_events();
            let step = Duration::from_millis(33);
            let (mut updates, mut last_at, mut writes) = (Vec::new(), None::<Duration>, 0);
            for i in 0..300u32 {
                let at = step * i;
                let hue = (i * 3 % 256) as u8;
                d.write_frame(&frame(Rgb::new(hue, 255 - hue, 40), Rgb::new(40, hue, 255 - hue), FAN_LEDS))
                    .unwrap();
                d.tick().unwrap();
                let now = rig.rgb().len();
                if now > writes {
                    if let Some(prev) = last_at {
                        assert!(at - prev >= gap - step, "two updates {:?} apart at {rate}/s", at - prev);
                    }
                    last_at = Some(at);
                    updates.push(at);
                    writes = now;
                }
                rig.bus.clock().sleep(step);
            }
            // At most the rate allows; a little under it, since frames come every 33 ms.
            let most = (10.0 * rate) as usize;
            assert!(
                (most * 9 / 10..=most).contains(&updates.len()),
                "{} updates in 10 s at {rate}/s",
                updates.len()
            );
        }
        assert_eq!(rig.live_frames(), 0, "no live fan frames");
    }

    #[test]
    fn the_vision_offers_fewer_effects() {
        let rig = Rig::new("vision_effects");
        let mut vision = rig.lighting(Model::Vision);
        let choices = |d: &AioLighting| match &d.options()[0].kind {
            candela_core::OptionKind::Choice { options } => options.clone(),
            other => panic!("{other:?}"),
        };
        assert_eq!(
            choices(&vision),
            [OWN, CANDELA, "Static colour", "Rainbow", "Rainbow morph", "Breathing", "Runway", "Meteor", MOTHERBOARD, OFF]
        );
        assert!(vision.set_option("mode", &json!("Ticker tape")).is_err());
        vision.set_option("mode", &json!("Meteor")).unwrap();
        let lcd = rig.lighting(Model::Lcd);
        let all = choices(&lcd);
        assert_eq!(all.len(), 4 + EFFECTS.len());
        assert!(all.iter().any(|m| m == "Ticker tape") && all.iter().any(|m| m == "Bounce"));
        assert!(!all.iter().any(|m| m == "Voice"));
        assert_eq!(Model::from_pid(0x7395), Some(Model::Vision));
        assert_eq!(Model::from_pid(0x7398), None, "the HydroShift LCD has no pump lighting");
    }

    #[test]
    fn options_explain_the_flash_caution_and_check_values() {
        let rig = Rig::new("options");
        let mut d = rig.lighting(Model::Lcd);
        let opts = d.options();
        let keys: Vec<&str> = opts.iter().map(|o| o.key.as_str()).collect();
        assert_eq!(
            keys,
            [
                "mode", "max_rate", "color_1", "color_2", "color_3", "color_4", "speed", "brightness",
                "direction", "pump_scope", "variant", "fan_lighting", "pump_order"
            ],
            "no live fan colours and no fan effect any more (third check)"
        );
        // Built-in lighting in the Lighting menu, Candela-colour tuning there too
        // (group output), the physical setup in LED layout, and the scope byte among
        // the driver options.
        let group = |k: &str| opt(&d, k).group;
        for k in ["mode", "color_1", "speed", "brightness", "direction"] {
            assert_eq!(group(k).as_deref(), Some("lighting"), "{k}");
        }
        assert_eq!(group("max_rate").as_deref(), Some("output"));
        for k in ["variant", "pump_order"] {
            assert_eq!(group(k).as_deref(), Some("layout"), "{k}");
        }
        assert_eq!(group("pump_scope"), None);
        assert!(opt(&d, "mode").help.contains("flash"));
        assert!(opt(&d, "max_rate").help.contains("flash"));
        let rate = opt(&d, "max_rate");
        assert_eq!((rate.default.as_f64(), rate.value.as_f64()), (Some(1.0), Some(1.0)));
        assert_eq!(opt(&d, "color_1").default, json!("#ff0000"));
        assert!(d.capabilities().notes.iter().any(|n| n.contains("flash")));
        assert_eq!(d.capabilities().output, OutputMode::Still { min_interval_ms: 1000 }, "no moving effects: it may store every colour");
        // The notes say why the pump head stands still and what the fans get.
        let note = |d: &AioLighting, start: &str| d.capabilities().notes.into_iter().find(|n| n.starts_with(start)).unwrap();
        assert!(note(&d, "Pump head:").contains("at most once a second"), "{}", note(&d, "Pump head:"));
        assert!(note(&d, "Pump head:").contains("one colour at a time"));
        assert!(note(&d, "Fans:").contains("one colour for all their LEDs"));
        assert!(d.set_option("mode", &json!("Disco")).is_err());
        assert!(d.set_option("color_5", &json!("#ffffff")).is_err());
        assert!(d.set_option("color_1", &json!("red")).is_err());
        // A saved rate above one a second (4 was the most before the third check) loads
        // as one.
        d.set_option("max_rate", &json!(4)).unwrap();
        assert_eq!(opt(&d, "max_rate").value, json!(1.0), "clamped");
        d.set_option("max_rate", &json!(0.5)).unwrap();
        assert!(note(&d, "Pump head:").contains("at most 0.5 times a second"));
        assert_eq!(d.capabilities().output, OutputMode::Still { min_interval_ms: 2000 });
        d.set_option("color_3", &json!("#ABCDEF")).unwrap();
        assert_eq!(opt(&d, "color_3").value, json!("#abcdef"));
        // Laid out like the product: two light bars on the pump head, fan rings above.
        assert_eq!(d.zones(), GalahadIi::default().model().zones);
        let zones = d.zones();
        assert_eq!((zones[0].name.as_str(), zones[0].led_count, zones[0].resizable), ("Pump head", 12, None));
        assert_eq!((zones[1].name.as_str(), zones[1].led_count, zones[1].resizable), ("Fans", 24, Some([8, 50])));
        assert!(zones.iter().all(|z| matches!(z.layout, ZoneLayout::Points { .. }) && z.rect.is_some()));
        assert_eq!(d.info().kind, DeviceKind::Cooler);
    }

    #[test]
    fn zones_look_like_the_galahad_ii() {
        let rig = Rig::new("looks");
        let mut d = rig.lighting(Model::Lcd);
        let space = device_space_points(0, d.zones());
        let pump: Vec<[f32; 2]> = space[..12].iter().map(|l| [l.x, l.y]).collect();
        let fan: Vec<[f32; 2]> = space[12..].iter().map(|l| [l.x, l.y]).collect();
        // Two vertical bars of six, left then right, each top to bottom, with the screen
        // between them; centred below the fan row.
        let (left, right) = (pump[0][0], pump[6][0]);
        assert!(pump[..6].iter().all(|p| p[0] == left) && pump[6..].iter().all(|p| p[0] == right));
        assert!(right - left > 0.15, "room for the screen between the bars");
        assert!(((left + right) / 2.0 - 0.5).abs() < 1e-5, "centred");
        assert!(pump[..6].windows(2).all(|w| w[1][1] > w[0][1]), "top to bottom");
        let fans_bottom = fan.iter().map(|p| p[1]).fold(0.0, f32::max);
        assert!(pump.iter().all(|p| p[1] > fans_bottom), "the pump head sits below the fans");
        // Three fan rings across the top.
        let centres: Vec<f32> = fan.chunks(8).map(|r| r.iter().map(|p| p[0]).sum::<f32>() / 8.0).collect();
        assert_eq!(centres.len(), 3);
        assert!(centres.windows(2).all(|w| w[1] > w[0] + 0.25));
        // Resizing reshapes the rings: two fans.
        d.set_zone_size(1, 16).unwrap();
        let two = GalahadIi {
            fan_leds: 16,
            ..Default::default()
        };
        assert_eq!(d.zones()[1], two.model().zones[1]);
        assert_eq!(device_space_points(0, d.zones()).len(), 28);
    }

    #[test]
    fn the_fan_led_count_goes_out_with_the_fan_lighting() {
        let rig = Rig::new("fan_leds");
        let mut d = rig.lighting(Model::Lcd);
        d.set_option("mode", &json!("Rainbow")).unwrap();
        d.start().unwrap();
        d.tick().unwrap();
        rig.bus.clear_events();
        d.set_zone_size(1, 50).unwrap();
        // The fans' command: the effect's first colour, still (third check).
        let still = d.lock().fan_light().unwrap();
        assert_eq!(still.mode, MODE_STATIC);
        assert_eq!(rig.rgb(), vec![fans(still, 50)], "only the fan command changed");
        assert!(d.set_zone_size(1, 7).is_err());
        assert!(d.set_zone_size(1, 51).is_err());
        assert!(d.set_zone_size(0, 12).is_err());
        assert!(d.set_zone_size(2, 12).is_err());
        assert_eq!(d.zones()[1].led_count, 50);
        assert_eq!(d.total_leds(), 62);

        // In Candela colours the fans go out again with the new count.
        d.set_option("mode", &json!(CANDELA)).unwrap();
        d.write_frame(&frame(RED, BLUE, 50)).unwrap();
        rig.bus.clear_events();
        rig.bus.clock().sleep(Duration::from_secs(1));
        d.set_zone_size(1, 30).unwrap();
        d.write_frame(&frame(RED, BLUE, 30)).unwrap();
        assert_eq!(rig.rgb(), vec![fans(Light::color(BLUE), 30)]);

        // (Live fans were set up again for a new count here; since the third check there
        // are none, and the throttled colour goes out with the count instead.)
        rig.bus.clear_events();
        d.set_zone_size(1, 16).unwrap();
        rig.bus.clock().sleep(Duration::from_secs(1));
        d.write_frame(&frame(RED, GREEN, 16)).unwrap();
        assert_eq!(rig.fan_commands(), vec![Light::color(GREEN).fan_payload(16).to_vec()]);
        assert_eq!(rig.live_frames(), 0);
    }

    #[test]
    fn parts_on_custom_fans_send_what_their_led_count_sent() {
        // By hand: 28 LEDs of other ARGB fans.
        let send = |rig: &Rig, d: &mut dyn Device| {
            d.set_option("mode", &json!(CANDELA)).unwrap();
            d.start().unwrap();
            rig.bus.clear_events();
            d.write_frame(&frame(RED, BLUE, 28)).unwrap();
            rig.rgb()
        };
        let plain_rig = Rig::new("parts_plain");
        let mut plain = plain_rig.lighting(Model::Lcd);
        plain.set_option("variant", &json!("Other ARGB fans or strips on the AIO")).unwrap();
        plain.set_zone_size(1, 28).unwrap();
        let want = send(&plain_rig, &mut plain);

        let rig = Rig::new("parts");
        let mut d = with_parts(rig.lighting(Model::Lcd));
        assert!(d.setup().is_none(), "its own fans: no parts");
        d.set_option("variant", &json!("Other ARGB fans or strips on the AIO")).unwrap();
        let setup = d.setup().expect("other fans: parts");
        assert_eq!(setup.limits["limits"][0]["min_leds"], 8);
        assert_eq!(setup.limits["limits"][0]["max_leds"], 50);
        d.set_setup(&json!({ "channels": [{ "devices": [{ "component": "generic.argb.fan120_12", "count": 2 }, { "leds": 4 }] }] }))
            .unwrap();
        let names: Vec<&str> = d.zones().iter().map(|z| z.name.as_str()).collect();
        assert_eq!(names, ["Pump head", "Fans · 1 · ARGB fan 120 mm, 12 LEDs", "Fans · 2 · ARGB fan 120 mm, 12 LEDs", "Fans · 3 · LED strip (4 LEDs)"]);
        assert_eq!(d.total_leds(), 12 + 28);
        assert_eq!(send(&rig, d.as_mut()), want, "the same fan command and colours");
        // The AIO's limits: 8 to 50.
        let e = d.set_setup(&json!({ "channels": [{ "devices": [{ "leds": 4 }] }] })).unwrap_err().to_string();
        assert!(e.contains("at least 8"), "{e}");
        let e = d.set_setup(&json!({ "channels": [{ "devices": [{ "component": "generic.argb.fan140_24", "count": 3 }] }] })).unwrap_err().to_string();
        assert!(e.contains("22 over the 50"), "{e}");
        // Back to its own fans: no parts, its own zones.
        d.set_option("variant", &json!("Standard (stock fans on the AIO)")).unwrap();
        assert!(d.setup().is_none());
        assert_eq!(d.zones()[1].name, "Fans");
        assert!(d.zones()[1].resizable.is_some(), "the stock fans take a count as before");
    }

    #[test]
    fn motherboard_off_and_pump_only_effects() {
        let rig = Rig::new("special_modes");
        let mut d = rig.lighting(Model::Lcd);
        d.start().unwrap();
        d.set_option("mode", &json!(MOTHERBOARD)).unwrap();
        d.tick().unwrap();
        assert_eq!(rig.rgb(), vec![pump(Light::motherboard()), fans(Light::motherboard(), 24)]);
        rig.bus.clear_events();
        d.set_option("mode", &json!(OFF)).unwrap();
        assert_eq!(rig.rgb(), vec![pump(Light::off()), fans(Light::off(), 24)]);
        rig.bus.clear_events();
        d.set_option("mode", &json!("Bounce")).unwrap();
        let w = rig.rgb();
        assert_eq!(w[0].1[..2], [0, 16], "scope 0, as L-Connect");
        // (The fans got the rainbow here before the third check.)
        assert_eq!(w[1].1[0], 3, "the fans get the still colour");
        // Static colour sends colour 1 only.
        rig.bus.clear_events();
        d.set_option("mode", &json!("Static colour")).unwrap();
        let w = rig.rgb();
        assert_eq!(w[0].1, Light { brightness: 4, ..Light::color(RED) }.pump_payload(0));
        // Back to the AIO's own lighting: nothing is sent and the AIO is let go.
        rig.bus.clear_events();
        d.set_option("mode", &json!(OWN)).unwrap();
        assert!(rig.bus.hid_writes().is_empty());
        d.write_frame(&frame(RED, RED, FAN_LEDS)).unwrap();
        assert!(rig.bus.hid_writes().is_empty());
        d.set_option("mode", &json!("Rainbow")).unwrap();
        assert_eq!(rig.opens(), 2, "opened again for the new mode");
    }

    /// Up to the third check the fans could follow the pump head's effect or take one of
    /// six of their own; the sources number those differently, so now the fans get the
    /// still colour only, and a saved `fan_effect` (or `fan_direct`) loads and changes
    /// nothing.
    #[test]
    fn the_fans_get_the_still_colour_and_the_scope_byte_is_an_option() {
        let rig = Rig::new("fan_effects");
        let mut d = rig.lighting(Model::Lcd);
        d.start().unwrap();
        d.set_option("mode", &json!("Meteor")).unwrap();
        d.tick().unwrap();
        let w = rig.rgb();
        assert_eq!((w[0].1[1], w[1].1[0]), (6, 3), "meteor on the pump head, the still colour on the fans");
        assert_eq!(w[1].1[3..6], [255, 0, 0], "in colour 1");
        rig.bus.clear_events();
        for (key, value) in [("fan_effect", json!("Breathing")), ("fan_effect", json!("Bounce")), ("fan_direct", json!(true))] {
            d.set_option(key, &value).unwrap();
        }
        assert!(rig.rgb().is_empty(), "nothing changed");
        assert!(d.options().iter().all(|o| !GONE_OPTIONS.contains(&o.key.as_str())));
        d.set_option("pump_scope", &json!("2 (as lian-li-linux)")).unwrap();
        let w = rig.rgb();
        assert_eq!((w.len(), w[0].1[0]), (1, 2), "the pump command again, with scope 2");
        assert!(d.set_option("pump_scope", &json!("1")).is_err());
    }

    #[test]
    fn the_sl_inf_version_has_nothing_on_the_fan_channel() {
        let rig = Rig::new("variant");
        let mut d = rig.lighting(Model::Lcd);
        d.start().unwrap();
        d.set_option("mode", &json!("Rainbow")).unwrap();
        d.tick().unwrap();
        rig.bus.clear_events();
        d.set_option("variant", &json!("SL-INF (fans on a UNI HUB SL-INF)")).unwrap();
        assert_eq!(d.zones().len(), 1, "the pump head only");
        let notes = d.capabilities().notes;
        assert!(notes.iter().any(|n| n.starts_with("Fans:") && n.contains("UNI HUB SL-INF")), "{notes:?}");
        assert_eq!(d.total_leds(), 12);
        assert!(rig.fan_commands().is_empty(), "nothing goes to the fan channel");
        assert!(d.set_zone_size(1, 24).is_err());
        rig.bus.clear_events();
        d.set_option("mode", &json!("Breathing")).unwrap();
        let w = rig.rgb();
        assert_eq!((w.len(), w[0].0), (1, CMD_SET_PUMP_LIGHT));
        // Candela colours: the pump head only, from a 12-LED frame.
        d.set_option("mode", &json!(CANDELA)).unwrap();
        rig.bus.clear_events();
        d.write_frame(&[RED; 12]).unwrap();
        assert_eq!(rig.rgb(), vec![pump(Light::color(RED))]);
        assert_eq!(rig.live_frames(), 0);
        // Back to the standard version: the fans come back.
        d.set_option("variant", &json!("Standard (stock fans on the AIO)")).unwrap();
        assert_eq!(d.total_leds(), 36);
        let drawing = d.drawing().unwrap();
        assert_eq!(drawing.leds.len(), 36);
        assert!(drawing.exact);
    }

    #[test]
    fn the_drawing_ties_the_lighting_to_the_aios_screen() {
        let rig = Rig::new("drawing");
        let d = rig
            .lighting(Model::Lcd)
            .with_lcd("lianli_hid_lcd:0416:7391:X".into(), "lianli_hid_lcd:0416:7391:".into());
        let drawing = d.drawing().unwrap();
        assert_eq!(drawing.product.id, "lianli.galahad2_lcd");
        let screen = drawing.screen.unwrap();
        assert_eq!(screen.lcd.as_deref(), Some("lianli_hid_lcd:0416:7391:X"));
        assert_eq!(screen.lcd_match.as_deref(), Some("lianli_hid_lcd:0416:7391:"));
        assert_eq!(d.info().product.as_deref(), Some("lianli.galahad2_lcd"));
        let vision = rig.lighting(Model::Vision).drawing().unwrap();
        assert!(!vision.exact, "drawn as the LCD's pump head");
        assert_eq!(vision.product.id, "lianli.galahad2_vision");
    }

    #[test]
    fn screen_and_lighting_share_one_connection_lighting_first() {
        let rig = Rig::new("shared_lighting_first");
        let mut light = rig.lighting(Model::Lcd);
        light.set_option("mode", &json!("Meteor")).unwrap();
        light.start().unwrap();
        let mut screen = rig.screen();
        assert_eq!(rig.opens(), 1, "one handle for both");
        // The screen's start runs the start-up (the lighting's pacer isn't running in
        // this test); the held-back lighting goes out before the screen's settings.
        screen.start().unwrap();
        let cmds: Vec<(u8, u8)> = rig.bus.hid_writes().iter().map(|w| (w[0], w[1])).collect();
        assert_eq!(
            cmds,
            vec![
                (REPORT_A, CMD_GET_FIRMWARE),
                (REPORT_A, CMD_HANDSHAKE),
                (REPORT_A, CMD_SET_PUMP_LIGHT),
                (REPORT_A, CMD_SET_FAN_LIGHT),
                (REPORT_B, 0x0C),
            ]
        );
        assert_eq!(screen.info().firmware.as_deref(), Some("1.6"));
        // The lighting's own start-up step now finds it done: nothing more is written.
        rig.bus.clear_events();
        light.tick().unwrap();
        assert!(rig.bus.hid_writes().is_empty());

        // Stopping the lighting leaves the screen alone.
        light.stop().unwrap();
        drop(light);
        screen.show_frame(&Frame::solid(SIZE, SIZE, [1, 2, 3])).unwrap();
        assert!(rig.bus.hid_writes().iter().all(|w| w[0] == REPORT_B));
        assert!(screen.readings().iter().any(|(k, _)| k == "aio.pump_rpm"));
        assert_eq!(rig.opens(), 1);
        screen.stop().unwrap();
        drop(screen);
        // Everyone let go: the next user opens the AIO again.
        let mut light = rig.lighting(Model::Lcd);
        light.set_option("mode", &json!("Meteor")).unwrap();
        light.start().unwrap();
        assert_eq!(rig.opens(), 2);
    }

    #[test]
    fn screen_and_lighting_share_one_connection_screen_first() {
        let rig = Rig::new("shared_screen_first");
        let mut screen = rig.screen();
        screen.start().unwrap();
        rig.bus.clear_events();
        let mut light = rig.lighting(Model::Lcd);
        light.set_option("mode", &json!("Runway")).unwrap();
        light.start().unwrap();
        assert_eq!(rig.opens(), 1);
        // The AIO has started already: the effect goes out at once, no second start-up.
        let runway = light.lock().hardware_light().unwrap();
        // The fans show the effect's first colour, still (third check).
        let runway_fans = light.lock().fan_light().unwrap();
        let cmds: Vec<u8> = rig.bus.hid_writes().iter().map(|w| w[1]).collect();
        assert_eq!(cmds, vec![CMD_SET_PUMP_LIGHT, CMD_SET_FAN_LIGHT]);
        assert_eq!(rig.rgb(), vec![pump(runway), fans(runway_fans, 24)]);

        // A rescan stops and recreates the lighting while the screen keeps running:
        // the same effect isn't written again on the same connection.
        light.stop().unwrap();
        drop(light);
        rig.bus.clear_events();
        let mut light = rig.lighting(Model::Lcd);
        light.set_option("mode", &json!("Runway")).unwrap();
        light.start().unwrap();
        assert!(rig.bus.hid_writes().is_empty());

        // The screen stops (back to the AIO's own screen); the lighting carries on.
        screen.stop().unwrap();
        drop(screen);
        rig.bus.clear_events();
        light.set_option("speed", &json!("Slowest")).unwrap();
        assert_eq!(rig.rgb().len(), 2);
        assert_eq!(rig.opens(), 1);
    }

    #[test]
    fn a_screen_opened_again_after_a_reseat_gets_a_fresh_connection() {
        let rig = Rig::new("reseat");
        let mut light = rig.lighting(Model::Lcd);
        light.set_option("mode", &json!("Runway")).unwrap();
        light.start().unwrap();
        let mut screen = rig.screen();
        screen.start().unwrap();
        // Reseated: the old handle is dead, and the screen's worker ends.
        rig.bus.fail_hid_writes(1, crate::transport::mock::Fail::Disconnected);
        let picture = Frame::solid(SIZE, SIZE, [1, 2, 3]);
        assert!(matches!(screen.show_frame(&picture), Err(DeviceError::Disconnected)));
        drop(screen);
        // The lighting still holds the dead connection; the screen found again opens
        // the AIO afresh, runs its start-up and draws.
        rig.bus.clear_events();
        let mut screen = rig.screen();
        assert_eq!(rig.opens(), 2);
        screen.start().unwrap();
        screen.show_frame(&picture).unwrap();
        let cmds: Vec<u8> = rig.bus.hid_writes().iter().map(|w| w[1]).collect();
        assert_eq!(cmds[..3], [CMD_GET_FIRMWARE, CMD_HANDSHAKE, 0x0C]);
        assert_eq!(cmds.last(), Some(&0x0E));
        // The lighting learns it with its next command (its worker then finds the
        // AIO again, and joins the screen's connection).
        assert!(matches!(light.set_option("speed", &json!("Fast")), Err(DeviceError::Disconnected)));
        assert!(matches!(light.write_frame(&frame(RED, RED, FAN_LEDS)), Err(DeviceError::Disconnected)));
        drop(light);
        let mut light = rig.lighting(Model::Lcd);
        light.set_option("mode", &json!("Runway")).unwrap();
        light.start().unwrap();
        assert_eq!(rig.opens(), 2);
        let runway = light.lock().hardware_light().unwrap();
        // The fans show the effect's first colour, still (third check).
        let runway_fans = light.lock().fan_light().unwrap();
        assert_eq!(rig.rgb(), vec![pump(runway), fans(runway_fans, 24)]);
    }

    #[test]
    fn after_sleep_the_lighting_goes_out_again_on_the_screens_connection() {
        let rig = Rig::new("woke_screen");
        let mut screen = rig.screen();
        screen.start().unwrap();
        let mut light = rig.lighting(Model::Lcd);
        light.set_option("mode", &json!("Runway")).unwrap();
        light.start().unwrap();
        let runway = light.lock().hardware_light().unwrap();
        // The fans show the effect's first colour, still (third check).
        let runway_fans = light.lock().fan_light().unwrap();
        assert_eq!(rig.rgb(), vec![pump(runway), fans(runway_fans, 24)]);
        // The PC slept (the AIO may have lost its power): the service tells the open
        // AIOs (`woke`, here only this test's), then its device worker stops and
        // starts the lighting, while the screen keeps the connection.
        rig.bus.clear_events();
        lianli_aio::woke_where(|k| k == rig.key);
        light.stop().unwrap();
        light.start().unwrap();
        assert_eq!(rig.rgb(), vec![pump(runway), fans(runway_fans, 24)]);
        assert_eq!(rig.opens(), 1);
        // A restart without sleep (a rescan) still sends nothing.
        rig.bus.clear_events();
        light.stop().unwrap();
        light.start().unwrap();
        assert!(rig.rgb().is_empty());
    }

    #[test]
    fn a_stopped_lightings_held_back_commands_are_dropped() {
        let rig = Rig::new("dropped_on_stop");
        let mut light = rig.lighting(Model::Lcd);
        light.set_option("mode", &json!("Rainbow")).unwrap();
        light.start().unwrap();
        let mut screen = rig.screen();
        light.stop().unwrap();
        screen.start().unwrap();
        assert!(rig.rgb().is_empty());
    }

    #[test]
    fn lighting_never_splits_a_frame() {
        let rig = Rig::new("no_split_frames");
        let mut screen = rig.screen();
        screen.start().unwrap();
        let mut light = rig.lighting(Model::Lcd);
        light.set_option("mode", &json!(OFF)).unwrap();
        light.start().unwrap();
        rig.bus.clear_events();
        // When the first frame packet is written, the lighting changes its mode on
        // another thread; it must wait until the frame and its acknowledgement are done.
        let (go_tx, go) = mpsc::channel::<()>();
        let go_tx = Mutex::new(Some(go_tx));
        rig.bus.respond(move |e| {
            if let Event::HidWrite(p) = e
                && p[0] == REPORT_B
                && let Some(tx) = go_tx.lock().unwrap().take()
            {
                tx.send(()).unwrap();
                std::thread::sleep(Duration::from_millis(30));
            }
            vec![]
        });
        let other = std::thread::spawn(move || {
            go.recv().unwrap();
            light.set_option("mode", &json!("Rainbow")).unwrap();
            light
        });
        // A noisy picture makes a frame of several packets.
        let mut rgba = Vec::new();
        for i in 0..SIZE * SIZE {
            let v = (i.wrapping_mul(2_654_435_761) >> 13) as u8;
            rgba.extend_from_slice(&[v, v.wrapping_mul(7), v.wrapping_mul(13), 255]);
        }
        screen.show_frame(&Frame::from_rgba(SIZE, SIZE, rgba).unwrap()).unwrap();
        let _light = other.join().unwrap();
        let reports: Vec<u8> = rig.bus.hid_writes().iter().map(|w| w[0]).collect();
        let frame_packets = reports.iter().filter(|r| **r == REPORT_B).count();
        assert!(frame_packets > 2, "{frame_packets} packets");
        let first = reports.iter().position(|r| *r == REPORT_B).unwrap();
        assert!(reports[first..first + frame_packets].iter().all(|r| *r == REPORT_B), "{reports:?}");
        assert_eq!(rig.rgb().len(), 2, "the lighting went out after the frame");
    }

    #[test]
    fn the_pacer_runs_the_start_up_when_the_screen_is_closed() {
        let rig = Rig::new("pacer_start_up");
        let mut d = rig.threaded(Model::Lcd, rig.bus.clock());
        d.set_option("mode", &json!("Breathing")).unwrap();
        d.start().unwrap();
        wait_until("the effect", || rig.rgb().len() == 2);
        let cmds: Vec<u8> = rig.bus.hid_writes().iter().map(|w| w[1]).collect();
        assert_eq!(cmds, vec![CMD_GET_FIRMWARE, CMD_HANDSHAKE, CMD_SET_PUMP_LIGHT, CMD_SET_FAN_LIGHT]);
        d.stop().unwrap();
        assert!(d.pacer.is_none());
    }

    #[test]
    fn the_pacer_sends_a_throttled_change_when_its_turn_comes() {
        let rig = Rig::new("pacer_trailing_edge");
        // Real time for the throttling (the AIO's start-up stays virtual).
        let mut d = rig.threaded(Model::Lcd, Arc::new(SystemClock));
        d.set_option("mode", &json!(CANDELA)).unwrap();
        d.set_option("max_rate", &json!(4)).unwrap();
        d.start().unwrap();
        d.write_frame(&frame(RED, BLUE, FAN_LEDS)).unwrap();
        wait_until("the first colours", || rig.rgb().len() == 2);
        let first = Instant::now();
        // A change right away is throttled, and no further frame arrives: the pacer
        // must still send it once its turn comes.
        d.write_frame(&frame(RED, GREEN, FAN_LEDS)).unwrap();
        wait_until("the throttled change", || rig.rgb().len() == 3);
        assert!(first.elapsed() >= Duration::from_millis(150), "{:?}", first.elapsed());
        assert_eq!(rig.rgb()[2], fans(Light::color(GREEN), 24));
        d.stop().unwrap();
    }

    /// Sends that keep failing: after two seconds of them every frame reports the
    /// failure (the service counts those and starts the device again), the log is
    /// told once and then every half minute, and a send that works ends it.
    #[test]
    fn a_lasting_write_failure_is_reported_by_frames_and_logged_now_and_then() {
        let rig = Rig::new("lighting-lasting-failure");
        let mut d = rig.lighting(Model::Lcd);
        d.set_option("mode", &json!(CANDELA)).unwrap();
        d.start().unwrap();
        d.tick().unwrap();
        d.write_frame(&frame(RED, BLUE, FAN_LEDS)).unwrap();
        // One send fails and the next works: nothing lasting.
        rig.bus.clock().sleep(Duration::from_secs(2));
        rig.bus.fail_hid_writes(1, crate::transport::mock::Fail::Stall);
        assert!(d.write_frame(&frame(BLUE, BLUE, FAN_LEDS)).is_err());
        assert_eq!(d.lock().failed, 1);
        rig.bus.clock().sleep(Duration::from_secs(2));
        d.write_frame(&frame(BLUE, BLUE, FAN_LEDS)).unwrap();
        {
            let st = d.lock();
            assert_eq!((st.failed, st.warned), (0, None));
        }

        rig.bus.fail_hid_writes(1000, crate::transport::mock::Fail::Stall);
        let (mut attempts, mut warnings) = (0, 0);
        for step in 0..200 {
            rig.bus.clock().sleep(Duration::from_secs(2));
            let colour = if step % 2 == 0 { GREEN } else { RED };
            // The attempt itself fails...
            assert!(d.write_frame(&frame(colour, colour, FAN_LEDS)).is_err(), "step {step}");
            attempts += 1;
            if d.lock().warn_due(rig.bus.clock().now()) {
                warnings += 1;
            }
            // ...and a frame during the wait says so once the failure lasts.
            let waiting = d.write_frame(&frame(colour, colour, FAN_LEDS));
            assert_eq!(waiting.is_err(), attempts >= LASTING_FAILURES, "step {step}: {waiting:?}");
        }
        assert_eq!(d.lock().failed, 200);
        assert_eq!(warnings, 200 * 2 / 30 + 1, "at the start and every half minute, not at every try");
        d.stop().unwrap();
    }

    #[test]
    fn an_unplugged_aio_is_reported_by_the_next_frame() {
        let rig = Rig::new("lighting-unplugged");
        let mut d = rig.lighting(Model::Lcd);
        d.set_option("mode", &json!("Rainbow")).unwrap();
        d.start().unwrap();
        d.tick().unwrap();
        d.write_frame(&frame(RED, RED, FAN_LEDS)).unwrap();
        rig.bus.fail_hid_writes(1, crate::transport::mock::Fail::Disconnected);
        assert!(matches!(d.set_option("speed", &json!("Fast")), Err(DeviceError::Disconnected)));
        assert_eq!(opt(&d, "speed").value, json!("Medium"), "the old value stays");
        // Frames do no I/O in this mode, so the next one reports it.
        assert!(matches!(d.write_frame(&frame(RED, RED, FAN_LEDS)), Err(DeviceError::Disconnected)));
        d.stop().unwrap();
    }

    /// Were `the_live_fan_frame_is_byte_exact` and `live_fans_are_set_up_once_then_streamed`:
    /// the third check took the live fan frames (B-command `14`) away, so the fans get
    /// one colour (the average of their LEDs) by the throttled `85` command instead.
    #[test]
    fn candela_colours_give_the_fans_one_throttled_colour_and_no_live_frames() {
        let rig = Rig::new("no_live_fans");
        let mut d = rig.lighting(Model::Lcd);
        d.set_option("mode", &json!(CANDELA)).unwrap();
        d.start().unwrap();
        let mut ring: Vec<Rgb> = (0..24u8).map(|i| Rgb::new(10 * i, 0, 255 - 10 * i)).collect();
        let with_fans = |fans: &[Rgb]| {
            let mut f = vec![RED; PUMP_LEDS];
            f.extend_from_slice(fans);
            f
        };
        d.write_frame(&with_fans(&ring)).unwrap();
        assert!(rig.bus.hid_writes().is_empty(), "nothing before the start-up");
        d.tick().unwrap();
        let cmds: Vec<(u8, u8)> = rig.bus.hid_writes().iter().map(|w| (w[0], w[1])).collect();
        assert_eq!(cmds[2..], [(REPORT_A, CMD_SET_PUMP_LIGHT), (REPORT_A, CMD_SET_FAN_LIGHT)]);
        let avg = average(&ring).unwrap();
        assert_eq!(rig.rgb(), vec![pump(Light::color(RED)), fans(Light::color(avg), 24)]);
        assert_eq!(rig.live_frames(), 0);

        // Changes at 30 frames a second: nothing until a second has passed, then one
        // command with the latest average.
        rig.bus.clear_events();
        for step in 0..5u8 {
            rig.bus.clock().sleep(Duration::from_millis(33));
            ring.rotate_left(1);
            ring[0] = Rgb::new(step, step, step);
            d.write_frame(&with_fans(&ring)).unwrap();
        }
        assert!(rig.bus.hid_writes().is_empty(), "throttled");
        rig.bus.clock().sleep(Duration::from_secs(1));
        d.tick().unwrap();
        assert_eq!(rig.fan_commands(), vec![Light::color(average(&ring).unwrap()).fan_payload(24).to_vec()]);
        assert_eq!(rig.live_frames(), 0);
    }

    /// Was `live_fans_keepalive_and_set_up_again`: with no live frames there is no
    /// keepalive and no set-up any more (third check); an unchanged colour isn't sent
    /// again, also not after the AIO was reset or a new start.
    #[test]
    fn unchanged_colours_are_not_sent_again() {
        let rig = Rig::new("no_fan_keepalive");
        let mut d = rig.lighting(Model::Lcd);
        d.set_option("mode", &json!(CANDELA)).unwrap();
        d.start().unwrap();
        d.tick().unwrap();
        d.write_frame(&frame(RED, GREEN, FAN_LEDS)).unwrap();
        assert_eq!(rig.fan_commands(), vec![Light::color(GREEN).fan_payload(24).to_vec()]);
        rig.bus.clear_events();
        let mut at = Duration::ZERO;
        let step = Duration::from_millis(100);
        while at < Duration::from_secs(10) {
            rig.bus.clock().sleep(step);
            at += step;
            d.write_frame(&frame(RED, GREEN, FAN_LEDS)).unwrap();
            d.tick().unwrap();
        }
        assert!(rig.bus.hid_writes().is_empty(), "no keepalives");
        assert_eq!(d.lock().next_due(d.clock.now()), None, "the pacer has nothing to do");
        // After the AIO was reset (the screen's recovery): only a change goes out.
        d.lock().conn.clone().unwrap().note_reset();
        rig.bus.clock().sleep(Duration::from_secs(1));
        d.write_frame(&frame(RED, BLUE, FAN_LEDS)).unwrap();
        assert_eq!(rig.fan_commands(), vec![Light::color(BLUE).fan_payload(24).to_vec()]);
        assert_eq!(rig.live_frames(), 0);
    }

    /// Was `live_fans_never_spam_static_commands_and_the_pump_stays_throttled`: the
    /// fans are throttled like the pump head now (third check), at most once a second.
    #[test]
    fn a_colour_cycle_on_everything_stays_at_one_update_a_second() {
        let rig = Rig::new("cycle_throttled");
        let mut d = rig.lighting(Model::Lcd);
        d.set_option("mode", &json!(CANDELA)).unwrap();
        // A saved config that still asks for live fans changes nothing.
        d.set_option("fan_direct", &json!(true)).unwrap();
        d.start().unwrap();
        d.tick().unwrap();
        // A colour cycle on everything at 30 fps for 10 s (each zone's average
        // changes with every frame).
        let step = Duration::from_millis(33);
        for i in 0..300u32 {
            let h = ((i * 4) % 256) as u8;
            d.write_frame(&frame(Rgb::new(h, 255 - h, 128), Rgb::new(255 - h, h, 64), FAN_LEDS)).unwrap();
            d.tick().unwrap();
            rig.bus.clock().sleep(step);
        }
        assert_eq!(rig.live_frames(), 0);
        let pump_updates = rig.rgb().iter().filter(|(c, _)| *c == CMD_SET_PUMP_LIGHT).count();
        let fan_updates = rig.fan_commands().len();
        assert!((9..=11).contains(&pump_updates), "{pump_updates} pump updates in 10 s at 1/s");
        assert!((9..=11).contains(&fan_updates), "{fan_updates} fan updates in 10 s at 1/s");
    }

    #[test]
    fn fan_control_shares_the_connection_whatever_the_lighting_does() {
        use crate::drivers::lianli_aio::{CMD_SET_FAN_SPEED, CMD_SET_PUMP_SPEED};
        use crate::drivers::lianli_aio_fans::{FANS, PUMP};
        let rig = Rig::new("fans_and_lighting");
        let mut d = rig.lighting(Model::Lcd);
        let channels = d.fan_channels();
        assert_eq!(channels.len(), 2);
        assert_eq!((channels[0].id.as_str(), channels[0].floor), (PUMP, Some(50.0)));
        assert_eq!((channels[1].id.as_str(), channels[1].fans, channels[1].min_duty), (FANS, 3, 10.0));
        d.set_zone_size(1, 16).unwrap();
        assert_eq!(d.fan_channels()[1].fans, 2, "8 LEDs per fan");

        // The lighting's own mode opens nothing; readings don't either.
        d.start().unwrap();
        assert!(d.fan_readings().iter().all(|r| r.rpm.is_none()));
        assert!(d.sensor_readings().is_empty());
        assert_eq!(rig.opens(), 0);

        // A managed pump opens the AIO; the lighting joins the same connection. The
        // speed waits for the AIO's answer (third check).
        let early = d.set_fan(PUMP, FanSet::Duty(60.0));
        assert!(matches!(early, Err(DeviceError::Unsupported(_))), "{early:?}");
        d.set_option("mode", &json!("Rainbow")).unwrap();
        assert_eq!(rig.opens(), 1);
        d.fans.tick().unwrap();
        d.tick().unwrap();
        let speeds: Vec<(u8, Vec<u8>)> = rig
            .bus
            .hid_writes()
            .iter()
            .filter(|w| matches!(w[1], CMD_SET_PUMP_SPEED | CMD_SET_FAN_SPEED))
            .map(|w| (w[1], w[A_HEADER..A_HEADER + 2].to_vec()))
            .collect();
        assert_eq!(speeds, vec![(CMD_SET_PUMP_SPEED, vec![0, 60])]);
        assert_eq!(d.fan_readings()[0], FanReading::new(PUMP, Some(2400), Some(60.0)));
        assert_eq!(d.sensor_readings()[0].value, 37.5);

        // The lighting going back to the AIO's own keeps fan control's connection,
        // and a lighting stop leaves the speeds alone.
        d.set_option("mode", &json!(OWN)).unwrap();
        d.stop().unwrap();
        rig.bus.clear_events();
        d.set_fan(PUMP, FanSet::Duty(75.0)).unwrap();
        assert_eq!(rig.bus.hid_writes().len(), 1, "written at once on the open connection");
        assert_eq!(rig.opens(), 1);

        // The SL-INF version's radiator fans run off a UNI HUB: only the pump is a
        // channel, but the fans still take an exit setting (the service sends one
        // when a managed channel goes away). Never a hand-back (third check): an exit
        // speed.
        d.set_option("variant", &json!("SL-INF (fans on a UNI HUB SL-INF)")).unwrap();
        let ids: Vec<String> = d.fan_channels().into_iter().map(|c| c.id).collect();
        assert_eq!(ids, [PUMP]);
        rig.bus.clear_events();
        assert!(matches!(d.set_fan(FANS, FanSet::Hardware), Err(DeviceError::Unsupported(_))));
        assert!(rig.bus.hid_writes().is_empty());
        d.set_fan(FANS, FanSet::Duty(100.0)).unwrap();
        d.set_fan(FANS, FanSet::Release).unwrap();
        assert_eq!(rig.bus.hid_writes()[0][..8], [0x01, CMD_SET_FAN_SPEED, 0, 0, 0, 2, 0, 100]);
        d.set_fan(PUMP, FanSet::Release).unwrap();
        drop(d);
        assert!(lianli_aio::existing(&rig.key).is_none());
    }

    /// What the emergency service does with a Galahad II LCD it opened afresh (never
    /// started): both channels at full speed (or the pump handed back), the release,
    /// and both again after a pause while either fails. Before the AIO has answered
    /// the set says it waits; after the answer but before the start-up is done the set
    /// is taken but the release says the speed hasn't gone out. Once started, the
    /// speeds go out, once each, and nothing else does.
    #[test]
    fn the_emergency_service_rescues_both_channels_with_one_set() {
        use crate::drivers::lianli_aio::{CMD_SET_FAN_SPEED, CMD_SET_PUMP_SPEED};
        use crate::drivers::lianli_aio_fans::{FANS, PUMP};
        for (pump, payload) in [(FanSet::Duty(100.0), [0, 100]), (FanSet::Hardware, [1, 100])] {
            let rig = Rig::new(&format!("rescue_{}", payload[0]));
            let mut d = rig.lighting(Model::Lcd);
            assert!(d.fan_channels().iter().all(|c| c.rescued_by == candela_core::RescueBy::OneSet));
            let mut todo = vec![(PUMP.to_string(), pump), (FANS.to_string(), FanSet::Duty(100.0))];
            let mut failures = Vec::new();
            for attempt in 1.. {
                assert!(attempt <= 3, "still not done: {failures:?}");
                let done = d.rescue_fans(&todo);
                failures = done
                    .into_iter()
                    .filter_map(|(c, r)| r.err().map(|e| (c, e.to_string())))
                    .collect::<Vec<_>>();
                todo.retain(|(c, _)| failures.iter().any(|(f, _)| f == c));
                if todo.is_empty() {
                    break;
                }
                // The guard's pause, and meanwhile fan control's thread: the first
                // time it gets the AIO's answer but not to the end of the start-up.
                assert_eq!(rig.opens(), 1, "opened once, held between the attempts");
                rig.bus.clock().sleep(Duration::from_secs(2));
                let conn = lianli_aio::existing(&rig.key).unwrap();
                if attempt == 1 {
                    assert!(failures.iter().all(|(_, e)| e.contains("waiting")), "{failures:?}");
                    let answered = conn.clone();
                    assert!(conn.initialize(&|| answered.answered()).is_err());
                } else {
                    let release = "its release failed: I/O error: the AIO is still starting";
                    assert!(failures.iter().all(|(_, e)| e.contains(release)), "{failures:?}");
                    d.fans.tick().unwrap();
                }
            }
            drop(d);
            let cmds: Vec<u8> = rig.bus.hid_writes().iter().map(|w| w[1]).collect();
            // The start-up (its handshake again, for the part the first attempt left),
            // the two speeds, and the thread's status request; nothing else.
            assert_eq!(
                cmds,
                [
                    CMD_GET_FIRMWARE,
                    CMD_HANDSHAKE,
                    CMD_HANDSHAKE,
                    CMD_SET_PUMP_SPEED,
                    CMD_SET_FAN_SPEED,
                    CMD_HANDSHAKE
                ]
            );
            let speeds: Vec<Vec<u8>> = rig
                .bus
                .hid_writes()
                .iter()
                .filter(|w| matches!(w[1], CMD_SET_PUMP_SPEED | CMD_SET_FAN_SPEED))
                .map(|w| w[..A_HEADER + 2].to_vec())
                .collect();
            assert_eq!(
                speeds,
                [
                    vec![REPORT_A, CMD_SET_PUMP_SPEED, 0, 0, 0, 2, payload[0], payload[1]],
                    vec![REPORT_A, CMD_SET_FAN_SPEED, 0, 0, 0, 2, 0, 100],
                ]
            );
            assert!(lianli_aio::existing(&rig.key).is_none(), "let go of");
        }
    }

    #[test]
    fn colour_helpers() {
        assert!(!visibly_different(Rgb::new(100, 100, 100), Rgb::new(103, 100, 100)));
        assert!(!visibly_different(Rgb::new(200, 0, 0), Rgb::new(210, 0, 0)), "5 % of 210");
        assert!(visibly_different(Rgb::new(200, 0, 0), Rgb::new(220, 0, 0)));
        assert!(visibly_different(Rgb::new(4, 0, 0), Rgb::new(9, 0, 0)), "dark colours");
        assert!(visibly_different(Rgb::BLACK, Rgb::new(0, 0, 2)), "on or off");
        assert_eq!(average(&[Rgb::new(0, 10, 255), Rgb::new(255, 11, 255)]), Some(Rgb::new(128, 11, 255)));
        assert_eq!(average(&[]), None);
    }
}

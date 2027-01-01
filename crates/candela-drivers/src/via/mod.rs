//! Keyboards with VIA or Vial firmware: any maker's QMK-based keyboard that
//! answers VIA's configuration protocol on QMK's raw HID interface (vendor usage
//! page FF60, usage 61), and Vial firmware where it differs. Experimental.
//!
//! # Protocol
//!
//! Built from Candela's description of the protocol, `docs/protocols/via.md`,
//! alone. Every request and reply is one 32-byte report without a report id;
//! the reply is the request with values written into it, matched to its request
//! by its first bytes ([`port`]).
//!
//! - **Recognition** ([`recognition`]). The Vial bootloader, Bluetooth and
//!   interfaces whose reports aren't QMK's 32 bytes are never taken. The
//!   protocol-version read goes only to boards with the Vial marker in their
//!   serial number, to the boards [`SUPPORTED`] lists by their ids, and to boards
//!   the user turned on with a device rule; every other FF60/61 device is only
//!   named as a possible VIA keyboard. A board is taken only on a version reply of
//!   the right shape: 11 to 13 (the channel layout, [`channels`]), or 9 with the
//!   Vial marker (Vial's layout, [`vial`], and VialRGB, [`vialrgb`], when the Vial
//!   read flags it). After any other reply nothing more is sent.
//! - **Lighting systems** are found with reads only: the four channel probes, or
//!   VialRGB's info, effect list, LED count and positions, or Vial's patterned
//!   gets.
//! - **Start** reads and keeps the start values of each system, sets the effect
//!   first, then speed; frames set colour and brightness. Everything goes to the
//!   board's RAM; nothing is ever saved on the board. The effects are counted
//!   once, in the first start, while the system is on.
//! - **Frames**: each lighting system is one zone showing the board's effect in
//!   Candela's colour and brightness. On VialRGB boards with the direct effect,
//!   every LED is set from the host, nine per request, only those that changed.
//! - **Stop** writes the start values back, in the order section 7 gives. Until
//!   then they are kept on disk ([`crate::own_lighting`]), with what Candela shows
//!   ([`Shows`]) and what the opening read of the board: when Candela ended without a
//!   stop, a system still on the effect Candela uses shows Candela's lighting, and the
//!   values kept are its start values.
//!
//! Every request goes out through one gate ([`gate`]): only what section 6
//! allows for the board's layout, nothing of section 11. What the keys do is read and
//! changed by [`crate::via_keymap`], from a description and with a gate of its own, on
//! boards whose shape is known.
//!
//! **Another program on the same board** (section 14, question 18; [`crate::qmk_guard`]):
//! every open handle gets every reply, and the Vial app takes the first report it reads
//! as its answer, Candela's too. So while another program uses the board Candela sends
//! it nothing: a report that answers no request of Candela's starts a pause of 10 s
//! from the last one, for the lighting and the keys. Meanwhile the lighting stays as it
//! was, the keys' routes refuse ([`KeepsKeys::held_off`]) and the device says what to do
//! ([`Device::warning`]); then the current frame goes out once, whole. A start in the
//! pause waits for the first frame after it. A stop waits for the rest of the pause, at
//! most 3 s, then puts the lighting back; after that the put-back is owed: the start
//! values stay on disk with what Candela left showing, and the next opening puts them back
//! once the board is quiet, if it still shows that ([`Via::settle`]). An opening while
//! another program talks, or during a pause a handle before began, is given up and tried
//! again later; otherwise it listens first. The lighting is quiet while its colours don't
//! change (sections 7 and 12): no frame goes out again unchanged. The Vial app is among the
//! daemon's other lighting programs; the VIA app runs in a browser, where only its replies
//! tell of it.

mod channels;
mod effects;
mod gate;
mod port;
mod recognition;
mod vial;
mod vialrgb;

#[cfg(test)]
mod tests;

use crate::SupportedDevice;
use crate::hid_util::{self, HidIo};
use crate::keychron_qmk::rgb_to_hsv;
use crate::own_lighting::OwnLighting;
use crate::qmk_guard::{self, Guarded, Pauses, Verdict};
use crate::via_keymap::KeyStore;
use candela_core::keymap::KeepsKeys;
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceOption, DeviceResult,
    OPTION_GROUP_LIGHTING, OutputMode, Resend, Rgb, ZoneInfo, ZoneLayout,
};
use channels::{System, Value};
use effects::{CANDELA, Choice, Names};
use gate::Gate;
use hidapi::HidApi;
use port::{Port, Request, hex};
use recognition::{Before, Layout, PAGE, Probe, Seen, USAGE};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use vialrgb::{DIRECT_EFFECT, Led, Mode, OFF, ONE_COLOUR};

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "via";

/// Sharkoon's USB vendor id.
const SHARKOON: u16 = 0x6332;

/// Frames a second at most (section 8).
const MAX_FPS: f32 = 30.0;
/// The report descriptor's largest size (Linux's HID_MAX_DESCRIPTOR_SIZE).
const DESCRIPTOR_MAX: usize = 4096;
/// The speed an option shows before the board's is known.
const DEFAULT_SPEED: u8 = 127;
/// The service's tick while the lighting stands still ([`Device::keepalive`]): nothing
/// goes out then (section 7, Keepalive: none), unless a frame is owed after a pause.
const TICK_MS: u32 = 2000;
/// The record of a colour-write test (4.3) that hasn't put the colour back yet
/// ([`start_vial`], [`Tested`]).
const PROBE: &str = "rgb/probe";
/// The effect a set of the count leaves the board on: its last one (section 7, Open, step
/// 8), whose number isn't known until the count's read.
const LAST: u8 = 0xFF;

/// A known VIA board, listed by its ids: probed without the user's say.
const fn board(name: &'static str, pid: u16) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: "Sharkoon",
        name,
        vid: SHARKOON,
        pid: Some(pid),
        interface: None,
        usage_page: Some(PAGE),
        usage: Some(USAGE),
        collection: None,
        experimental: true,
    }
}

/// Devices handled by this driver: QMK's raw HID interface on any maker's
/// keyboard, which a device another driver lists or a device rule names is left
/// to ([`crate::claimed`]), and the known VIA boards, listed by their ids.
pub const SUPPORTED: &[SupportedDevice] = &[
    SupportedDevice {
        driver: DRIVER,
        vendor: "Any maker",
        name: "VIA or Vial keyboard",
        vid: crate::ANY_VENDOR,
        pid: None,
        interface: None,
        usage_page: Some(PAGE),
        usage: Some(USAGE),
        collection: None,
        experimental: true,
    },
    board("SKILLER SGK50 S2", 0x3662),
    board("SKILLER SGK50 S3", 0x3663),
    board("SKILLER SGK50 S4", 0x1020),
];

const RAM_NOTE: &str = "Experimental. Candela sets the keyboard's own lighting in its memory \
    only and writes back what it found when it stops; it never saves the lighting on the \
    keyboard. If another program is using the keyboard when Candela stops, the keyboard keeps \
    Candela's lighting until Candela opens it again. A lighting key on the keyboard, the VIA app \
    or Save in the Vial app stores whatever shows at that moment, Candela's colours included.";
const ZONES_NOTE: &str = "Each lighting system is one zone showing one of the keyboard's own \
    effects in Candela's colour and brightness; choose the effect in the Lighting menu.";
const CHANNELS_STOP_NOTE: &str = "When Candela stops, the brightness can come back one step \
    lower at the very top of its range, and a lighting system that was off is off again but \
    keeps the effect Candela chose.";
const VIAL_STOP_NOTE: &str = "When Candela stops, lighting that was off is off again, with the \
    keyboard's first effect selected.";
const PER_KEY_NOTE: &str = "Per-key colours through VialRGB's direct effect.";
const BREATHING_NOTE: &str = "The backlight breathes. Switching that off would write the \
    keyboard's memory, so Candela leaves it on.";
const VIAL_DARK: &str = "The lighting stays dark: its brightness was 0 when Candela started. Turn \
    the brightness up on the keyboard, then replug it.";
const VIAL_BACKLIGHT_NOTE: &str = "The backlight is left as it is: on this firmware its \
    brightness setting shares its number with some boards' own lighting code.";
/// Section 14, question 20.
const VIAL_APP_NOTE: &str = "If the Vial app was open while Candela changed colours, close \
    and open it again before you save a layout or change macros, tap dance or combos in it: it \
    may have read wrong values.";
/// What a zone showed last: colour (hue, saturation) and brightness.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Shown {
    colour: Option<[u8; 2]>,
    brightness: Option<u8>,
}

/// What a system shows, or showed, as far as its values are read back: for a put-back owed
/// at an opening ([`judge`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Look {
    effect: Option<u16>,
    colour: Option<[u8; 2]>,
    brightness: Option<u8>,
    speed: Option<u8>,
}

/// The look of a channel system's start values, or of what it shows now.
fn channel_look(system: System, v: &channels::Start) -> Look {
    Look {
        effect: system.effects().then_some(v.effect.into()),
        colour: system.colour().then_some(v.colour),
        brightness: Some(v.brightness),
        speed: system.effects().then_some(v.speed),
    }
}

/// The look of Vial's RGB system (protocol 9): whether it is on isn't read back.
fn vial_look(effect: u8, brightness: u8, colour: [u8; 2]) -> Look {
    Look {
        effect: Some(effect.into()),
        colour: Some(colour),
        brightness: Some(brightness),
        speed: None,
    }
}

fn mode_look(m: &Mode) -> Look {
    let [h, s, v] = m.hsv;
    Look {
        effect: Some(m.effect),
        colour: Some([h, s]),
        brightness: Some(v),
        speed: Some(m.speed),
    }
}

/// What Candela shows on a system, kept next to its start values (`{system}/set`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Shows {
    /// The effect Candela set; while it changes it, the one it sets. `None` while it counts
    /// the effects, which leaves the board on its last one, and on a system without
    /// effects.
    effect: Option<u16>,
    /// While Candela changes the effect: the one the system had. Cut short, only the
    /// effect Candela was setting counts as its doing ([`judge`]).
    was: Option<u16>,
    /// Its colour, brightness and speed as Candela set them, from a stop that left the
    /// put-back owed: while Candela runs they change with every frame, so they aren't
    /// kept then.
    frame: Option<Look>,
    /// What the opening read of the board it was kept for ([`Kept::board`]).
    board: String,
}

/// The colour read before a colour-write test (4.3) that hasn't put it back yet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Tested {
    colour: [u8; 2],
    board: String,
}

/// What a system shows now (`now`, just read) next to its start values (`own`; `None` when
/// a read can't tell them) and what Candela left there (`left`): see [`Verdict`].
/// `scaled`: the board keeps its brightness in steps of its own (section 4.5), so that is
/// compared as [`qmk_guard::about`] does.
fn judge(now: Look, own: Option<Look>, left: &Shows, scaled: bool) -> Verdict {
    if own == Some(now) {
        return Verdict::Own;
    }
    let mut told = false;
    if let Some(effect) = now.effect {
        match left.effect {
            Some(set) if set == effect => {}
            // A change cut short that didn't take: whose lighting that is can't be told.
            _ if left.was == Some(effect) => return Verdict::Unknown,
            Some(_) => return Verdict::Changed,
            None => return Verdict::Unknown,
        }
        told = true;
    }
    if let Some(f) = left.frame {
        let brightness = match (now.brightness, f.brightness) {
            (_, None) => true,
            (Some(read), Some(written)) if scaled => qmk_guard::about(read, written),
            (read, written) => read == written,
        };
        let colour = f.colour.is_none_or(|c| now.colour == Some(c));
        // A speed Candela never set is the one read at the start.
        let speed = f.speed.or(own.and_then(|o| o.speed)).is_none_or(|v| now.speed == Some(v));
        if !(brightness && colour && speed) {
            return Verdict::Changed;
        }
        told |= f.brightness.is_some() || f.colour.is_some() || f.speed.is_some();
    }
    if told { Verdict::Candelas } else { Verdict::Unknown }
}

/// [`judge`] for a channel system.
fn channel_verdict(system: System) -> impl Fn(&channels::Start, &channels::Start, &Shows) -> Verdict {
    move |now, own, left| {
        if !system.effects() {
            return backlight_verdict(now.brightness, own.brightness, left);
        }
        judge(channel_look(system, now), Some(channel_look(system, own)), left, true)
    }
}

/// [`judge`] for the backlight, which has only a brightness, in a few steps: what Candela
/// wrote reads back as its step, far lower than written (section 4.5). A brightness that is
/// neither its own nor what Candela's reads back as can't be told.
fn backlight_verdict(now: u8, own: u8, left: &Shows) -> Verdict {
    if now == own {
        return Verdict::Own;
    }
    match left.frame.and_then(|f| f.brightness) {
        Some(written) if now == backlight_read(written) => Verdict::Candelas,
        _ => Verdict::Unknown,
    }
}

/// What the backlight reads back after `written` was set (section 4.5: it stores
/// written × steps / 255 and reads step × 255 / steps), with 3 steps, as there are unless
/// the board's build sets others; on such a board a read is told by [`backlight_verdict`]
/// only when it is its own.
fn backlight_read(written: u8) -> u8 {
    const STEPS: u16 = 3;
    (u16::from(written) * STEPS / 255 * 255 / STEPS) as u8
}

/// [`judge`] for Vial's RGB system: whether it is on isn't read back, so a read can't tell
/// one that was off.
fn vial_verdict(now: &vial::Start, own: &vial::Start, left: &Shows) -> Verdict {
    let look = |v: &vial::Start| vial_look(v.effect, v.brightness, v.colour);
    judge(look(now), own.on.then(|| look(own)), left, false)
}

/// [`judge`] for VialRGB: the direct effect's colours aren't read back, so a read can't
/// tell a board that was on it.
fn rgb_verdict(now: &Mode, own: &Mode, left: &Shows) -> Verdict {
    judge(mode_look(now), (own.effect != DIRECT_EFFECT).then(|| mode_look(own)), left, false)
}

/// The start values kept on disk until stop wrote them back, by system, with what Candela
/// shows there ([`Shows`]).
struct Kept {
    own: OwnLighting,
    id: String,
    /// For the logs.
    name: String,
    /// What the opening read of the board: the protocol, and on Vial boards Vial's
    /// protocol and the board's id, with VialRGB its version, ceiling and LED count. A
    /// record kept for another board or firmware with the same id isn't used.
    board: String,
}

impl Kept {
    fn key(&self, system: &str) -> String {
        format!("{}/{system}", self.id)
    }

    fn set_key(&self, system: &str) -> String {
        self.key(&format!("{system}/set"))
    }

    /// The start values of `system`: `read`, or those kept, when the board shows Candela's
    /// lighting rather than its own (`verdict`, [`judge`]), or when it may.
    fn start<S: Copy + Serialize + DeserializeOwned>(
        &self,
        system: &str,
        read: S,
        verdict: impl Fn(&S, &S, &Shows) -> Verdict,
    ) -> S {
        let key = self.key(system);
        let left = self.here(system);
        let kept = left.as_ref().and_then(|_| self.own.kept::<S>(&key));
        let start = match (kept, left) {
            // This run's own record, of a handle lost or opened again without a stop: the
            // board shows Candela's lighting.
            (Some(kept), _) if self.runs(system) => Some(kept),
            // A session before's whose lighting, as far as can be told, it still shows.
            (Some(kept), Some(left)) => match verdict(&read, &kept, &left) {
                Verdict::Own | Verdict::Changed => None,
                Verdict::Candelas | Verdict::Unknown => Some(kept),
            },
            _ => None,
        };
        let start = start.unwrap_or_else(|| {
            // Nothing set yet: what it shows is its own.
            self.set(system, None);
            read
        });
        self.own.keep(&key, &start);
        start
    }

    /// What Candela shows on `system`, if anything is kept.
    fn shown(&self, system: &str) -> Option<Shows> {
        self.own.kept(&self.set_key(system))
    }

    /// What Candela left on `system`, if its records were kept for this board
    /// ([`Kept::board`]); those of another board or firmware are dropped, with nothing
    /// written.
    fn here(&self, system: &str) -> Option<Shows> {
        let shows = self.shown(system);
        if let Some(s) = shows.as_ref().filter(|s| s.board == self.board) {
            return Some(s.clone());
        }
        if shows.is_some() || self.own.kept::<serde_json::Value>(&self.key(system)).is_some() {
            tracing::info!(
                "via: {}: the lighting kept from before was read from {}, this board is {}: \
                 dropped, nothing written",
                self.name,
                shows.map_or_else(|| "a board not named".to_string(), |s| s.board),
                self.board
            );
            self.put_back(system);
        }
        None
    }

    /// Candela sets `to` on `system` (`None`: the count's last effect) where it had `was`:
    /// cut short, the board shows either.
    fn changing(&self, system: &str, was: Option<u16>, to: Option<u16>) {
        let shows = Shows { effect: to, was: was.filter(|&w| Some(w) != to), frame: None, board: self.board.clone() };
        self.own.keep(&self.set_key(system), &shows);
    }

    /// Candela's effect on `system` is `effect` (`None` on a system without effects).
    fn set(&self, system: &str, effect: Option<u16>) {
        self.changing(system, None, effect);
    }

    /// The effect Candela set last on `system`.
    fn effect(&self, system: &str) -> Option<u16> {
        self.shown(system).and_then(|s| s.effect)
    }

    /// A stop left the put-back of `system` owed, or an opening's put-back didn't finish:
    /// what went out last there (`now`, [`Port::sent`]) goes with its start values, over
    /// what was kept of it, for the next opening.
    fn left(&self, system: &str, now: Look) {
        let mut shows = self.shown(system).unwrap_or_default();
        if now.effect.is_some() {
            shows.effect = now.effect;
            shows.was = None;
        }
        let before = shows.frame.unwrap_or_default();
        shows.frame = Some(Look {
            effect: None,
            colour: now.colour.or(before.colour),
            brightness: now.brightness.or(before.brightness),
            speed: now.speed.or(before.speed),
        });
        shows.board = self.board.clone();
        self.own.keep(&self.set_key(system), &shows);
        self.own.leave(&self.key(system));
        self.own.leave(&self.set_key(system));
    }

    /// Whether this run keeps the records of `system` for a device it runs: a handle of it
    /// was lost or opened again without a stop.
    fn runs(&self, system: &str) -> bool {
        self.own.runs(&self.key(system)) || self.own.runs(&self.set_key(system))
    }

    /// The start values of `system` that a session before didn't put back.
    fn owed<S: DeserializeOwned>(&self, system: &str) -> Option<S> {
        self.own.kept(&self.key(system))
    }

    /// The colour read before a colour-write test that a session before cut short, if it
    /// was kept for this board.
    fn probe(&self) -> Option<Tested> {
        let probe = self.own.kept::<Tested>(&self.key(PROBE))?;
        if probe.board == self.board {
            return Some(probe);
        }
        tracing::info!(
            "via: {}: the colour kept from before was read from {}, this board is {}: dropped, \
             nothing written",
            self.name,
            probe.board,
            self.board
        );
        self.put_back(PROBE);
        None
    }

    fn keep_probe(&self, colour: [u8; 2]) {
        self.own.keep(&self.key(PROBE), &Tested { colour, board: self.board.clone() });
    }

    /// `system` has its start values back.
    fn put_back(&self, system: &str) {
        self.own.put_back(&self.key(system));
        self.own.put_back(&self.set_key(system));
    }
}

/// What the last sets that went out to a channel system wrote ([`Port::sent`]).
fn channel_sent<I: HidIo>(port: &Port<I>, system: System) -> Look {
    let value = |v: Value| port.sent(&channels::set(system, v, &[]));
    Look {
        effect: value(Value::Effect).filter(|_| system.effects()).map(|b| b[0]).filter(|&e| e != LAST).map(u16::from),
        colour: value(Value::Colour).filter(|_| system.colour()).map(|b| [b[0], b[1]]),
        brightness: value(Value::Brightness).map(|b| b[0]),
        speed: value(Value::Speed).filter(|_| system.effects()).map(|b| b[0]),
    }
}

/// What the last sets that went out to Vial's RGB system wrote.
fn vial_sent<I: HidIo>(port: &Port<I>) -> Look {
    let value = |v| port.sent(&vial::set(v, &[]));
    Look {
        effect: value(vial::EFFECT).map(|b| b[0]).filter(|&e| e != LAST).map(u16::from),
        colour: value(vial::COLOUR).map(|b| [b[0], b[1]]),
        brightness: value(vial::BRIGHTNESS).map(|b| b[0]),
        speed: None,
    }
}

/// What the last mode that went out to VialRGB's matrix set.
fn rgb_sent<I: HidIo>(port: &Port<I>) -> Look {
    let any = Mode { effect: OFF, speed: 0, hsv: [0; 3] };
    port.sent(&vialrgb::mode_request(&any)).map_or_else(Look::default, |b| Look {
        effect: Some(u16::from_le_bytes([b[0], b[1]])),
        speed: Some(b[2]),
        colour: Some([b[3], b[4]]),
        brightness: Some(b[5]),
    })
}

/// What came of putting one system back: `true` when it is done with, back or failed. A
/// put-back another program cut short (held back, or no reply while it talks) stays
/// owed.
fn put_back_done<I: HidIo>(
    port: &mut Port<I>,
    kept: &Kept,
    system: &str,
    r: DeviceResult<()>,
    first_error: &mut Option<DeviceError>,
) -> bool {
    match r {
        Ok(()) => {
            kept.put_back(system);
            true
        }
        Err(_) if port.take_held() => false,
        Err(DeviceError::Timeout) if port.quiet() => false,
        Err(e) => {
            first_error.get_or_insert(e);
            true
        }
    }
}

/// One system of the channel layout (protocol 11 to 13), driven as one zone.
#[derive(Debug)]
struct ChannelZone {
    system: System,
    /// How many effects it has (section 7, Open, step 8), once counted.
    count: Option<u8>,
    choice: Choice,
    /// The speed the user chose; `None` leaves the board's.
    speed: Option<u8>,
    /// What it showed when Candela took it; `Some` until it is put back.
    start: Option<channels::Start>,
    shown: Shown,
    /// The effect or speed changed since it was set.
    dirty: bool,
}

impl ChannelZone {
    fn new(system: System) -> Self {
        Self {
            system,
            count: None,
            choice: Choice::Candela,
            speed: None,
            start: None,
            shown: Shown::default(),
            dirty: false,
        }
    }

    /// The effect number to set: the user's board effect while it is one the
    /// board has, else 1 (one colour, one brightness, the static light).
    fn effect(&self) -> u8 {
        match self.choice {
            Choice::Board(n) if n >= 2 && self.count.is_some_and(|c| n <= u16::from(c)) => n as u8,
            _ => 1,
        }
    }

    /// The names of its effects: the Sharkoon list only on a listed Sharkoon board
    /// whose RGB matrix counts the 44 effects the list is for (9.2).
    fn names(&self, listed: bool) -> Names {
        if listed && self.system == System::RgbMatrix && self.count == Some(effects::SHARKOON_COUNT)
        {
            Names::Sharkoon
        } else {
            Names::Numbered
        }
    }

    /// The names a saved label may use (the count isn't known before the first start).
    fn names_to_parse(&self, listed: bool) -> Names {
        if listed && self.system == System::RgbMatrix {
            Names::Sharkoon
        } else {
            Names::Numbered
        }
    }
}

/// The RGB system of a Vial board without VialRGB (protocol 9, 80 to 83).
#[derive(Debug, Default)]
struct VialZone {
    count: Option<u8>,
    choice: Choice,
    start: Option<vial::Start>,
    /// What it showed, read before the colour-write test: kept until the test put the
    /// colour back, so that one another program cut short puts this colour back.
    read: Option<vial::Values>,
    shown: Shown,
    dirty: bool,
}

impl VialZone {
    fn effect(&self) -> u8 {
        match self.choice {
            Choice::Board(n) if n >= 2 && self.count.is_some_and(|c| n <= u16::from(c)) => n as u8,
            _ => 1,
        }
    }
}

/// The RGB matrix of a VialRGB board: one zone, per key with the direct effect.
#[derive(Debug)]
struct RgbZone {
    ceiling: u8,
    /// The supported effect ids.
    effects: Vec<u16>,
    /// With the direct effect, one entry per LED: its position where it can be
    /// read (the first 256). Empty without.
    leds: Vec<Option<Led>>,
    choice: Choice,
    speed: Option<u8>,
    /// What it showed when Candela took it; `Some` until it is put back.
    start: Option<Mode>,
    /// The mode Candela set last.
    mode: Option<Mode>,
    /// Per LED, the colour last sent with the direct effect.
    shown: Vec<Option<[u8; 3]>>,
    dirty: bool,
}

impl RgbZone {
    fn per_key(&self) -> bool {
        !self.leds.is_empty()
    }

    /// The effect Candela's colours use: direct on a per-key board, else one colour.
    fn candela_effect(&self) -> Option<u16> {
        if self.per_key() {
            Some(DIRECT_EFFECT)
        } else if self.effects.contains(&ONE_COLOUR) {
            Some(ONE_COLOUR)
        } else {
            None
        }
    }

    /// The board's own effects offered besides Candela's colours.
    fn board_effects(&self) -> Vec<u16> {
        let candela = self.candela_effect();
        self.effects
            .iter()
            .copied()
            .filter(|&id| id != OFF && id != DIRECT_EFFECT && Some(id) != candela)
            .collect()
    }

    /// The effect to set.
    fn effect(&self) -> u16 {
        let board = self.board_effects();
        match self.choice {
            Choice::Board(n) if board.contains(&n) => n,
            _ => self
                .candela_effect()
                .or_else(|| board.first().copied())
                .unwrap_or(OFF),
        }
    }

    /// An effect that switches the matrix on, for putting a colour in before
    /// switching it off (section 7, Stop, step 2).
    fn on_effect(&self) -> Option<u16> {
        if self.effects.contains(&ONE_COLOUR) {
            Some(ONE_COLOUR)
        } else {
            self.effects.iter().copied().find(|&id| id != OFF)
        }
    }

    /// The effect stop puts back for a start effect of `id`. The direct effect
    /// would leave the board dark until a program sends colours, so one colour
    /// goes back instead where the board has it (section 14, question 6).
    fn hand_back(&self, id: u16) -> u16 {
        let one_colour = self.effects.contains(&ONE_COLOUR);
        match id {
            DIRECT_EFFECT if one_colour => ONE_COLOUR,
            id if id == OFF || self.effects.contains(&id) => id,
            _ if one_colour => ONE_COLOUR,
            id => id,
        }
    }
}

/// The board's lighting, by layout.
#[derive(Debug)]
enum Lighting {
    /// Protocol 11 to 13: one zone per system the probes found.
    Channels(Vec<ChannelZone>),
    /// Protocol 9, Vial without VialRGB: the RGB system on 80 to 83.
    Vial(VialZone),
    /// Vial with VialRGB.
    VialRgb(RgbZone),
}

/// What is known of a device before it is probed.
struct Meta {
    id: String,
    vendor: String,
    name: String,
    location: String,
    serial: Option<String>,
    /// Its USB vendor and product id.
    ids: (u16, u16),
    vial_marker: bool,
    /// Its ids are on the list of known boards (not a device rule's).
    listed: bool,
    /// Where the end of each pause is kept for the handles opened after ([`Pauses`]).
    pauses: Pauses,
    /// The records kept from before ([`Kept`]).
    own: OwnLighting,
}

/// A recognised VIA or Vial keyboard.
pub struct Via<I> {
    info: DeviceInfo,
    port: Port<I>,
    kept: Kept,
    lighting: Lighting,
    zones: Vec<ZoneInfo>,
    /// What its keys do, for boards whose keys' places are known.
    keys: Option<KeyStore>,
    listed: bool,
    /// It has the Vial marker.
    vial_marker: bool,
    /// Notes from opening.
    notes: Vec<String>,
    /// Notes from the last start.
    start_notes: Vec<String>,
    started: bool,
    /// Started while another program talked to it ([`qmk_guard::Watch`]), or cut short by it:
    /// Candela takes the lighting with the first frame after the pause.
    start_owed: bool,
    /// Frames were held back meanwhile: the next one goes out whole.
    frame_owed: bool,
    /// The last frame's colours: an owed frame goes out with them ([`Device::keepalive`]).
    last: Vec<Rgb>,
    /// A stop couldn't put the lighting back: the board still shows Candela's.
    left_showing: bool,
}

/// What a layout's opening found.
struct Found {
    lighting: Lighting,
    /// The firmware's name.
    firmware: String,
    /// What the opening read of the board ([`Kept::board`]).
    board: String,
    notes: Vec<String>,
}

/// Takes a board: its queued reports dropped and a moment listened to
/// ([`Port::ready`]), the version read, then the layout's reads (section 7, Open, steps 5
/// to 7). Given up with nothing more sent when another program talks to the board, before
/// or meanwhile, whatever was read: it is opened again later.
fn connect<I: HidIo>(port: Port<I>, meta: Meta) -> Result<Via<I>, String> {
    let mut port = port.at(&meta.location, meta.pauses.clone());
    let found = match port.ready() {
        Ok(dropped) => {
            if dropped > 0 {
                tracing::debug!("via: {}: dropped {dropped} queued reports", meta.name);
            }
            find(&mut port, &meta)
        }
        Err(e) => Err(e.to_string()),
    };
    // A reply of another program's may have been taken for one of the board's.
    if port.take_held() || port.quiet() {
        port.give_up();
        return Err(qmk_guard::OPENS_LATER.to_string());
    }
    let Found {
        lighting,
        firmware,
        board,
        notes,
    } = found.inspect_err(|_| port.gate = Gate::Closed)?;
    let zones = zone_infos(&lighting);
    port.opened();
    let kept = Kept {
        own: meta.own,
        id: meta.id.clone(),
        name: meta.name.clone(),
        board,
    };
    Ok(Via {
        info: DeviceInfo {
            id: meta.id,
            name: meta.name,
            vendor: meta.vendor,
            kind: DeviceKind::Keyboard,
            driver: DRIVER.to_string(),
            location: meta.location,
            serial: meta.serial,
            firmware: Some(firmware),
            product: None,
        },
        port,
        kept,
        lighting,
        zones,
        keys: KeyStore::of(meta.ids.0, meta.ids.1).filter(|_| !meta.vial_marker),
        listed: meta.listed,
        vial_marker: meta.vial_marker,
        notes,
        start_notes: Vec::new(),
        started: false,
        start_owed: false,
        frame_owed: false,
        last: Vec::new(),
        left_showing: false,
    })
}

/// The version read, then the layout's reads.
fn find<I: HidIo>(port: &mut Port<I>, meta: &Meta) -> Result<Found, String> {
    let reply = port
        .ask_twice(&Request::version())
        .map_err(|e| format!("the protocol-version read: {e}"))?;
    let (version, layout) = match recognition::judge_version(reply.as_ref(), meta.vial_marker) {
        Ok(v) => v,
        Err(why) => {
            port.gate = Gate::Closed;
            tracing::info!("via: {} left alone: {why}", meta.name);
            return Err(why);
        }
    };
    match layout {
        Layout::Channels => open_channels(port, version),
        Layout::Vial => open_vial(port, owed_board(&meta.own, &meta.id).as_deref()),
    }
}

/// Protocol 11 to 13: the channel probes (section 7, Open, step 7).
fn open_channels<I: HidIo>(port: &mut Port<I>, version: u16) -> Result<Found, String> {
    port.gate = Gate::channels();
    let found = channels::probe(port).map_err(|e| format!("finding its lighting: {e}"))?;
    if found.is_empty() {
        return Err(format!(
            "VIA protocol {version}, but none of its lighting systems answers"
        ));
    }
    for system in &found {
        port.gate.found(system.channel());
    }
    let zones = found.into_iter().map(ChannelZone::new).collect();
    Ok(Found {
        lighting: Lighting::Channels(zones),
        firmware: format!("VIA protocol {version}"),
        board: format!("VIA protocol {version}"),
        notes: Vec::new(),
    })
}

/// The board a record kept for this Vial board was read from, if one is owed.
fn owed_board(own: &OwnLighting, id: &str) -> Option<String> {
    let shows = |system: &str| own.kept::<Shows>(&format!("{id}/{system}/set")).map(|s| s.board);
    shows("rgb")
        .or_else(|| shows("vialrgb"))
        .or_else(|| own.kept::<Tested>(&format!("{id}/{PROBE}")).map(|t| t.board))
}

/// What a board says when its Vial read gives nothing ([`Kept::board`]).
const NO_VIAL_READ: &str = "Vial (VIA protocol 9)";

/// Why an opening with a record owed fails when the Vial read says nothing.
const NO_IDENTITY: &str = "no answer to the Vial read, which the lighting Candela keeps for \
    this keyboard is tied to; the record stays, and Candela tries again later";

/// Protocol 9 with the Vial marker: the Vial read, then VialRGB's reads or the
/// patterned probes. A record kept from before (`owed`: the board it was read from) is
/// tied to what the Vial read says: one that says nothing (no reply, or the request back,
/// section 5) is asked again, up to two more times, and still saying nothing the opening
/// fails, the record left as it is. (Not where the record was kept for a board whose read
/// says nothing: that is its answer.)
fn open_vial<I: HidIo>(port: &mut Port<I>, owed: Option<&str>) -> Result<Found, String> {
    port.gate = Gate::vial();
    let tied = owed.is_some_and(|board| board != NO_VIAL_READ);
    let unknown = |said: &DeviceResult<vial::Said>| {
        matches!(said, Err(DeviceError::Timeout) | Ok(vial::Said::Nothing))
    };
    let mut said = vial::vial_read(port);
    for _ in 0..2 {
        if !tied || !unknown(&said) {
            break;
        }
        said = vial::vial_read(port);
    }
    if tied && unknown(&said) {
        return Err(NO_IDENTITY.to_string());
    }
    let read = match said.map_err(|e| format!("the Vial read: {e}"))? {
        vial::Said::Read(read) => Some(read),
        vial::Said::Unhandled | vial::Said::Nothing => None,
    };
    let (firmware, board) = match &read {
        Some(r) => {
            tracing::debug!(
                "via: Vial protocol {}, board id {}",
                r.protocol,
                hex(&r.board)
            );
            (
                format!("Vial protocol {} (VIA protocol 9)", r.protocol),
                format!("Vial protocol {}, board id {}", r.protocol, hex(&r.board)),
            )
        }
        None => ("Vial (VIA protocol 9)".to_string(), NO_VIAL_READ.to_string()),
    };
    // On VialRGB boards section 7 probes neither 81 nor 0A, so an RGB light or a
    // backlight next to the matrix is left alone (section 14, question 12).
    if read.is_some_and(|r| r.vialrgb) {
        port.gate.vialrgb_flagged();
        let zone = open_vialrgb(port).map_err(|e| format!("VialRGB: {e}"))?;
        let board = format!(
            "{board}, VialRGB {}, ceiling {}, {} LEDs",
            vialrgb::VERSION,
            zone.ceiling,
            zone.leds.len()
        );
        return Ok(Found {
            lighting: Lighting::VialRgb(zone),
            firmware,
            board,
            notes: Vec::new(),
        });
    }
    let probe = |port: &mut Port<I>, value| {
        vial::handled(port, value).map_err(|e| format!("finding its lighting: {e}"))
    };
    let rgb = probe(port, vial::EFFECT)?;
    let backlight = probe(port, vial::BACKLIGHT_BREATHING)?;
    if !rgb {
        return Err(if backlight {
            "Vial keyboard whose only lighting is a backlight, which Candela doesn't set on \
             protocol 9"
                .to_string()
        } else {
            "Vial keyboard without lighting that VIA reaches".to_string()
        });
    }
    let notes = if backlight {
        vec![VIAL_BACKLIGHT_NOTE.to_string()]
    } else {
        Vec::new()
    };
    Ok(Found {
        lighting: Lighting::Vial(VialZone::default()),
        firmware,
        board,
        notes,
    })
}

/// VialRGB: info, supported effects, and with the direct effect the LED count
/// and positions (section 7, Open, step 7).
fn open_vialrgb<I: HidIo>(port: &mut Port<I>) -> Result<RgbZone, String> {
    let e = |e: DeviceError| e.to_string();
    let info = vialrgb::read_info(port).map_err(e)?;
    port.gate.vialrgb_info(info.version, info.ceiling);
    if info.version != vialrgb::VERSION {
        return Err(format!(
            "version {} isn't described; Candela uses none of it",
            info.version
        ));
    }
    let effects = vialrgb::read_effects(port).map_err(e)?;
    port.gate.vialrgb_effects(&effects);
    let mut leds = Vec::new();
    if effects.contains(&DIRECT_EFFECT) {
        let count = vialrgb::read_led_count(port).map_err(e)?;
        if count > vialrgb::MAX_LEDS {
            tracing::warn!("via: VialRGB reports {count} LEDs; per-key colours left out");
        } else {
            port.gate.vialrgb_leds(count);
            for i in 0..usize::from(count) {
                leds.push(match u8::try_from(i) {
                    Ok(index) => Some(vialrgb::read_led(port, index).map_err(e)?),
                    Err(_) => None,
                });
            }
        }
    }
    let zone = RgbZone {
        ceiling: info.ceiling,
        effects,
        leds,
        choice: Choice::Candela,
        speed: None,
        start: None,
        mode: None,
        shown: Vec::new(),
        dirty: false,
    };
    if zone.effect() == OFF {
        return Err("the board lists no effect Candela can use".into());
    }
    Ok(zone)
}

/// The zones of the board's lighting.
fn zone_infos(lighting: &Lighting) -> Vec<ZoneInfo> {
    match lighting {
        Lighting::Channels(zones) => zones
            .iter()
            .map(|z| ZoneInfo::new(z.system.name(), 1, ZoneLayout::Single))
            .collect(),
        Lighting::Vial(_) => vec![ZoneInfo::new("RGB lighting", 1, ZoneLayout::Single)],
        Lighting::VialRgb(z) if z.per_key() => {
            // LEDs past the 256th have no readable position (section 14, question
            // 9): they go in a row under the board.
            let unplaced = z.leds.len().saturating_sub(vialrgb::POSITIONS_MAX).max(1) as f32;
            let points = z
                .leds
                .iter()
                .enumerate()
                .map(|(i, led)| match led {
                    Some(led) => led.point(),
                    None => [(i - vialrgb::POSITIONS_MAX) as f32 / unplaced, 1.0],
                })
                .collect();
            let mut zone = ZoneInfo::new("Keys", z.leds.len(), ZoneLayout::Points { points });
            zone.led_names = z
                .leds
                .iter()
                .enumerate()
                .map(|(i, led)| match led {
                    Some(led) => led.name(i),
                    None => format!("LED {i}"),
                })
                .collect();
            vec![zone]
        }
        Lighting::VialRgb(_) => vec![ZoneInfo::new("RGB matrix", 1, ZoneLayout::Single)],
    }
}

/// The average of `colors` (black for none).
fn average(colors: &[Rgb]) -> Rgb {
    if colors.is_empty() {
        return Rgb::BLACK;
    }
    let n = colors.len() as u32;
    let sum = |f: fn(&Rgb) -> u8| colors.iter().map(|c| u32::from(f(c))).sum::<u32>();
    Rgb::new(
        (sum(|c| c.r) / n) as u8,
        (sum(|c| c.g) / n) as u8,
        (sum(|c| c.b) / n) as u8,
    )
}

/// Start for one channel system: start values, the count of its effects (once,
/// while it is on), its effect, then its speed (section 7, Start).
fn start_channel<I: HidIo>(
    port: &mut Port<I>,
    z: &mut ChannelZone,
    kept: &Kept,
    notes: &mut Vec<String>,
) -> DeviceResult<()> {
    let start = channels::read_start(port, z.system)?;
    let key = z.system.key();
    // A start that another program cut short keeps what the board showed before it.
    if z.start.is_none() {
        z.start = Some(kept.start(key, start, channel_verdict(z.system)));
    }
    z.shown = Shown::default();
    z.dirty = false;
    if !z.system.effects() {
        if channels::backlight_breathes(port)? {
            notes.push(BREATHING_NOTE.to_string());
        }
        return Ok(());
    }
    // Cut short, the board shows the effect it had or the one Candela was setting.
    let mut had = u16::from(start.effect);
    if z.count.is_none() {
        // Counting selects the last effect, so it waits until the system is on:
        // one that is off gets Candela's effect first, which switches it on.
        kept.changing(key, Some(had), None);
        if start.effect == 0 {
            channels::write(port, z.system, Value::Effect, &[z.effect()])?;
        }
        let count = channels::count_effects(port, z.system)?;
        z.count = Some(count);
        had = count.into();
    }
    let effect = u16::from(z.effect());
    kept.changing(key, Some(had), Some(effect));
    channels::write(port, z.system, Value::Effect, &[z.effect()])?;
    kept.set(key, Some(effect));
    if let Some(speed) = z.speed {
        channels::write(port, z.system, Value::Speed, &[speed])?;
    }
    Ok(())
}

/// One frame's colour on a channel system: colour, then brightness, each only
/// when it changed. A black frame keeps the colour and sets brightness 0.
fn frame_channel<I: HidIo>(
    port: &mut Port<I>,
    z: &mut ChannelZone,
    kept: &Kept,
    c: Rgb,
) -> DeviceResult<()> {
    if z.dirty {
        z.dirty = false;
        if z.system.effects() {
            let (key, effect) = (z.system.key(), u16::from(z.effect()));
            kept.changing(key, kept.effect(key), Some(effect));
            channels::write(port, z.system, Value::Effect, &[z.effect()])?;
            kept.set(key, Some(effect));
            if let Some(speed) = z.speed {
                channels::write(port, z.system, Value::Speed, &[speed])?;
            }
        }
    }
    let [h, s, v] = rgb_to_hsv(c);
    if z.system.colour() && v > 0 && z.shown.colour != Some([h, s]) {
        channels::write(port, z.system, Value::Colour, &[h, s])?;
        z.shown.colour = Some([h, s]);
    }
    if z.shown.brightness != Some(v) {
        channels::write(port, z.system, Value::Brightness, &[v])?;
        z.shown.brightness = Some(v);
    }
    Ok(())
}

/// Start for Vial's RGB system: start values (and whether it is on), the count
/// of its effects (once, while it is on), then its effect: twice while it may be
/// off. The values are read once, before the colour-write test: a test another program
/// cut short would leave the hue one step away to be read next time, so the colour read
/// before it is kept, on disk too, until the test has put it back.
fn start_vial<I: HidIo>(port: &mut Port<I>, z: &mut VialZone, kept: &Kept) -> DeviceResult<()> {
    let read = match z.read {
        Some(read) => read,
        None => {
            let mut read = vial::read_values(port)?;
            // A test of this run's that a lost handle cut short left the hue one step away.
            if kept.runs(PROBE)
                && let Some(probe) = kept.probe()
            {
                read.colour = probe.colour;
            }
            *z.read.insert(read)
        }
    };
    kept.keep_probe(read.colour);
    let on = vial::is_on(port, read.colour)?;
    kept.put_back(PROBE);
    z.read = None;
    let start = read.start(on);
    // A start that another program cut short keeps what the board showed before it.
    if z.start.is_none() {
        z.start = Some(kept.start("rgb", start, vial_verdict));
    }
    z.shown = Shown::default();
    z.dirty = false;
    // Cut short, the board shows the effect it had or the one Candela was setting.
    let mut had = u16::from(start.effect);
    let mut on = start.on;
    if z.count.is_none() {
        kept.changing("rgb", Some(had), None);
        if !on {
            vial::set_effect(port, z.effect(), true)?;
            on = true;
        }
        let count = vial::count_effects(port)?;
        z.count = Some(count);
        had = count.into();
    }
    let effect = u16::from(z.effect());
    kept.changing("rgb", Some(had), Some(effect));
    vial::set_effect(port, z.effect(), !on)?;
    kept.set("rgb", Some(effect));
    Ok(())
}

/// One frame's colour on Vial's RGB system. The brightness never goes above what
/// the board had at start ([`vial`]).
fn frame_vial<I: HidIo>(
    port: &mut Port<I>,
    z: &mut VialZone,
    kept: &Kept,
    c: Rgb,
) -> DeviceResult<()> {
    let Some(start) = z.start else {
        return Ok(());
    };
    if z.dirty {
        z.dirty = false;
        let effect = u16::from(z.effect());
        kept.changing("rgb", kept.effect("rgb"), Some(effect));
        vial::set_effect(port, z.effect(), false)?;
        kept.set("rgb", Some(effect));
    }
    let [h, s, v] = rgb_to_hsv(c);
    if v > 0 && z.shown.colour != Some([h, s]) {
        vial::write(port, vial::COLOUR, &[h, s])?;
        z.shown.colour = Some([h, s]);
    }
    let raw = vial::brightness(v, start.brightness);
    if z.shown.brightness != Some(raw) {
        vial::write(port, vial::BRIGHTNESS, &[raw])?;
        z.shown.brightness = Some(raw);
    }
    Ok(())
}

/// Start for VialRGB: the start mode, then Candela's: the direct effect (or the
/// user's effect), keeping the board's speed and colour (section 7, Start, step 4).
fn start_rgb<I: HidIo>(
    port: &mut Port<I>,
    z: &mut RgbZone,
    kept: &Kept,
    notes: &mut Vec<String>,
) -> DeviceResult<()> {
    let read = vialrgb::read_mode(port)?;
    // A start that another program cut short keeps what the board showed before it.
    let start = match z.start {
        Some(start) => start,
        None => kept.start("vialrgb", read, rgb_verdict),
    };
    z.start = Some(start);
    z.dirty = false;
    if start.effect == DIRECT_EFFECT {
        notes.push(if z.hand_back(DIRECT_EFFECT) == ONE_COLOUR {
            "The keyboard was on VialRGB's direct effect when Candela started. Putting that back \
             would leave it dark until a program sends colours, so Candela leaves it on one colour \
             when it stops."
                .to_string()
        } else {
            "The keyboard was on VialRGB's direct effect when Candela started; Candela puts that \
             back when it stops, which leaves it dark until a program sends colours."
                .to_string()
        });
    }
    let [h, s, v] = start.hsv;
    let mode = Mode {
        effect: z.effect(),
        speed: z.speed.unwrap_or(start.speed),
        hsv: [h, s, v.min(z.ceiling)],
    };
    kept.changing("vialrgb", Some(read.effect), Some(mode.effect));
    vialrgb::set_mode(port, &mode)?;
    kept.set("vialrgb", Some(mode.effect));
    z.mode = Some(mode);
    z.shown = vec![None; z.leds.len()];
    Ok(())
}

/// One frame on VialRGB: with the direct effect, the LEDs that changed, in runs
/// of at most nine; with any other effect, the frame's average colour in `07 41`.
/// Brightness goes to the board's scale (0 to its ceiling).
fn frame_rgb<I: HidIo>(
    port: &mut Port<I>,
    z: &mut RgbZone,
    kept: &Kept,
    colors: &[Rgb],
) -> DeviceResult<()> {
    let Some(mode) = z.mode else {
        return Ok(());
    };
    let effect = z.effect();
    let speed = z.speed.unwrap_or(mode.speed);
    if effect == DIRECT_EFFECT {
        if z.dirty || mode.effect != DIRECT_EFFECT || mode.speed != speed {
            let next = Mode {
                effect,
                speed,
                ..mode
            };
            kept.changing("vialrgb", Some(mode.effect), Some(next.effect));
            vialrgb::set_mode(port, &next)?;
            kept.set("vialrgb", Some(next.effect));
            z.mode = Some(next);
            z.shown.fill(None);
            z.dirty = false;
        }
        let hsv: Vec<[u8; 3]> = (0..z.leds.len())
            .map(|i| {
                let [h, s, v] = rgb_to_hsv(colors.get(i).copied().unwrap_or(Rgb::BLACK));
                [h, s, vialrgb::scale(v, z.ceiling)]
            })
            .collect();
        let changed: Vec<bool> = hsv
            .iter()
            .zip(&z.shown)
            .map(|(c, shown)| *shown != Some(*c))
            .collect();
        for (first, count) in vialrgb::runs(&changed) {
            let Ok(first16) = u16::try_from(first) else {
                break;
            };
            let run = &hsv[first..first + count];
            port.ask(&vialrgb::direct_request(first16, run))?;
            for (i, c) in run.iter().enumerate() {
                z.shown[first + i] = Some(*c);
            }
        }
        return Ok(());
    }
    let [h, s, v] = rgb_to_hsv(average(colors));
    // Black keeps the colour and sets brightness 0.
    let hsv = if v == 0 {
        [mode.hsv[0], mode.hsv[1], 0]
    } else {
        [h, s, vialrgb::scale(v, z.ceiling)]
    };
    let next = Mode { effect, speed, hsv };
    if z.dirty || next != mode {
        // Colours alone leave the record as it is: the file is written once a session.
        if z.dirty || next.effect != mode.effect {
            kept.changing("vialrgb", Some(mode.effect), Some(next.effect));
        }
        vialrgb::set_mode(port, &next)?;
        if z.dirty || next.effect != mode.effect {
            kept.set("vialrgb", Some(next.effect));
        }
        z.mode = Some(next);
        z.dirty = false;
    }
    Ok(())
}

/// Stop for VialRGB (section 7, Stop, step 2): one `07 41` with the start values;
/// for a board that was off, first an effect that is on, with the start speed and
/// colour (the colour goes in only while the matrix is on), then off.
fn stop_rgb<I: HidIo>(port: &mut Port<I>, z: &mut RgbZone, start: Mode) -> DeviceResult<()> {
    z.mode = None;
    let [h, s, v] = start.hsv;
    let back = Mode {
        effect: z.hand_back(start.effect),
        hsv: [h, s, v.min(z.ceiling)],
        ..start
    };
    if back.effect == OFF
        && let Some(on) = z.on_effect()
    {
        vialrgb::set_mode(port, &Mode { effect: on, ..back })?;
    }
    vialrgb::set_mode(port, &back)
}

/// The effect option of a zone: Candela's colours, then the board's effects
/// (`board`), named by `names`.
fn effect_option(
    key: &str,
    zone: &str,
    names: Names,
    board: &[u16],
    choice: Choice,
) -> DeviceOption {
    let mut labels = vec![CANDELA.to_string()];
    labels.extend(board.iter().map(|&n| names.label(n)));
    let value = match choice {
        Choice::Candela => CANDELA.to_string(),
        Choice::Board(n) => names.label(n),
    };
    // A saved choice whose effect isn't counted yet stays shown.
    if !labels.contains(&value) {
        labels.push(value.clone());
    }
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    DeviceOption::choice(
        format!("{key}_effect"),
        format!("{zone} effect"),
        "Candela's colours: the keyboard shows the colours Candela sends. The others are the \
         keyboard's own effects, in Candela's colour and brightness; they are listed once Candela \
         has counted them, the first time it runs the lighting.",
        &labels,
        &value,
        CANDELA,
    )
    .in_group(OPTION_GROUP_LIGHTING)
}

/// The speed option of a zone, showing the user's speed or else the board's.
fn speed_option(key: &str, zone: &str, value: Option<u8>) -> DeviceOption {
    DeviceOption::number(
        format!("{key}_speed"),
        format!("{zone} speed"),
        "How fast the keyboard's own effects run. Until you change it, the keyboard keeps its own \
         speed.",
        (0.0, 255.0, 1.0),
        "",
        f64::from(value.unwrap_or(DEFAULT_SPEED)),
        f64::from(DEFAULT_SPEED),
    )
    .in_group(OPTION_GROUP_LIGHTING)
}

/// A speed option's value: a number, clamped to 0 to 255.
fn speed_value(value: &serde_json::Value) -> Option<u8> {
    value
        .as_f64()
        .filter(|v| v.is_finite())
        .map(|v| v.round().clamp(0.0, 255.0) as u8)
}

impl<I: HidIo> Via<I> {
    fn per_key(&self) -> bool {
        matches!(&self.lighting, Lighting::VialRgb(z) if z.per_key())
    }

    /// Whether Candela must still wait because another program uses the board
    /// ([`qmk_guard`]): it reads what is already there, which keeps the pause going
    /// while the other program talks. The frames held back meanwhile are owed.
    fn waits(&mut self) -> bool {
        if !self.port.quiet() {
            return false;
        }
        self.port.listen();
        let waits = self.port.quiet();
        self.frame_owed |= waits;
        waits
    }

    /// Whether the pause cut `r` short: a request held back, or a reply that didn't come
    /// while another program talked to the board. That isn't the device's error.
    fn cut_short<T>(&mut self, r: &DeviceResult<T>) -> bool {
        let held = self.port.take_held();
        match r {
            Ok(_) => false,
            Err(DeviceError::Timeout) => held || self.port.quiet(),
            Err(_) => held,
        }
    }

    /// Start (section 7, Start), unless another program cuts it short: then it waits for
    /// the first frame after the pause.
    fn take_over(&mut self) -> DeviceResult<()> {
        let Self {
            port,
            lighting,
            kept,
            start_notes,
            ..
        } = self;
        start_notes.clear();
        port.take_held();
        let r = match lighting {
            Lighting::Channels(zones) => zones
                .iter_mut()
                .try_for_each(|z| start_channel(port, z, kept, start_notes)),
            Lighting::Vial(z) => start_vial(port, z, kept),
            Lighting::VialRgb(z) => start_rgb(port, z, kept, start_notes),
        };
        self.start_owed = self.cut_short(&r);
        if self.start_owed {
            return Ok(());
        }
        if r.is_ok() {
            self.left_showing = false;
        }
        r
    }

    /// The next frame goes out whole, the effect too: another program may have changed
    /// them.
    fn afresh(&mut self) {
        match &mut self.lighting {
            Lighting::Channels(zones) => zones.iter_mut().for_each(|z| {
                z.shown = Shown::default();
                z.dirty = true;
            }),
            Lighting::Vial(z) => {
                z.shown = Shown::default();
                z.dirty = true;
            }
            Lighting::VialRgb(z) => {
                z.shown.fill(None);
                z.dirty = true;
            }
        }
    }

    /// One frame.
    fn frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        let Self {
            port,
            lighting,
            kept,
            ..
        } = self;
        match lighting {
            Lighting::Channels(zones) => {
                for (z, c) in zones.iter_mut().zip(colors) {
                    if z.start.is_some() {
                        frame_channel(port, z, kept, *c)?;
                    }
                }
                Ok(())
            }
            Lighting::Vial(z) => frame_vial(
                port,
                z,
                kept,
                colors.first().copied().unwrap_or(Rgb::BLACK),
            ),
            Lighting::VialRgb(z) => frame_rgb(port, z, kept, colors),
        }
    }

    /// Whether a put-back is owed: a system with its start values, or a colour-write
    /// test whose colour isn't back.
    fn owes(&self) -> bool {
        match &self.lighting {
            Lighting::Channels(zones) => zones.iter().any(|z| z.start.is_some()),
            Lighting::Vial(z) => z.start.is_some() || z.read.is_some(),
            Lighting::VialRgb(z) => z.start.is_some(),
        }
    }

    /// Stop's put-back (section 7, Stop). What another program cut short stays owed,
    /// with its start values, for the next try.
    fn hand_back(&mut self) -> DeviceResult<()> {
        let Self {
            port,
            lighting,
            kept,
            ..
        } = self;
        port.take_held();
        let mut first_error = None;
        match lighting {
            Lighting::Channels(zones) => {
                for z in zones {
                    if let Some(start) = z.start {
                        let r = channels::put_back(port, z.system, &start);
                        if put_back_done(port, kept, z.system.key(), r, &mut first_error) {
                            z.start = None;
                        }
                    }
                }
            }
            Lighting::Vial(z) => {
                if let Some(read) = z.read {
                    let r = vial::write(port, vial::COLOUR, &read.colour);
                    if put_back_done(port, kept, PROBE, r, &mut first_error) {
                        z.read = None;
                    }
                }
                if let Some(start) = z.start {
                    let r = vial::put_back(port, &start);
                    if put_back_done(port, kept, "rgb", r, &mut first_error) {
                        z.start = None;
                    }
                }
            }
            Lighting::VialRgb(z) => {
                if let Some(start) = z.start {
                    let r = stop_rgb(port, z, start);
                    if put_back_done(port, kept, "vialrgb", r, &mut first_error) {
                        z.start = None;
                    }
                }
            }
        }
        first_error.map_or(Ok(()), Err)
    }

    /// Puts back, at the opening, what a session before left owed (a stop while another
    /// program used the board, or none at all), when the board is quiet and still shows
    /// what Candela left there ([`judge`]): it shows its own already, or anything else,
    /// and nothing is written. Either way the record goes. A record this run keeps for a
    /// handle lost or opened again ([`Kept::runs`]) stays for the next start. Cut short, the
    /// record stays, with what went out of the put-back, and the next start judges the
    /// same: what shows is still Candela's doing, not the board's own.
    fn settle(&mut self) {
        if self.port.quiet() {
            return;
        }
        let r = self.settle_systems();
        self.port.take_held();
        if let Err(e) = r {
            tracing::debug!(
                "via: {}: putting back what the last session left: {e}",
                self.info.name
            );
        }
    }

    fn settle_systems(&mut self) -> DeviceResult<()> {
        let Self {
            port,
            lighting,
            kept,
            ..
        } = self;
        let settled = |system: &str, verdict| {
            qmk_guard::settled(&format!("via: {}, {system}", kept.name), verdict);
        };
        // The records to settle: those of a session before, kept for this board.
        let left = |system: &str| (!kept.runs(system)).then(|| kept.here(system)).flatten();
        match lighting {
            Lighting::Channels(zones) => {
                for z in zones.iter() {
                    let key = z.system.key();
                    let Some(left) = left(key) else {
                        continue;
                    };
                    if let Some(start) = kept.owed::<channels::Start>(key) {
                        let now = channels::read_start(port, z.system)?;
                        let verdict = channel_verdict(z.system)(&now, &start, &left);
                        if verdict == Verdict::Candelas {
                            let r = channels::put_back(port, z.system, &start);
                            if r.is_err() {
                                kept.left(key, channel_sent(port, z.system));
                            }
                            r?;
                        }
                        settled(key, verdict);
                    }
                    kept.put_back(key);
                }
                Ok(())
            }
            Lighting::Vial(_) => {
                let mut now = None;
                if !kept.runs(PROBE)
                    && let Some(probe) = kept.probe()
                {
                    let mut read = vial::read_values(port)?;
                    // The test writes a hue one step away (4.3).
                    let tested = [probe.colour[0].wrapping_add(1), probe.colour[1]];
                    let verdict = match read.colour {
                        c if c == tested => Verdict::Candelas,
                        c if c == probe.colour => Verdict::Own,
                        _ => Verdict::Changed,
                    };
                    if verdict == Verdict::Candelas {
                        vial::write(port, vial::COLOUR, &probe.colour)?;
                        read.colour = probe.colour;
                    }
                    kept.put_back(PROBE);
                    settled("rgb colour", verdict);
                    now = Some(read);
                }
                if let Some(left) = left("rgb") {
                    if let Some(start) = kept.owed::<vial::Start>("rgb") {
                        let read = match now {
                            Some(read) => read,
                            None => vial::read_values(port)?,
                        };
                        let verdict = vial_verdict(&read.start(true), &start, &left);
                        if verdict == Verdict::Candelas {
                            let r = vial::put_back(port, &start);
                            if r.is_err() {
                                kept.left("rgb", vial_sent(port));
                            }
                            r?;
                        }
                        settled("rgb", verdict);
                    }
                    kept.put_back("rgb");
                }
                Ok(())
            }
            Lighting::VialRgb(z) => {
                if let Some(left) = left("vialrgb") {
                    if let Some(start) = kept.owed::<Mode>("vialrgb") {
                        let now = vialrgb::read_mode(port)?;
                        let verdict = rgb_verdict(&now, &start, &left);
                        if verdict == Verdict::Candelas {
                            let r = stop_rgb(port, z, start);
                            if r.is_err() {
                                kept.left("vialrgb", rgb_sent(port));
                            }
                            r?;
                        }
                        settled("vialrgb", verdict);
                    }
                    kept.put_back("vialrgb");
                }
                Ok(())
            }
        }
    }

    /// A stop left the put-back owed: what Candela left showing, from what went out last
    /// ([`Port::sent`]), goes with the start values that stay, for the next opening.
    fn leave(&self) {
        let Self {
            port,
            lighting,
            kept,
            ..
        } = self;
        match lighting {
            Lighting::Channels(zones) => {
                for z in zones.iter().filter(|z| z.start.is_some()) {
                    kept.left(z.system.key(), channel_sent(port, z.system));
                }
            }
            Lighting::Vial(z) => {
                if z.read.is_some() {
                    kept.own.leave(&kept.key(PROBE));
                }
                if z.start.is_some() {
                    kept.left("rgb", vial_sent(port));
                }
            }
            Lighting::VialRgb(z) => {
                if z.start.is_some() {
                    kept.left("vialrgb", rgb_sent(port));
                }
            }
        }
    }
}

impl<I: HidIo + 'static> Device for Via<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn keeps_keys(&mut self) -> Option<Box<dyn KeepsKeys + '_>> {
        let Self { keys, port, .. } = self;
        let store = keys.as_mut()?;
        let link = port.for_keys();
        link.listen();
        Some(Box::new(Guarded { store, link }))
    }

    fn capabilities(&self) -> Capabilities {
        let output = if self.per_key() {
            OutputMode::Live { max_fps: MAX_FPS }
        } else {
            OutputMode::ZoneColors { max_fps: MAX_FPS }
        };
        let mut notes = vec![RAM_NOTE.to_string()];
        if self.left_showing {
            notes.push(qmk_guard::LEFT_SHOWING.to_string());
        }
        match &self.lighting {
            Lighting::Channels(_) => {
                notes.push(ZONES_NOTE.to_string());
                notes.push(CHANNELS_STOP_NOTE.to_string());
            }
            Lighting::Vial(z) => {
                notes.push(ZONES_NOTE.to_string());
                match z.start {
                    // A warning instead (`warning`).
                    Some(start) if start.brightness == 0 => {}
                    Some(start) => notes.push(format!(
                        "Brightness never goes above what the keyboard had when Candela started \
                         ({} of 255): it isn't known whether this firmware keeps a higher value \
                         within the keyboard's limit.",
                        start.brightness
                    )),
                    None => {}
                }
                notes.push(VIAL_STOP_NOTE.to_string());
            }
            Lighting::VialRgb(z) if z.per_key() => notes.push(PER_KEY_NOTE.to_string()),
            Lighting::VialRgb(_) => notes.push(ZONES_NOTE.to_string()),
        }
        if self.vial_marker {
            notes.push(VIAL_APP_NOTE.to_string());
        }
        notes.extend(self.notes.iter().cloned());
        notes.extend(self.start_notes.iter().cloned());
        Capabilities {
            output,
            keepalive_ms: Some(TICK_MS),
            notes,
        }
    }

    fn start(&mut self) -> DeviceResult<()> {
        // From the first change on, stop has something to put back.
        self.started = true;
        self.frame_owed = false;
        if self.waits() {
            self.start_notes.clear();
            self.start_owed = true;
            return Ok(());
        }
        self.take_over()
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        self.last.clear();
        self.last.extend_from_slice(colors);
        if !self.started || self.waits() {
            return Ok(());
        }
        if self.start_owed {
            self.take_over()?;
            if self.start_owed {
                return Ok(());
            }
            // Start leaves nothing shown: this frame goes out whole anyway.
            self.frame_owed = false;
        }
        if std::mem::take(&mut self.frame_owed) {
            self.afresh();
        }
        self.port.take_held();
        let r = self.frame(colors);
        if self.cut_short(&r) {
            self.frame_owed = true;
            return Ok(());
        }
        r
    }

    /// The service's tick while the lighting stands still: nothing goes out, unless a
    /// pause left a frame or a start owed; then the last frame goes out once, whole.
    /// Reading what is there tells of another program meanwhile.
    fn keepalive(&mut self) -> DeviceResult<()> {
        if !self.started || !(self.start_owed || self.frame_owed) || self.last.is_empty() {
            self.port.listen();
            return Ok(());
        }
        let last = std::mem::take(&mut self.last);
        self.write_frame(&last)
    }

    /// Never: the lighting is quiet while its colours don't change (sections 7 and 12).
    fn resend(&self) -> Resend {
        Resend::NEVER
    }

    fn forget_shown(&mut self) {
        match &mut self.lighting {
            Lighting::Channels(zones) => zones.iter_mut().for_each(|z| z.shown = Shown::default()),
            Lighting::Vial(z) => z.shown = Shown::default(),
            Lighting::VialRgb(z) => {
                z.shown.fill(None);
                z.dirty = true;
            }
        }
    }

    fn options(&self) -> Vec<DeviceOption> {
        let mut out = Vec::new();
        match &self.lighting {
            Lighting::Channels(zones) => {
                for z in zones.iter().filter(|z| z.system.effects()) {
                    let board: Vec<u16> = z
                        .count
                        .map_or_else(Vec::new, |c| (2..=u16::from(c)).collect());
                    let (key, name) = (z.system.key(), z.system.name());
                    out.push(effect_option(
                        key,
                        name,
                        z.names(self.listed),
                        &board,
                        z.choice,
                    ));
                    out.push(speed_option(
                        key,
                        name,
                        z.speed.or(z.start.map(|s| s.speed)),
                    ));
                }
            }
            Lighting::Vial(z) => {
                let board: Vec<u16> = z
                    .count
                    .map_or_else(Vec::new, |c| (2..=u16::from(c)).collect());
                out.push(effect_option(
                    "rgb",
                    "RGB lighting",
                    Names::Numbered,
                    &board,
                    z.choice,
                ));
            }
            Lighting::VialRgb(z) => {
                let speed = z
                    .speed
                    .or(z.mode.map(|m| m.speed))
                    .or(z.start.map(|m| m.speed));
                out.push(effect_option(
                    "rgb_matrix",
                    "RGB matrix",
                    Names::VialRgb,
                    &z.board_effects(),
                    z.choice,
                ));
                out.push(speed_option("rgb_matrix", "RGB matrix", speed));
            }
        }
        out
    }

    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        let bad = || DeviceError::Unsupported(format!("invalid value {value} for {key}"));
        let choice = |names: Names| value.as_str().and_then(|s| names.parse(s)).ok_or_else(bad);
        let listed = self.listed;
        match &mut self.lighting {
            Lighting::Channels(zones) => {
                for z in zones.iter_mut().filter(|z| z.system.effects()) {
                    if key == format!("{}_effect", z.system.key()) {
                        z.choice = choice(z.names_to_parse(listed))?;
                        z.dirty = true;
                        return Ok(());
                    }
                    if key == format!("{}_speed", z.system.key()) {
                        z.speed = Some(speed_value(value).ok_or_else(bad)?);
                        z.dirty = true;
                        return Ok(());
                    }
                }
            }
            Lighting::Vial(z) => {
                if key == "rgb_effect" {
                    z.choice = choice(Names::Numbered)?;
                    z.dirty = true;
                    return Ok(());
                }
            }
            Lighting::VialRgb(z) => {
                if key == "rgb_matrix_effect" {
                    z.choice = choice(Names::VialRgb)?;
                    z.dirty = true;
                    return Ok(());
                }
                if key == "rgb_matrix_speed" {
                    z.speed = Some(speed_value(value).ok_or_else(bad)?);
                    z.dirty = true;
                    return Ok(());
                }
            }
        }
        Err(DeviceError::Unsupported(format!("no option {key}")))
    }

    /// Puts the start values back (section 7, Stop). While another program uses the
    /// board nothing goes out, not even this: it waits for the rest of the pause, at
    /// most 3 s ([`qmk_guard::STOP_WAIT`]). After that the put-back is owed: the start
    /// values stay, for the next start and stop, and on disk with what Candela left
    /// showing for the next opening ([`Via::settle`]), and the device says that it still
    /// shows Candela's lighting.
    fn stop(&mut self) -> DeviceResult<()> {
        self.started = false;
        self.start_owed = false;
        self.frame_owed = false;
        if !self.owes() {
            return Ok(());
        }
        let until = self.port.now() + qmk_guard::STOP_WAIT;
        let mut result = Ok(());
        for _ in 0..4 {
            let left = until.saturating_duration_since(self.port.now());
            if !self.port.wait_quiet(left) {
                break;
            }
            result = self.hand_back();
            if !self.owes() {
                self.left_showing = false;
                return result;
            }
        }
        tracing::info!(
            "via: {}: another program is using it, so it still shows Candela's lighting; \
             Candela puts the keyboard's own back once it is quiet and opened again",
            self.info.name
        );
        self.leave();
        self.left_showing = true;
        result
    }

    fn warning(&self) -> Option<String> {
        if self.port.quiet() {
            return Some(qmk_guard::WARNING.to_string());
        }
        // On this firmware Candela never goes above the brightness it found.
        let dark = matches!(&self.lighting, Lighting::Vial(z) if z.start.is_some_and(|s| s.brightness == 0));
        dark.then(|| VIAL_DARK.to_string())
    }
}

/// What the scan says about an FF60/61 device Candela may not probe on its own.
fn unprobed(name: &str, seen: &Seen<'_>) -> String {
    format!(
        "{name} (USB {vid:04x}:{pid:04x}) may be a VIA keyboard. Candela sends it nothing until \
         you turn it on for this device: in the VIA and Vial keyboards module, add a device rule \
         for USB {vid:04x}:{pid:04x} like one of the keyboards it lists",
        vid = seen.vid,
        pid = seen.pid,
    )
}

/// Opens one matched HID interface: what can be read without sending anything
/// first (serial number, bus, report lengths), then, if the board may be probed,
/// the version read and the reads of its layout.
pub fn open(
    api: &HidApi,
    info: &hidapi::DeviceInfo,
    entry: &'static SupportedDevice,
) -> Result<Box<dyn Device>, String> {
    let (vendor, name) = crate::found_names(entry, info);
    let serial = info
        .serial_number()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let seen = Seen {
        vid: info.vendor_id(),
        pid: info.product_id(),
        serial,
        bluetooth: matches!(info.bus_type(), hidapi::BusType::Bluetooth),
    };
    let before = recognition::before_sending(&seen, entry);
    if let Before::Refuse(why) = &before {
        return Err(format!("{name}: {why}"));
    }
    let dev = hid_util::open_device(api, info)?;
    let mut desc = vec![0u8; DESCRIPTOR_MAX];
    let n = dev.get_report_descriptor(&mut desc).map_err(|e| {
        format!("{name}: reading its report descriptor: {e}; Candela sends nothing to it")
    })?;
    desc.truncate(n);
    recognition::check_reports(&desc)
        .map_err(|e| format!("{name}: {e}; Candela sends nothing to it"))?;
    let Before::Probe(probe) = before else {
        return Err(unprobed(&name, &seen));
    };
    // Every Vial board has the same serial number, so those are told apart by
    // their USB port.
    let id = if seen.vial_marker() {
        hid_util::port_id(DRIVER, info)
    } else {
        hid_util::device_id(DRIVER, info)
    };
    let meta = Meta {
        id,
        vendor,
        name: name.clone(),
        location: info.path().to_string_lossy().into_owned(),
        serial: serial.map(String::from),
        ids: (seen.vid, seen.pid),
        vial_marker: seen.vial_marker(),
        listed: probe == Probe::Listed,
        pauses: Pauses::service(),
        own: OwnLighting::service(),
    };
    let mut port = Port::new(dev, Gate::Version);
    // Keychron's own commands are another program's on its boards (the Launcher's).
    if crate::keychron_qmk::SUPPORTED.iter().any(|e| e.vid == seen.vid) {
        port = port.also_counting(qmk_guard::KEYCHRONS_OWN);
    }
    connect(port, meta)
        .map(|mut d| {
            d.settle();
            Box::new(d) as Box<dyn Device>
        })
        .map_err(|e| format!("{name}: {e}"))
}

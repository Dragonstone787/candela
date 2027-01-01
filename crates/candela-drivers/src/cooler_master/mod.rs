//! Cooler Master's ARGB controllers, the MM712 mouse, the MasterKeys Pro, MK750,
//! SK630 and SK650 keyboards: live lighting; the MP750 mats: still colours.
//!
//! **Experimental.** Nobody has run it on a device yet. Built from the written
//! description in
//! [`docs/protocols/cooler-master.md`](../../../../docs/protocols/cooler-master.md)
//! and Candela's own code alone; section numbers in comments are that description's.
//!
//! What it drives: the ports of the ARGB LED Controller and the Small ARGB
//! controller (firmware with live colours only), the parts on the ports of the ARGB
//! Gen 2 A1 controllers, the MM712's one light on its cable, each key of the
//! MasterKeys Pro S, Pro L and Pro L White and of the European MK750 (with its light
//! bar), SK630 and SK650, the others of those three in one colour, and the MP750
//! mats in one still colour ([`mat`]).
//!
//! The protocol in short ([`wire`]): 64-byte HID reports without a report id. Every
//! family has a message that starts live colours, and frames in one or more packets.
//!
//! The quirks:
//!
//! - Only the messages of [`wire::Family::allows`] can go out, checked right before
//!   the only write: nothing that saves, chooses a profile or an effect, or sets a
//!   LED count.
//! - The MM711, MM720, MM730 and MM530 mice are left out: whether their zone colours
//!   stay on the mouse without the save message isn't known (questions 4 and 5).
//! - The ARGB LED Controller and the small one answer nothing and have no known way
//!   back to the effect from before: they keep the last colours. Their firmware's
//!   date is their serial number; without live colours they aren't opened.
//! - A second-generation controller wants a row of black frames before the first real
//!   one, then every part's frame again and again. Section 7 gives a round every
//!   40 ms; a still picture is repeated every 50 ms, the service's shortest time.
//! - The Pro L White gets the brightest of the three colours as its brightness.
//! - The MK750, SK630 and SK650 have LEDs from number 128, which the frame's eight
//!   packets don't reach (question 12): those get a message each, only when their
//!   colour changed, [`ABOVE_EACH`] at a time after each frame and with each
//!   keepalive. Only their European boards' LED numbers are known (question 13): the
//!   others (US, Japanese, a firmware text that can't be read) get one colour for
//!   the whole keyboard.
//! - A keyboard's answer `FF AA` is a refusal, never data
//!   (`docs/research/wave1-open-questions.md`, section 4). A refused take-over: it
//!   isn't opened. A refused firmware question: one colour, as without the text. A
//!   refused colour message fails its frame; [`REFUSED_MAX`] such frames in a row
//!   give the keyboard back for good. A later keyboard that doesn't answer when it is
//!   opened has newer firmware that speaks another way: it isn't opened either.
//! - The MM711, MM720, MM730, MM530 and MM531 mice, the later keyboards but those three,
//!   and every other id of the description are left alone (the tests' list of them).

mod keys;
mod mat;
#[cfg(test)]
mod tests;
mod wire;

use crate::hid_lamparray::descriptor::Kind;
use crate::hid_util::{self, HidIo};
use crate::laptop_usb::report_len;
use crate::read_only::{describe, report_descriptor};
use crate::{Opened, SupportedDevice};
use candela_core::sleep::{NOTE_FALLS_BACK, SleepShow};
use candela_core::with_parts::{Ports, WithParts};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, Rgb, SleepLighting,
    ZoneInfo, ZoneLayout,
};
use hidapi::HidApi;
use std::time::{Duration, Instant};
use keys::Board;
use wire::{ALL, FIRST_MAX, Family, GEN2_MAX, Wire, message};

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "cooler_master";
const VENDOR: &str = "Cooler Master";
pub(crate) const VID: u16 = 0x2516;

const PRO_L: u16 = 0x003B;
const PRO_L_WHITE: u16 = 0x0047;
const MK750: u16 = 0x0067;
const SK630: u16 = 0x0089;
const SK650: u16 = 0x008D;

const MAX_FPS: f32 = 20.0;
/// Frames of a second-generation controller, at most.
const GEN2_FPS: f32 = 25.0;
/// The service repeats a still frame after half of this.
const GEN2_KEEPALIVE: Duration = Duration::from_millis(100);
/// Between the packets of its frames (section 8).
const GEN2_GAP: Duration = Duration::from_millis(2);
/// From the second start message to the first real frame (section 7).
const GEN2_SETTLE: Duration = Duration::from_millis(104);
/// Between two questions about a port, and before the live colours end.
const GEN2_AGAIN: Duration = Duration::from_millis(50);
const GEN2_SILENCE: Duration = Duration::from_millis(10);
/// A later keyboard's LEDs from 128 that go out after a frame or in a keepalive, at
/// most: with one keepalive every 50 ms the SK650's 35 take half a second.
const ABOVE_EACH: usize = 4;
/// The service calls the keepalive after half of this without a frame.
const ABOVE_TICK: Duration = Duration::from_millis(100);

const NOTE_WHOLE: &str =
    "One colour for the whole keyboard: the order of the keys of its layout isn't known.";
/// Frames in a row with a refused message, after which a keyboard is given back for
/// good.
const REFUSED_MAX: u8 = 3;
const NOT_THIS_PROTOCOL: &str = "it doesn't answer as a MasterKeys keyboard does: newer \
    firmware speaks another way; Candela sends it nothing more";
const REFUSES: &str = "it refuses the MasterKeys messages; Candela sends it nothing more";
const REFUSED_FRAMES: &str = "it refused three frames in a row, so Candela gave it back";

const fn entry(
    pid: u16,
    name: &'static str,
    interface: i32,
    (page, usage): (u16, u16),
) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: VENDOR,
        name,
        vid: VID,
        pid: Some(pid),
        interface: Some(interface),
        usage_page: Some(page),
        usage: Some(usage),
        collection: None,
        experimental: true,
    }
}

/// The devices of section 2 whose live colours are known not to be kept.
pub const SUPPORTED: &[SupportedDevice] = &[
    entry(0x1011, "ARGB LED Controller", 0, (0xFF00, 1)),
    entry(0x1000, "Small ARGB Controller", 0, (0xFF00, 1)),
    entry(0x0173, "ARGB Gen 2 A1", 1, (0xFF01, 1)),
    entry(0x01C9, "ARGB Gen 2 A1 V2", 1, (0xFF01, 1)),
    entry(0x01CB, "ARGB Gen 2 A1 Mini", 1, (0xFF01, 1)),
    entry(0x0169, "MM712", 3, (0xFF0A, 2)),
    entry(0x003C, "MasterKeys Pro S", 1, (0xFF00, 1)),
    entry(PRO_L, "MasterKeys Pro L", 1, (0xFF00, 1)),
    entry(PRO_L_WHITE, "MasterKeys Pro L White", 1, (0xFF00, 1)),
    entry(MK750, "MK750", 1, (0xFF00, 1)),
    entry(SK630, "SK630", 1, (0xFF00, 1)),
    entry(SK650, "SK650", 1, (0xFF00, 1)),
    // Section 16.3 names no interface.
    SupportedDevice {
        interface: None,
        ..entry(0x0105, "MP750 Medium", 0, (0xFF00, 1))
    },
    SupportedDevice {
        interface: None,
        ..entry(0x0107, "MP750 Large", 0, (0xFF00, 1))
    },
    SupportedDevice {
        interface: None,
        ..entry(0x0109, "MP750 XL", 0, (0xFF00, 1))
    },
];

/// The ids of sections 2 and 16 this driver leaves alone, and why (the tests check
/// that this driver never opens them; another driver may, as the monitors'). No
/// device rule may take them ([`crate::rules::NEVER_OPEN`]), but the monitors'.
pub(crate) const LEFT_ALONE: &[(u16, &str)] = &[
    (0x0101, "MM711: nobody knows whether its colours stay without being saved (section 16.1)"),
    (0x0141, "MM720: as above"),
    (0x0165, "MM730: as above"),
    (0x0065, "MM530: as above"),
    (0x0097, "MM531: no public driver (section 16.2)"),
    (0x0069, "MK850: its lighting needs messages nobody understands yet (section 16.4)"),
    (0x008F, "MK730: as above"),
    (0x0159, "SK620 white: as above"),
    (0x0157, "SK620 black: as above"),
    (0x014B, "SK622 white: as above"),
    (0x0149, "SK622 black: as above"),
    (0x015D, "SK652: as above"),
    (0x01AB, "SK653: as above"),
    (0x009F, "CK530: as above"),
    (0x0147, "CK530 V2: as above"),
    (0x0145, "CK550 V2: as above"),
    (0x007F, "CK552: as above"),
    (0x014F, "CK351: its colours go into a profile saved on it (section 16.4)"),
    (0x016D, "CK721: as above"),
    (0x0183, "CK721: as above"),
    (0x01EE, "CK721 Line: as above"),
    (0x01F2, "CK721 Line: as above"),
    (0x016F, "MK721: as above"),
    (0x01C3, "MK721: as above"),
    (0x004F, "RGB controller: nobody has described how it works"),
    (0x01BB, "monitor: another description's (monitor lighting)"),
    (0x01BF, "monitor: another description's (monitor lighting)"),
    (0x01A9, "GD160 desk: nobody has described how it works"),
];

fn family(pid: u16) -> Option<Family> {
    Some(match pid {
        0x1011 => Family::Argb,
        0x1000 => Family::Small,
        0x0173 | 0x01C9 | 0x01CB => Family::Gen2,
        0x0169 => Family::Mouse,
        0x003C | PRO_L | PRO_L_WHITE => Family::Keys,
        MK750 => Family::LaterKeys(Board::Mk750),
        SK630 => Family::LaterKeys(Board::Sk630),
        SK650 => Family::LaterKeys(Board::Sk650),
        0x0105 | 0x0107 | 0x0109 => Family::Mat,
        _ => return None,
    })
}

/// Whether the first controllers' firmware has live colours: its date is the serial
/// number, `A` and year, month, day, hour, minute (section 2.1).
fn live_firmware(family: Family, serial: Option<&str>) -> Result<(), String> {
    let since = match family {
        Family::Argb => 202_105_291_658u64,
        Family::Small => 202_104_052_336,
        _ => return Ok(()),
    };
    let date = serial
        .map(str::trim)
        .and_then(|s| s.strip_prefix('A'))
        .filter(|d| d.len() == 12 && d.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|d| d.parse::<u64>().ok());
    match date {
        Some(d) if d >= since => Ok(()),
        Some(_) => Err("its firmware has no live colours; update it with MasterPlus".into()),
        None => {
            tracing::info!("Cooler Master: serial number {serial:?} doesn't tell the firmware's date");
            Err("its serial number doesn't tell which firmware it has, so Candela sends nothing to it".into())
        }
    }
}

/// Where a zone's colours go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    /// A port of the ARGB LED Controller, from 0.
    Port(u8),
    /// The small controller's port.
    Only,
    /// A port of a second-generation controller, as a mask, and a part's address (0:
    /// first-generation parts).
    Part(u8, u8),
    Mouse,
    /// A keyboard's LEDs by their numbers: all its zones together.
    Keys,
    /// A later keyboard in one colour.
    Whole,
}

/// A later keyboard's LED from 128 (16.4).
#[derive(Clone, Copy)]
struct Above {
    led: u8,
    /// The colour it is to show; `None` before a frame.
    want: Option<Rgb>,
    /// The colour it was last given; `None`: not known.
    told: Option<Rgb>,
}

struct Lights<I> {
    wire: Wire<I>,
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    /// Each zone's target.
    targets: Vec<Target>,
    /// The colours each zone shows from Candela.
    shown: Vec<Option<Vec<Rgb>>>,
    /// Keyboards: the LED number of each LED, zone after zone.
    leds: Vec<u8>,
    /// A keyboard with white LEDs only.
    white: bool,
    /// Keyboards: what the frame last gave LEDs 0 to 127.
    framed: Option<[Rgb; 128]>,
    /// The LEDs from 128, and the one whose turn is next.
    above: Vec<Above>,
    turn: usize,
    /// Keyboards: calls in a row with a refused message, whether a message of the
    /// call now was taken, and whether the keyboard was given back for good.
    refused: u8,
    taken: bool,
    given_back: bool,
}

impl<I: HidIo> Lights<I> {
    fn open(io: I, pid: u16, info: DeviceInfo) -> DeviceResult<Self> {
        let family = family(pid).ok_or(DeviceError::Disconnected)?;
        let mut d = Self {
            wire: Wire { io, family },
            info,
            zones: Vec::new(),
            targets: Vec::new(),
            shown: Vec::new(),
            leds: Vec::new(),
            white: pid == PRO_L_WHITE,
            framed: None,
            above: Vec::new(),
            turn: 0,
            refused: 0,
            taken: false,
            given_back: false,
        };
        match family {
            Family::Argb => {
                for port in 0..4 {
                    d.add(
                        plain(format!("Port {}", port + 1), 0, FIRST_MAX),
                        Target::Port(port),
                    );
                }
            }
            Family::Small => d.add(plain("Port".into(), 0, FIRST_MAX), Target::Only),
            Family::Gen2 => d.look(if pid == 0x01CB { 1 } else { 3 })?,
            Family::Mouse => {
                d.add(ZoneInfo::new("Mouse", 1, ZoneLayout::Single), Target::Mouse);
            }
            Family::Keys | Family::LaterKeys(_) => {
                let firmware = d.keyboard_firmware()?;
                // "layout.minor.major"; layout 1 is ANSI, 2 ISO; no text: neither.
                let text = firmware.as_deref().unwrap_or_default();
                let ansi = text.starts_with("1.");
                let iso = text.starts_with("2.");
                let (board, later) = match (family, pid) {
                    (Family::LaterKeys(board), _) => (board, true),
                    (_, PRO_L | PRO_L_WHITE) => (Board::ProL, false),
                    _ => (Board::ProS, false),
                };
                d.info.firmware = firmware;
                if later && !iso {
                    // Only their European tables are known (question 13).
                    d.add(ZoneInfo::new("Keys", 1, ZoneLayout::Single), Target::Whole);
                    return Ok(d);
                }
                let (zones, leds) = keys::zones(board, ansi);
                for zone in zones {
                    d.add(zone, Target::Keys);
                }
                d.above = leds
                    .iter()
                    .filter(|&&led| led >= 128)
                    .map(|&led| Above {
                        led,
                        want: None,
                        told: None,
                    })
                    .collect();
                d.above.sort_unstable_by_key(|a| a.led);
                d.leds = leds;
            }
            // Never lights: `open_device` opens a mat as a [`mat::Mat`].
            Family::Mat => return Err(DeviceError::Unsupported("a mat isn't lit here".into())),
        }
        Ok(d)
    }

    fn add(&mut self, zone: ZoneInfo, target: Target) {
        self.zones.push(zone);
        self.targets.push(target);
        self.shown.push(None);
    }

    /// Takes the keyboard, asks for its firmware text and gives it back (section 7).
    /// A refused take-over: nothing more goes out. A refused question: no text.
    fn keyboard_firmware(&mut self) -> DeviceResult<Option<String>> {
        self.opening(wire::KEYS_TAKE, echoed)?
            .ok_or_else(|| DeviceError::NotAnswering(REFUSES.into()))?;
        let head = wire::KEYS_FIRMWARE;
        let text = self.opening(head, |r| {
            let text: String = r
                .strip_prefix(head)?
                .get(2..)?
                .iter()
                .take_while(|b| b.is_ascii_graphic())
                .map(|&b| char::from(b))
                .collect();
            Some(text)
        });
        // Given back even when the question went unanswered: it was taken.
        let back = self.give_back();
        let text = text?;
        back?;
        Ok(text)
    }

    /// A question when the keyboard is opened. A later keyboard gets it once: one that
    /// doesn't answer within the time of section 3 has newer firmware that speaks
    /// another way (`docs/research/wave1-open-questions.md`, section 4). The Pro S and
    /// Pro L get it a second time, as every question.
    fn opening<T>(
        &mut self,
        head: &[u8],
        take: impl FnMut(&[u8]) -> Option<T>,
    ) -> DeviceResult<Option<T>> {
        let m = message(head);
        if !matches!(self.wire.family, Family::LaterKeys(_)) {
            return self.wire.ask_or_refused(&m, take);
        }
        self.wire.once_or_refused(&m, take).map_err(|e| match e {
            DeviceError::Timeout => DeviceError::NotAnswering(NOT_THIS_PROTOCOL.into()),
            e => e,
        })
    }

    /// Gives the keyboard back to its own effect (section 7).
    fn give_back(&mut self) -> DeviceResult<()> {
        match self.wire.ask_or_refused(&message(wire::KEYS_GIVE), echoed)? {
            Some(()) => Ok(()),
            None => Err(DeviceError::Protocol(said_no(wire::KEYS_GIVE))),
        }
    }

    /// Finds out what hangs on the `ports` of a second-generation controller.
    fn look(&mut self, ports: u8) -> DeviceResult<()> {
        let version = |r: &[u8]| {
            (r.starts_with(&[0x80, wire::GEN2_FIRMWARE, 0x03]) && r.len() >= 5)
                .then(|| u16::from_le_bytes([r[3], r[4]]))
        };
        let v = self
            .wire
            .ask(&wire::gen2_read(wire::GEN2_FIRMWARE, None), version)?;
        self.info.firmware = Some(format!("{v:04X}"));
        for port in 1..=ports {
            let mask = 1 << (port - 1);
            let first = match self.steady(wire::GEN2_GENERATION, mask)?.as_deref() {
                Some([1, ..]) => true,
                Some([0, ..]) => false,
                _ => continue,
            };
            let name = format!("Port {port}");
            if first {
                // Parts and LEDs in each; the user can correct the sum.
                let leds = match self.steady(wire::GEN2_FIRST_PARTS, mask)?.as_deref() {
                    Some([parts, leds, ..]) => usize::from(*parts) * usize::from(*leds),
                    _ => 0,
                };
                self.add(
                    plain(name, leds.min(GEN2_MAX), GEN2_MAX),
                    Target::Part(mask, 0),
                );
                continue;
            }
            let Some(parts) = self.steady(wire::GEN2_SECOND_PARTS, mask)? else {
                continue;
            };
            let count = usize::from(parts.first().copied().unwrap_or(0)).min(5);
            let pairs = parts[1.min(parts.len())..].chunks_exact(2).take(count);
            for (i, part) in pairs.enumerate() {
                let (address, leds) = (part[0], usize::from(part[1]).min(GEN2_MAX));
                if leds > 0 && address != ALL {
                    let zone =
                        ZoneInfo::new(format!("{name} part {}", i + 1), leds, ZoneLayout::Linear);
                    self.add(zone, Target::Part(mask, address));
                }
            }
        }
        Ok(())
    }

    /// What a port answers to `command`, once two answers in a row agree (section
    /// 7); an empty port gives none.
    fn steady(&mut self, command: u8, mask: u8) -> DeviceResult<Option<Vec<u8>>> {
        let head = [0x80, command, 0x03, mask];
        let mut before: Option<Option<Vec<u8>>> = None;
        for _ in 0..4 {
            let asked = self.wire.once(&wire::gen2_read(command, Some(mask)), |r| {
                r.strip_prefix(&head).map(<[u8]>::to_vec)
            });
            let now = match asked {
                Ok(d) => Some(d),
                Err(DeviceError::Timeout) => None,
                Err(e) => return Err(e),
            };
            if before.as_ref() == Some(&now) {
                return Ok(now);
            }
            before = Some(now);
            std::thread::sleep(GEN2_AGAIN);
        }
        Ok(None)
    }

    /// The live switch of a second-generation controller, which repeats the value.
    fn gen2_live(&mut self, head: &'static [u8]) -> DeviceResult<()> {
        let want = [0x80, 0x01, 0x03, head[3]];
        self.wire
            .ask(&message(head), |r| r.starts_with(&want).then_some(()))
    }

    fn gen2_send(&mut self, frame: [wire::Message; 3]) -> DeviceResult<()> {
        for (i, m) in frame.iter().enumerate() {
            if i > 0 {
                std::thread::sleep(GEN2_GAP);
            }
            self.wire.send(m)?;
        }
        Ok(())
    }

    /// One zone's colours.
    fn send(&mut self, target: Target, leds: &[Rgb]) -> DeviceResult<()> {
        match target {
            Target::Port(p) => {
                for m in wire::argb_frame(p, leds) {
                    self.wire.send(&m)?;
                }
            }
            Target::Only => {
                for m in wire::small_frame(leds) {
                    self.wire.send(&m)?;
                }
            }
            Target::Part(mask, address) => {
                self.gen2_send(wire::gen2_frame(mask, address, leds))?;
            }
            Target::Mouse => self.wire.send(&wire::mouse_colour(leds[0]))?,
            Target::Keys => {
                let mut all = [Rgb::BLACK; 256];
                for (&at, &c) in self.leds.iter().zip(leds) {
                    all[usize::from(at)] = if self.white {
                        let v = c.r.max(c.g).max(c.b);
                        Rgb { r: v, g: v, b: v }
                    } else {
                        c
                    };
                }
                let mut low = [Rgb::BLACK; wire::KEYS_PACKETS * wire::KEYS_EACH];
                let framed = low.len();
                low.copy_from_slice(&all[..framed]);
                if self.framed != Some(low) {
                    self.framed = None;
                    for m in wire::keys_frame(&low) {
                        self.keys_ask(&m)?;
                    }
                    self.framed = Some(low);
                }
                for a in &mut self.above {
                    a.want = Some(all[usize::from(a.led)]);
                }
                self.catch_up()?;
            }
            Target::Whole => self.keys_ask(&wire::keys_whole(leds[0]))?,
        }
        Ok(())
    }

    /// A keyboard message, answered with its first bytes. A refusal fails the call
    /// it is in; the [`REFUSED_MAX`]th such call in a row gives the keyboard back for
    /// good.
    fn keys_ask(&mut self, m: &wire::Message) -> DeviceResult<()> {
        let head = [m[0], m[1], m[2]];
        if self
            .wire
            .ask_or_refused(m, |r| r.starts_with(&head).then_some(()))?
            .is_some()
        {
            self.taken = true;
            return Ok(());
        }
        self.refused += 1;
        if self.refused < REFUSED_MAX {
            return Err(DeviceError::Protocol(said_no(&head)));
        }
        tracing::warn!(
            "cooler_master: {} refused {REFUSED_MAX} frames in a row; given back",
            self.info.said()
        );
        self.given_back = true;
        // Nothing else could go out after it.
        let _ = self.give_back();
        Err(DeviceError::NotAnswering(REFUSED_FRAMES.into()))
    }

    /// One call's keyboard messages, unless the keyboard was given back for good. A
    /// call whose messages were all taken starts the count of refused ones again.
    fn counted(&mut self, call: impl FnOnce(&mut Self) -> DeviceResult<()>) -> DeviceResult<()> {
        if self.given_back {
            return Err(DeviceError::NotAnswering(REFUSED_FRAMES.into()));
        }
        self.taken = false;
        let done = call(self);
        if done.is_ok() && self.taken {
            self.refused = 0;
        }
        done
    }

    /// One frame: each zone that changed, or a keyboard's zones together.
    fn frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if colors.len() != self.total_leds() {
            return Err(DeviceError::Protocol(format!(
                "expected {} colours, got {}",
                self.total_leds(),
                colors.len()
            )));
        }
        if !self.leds.is_empty() {
            // A keyboard's zones go out together: one frame, and the LEDs above it.
            return self.send(Target::Keys, colors);
        }
        let mut rest = colors;
        for z in 0..self.zones.len() {
            let (leds, after) = rest.split_at(self.zones[z].led_count);
            rest = after;
            if leds.is_empty() || (!self.streams() && self.shown[z].as_deref() == Some(leds)) {
                continue;
            }
            self.shown[z] = None;
            self.send(self.targets[z], leds)?;
            self.shown[z] = Some(leds.to_vec());
        }
        Ok(())
    }

    /// Gives up to [`ABOVE_EACH`] of the LEDs from 128 whose colour changed their
    /// colour, each in its turn, so that none waits for ever while others change.
    fn catch_up(&mut self) -> DeviceResult<()> {
        let (n, first) = (self.above.len(), self.turn);
        let mut sent = 0;
        for step in 0..n {
            if sent == ABOVE_EACH {
                break;
            }
            let i = (first + step) % n;
            let Above { led, want, told } = self.above[i];
            let Some(want) = want.filter(|&w| told != Some(w)) else {
                continue;
            };
            self.above[i].told = None;
            self.keys_ask(&wire::keys_one(led, want))?;
            self.above[i].told = Some(want);
            self.turn = (i + 1) % n;
            sent += 1;
        }
        Ok(())
    }

    /// Whether every frame has to be repeated.
    fn streams(&self) -> bool {
        self.wire.family == Family::Gen2
    }
}

/// Whether a keyboard's answer repeats a mode message (`41`).
fn echoed(r: &[u8]) -> Option<()> {
    r.starts_with(&[0x41]).then_some(())
}

/// The error of a message a keyboard refused, by its first bytes.
fn said_no(head: &[u8]) -> String {
    let bytes: Vec<String> = head.iter().map(|b| format!("{b:02X}")).collect();
    format!("the keyboard refused {}", bytes.join(" "))
}

/// A port whose LEDs the user counts.
fn plain(name: String, leds: usize, max: usize) -> ZoneInfo {
    ZoneInfo::new(name, leds, ZoneLayout::Linear).resizable(0, max)
}

impl<I: HidIo> Device for Lights<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        let untested = "Untested. Quit MasterPlus and MasterCTRL while Candela runs.";
        match self.wire.family {
            Family::Argb | Family::Small => {
                Capabilities::live(MAX_FPS).with_note(untested).with_note(
                    "Set the LEDs of each port. It keeps the last colours when Candela stops.",
                )
            }
            Family::Gen2 => {
                // Two pauses in each part's frame, and as much again to send it.
                let round = 0.006 * self.targets.len().max(1) as f32;
                Capabilities::live(GEN2_FPS.min(1.0 / round))
                    .with_note(untested)
                    .with_keepalive(GEN2_KEEPALIVE)
            }
            Family::Mouse => Capabilities::live(MAX_FPS)
                .with_note(untested)
                .with_note("On its cable only."),
            Family::Keys => Capabilities::live(MAX_FPS).with_note(untested),
            Family::LaterKeys(_) if self.leds.is_empty() => Capabilities::live(MAX_FPS)
                .with_note(untested)
                .with_note(NOTE_WHOLE),
            Family::LaterKeys(_) => Capabilities::live(MAX_FPS)
                .with_note(untested)
                .with_keepalive(ABOVE_TICK),
            Family::Mat => unreachable!("a mat is opened as a mat::Mat, never as lights"),
        }
    }

    /// The LED count only says how many colours go out: nothing is written for it.
    fn lend_ports(&self) -> Result<usize, String> {
        Ok(usize::MAX)
    }

    fn set_zone_size(&mut self, zone: usize, led_count: usize) -> DeviceResult<()> {
        let z = self
            .zones
            .get_mut(zone)
            .filter(|z| {
                z.resizable
                    .is_some_and(|[a, b]| (a..=b).contains(&led_count))
            })
            .ok_or_else(|| {
                DeviceError::Unsupported(format!("no port takes {led_count} LEDs there"))
            })?;
        z.led_count = led_count;
        self.shown[zone] = None;
        Ok(())
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.forget_shown();
        for a in &mut self.above {
            a.want = None;
        }
        match self.wire.family {
            Family::Argb => self.wire.send(&message(wire::ARGB_START)),
            Family::Small => self.wire.send(&message(wire::SMALL_START)),
            Family::Gen2 => {
                let black = wire::gen2_frame(ALL, ALL, &[]);
                self.gen2_live(wire::GEN2_LIVE_ON)?;
                for _ in 0..2 {
                    self.gen2_send(black)?;
                }
                self.gen2_live(wire::GEN2_LIVE_ON)?;
                let on = Instant::now();
                for _ in 0..5 {
                    self.gen2_send(black)?;
                }
                std::thread::sleep(GEN2_SETTLE.saturating_sub(on.elapsed()));
                Ok(())
            }
            Family::Mouse => {
                self.mouse_start()?;
                self.wire.send(&message(wire::MOUSE_LIVE_ON))
            }
            Family::Keys | Family::LaterKeys(_) if self.given_back => {
                Err(DeviceError::NotAnswering(REFUSED_FRAMES.into()))
            }
            Family::Keys | Family::LaterKeys(_) => {
                if self.wire.ask_or_refused(&message(wire::KEYS_TAKE), echoed)?.is_none() {
                    self.given_back = true;
                    return Err(DeviceError::NotAnswering(REFUSES.into()));
                }
                Ok(())
            }
            Family::Mat => unreachable!("a mat is opened as a mat::Mat, never as lights"),
        }
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        self.counted(|d| d.frame(colors))
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        if !self.above.is_empty() {
            return self.counted(Self::catch_up);
        }
        if !self.streams() {
            return Ok(());
        }
        let last: Vec<Rgb> = self.shown.iter().flatten().flatten().copied().collect();
        if last.len() == self.total_leds() {
            self.write_frame(&last)?;
        }
        Ok(())
    }

    fn forget_shown(&mut self) {
        self.shown.fill(None);
        self.framed = None;
        for a in &mut self.above {
            a.told = None;
        }
    }

    fn sleep_lighting(&self) -> SleepLighting {
        if self.streams() {
            SleepLighting::none(NOTE_FALLS_BACK)
        } else {
            SleepLighting::off_and_dim()
        }
    }

    /// Off or dimmed as frames; a keyboard's LEDs from 128 all at once then, as
    /// nothing comes after it.
    fn show_sleep(&mut self, show: &SleepShow<'_>) -> DeviceResult<()> {
        candela_core::sleep::show_as_frames(self, show)?;
        self.counted(|d| {
            for _ in 0..d.above.len().div_ceil(ABOVE_EACH) {
                d.catch_up()?;
            }
            Ok(())
        })
    }

    fn stop(&mut self) -> DeviceResult<()> {
        self.forget_shown();
        for a in &mut self.above {
            a.want = None;
        }
        match self.wire.family {
            // No way back is known (question 3).
            Family::Argb | Family::Small => Ok(()),
            Family::Gen2 => {
                std::thread::sleep(GEN2_SILENCE);
                self.gen2_live(wire::GEN2_LIVE_OFF)
            }
            Family::Mouse => {
                self.wire.send(&message(wire::MOUSE_LIVE_OFF))?;
                self.mouse_start()
            }
            // Given back already, or refused the take-over: nothing goes out.
            Family::Keys | Family::LaterKeys(_) if self.given_back => Ok(()),
            Family::Keys | Family::LaterKeys(_) => self.give_back(),
            Family::Mat => unreachable!("a mat is opened as a mat::Mat, never as lights"),
        }
    }
}

impl<I: HidIo> Lights<I> {
    fn mouse_start(&mut self) -> DeviceResult<()> {
        self.wire.ask(&message(wire::MOUSE_START), |r| {
            r.starts_with(&wire::MOUSE_START[..2]).then_some(())
        })
    }
}

/// Opens the lighting interface of a device whose reports and firmware fit.
pub fn open(api: &HidApi, found: &hidapi::DeviceInfo, entry: &'static SupportedDevice) -> Opened {
    (open_device(api, found, entry), Vec::new())
}

fn open_device(
    api: &HidApi,
    found: &hidapi::DeviceInfo,
    entry: &'static SupportedDevice,
) -> Result<Box<dyn Device>, String> {
    let pid = found.product_id();
    let family = family(pid)
        .filter(|_| found.vendor_id() == VID && entry.pid == Some(pid))
        .ok_or_else(|| format!("{DRIVER}: opens each id only as itself"))?;
    live_firmware(family, found.serial_number())?;
    let io = hid_util::open_device(api, found)?;
    check_descriptor(&report_descriptor(&io)?)?;
    let kind = match family {
        Family::Mouse => DeviceKind::Mouse,
        Family::Keys | Family::LaterKeys(_) => DeviceKind::Keyboard,
        Family::Mat => DeviceKind::Mousepad,
        _ => DeviceKind::Controller,
    };
    // The first controllers' serial number is their firmware's date: every unit's.
    let id = if matches!(family, Family::Argb | Family::Small) {
        hid_util::port_id(DRIVER, found)
    } else {
        hid_util::device_id(DRIVER, found)
    };
    let info = describe(found, id, (VENDOR, entry.name), kind, DRIVER);
    let failed = |e| match e {
        DeviceError::Disconnected => format!("{VENDOR} {} doesn't answer", entry.name),
        DeviceError::NotAnswering(why) => why,
        e => format!("{VENDOR} {}: {e}", entry.name),
    };
    if family == Family::Mat {
        return Ok(Box::new(mat::Mat::open(io, info).map_err(failed)?));
    }
    let d = Lights::open(io, pid, info).map_err(failed)?;
    if d.zones.is_empty() {
        return Err(format!(
            "{VENDOR} {}: nothing is plugged into its ports",
            entry.name
        ));
    }
    Ok(WithParts::wrap(Box::new(d), Ports::resizable()))
}

/// 64-byte reports both ways, without report ids (section 3).
fn check_descriptor(desc: &[u8]) -> Result<(), String> {
    let lens = [Kind::Output, Kind::Input].map(|k| report_len(desc, k, 0));
    if lens != [Some(65); 2] {
        return Err(format!(
            "its reports ({lens:?}) aren't this family's; Candela sends nothing to it"
        ));
    }
    Ok(())
}

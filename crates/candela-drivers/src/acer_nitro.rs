//! The keyboard light of Acer Nitro and Predator laptops whose lighting runs on an
//! ENE KB5130 controller: the keyboard's zones and, where the controller lists them,
//! its single lights. The computer sees the controller as the HID device `0cf2:5130`
//! on the I²C bus, not on USB.
//!
//! **Experimental.** Nobody has run it on a real laptop yet. Built from
//! [`docs/protocols/acer-nitro.md`](../../../docs/protocols/acer-nitro.md) (section
//! numbers in comments are its) and Candela's own code alone.
//!
//! The protocol in short (sections 3 and 4): feature reports only, each with its
//! report id first. `A1` lists the controller's light targets, `A2` chooses the one
//! whose capabilities `A3` then gives, and `A4` sets one target's mode, brightness,
//! colour and the zones of a mask. Candela sends `A4` only in the static mode (02)
//! at full brightness, Candela's own colours doing the dimming.
//!
//! The quirks:
//!
//! - `0cf2` is ENE's vendor id, under which Candela drives Lian Li's hubs too (section
//!   2.1). This driver opens only product `5130`, only its collection FF5A:01, never
//!   on USB or Bluetooth (on I²C where hidapi says, [`admit`]), and only as itself: a
//!   device rule that hands it another id is refused. Rules can't name `5130` either,
//!   as Candela supports it.
//! - Open (7): `A1`, then `A2` and `A3` for each target Candela knows (21 the keyboard,
//!   65 and 83 single lights). Without a usable `A1` (an error or a short reply), the
//!   keyboard is taken to have four zones, as both sources send it. A listed target
//!   is driven only when its `A2` goes out and its `A3` checks out, and skipped
//!   otherwise (4.1); a single light only when `A1` lists it (question 2). If no
//!   listed target is left, nothing is opened.
//! - A frame sends one `A4` per changed zone; four zones that change to one colour go
//!   in one message with mask 0F, which is confirmed for four zones only. Nothing
//!   goes out at start or stop: the keyboard keeps the last colours until a power-off,
//!   after which it shows its own start-up wave (7). The wave isn't sent back (mode
//!   07 isn't on the allow-list).
//! - At most 50 messages a second (8): the frame rate is what the controller's zones
//!   allow at that pace.
//! - Nothing is saved on the controller (6). Only the messages of section 6 pass the
//!   allow-list ([`Gate`]); every row of section 11 is refused.

use crate::SupportedDevice;
use crate::hid_lamparray::descriptor::Kind;
use crate::hid_util::{self, HidIo, classify};
use crate::laptop_usb::{open_lighting, refused, report_len};
use crate::read_only::describe;
use crate::Opened;
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, Rgb, ZoneInfo,
    ZoneLayout,
};
use hidapi::{BusType, HidApi};

pub const DRIVER: &str = "acer_nitro";

/// ENE's vendor id, the controller's product id and its collection (section 2).
const VID: u16 = 0x0CF2;
const PID: u16 = 0x5130;
const USAGE_PAGE: u16 = 0xFF5A;
const USAGE: u16 = 0x0001;

pub const SUPPORTED: &[SupportedDevice] = &[SupportedDevice {
    driver: DRIVER,
    vendor: "Acer",
    name: "Nitro and Predator keyboard",
    vid: VID,
    pid: Some(PID),
    interface: None,
    usage_page: Some(USAGE_PAGE),
    usage: Some(USAGE),
    collection: None,
    experimental: true,
}];

/// The feature reports (section 3), each with its length, report id included.
const LIST: u8 = 0xA1;
const LIST_LEN: usize = 5;
/// `A2` is two bytes: the id and a target.
const CHOOSE: u8 = 0xA2;
const ABOUT: u8 = 0xA3;
const ABOUT_LEN: usize = 9;
const SET: u8 = 0xA4;
const SET_LEN: usize = 11;

/// The targets Candela knows (section 4.1).
const KEYBOARD: u8 = 0x21;
const EXTRA_LIGHT: u8 = 0x65;
const LOGO: u8 = 0x83;
const KNOWN: [u8; 3] = [KEYBOARD, EXTRA_LIGHT, LOGO];

/// The static mode, the only one sent (section 4.2), and its fixed bytes.
const STATIC: u8 = 0x02;
const NO_SPEED: u8 = 0x00;
const DIRECTION: u8 = 0x01;
/// Full brightness: 100 %, the highest value anyone tried (section 8).
const FULL: u8 = 0x64;

/// A target's zones at most (section 4.1), and the keyboard's without a usable `A1`.
const MAX_ZONES: u8 = 16;
const KEYBOARD_ZONES: u8 = 4;
/// The only count of zones for which one message to all of them is confirmed
/// (section 4.2).
const ALL_AT_ONCE: u8 = 4;

/// Messages a second at most (section 8), and frames a second at most.
const MESSAGES_PER_SECOND: f32 = 50.0;
const MAX_FPS: f32 = 20.0;

const NOTE: &str = "Untested. Nothing is saved on the keyboard: when Candela stops, the last \
     colours stay until the laptop is switched off. PredatorSense and NitroSense must not set the \
     lighting at the same time.";
const NOTE_GUESSED: &str =
    "It didn't say which lights it has, so Candela lights four keyboard zones.";

/// One light target, as `A3` gave it or as the defaults have it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Target {
    id: u8,
    zones: u8,
}

/// The allow-list. Reads: `A1` and `A3`. Writes: `A2` for a target Candela knows,
/// and `A4` exactly as section 6 has it, in the static mode, to a target found at
/// open, for one of its zones or (on four zones) all of them. Nothing else passes.
#[derive(Clone, Debug, Default)]
struct Gate {
    /// The targets `A4` may go to: those found at open.
    targets: Vec<Target>,
}

impl Gate {
    /// A feature report to read: only `A1` and `A3`.
    fn check_get(&self, id: u8, len: usize) -> Result<(), String> {
        match (id, len) {
            (LIST, LIST_LEN) | (ABOUT, ABOUT_LEN) => Ok(()),
            _ => Err(format!(
                "not on the allow-list (only the reads A1 and A3): get {id:02X} ({len} bytes)"
            )),
        }
    }

    /// A feature report to send.
    fn check_set(&self, r: &[u8]) -> Result<(), String> {
        match r {
            [CHOOSE, target] if KNOWN.contains(target) => Ok(()),
            [CHOOSE, ..] => Err(refused(r, "A2 names a target Candela knows, and nothing else")),
            &[SET, target, mode, bright, speed, direction, _, _, _, lo, hi] => {
                let Some(t) = self.targets.iter().find(|t| t.id == target) else {
                    return Err(refused(r, "a target found at open"));
                };
                if mode != STATIC {
                    return Err(refused(r, "the static mode only"));
                }
                if bright > FULL {
                    return Err(refused(r, "brightness 100 at most"));
                }
                if (speed, direction) != (NO_SPEED, DIRECTION) {
                    return Err(refused(r, "speed 00 and direction 01 for the static mode"));
                }
                let mask = u16::from_le_bytes([lo, hi]);
                let one = mask.count_ones() == 1 && mask.trailing_zeros() < u32::from(t.zones);
                let all = t.zones == ALL_AT_ONCE && mask == every_zone(t.zones);
                if !(one || all) {
                    return Err(refused(r, "one of the target's zones, or all four of four"));
                }
                Ok(())
            }
            _ => Err(refused(r, "only A2 and A4 of their lengths are sent")),
        }
    }
}

/// The mask of a target's every zone.
fn every_zone(zones: u8) -> u16 {
    ((1u32 << zones) - 1) as u16
}

/// `A4` in the static mode: one target's zones of `mask` in one colour (section 4.2).
fn colour_report(target: u8, brightness: u8, colour: Rgb, mask: u16) -> [u8; SET_LEN] {
    let [lo, hi] = mask.to_le_bytes();
    [
        SET, target, STATIC, brightness, NO_SPEED, DIRECTION, colour.r, colour.g, colour.b, lo, hi,
    ]
}

/// The targets `A1` lists (section 4.1): at most three, without zeros. `None`: no
/// usable answer, a short reply among them (a short reply is a failed `A1`).
fn parse_list(r: &[u8]) -> Option<Vec<u8>> {
    let &[LIST, n, a, b, c] = r else {
        return None;
    };
    let ids: Vec<u8> = [a, b, c]
        .into_iter()
        .take(usize::from(n).min(3))
        .filter(|&id| id != 0)
        .collect();
    (!ids.is_empty()).then_some(ids)
}

/// The capabilities `A3` gives for `id` (section 4.1), if they check out: its own id,
/// 1 to 16 zones, and the static mode among its modes (a mask of 0 means all).
fn parse_about(r: &[u8], id: u8) -> Option<Target> {
    let &[ABOUT, got, _, _, zones, m0, m1, m2, m3, ..] = r else {
        return None;
    };
    let modes = u32::from_le_bytes([m0, m1, m2, m3]);
    let static_ok = modes == 0 || modes & (1 << (STATIC - 1)) != 0;
    (got == id && (1..=MAX_ZONES).contains(&zones) && static_ok).then_some(Target { id, zones })
}

/// The only way to the controller: every report passes the gate first.
struct Port<I> {
    io: I,
    gate: Gate,
}

impl<I: HidIo> Port<I> {
    fn set(&mut self, report: &[u8]) -> DeviceResult<()> {
        if let Err(why) = self.gate.check_set(report) {
            tracing::error!("{DRIVER}: {why}");
            return Err(DeviceError::Protocol(why));
        }
        self.io.send_feature_report(report).map_err(classify)
    }

    /// Feature report `id` of `len` bytes; on Windows in a buffer of the collection's
    /// longest feature report (section 3).
    fn get(&mut self, id: u8, len: usize) -> DeviceResult<Vec<u8>> {
        if let Err(why) = self.gate.check_get(id, len) {
            tracing::error!("{DRIVER}: {why}");
            return Err(DeviceError::Protocol(why));
        }
        let mut buf = vec![0u8; len.max(self.io.feature_report_len().unwrap_or(0))];
        buf[0] = id;
        let n = self.io.get_feature_report(&mut buf).map_err(classify)?;
        buf.truncate(n.min(len));
        Ok(buf)
    }
}

struct Keyboard<I> {
    port: Port<I>,
    info: DeviceInfo,
    targets: Vec<Target>,
    zones: Vec<ZoneInfo>,
    /// What each zone of each target was last set to, as far as known.
    shown: Vec<Vec<Option<Rgb>>>,
    notes: Vec<String>,
}

impl<I: HidIo> Keyboard<I> {
    /// The open of section 7: which targets the controller has. Reads only, and `A2`.
    fn connect(io: I, info: DeviceInfo) -> DeviceResult<Self> {
        let mut port = Port {
            io,
            gate: Gate::default(),
        };
        let mut notes = Vec::new();
        let listed = match port.get(LIST, LIST_LEN) {
            Ok(r) => parse_list(&r),
            Err(DeviceError::Disconnected) => return Err(DeviceError::Disconnected),
            Err(_) => None,
        };
        let mut targets = Vec::new();
        match listed {
            Some(ids) => {
                for id in ids {
                    if !KNOWN.contains(&id) {
                        notes.push(format!(
                            "It lists a light Candela doesn't know (target {id:02X}): left alone."
                        ));
                        continue;
                    }
                    // Section 4.1: a target whose A2 or A3 doesn't go as described
                    // is skipped (no defaults for it: those are for a failed A1).
                    match port.set(&[CHOOSE, id]) {
                        Ok(()) => {}
                        Err(DeviceError::Disconnected) => return Err(DeviceError::Disconnected),
                        Err(e) => {
                            tracing::warn!("{DRIVER}: choosing target {id:02X} failed ({e}): skipped");
                            continue;
                        }
                    }
                    let about = match port.get(ABOUT, ABOUT_LEN) {
                        Ok(r) => parse_about(&r, id),
                        Err(DeviceError::Disconnected) => return Err(DeviceError::Disconnected),
                        Err(_) => None,
                    };
                    match about {
                        Some(t) => targets.push(t),
                        None => tracing::warn!("{DRIVER}: target {id:02X}: its A3 doesn't check out: skipped"),
                    }
                }
                if targets.is_empty() {
                    return Err(DeviceError::Protocol(
                        "none of the lights it lists answered as expected, so Candela sends nothing to it"
                            .into(),
                    ));
                }
            }
            None => {
                notes.push(NOTE_GUESSED.into());
                targets.push(Target {
                    id: KEYBOARD,
                    zones: KEYBOARD_ZONES,
                });
            }
        }
        port.gate.targets = targets.clone();
        let zones = targets.iter().map(zone_of).collect();
        let shown = targets
            .iter()
            .map(|t| vec![None; usize::from(t.zones)])
            .collect();
        Ok(Self {
            port,
            info,
            targets,
            zones,
            shown,
            notes,
        })
    }

    /// The most messages one frame can take: one per zone.
    fn worst_frame(&self) -> usize {
        self.targets.iter().map(|t| usize::from(t.zones)).sum()
    }
}

/// A target's zone as Candela shows it (section 9).
fn zone_of(t: &Target) -> ZoneInfo {
    let name = match t.id {
        KEYBOARD => "Keyboard",
        LOGO => "Logo",
        _ => "Extra light",
    };
    let layout = if t.zones > 1 {
        ZoneLayout::Linear
    } else {
        ZoneLayout::Single
    };
    ZoneInfo::new(name, usize::from(t.zones), layout)
}

impl<I: HidIo> Device for Keyboard<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        let worst = self.worst_frame().max(1) as f32;
        let mut caps = Capabilities::live((MESSAGES_PER_SECOND / worst).min(MAX_FPS)).with_note(NOTE);
        for n in &self.notes {
            caps = caps.with_note(n.clone());
        }
        caps
    }

    /// Nothing goes out before there is a frame (section 7).
    fn start(&mut self) -> DeviceResult<()> {
        self.forget_shown();
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        let total = self.worst_frame();
        if colors.len() != total {
            return Err(DeviceError::Protocol(format!(
                "expected {total} colours, got {}",
                colors.len()
            )));
        }
        let mut at = 0;
        for (t, target) in self.targets.clone().iter().enumerate() {
            let n = usize::from(target.zones);
            let want = &colors[at..at + n];
            at += n;
            let changed: Vec<usize> = (0..n)
                .filter(|&z| self.shown[t][z] != Some(want[z]))
                .collect();
            let same = want.iter().all(|c| *c == want[0]);
            if target.zones == ALL_AT_ONCE && changed.len() > 1 && same {
                self.shown[t].fill(None);
                let all = every_zone(target.zones);
                self.port.set(&colour_report(target.id, FULL, want[0], all))?;
                self.shown[t].fill(Some(want[0]));
                continue;
            }
            for z in changed {
                self.shown[t][z] = None;
                self.port.set(&colour_report(target.id, FULL, want[z], 1 << z))?;
                self.shown[t][z] = Some(want[z]);
            }
        }
        Ok(())
    }

    fn forget_shown(&mut self) {
        for s in &mut self.shown {
            s.fill(None);
        }
    }

    /// The last colours stay (section 7).
    fn stop(&mut self) -> DeviceResult<()> {
        self.forget_shown();
        Ok(())
    }
}

/// Whether a found interface may be this controller (section 2.1): this driver's
/// entry, ENE's id with product `5130`, the collection FF5A:01, and a bus that isn't
/// USB or Bluetooth (I²C, or unknown where hidapi can't tell).
fn admit(
    (vid, pid): (u16, u16),
    (page, usage): (u16, u16),
    bus: BusType,
    entry: &SupportedDevice,
) -> Result<(), String> {
    let ids = format!("{vid:04x}:{pid:04x}");
    if entry.driver != DRIVER || (entry.vid, entry.pid) != (VID, Some(PID)) {
        return Err(format!("{DRIVER}: opens {VID:04x}:{PID:04x} only as itself"));
    }
    if (vid, pid) != (VID, PID) {
        return Err(format!(
            "{DRIVER}: {ids} isn't the ENE KB5130 controller ({VID:04x}:{PID:04x}): it may be a \
             Lian Li device, so nothing is sent to it"
        ));
    }
    if (page, usage) != (USAGE_PAGE, USAGE) {
        return Err(format!(
            "{DRIVER}: {ids}: only the collection FF5A:01 is opened, not {page:04X}:{usage:02X}"
        ));
    }
    if !matches!(bus, BusType::I2c | BusType::Unknown) {
        return Err(format!(
            "{DRIVER}: {ids} on {bus:?}: the controller is on the I²C bus, so this isn't it"
        ));
    }
    Ok(())
}

fn admit_info(info: &hidapi::DeviceInfo, entry: &SupportedDevice) -> Result<(), String> {
    admit(
        (info.vendor_id(), info.product_id()),
        (info.usage_page(), info.usage()),
        info.bus_type(),
        entry,
    )
}

/// The collection declares report `A4` with the length of section 3 at least.
fn declares_colours(descriptor: &[u8]) -> Result<(), String> {
    match report_len(descriptor, Kind::Feature, SET) {
        Some(n) if n >= SET_LEN => Ok(()),
        _ => Err(format!(
            "its collection FF5A:01 has no feature report A4 of {SET_LEN} bytes"
        )),
    }
}

/// Opens the controller's collection after every check of [`admit`]; sends only the
/// reads of section 7.
pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, entry: &'static SupportedDevice) -> Opened {
    (open_keyboard(api, info, entry), Vec::new())
}

fn open_keyboard(
    api: &HidApi,
    info: &hidapi::DeviceInfo,
    entry: &'static SupportedDevice,
) -> Result<Box<dyn Device>, String> {
    admit_info(info, entry)?;
    let may = |i: &hidapi::DeviceInfo| admit_info(i, entry).is_ok();
    let (io, found, ()) = open_lighting(api, info, may, declares_colours)?;
    let id = hid_util::device_id(DRIVER, &found);
    let info = describe(&found, id, (entry.vendor, entry.name), DeviceKind::Keyboard, DRIVER);
    let name = info.name.clone();
    let keyboard = Keyboard::connect(io, info).map_err(|e| format!("{name}: {e}"))?;
    Ok(Box::new(keyboard))
}

/// Against the golden packets of section 13 and the forbidden list of section 11.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::laptop_usb::tests::{descriptor, packet};
    use crate::read_only::testing::test_info;
    use crate::rules::DeviceRule;
    use crate::{Interface, Matcher};
    use std::sync::{Arc, Mutex};

    /// The golden packets of section 13, as the description prints them.
    const G1: &str = "A4 21 02 64 00 01 FF 00 00 01 00";
    const G2: &str = "A4 21 02 64 00 01 00 00 FF 08 00";
    const G3: &str = "A4 21 02 64 00 01 10 20 30 0F 00";
    const G4: &str = "A4 21 02 64 00 01 00 00 00 0F 00";
    const G5: &str = "A4 21 07 64 04 01 00 00 00 0F 00";
    const G6: &str = "A4 65 02 32 00 01 FF FF FF 01 00";
    const G7_CHOOSE: &str = "A2 21";
    const G7_ABOUT: &str = "A3 21 5A 09 04 FB 07 00 00";

    fn hex(s: &str) -> Vec<u8> {
        packet(s, s.split_whitespace().count())
    }

    /// A KB5130 as sections 4 and 7 have it: `A1` lists `list` (`None`: it fails),
    /// and `A3` answers for the target `A2` chose from `about`.
    #[derive(Default)]
    struct Controller {
        list: Option<Vec<u8>>,
        about: Vec<(u8, Vec<u8>)>,
        chosen: Option<u8>,
        /// Every report sent, and every read asked for (`get XX`), in order.
        log: Vec<String>,
        /// The collection's longest feature report, as on Windows.
        longest: Option<usize>,
        /// Lengths of the read buffers.
        buffers: Vec<usize>,
        /// The targets whose `A2` fails, with this error text.
        refuse_choose: Vec<(u8, &'static str)>,
    }

    #[derive(Clone, Default)]
    struct Fake(Arc<Mutex<Controller>>);

    impl HidIo for Fake {
        fn write(&mut self, _: &[u8]) -> DeviceResult<usize> {
            panic!("no output reports")
        }
        fn read_timeout(&mut self, _: &mut [u8], _: i32) -> DeviceResult<usize> {
            panic!("no input reports")
        }
        fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
            let mut c = self.0.lock().unwrap();
            let line: Vec<String> = data.iter().map(|b| format!("{b:02X}")).collect();
            c.log.push(line.join(" "));
            if data[0] == CHOOSE {
                if let Some((_, why)) = c.refuse_choose.iter().find(|(id, _)| *id == data[1]) {
                    return Err(DeviceError::Io((*why).into()));
                }
                c.chosen = Some(data[1]);
            }
            Ok(())
        }
        fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
            let mut c = self.0.lock().unwrap();
            c.log.push(format!("get {:02X}", buf[0]));
            c.buffers.push(buf.len());
            let answer = match buf[0] {
                LIST => c.list.clone(),
                ABOUT => {
                    let chosen = c.chosen;
                    c.about.iter().find(|(id, _)| Some(*id) == chosen).map(|a| a.1.clone())
                }
                _ => None,
            };
            let Some(a) = answer else {
                return Err(DeviceError::Io("no answer".into()));
            };
            let n = a.len().min(buf.len());
            buf[..n].copy_from_slice(&a[..n]);
            Ok(n)
        }
        fn feature_report_len(&mut self) -> Option<usize> {
            self.0.lock().unwrap().longest
        }
    }

    fn about(id: u8, zones: u8, modes: u32) -> (u8, Vec<u8>) {
        let mut r = vec![ABOUT, id, 0x5A, 0x09, zones];
        r.extend(modes.to_le_bytes());
        (id, r)
    }

    /// `A1`'s reply listing `ids`, padded to its length.
    fn list_of(ids: &[u8]) -> Vec<u8> {
        let mut r = vec![LIST, ids.len() as u8];
        r.extend(ids);
        r.resize(LIST_LEN, 0);
        r
    }

    /// A controller whose `A1` replies `list` (`None`: it fails), whose `A3` answers
    /// from `abouts` and whose `A2` fails for `refused`; and what opening it gives.
    fn opening(
        list: Option<Vec<u8>>,
        abouts: Vec<(u8, Vec<u8>)>,
        refused: Vec<(u8, &'static str)>,
    ) -> (DeviceResult<Keyboard<Fake>>, Fake) {
        let fake = Fake::default();
        {
            let mut c = fake.0.lock().unwrap();
            c.list = list;
            c.about = abouts;
            c.refuse_choose = refused;
        }
        (Keyboard::connect(fake.clone(), test_info(DRIVER)), fake)
    }

    fn keyboard(list: Option<&[u8]>, abouts: Vec<(u8, Vec<u8>)>) -> (Keyboard<Fake>, Fake) {
        match opening(list.map(list_of), abouts, vec![]) {
            (Ok(k), fake) => (k, fake),
            (Err(e), _) => panic!("it didn't open: {e}"),
        }
    }

    /// The usual one: the keyboard and the extra light, as golden packet 7 has them.
    fn usual() -> (Keyboard<Fake>, Fake) {
        keyboard(
            Some(&[KEYBOARD, EXTRA_LIGHT]),
            vec![(KEYBOARD, hex(G7_ABOUT)), about(EXTRA_LIGHT, 1, 0x3B)],
        )
    }

    /// What went out since the last look.
    fn sent(f: &Fake) -> Vec<String> {
        std::mem::take(&mut f.0.lock().unwrap().log)
    }

    #[test]
    fn golden_packets_1_to_4_and_6_are_what_the_driver_builds() {
        let red = Rgb::new(0xFF, 0, 0);
        let blue = Rgb::new(0, 0, 0xFF);
        for (built, golden) in [
            (colour_report(KEYBOARD, FULL, red, 0x01), G1),
            (colour_report(KEYBOARD, FULL, blue, 0x08), G2),
            (colour_report(KEYBOARD, FULL, Rgb::new(0x10, 0x20, 0x30), 0x0F), G3),
            (colour_report(KEYBOARD, FULL, Rgb::BLACK, 0x0F), G4),
            (colour_report(EXTRA_LIGHT, 0x32, Rgb::WHITE, 0x01), G6),
        ] {
            assert_eq!(built.to_vec(), hex(golden), "{golden}");
        }
        let (k, _) = usual();
        for g in [G1, G2, G3, G4, G6] {
            assert!(k.port.gate.check_set(&hex(g)).is_ok(), "{g}");
        }
    }

    #[test]
    fn golden_packet_7_the_keyboards_capabilities() {
        assert_eq!(
            parse_about(&hex(G7_ABOUT), KEYBOARD),
            Some(Target { id: KEYBOARD, zones: 4 })
        );
        let (k, fake) = usual();
        assert_eq!(k.targets, [Target { id: KEYBOARD, zones: 4 }, Target { id: EXTRA_LIGHT, zones: 1 }]);
        // Reads and the choice only: nothing that lights.
        assert_eq!(sent(&fake), ["get A1", G7_CHOOSE, "get A3", "A2 65", "get A3"]);
        let zones: Vec<(&str, usize)> = k.zones().iter().map(|z| (z.name.as_str(), z.led_count)).collect();
        assert_eq!(zones, [("Keyboard", 4), ("Extra light", 1)]);
        assert!(k.notes.is_empty());
    }

    /// Golden packet 5, the start-up wave: the lead hasn't allowed it (section 7), so
    /// it can't go out, nor any other mode but the static one.
    #[test]
    fn section_11_every_mode_but_static_is_refused() {
        let (k, _) = usual();
        assert!(k.port.gate.check_set(&hex(G5)).is_err());
        let good = hex(G3);
        for mode in (0..=255u8).filter(|&m| m != STATIC) {
            let mut r = good.clone();
            r[2] = mode;
            assert!(k.port.gate.check_set(&r).is_err(), "mode {mode:02X}");
        }
    }

    #[test]
    fn section_11_nothing_but_section_6_can_go_out() {
        let (k, _) = usual();
        let gate = &k.port.gate;
        let good = hex(G1);
        assert!(gate.check_set(&good).is_ok());
        // Any one byte changed: only a colour, or another single zone, passes.
        for at in 0..SET_LEN {
            for b in (0..=255u8).filter(|&b| b != good[at]) {
                let mut r = good.clone();
                r[at] = b;
                let colour = (6..9).contains(&at);
                let bright = at == 3 && b <= FULL;
                let zone = at == 9 && matches!(b, 0x02 | 0x04 | 0x08 | 0x0F);
                // The extra light has one zone, which golden packet 1's mask names.
                let light = at == 1 && b == EXTRA_LIGHT;
                assert_eq!(
                    gate.check_set(&r).is_ok(),
                    colour || bright || zone || light,
                    "byte {at} = {b:02X}"
                );
            }
        }
        // The single light: its one zone only.
        let mut light = hex(G6);
        assert!(gate.check_set(&light).is_ok());
        light[9] = 0x02;
        assert!(gate.check_set(&light).is_err());
        // Brightness above 100 (section 11).
        for b in 0x65..=0xFF {
            let mut r = good.clone();
            r[3] = b;
            assert!(gate.check_set(&r).is_err());
        }
        // The "A4 41–48" messages and every target not found at open, the logo
        // among them on this laptop.
        for target in (0..=255u8).filter(|t| ![KEYBOARD, EXTRA_LIGHT].contains(t)) {
            let mut r = good.clone();
            r[1] = target;
            assert!(gate.check_set(&r).is_err(), "target {target:02X}");
        }
        // Two zones of four, no zone, zones beyond the fourth.
        for mask in [0x0000u16, 0x0003, 0x0005, 0x000E, 0x0010, 0x0100, 0x8000, 0xFFFF, 0x001F] {
            let r = colour_report(KEYBOARD, FULL, Rgb::WHITE, mask);
            assert!(gate.check_set(&r).is_err(), "mask {mask:04X}");
        }
        // Other lengths and every other report id.
        assert!(gate.check_set(&good[..10]).is_err());
        assert!(gate.check_set(&[&good[..], &[0]].concat()).is_err());
        for id in (0..=255u8).filter(|&i| i != CHOOSE && i != SET) {
            let mut r = good.clone();
            r[0] = id;
            assert!(gate.check_set(&r).is_err(), "id {id:02X}");
            assert!(gate.check_set(&[id, KEYBOARD]).is_err());
        }
        // A2 for the targets Candela knows only.
        for t in 0..=255u8 {
            assert_eq!(gate.check_set(&[CHOOSE, t]).is_ok(), KNOWN.contains(&t), "A2 {t:02X}");
        }
        assert!(gate.check_set(&[CHOOSE, KEYBOARD, 0]).is_err());
        assert!(gate.check_set(&[]).is_err());
        // Reads: A1 and A3 of their lengths only.
        for id in 0..=255u8 {
            for len in [2, 5, 9, 11, 64] {
                let ok = (id, len) == (LIST, LIST_LEN) || (id, len) == (ABOUT, ABOUT_LEN);
                assert_eq!(gate.check_get(id, len).is_ok(), ok, "get {id:02X} {len}");
            }
        }
    }

    #[test]
    fn a_driver_that_asks_for_a_forbidden_report_sends_nothing() {
        let (mut k, fake) = usual();
        sent(&fake);
        assert!(k.port.set(&hex(G5)).is_err());
        assert!(k.port.set(&colour_report(0x41, FULL, Rgb::WHITE, 1)).is_err());
        assert!(k.port.get(SET, SET_LEN).is_err());
        assert!(sent(&fake).is_empty());
    }

    #[test]
    fn a_frame_sends_one_message_per_changed_zone_and_four_alike_in_one() {
        let (mut k, fake) = usual();
        sent(&fake);
        k.start().unwrap();
        assert!(sent(&fake).is_empty(), "nothing at start");
        let red = Rgb::new(0xFF, 0, 0);
        let blue = Rgb::new(0, 0, 0xFF);
        // Four zones of one colour: one message (golden packet 3); the light its own.
        let tint = Rgb::new(0x10, 0x20, 0x30);
        k.write_frame(&[tint, tint, tint, tint, Rgb::WHITE]).unwrap();
        assert_eq!(sent(&fake), [G3, "A4 65 02 64 00 01 FF FF FF 01 00"]);
        // Nothing changed: nothing.
        k.write_frame(&[tint, tint, tint, tint, Rgb::WHITE]).unwrap();
        assert!(sent(&fake).is_empty());
        // Zone 1 red, zone 4 blue: golden packets 1 and 2.
        k.write_frame(&[red, tint, tint, blue, Rgb::WHITE]).unwrap();
        assert_eq!(sent(&fake), [G1, G2]);
        // All four black: golden packet 4.
        k.write_frame(&[Rgb::BLACK; 5]).unwrap();
        assert_eq!(sent(&fake), [G4, "A4 65 02 64 00 01 00 00 00 01 00"]);
        // One zone back to what it was: only that zone, even if then all are alike.
        k.write_frame(&[Rgb::BLACK, Rgb::BLACK, red, Rgb::BLACK, Rgb::BLACK]).unwrap();
        k.write_frame(&[Rgb::BLACK; 5]).unwrap();
        assert_eq!(sent(&fake), ["A4 21 02 64 00 01 FF 00 00 04 00", "A4 21 02 64 00 01 00 00 00 04 00"]);
        // Forgotten (before a still frame goes again, after a wake): all again.
        k.forget_shown();
        k.write_frame(&[Rgb::BLACK; 5]).unwrap();
        assert_eq!(sent(&fake).len(), 2);
        assert!(k.write_frame(&[Rgb::BLACK; 4]).is_err(), "the wrong number of colours");
        k.stop().unwrap();
        assert!(sent(&fake).is_empty(), "nothing at stop");
    }

    #[test]
    fn at_most_fifty_messages_a_second() {
        let (k, _) = usual();
        let fps = k.capabilities().output.max_fps().unwrap();
        assert!(fps * k.worst_frame() as f32 <= 50.0, "{fps}");
        let (k, _) = keyboard(Some(&[KEYBOARD]), vec![about(KEYBOARD, 16, 0)]);
        assert_eq!(k.worst_frame(), 16);
        let fps = k.capabilities().output.max_fps().unwrap();
        assert!(fps * 16.0 <= 50.0 && fps > 0.0);
        // A keyboard of more than four zones gets one message per zone, never a mask
        // of several.
        let (mut k, fake) = keyboard(Some(&[KEYBOARD]), vec![about(KEYBOARD, 8, 0)]);
        sent(&fake);
        k.write_frame(&[Rgb::WHITE; 8]).unwrap();
        let masks: Vec<String> = sent(&fake).iter().map(|l| l[27..].to_string()).collect();
        assert_eq!(masks, ["01 00", "02 00", "04 00", "08 00", "10 00", "20 00", "40 00", "80 00"]);
    }

    /// Section 4.1: without a usable `A1`, four keyboard zones and no single light
    /// (question 2); a listed target is taken only as `A3` describes it, and skipped
    /// when its `A2` or `A3` fails. Changed with the review of 2026-12-24: before, a
    /// keyboard whose `A3` failed got the four zones too, and a short `A1` counted.
    #[test]
    fn the_targets_come_from_a1_and_a3_or_the_keyboards_defaults() {
        let four = [Target { id: KEYBOARD, zones: 4 }];
        let light = [Target { id: EXTRA_LIGHT, zones: 1 }];
        // A1 fails, lists nothing or replies short (as an error is): the defaults.
        for list in [None, Some(list_of(&[])), Some(hex("A1 01 21")), Some(hex("A1 01 21 00"))] {
            let (k, fake) = opening(list.clone(), vec![about(EXTRA_LIGHT, 1, 0)], vec![]);
            let Ok(k) = k else { panic!("{list:?}") };
            assert_eq!(k.targets, four, "{list:?}");
            assert!(k.capabilities().notes.iter().any(|n| n == NOTE_GUESSED));
            assert_eq!(sent(&fake), ["get A1"], "no A2 without a list");
        }
        // The keyboard's A3 fails or names another target: the keyboard is skipped,
        // no defaults for it; the extra light stays.
        let (k, _) = keyboard(Some(&[KEYBOARD, EXTRA_LIGHT]), vec![about(EXTRA_LIGHT, 1, 0)]);
        assert_eq!(k.targets, light);
        assert!(!k.notes.iter().any(|n| n == NOTE_GUESSED));
        let (k, _) = keyboard(
            Some(&[KEYBOARD, EXTRA_LIGHT]),
            vec![(KEYBOARD, about(LOGO, 4, 0).1), about(EXTRA_LIGHT, 1, 0)],
        );
        assert_eq!(k.targets, light);
        // Zones 0 or over 16, or no static mode among its modes (mode 1 alone; every
        // mode but static): skipped, a single light as well as the keyboard.
        for (zones, modes) in [(0, 0), (17, 0), (4, 0x01), (4, 0x7FD)] {
            let (k, _) = keyboard(Some(&[KEYBOARD, LOGO]), vec![about(KEYBOARD, 4, 0x7FB), about(LOGO, zones, modes)]);
            assert_eq!(k.targets, four, "logo {zones} {modes:X}");
            let (mut k, fake) = keyboard(Some(&[KEYBOARD, LOGO]), vec![about(KEYBOARD, zones, modes), about(LOGO, 1, 0)]);
            assert_eq!(k.targets, [Target { id: LOGO, zones: 1 }], "keyboard {zones} {modes:X}");
            sent(&fake);
            k.write_frame(&[Rgb::WHITE]).unwrap();
            assert_eq!(sent(&fake), ["A4 83 02 64 00 01 FF FF FF 01 00"], "nothing to the skipped keyboard");
        }
        // Nothing listed checks out: not opened, and nothing but the reads and A2 went out.
        let (k, fake) = opening(Some(list_of(&[KEYBOARD, EXTRA_LIGHT])), vec![(KEYBOARD, about(LOGO, 4, 0).1)], vec![]);
        assert!(matches!(k.err(), Some(DeviceError::Protocol(_))));
        assert_eq!(sent(&fake), ["get A1", "A2 21", "get A3", "A2 65", "get A3"]);
        let (k, _) = opening(Some(list_of(&[0x47])), vec![], vec![]);
        assert!(k.is_err(), "only a light Candela doesn't know");
        // An A2 that fails skips its target, without its A3; a lost device fails
        // the opening.
        let abouts = || vec![(KEYBOARD, hex(G7_ABOUT)), about(EXTRA_LIGHT, 1, 0)];
        let (k, fake) = opening(Some(list_of(&[KEYBOARD, EXTRA_LIGHT])), abouts(), vec![(KEYBOARD, "refused")]);
        let Ok(k) = k else { panic!("the extra light opens") };
        assert_eq!(k.targets, light);
        assert_eq!(sent(&fake), ["get A1", "A2 21", "A2 65", "get A3"]);
        let (k, _) = opening(Some(list_of(&[KEYBOARD, EXTRA_LIGHT])), abouts(), vec![(EXTRA_LIGHT, "refused")]);
        let Ok(k) = k else { panic!("the keyboard opens") };
        assert_eq!(k.targets, four);
        let (k, _) = opening(Some(list_of(&[KEYBOARD])), abouts(), vec![(KEYBOARD, "device disconnected")]);
        assert!(matches!(k.err(), Some(DeviceError::Disconnected)));
        // A mode mask of 0 means every mode; the logo when listed.
        let (k, _) = keyboard(Some(&[LOGO, KEYBOARD]), vec![about(KEYBOARD, 6, 0), about(LOGO, 1, 0x02)]);
        assert_eq!(k.targets, [Target { id: LOGO, zones: 1 }, Target { id: KEYBOARD, zones: 6 }]);
        assert_eq!(k.zones()[0].name, "Logo");
        // At most three targets, no zero; a short reply is none. Unknown ones are
        // left alone and named, and get no A2.
        assert_eq!(parse_list(&hex("A1 05 21 00 65")), Some(vec![KEYBOARD, EXTRA_LIGHT]));
        assert_eq!(parse_list(&hex("A1 01 21 65 83")), Some(vec![KEYBOARD]));
        assert_eq!(parse_list(&hex("A3 01 21 00 00")), None);
        assert_eq!(parse_list(&hex("A1 01")), None);
        assert_eq!(parse_list(&hex("A1 01 21")), None);
        assert_eq!(parse_list(&hex("A1 01 21 00")), None);
        let (k, fake) = keyboard(Some(&[0x47, KEYBOARD]), vec![about(KEYBOARD, 4, 0)]);
        assert_eq!(k.targets, four);
        assert!(k.notes.iter().any(|n| n.contains("target 47")));
        assert!(!sent(&fake).iter().any(|l| l == "A2 47"));
    }

    /// Section 3: on Windows every read is the collection's longest feature report.
    #[test]
    fn reads_use_the_collections_longest_report_on_windows() {
        let fake = Fake::default();
        {
            let mut c = fake.0.lock().unwrap();
            c.longest = Some(SET_LEN);
            c.list = Some(hex("A1 01 21 00 00"));
            c.about = vec![(KEYBOARD, hex(G7_ABOUT))];
        }
        let k = Keyboard::connect(fake.clone(), test_info(DRIVER)).unwrap();
        assert_eq!(k.targets, [Target { id: KEYBOARD, zones: 4 }]);
        assert_eq!(fake.0.lock().unwrap().buffers, [SET_LEN, SET_LEN]);
        let (_, fake) = usual();
        assert_eq!(fake.0.lock().unwrap().buffers, [LIST_LEN, ABOUT_LEN, ABOUT_LEN]);
    }

    #[test]
    fn only_the_controllers_collection_off_usb_is_opened_and_only_as_itself() {
        let [e] = SUPPORTED else { panic!() };
        assert_eq!((e.vid, e.pid, e.usage_page, e.usage), (VID, Some(PID), Some(0xFF5A), Some(1)));
        assert!(e.experimental);
        let ours = ((VID, PID), (USAGE_PAGE, USAGE));
        assert!(admit(ours.0, ours.1, BusType::I2c, e).is_ok());
        assert!(admit(ours.0, ours.1, BusType::Unknown, e).is_ok());
        for bus in [BusType::Usb, BusType::Bluetooth, BusType::Spi] {
            assert!(admit(ours.0, ours.1, bus, e).is_err(), "{bus:?}");
        }
        for (page, usage) in [(0xFF5A, 2), (0xFF72, 0xA1), (0x0001, 0x06), (0, 0)] {
            assert!(admit(ours.0, (page, usage), BusType::I2c, e).is_err());
        }
        // Another id, by a device rule that hands it over as this keyboard: refused.
        for pid in lianli_ids().into_iter().map(|(_, p)| p).chain([0x5131, 0x0000, 0xA1FF]) {
            assert!(admit((VID, pid), ours.1, BusType::I2c, e).is_err(), "{pid:04x}");
        }
        assert!(admit((0x1025, 0x174B), ours.1, BusType::I2c, e).is_err(), "the keyboard itself");
        // Its own id matched by another entry: refused too.
        let other = crate::supported_devices().into_iter().find(|s| s.vid == VID && s.driver != DRIVER).unwrap();
        assert!(admit(ours.0, ours.1, BusType::I2c, other).is_err());
        // The collection must declare report A4.
        assert!(declares_colours(&descriptor(Kind::Feature, Some(SET), 10)).is_ok());
        assert!(declares_colours(&descriptor(Kind::Feature, Some(SET), 9)).is_err());
        assert!(declares_colours(&descriptor(Kind::Feature, Some(LIST), 10)).is_err());
        assert!(declares_colours(&descriptor(Kind::Output, Some(SET), 10)).is_err());
    }

    /// Every Lian Li id Candela has under ENE's vendor id.
    fn lianli_ids() -> Vec<(u16, u16)> {
        let ids: Vec<(u16, u16)> = crate::supported_devices()
            .into_iter()
            .filter(|e| e.driver.starts_with("lianli") && e.vid == VID)
            .map(|e| (e.vid, e.pid.expect("exact ids")))
            .collect();
        assert!(ids.len() >= 6, "{ids:?}");
        ids
    }

    /// Section 2.1 and the lead's decision: no Lian Li driver takes `5130`, and this
    /// driver takes no Lian Li id, on made-up device lists with every collection.
    #[test]
    fn no_lian_li_driver_takes_5130_and_this_driver_no_lian_li_id() {
        let collections = [(0xFF5A, 0x01), (0xFF72, 0xA1), (0xFF00, 0x01), (0x0001, 0x06), (0, 0)];
        let mut listed = Vec::new();
        for (vid, pid) in lianli_ids().into_iter().chain([(VID, PID)]) {
            for number in [-1, 0, 1, 2] {
                for (page, usage) in collections {
                    let path = format!("/dev/hidraw{}", listed.len());
                    listed.push((listed.len(), Interface::new(vid, pid, number, page, usage, &path), path));
                }
            }
        }
        let matcher = Matcher::new(&[]);
        for (_, iface, _) in &listed {
            let found = matcher.find(iface);
            let driver = found.map(|m| m.open_as.driver);
            if iface.pid == PID {
                let ours = (iface.usage_page, iface.usage) == (USAGE_PAGE, USAGE);
                assert_eq!(driver == Some(DRIVER), ours, "{iface:?}");
                assert!(!driver.is_some_and(|d| d.starts_with("lianli")), "{iface:?}");
            } else {
                assert_ne!(driver, Some(DRIVER), "{iface:?}");
            }
        }
        for e in crate::supported_devices().into_iter().filter(|e| e.driver.starts_with("lianli")) {
            assert!(e.pid.is_some_and(|p| p != PID), "{}", e.driver);
        }
        let opts = crate::DetectOptions {
            experimental: true,
            ..Default::default()
        };
        let key = |i: usize| format!("device {}", listed[i].1.pid);
        let planned = crate::plan(&listed, key, &matcher, &opts);
        let ours: Vec<u16> = planned
            .iter()
            .filter(|(_, m, _)| m.open_as.driver == DRIVER)
            .map(|(i, _, _)| listed[*i].1.pid)
            .collect();
        assert_eq!(ours, [PID], "this driver opens 5130 once, and nothing else");
        assert!(planned
            .iter()
            .filter(|(i, _, _)| listed[*i].1.pid == PID)
            .all(|(_, m, _)| m.open_as.driver == DRIVER));
    }

    fn rule(usb: u16, like: u16) -> Result<DeviceRule, String> {
        DeviceRule::parse(&format!(
            r#"{{"format": "candela.device/1", "id": "test.rule", "name": "Test",
                "usb": {{"vid": "0cf2", "pid": "{usb:04x}"}}, "like": {{"vid": "0cf2", "pid": "{like:04x}"}}}}"#
        ))
    }

    /// Lead's decision 5, with what the device rules already offer: a rule for
    /// `5130` is refused, as Candela supports it (or sooner, as a Lian Li device
    /// that runs fans or a pump can be no rule's `like`); a rule that hands an
    /// unknown `0cf2` id to this driver is a rule, but the driver refuses the device.
    #[test]
    fn device_rules_cant_cross_between_lian_li_and_this_keyboard() {
        for (_, lianli) in lianli_ids() {
            let why = rule(PID, lianli).unwrap_err();
            assert!(why.contains("already supports") || why.contains("runs fans, a pump or power"), "{why}");
            assert!(rule(lianli, PID).is_err(), "{lianli:04x}");
        }
        let r = rule(0xA1FF, PID).unwrap();
        let rules = [r];
        let iface = Interface::new(VID, 0xA1FF, 0, USAGE_PAGE, USAGE, "/dev/hidraw9");
        let m = Matcher::new(&rules).find(&iface).unwrap();
        assert_eq!(m.open_as.driver, DRIVER);
        let why = admit((VID, 0xA1FF), (USAGE_PAGE, USAGE), BusType::Usb, m.open_as).unwrap_err();
        assert!(why.contains("isn't the ENE KB5130"), "{why}");
        assert!(admit((VID, 0xA1FF), (USAGE_PAGE, USAGE), BusType::I2c, m.open_as).is_err());
    }
}

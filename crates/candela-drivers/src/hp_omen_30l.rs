//! The lighting controller of HP's Omen 30L desktop: seven single-colour zones (the
//! OMEN logo, the light bar, the front fans and the CPU cooler).
//!
//! **Experimental.** Nobody has run it on a real 30L yet. Built from
//! [`docs/protocols/hp-omen.md`](../../../docs/protocols/hp-omen.md), part A (section
//! numbers in comments are its), and Candela's own code alone. Part B, the OMEN
//! laptops' keyboards, is a call into the laptop's BIOS: [`crate::hp_omen_laptop`].
//!
//! The protocol in short (section 4.1): plain HID output reports without a report id,
//! one zone per report. The "direct" kind (04) carries a zone's colour behind a byte
//! 64, with a brightness of 0–100 for the whole report; the "off" kind (05) switches
//! a zone off. Nothing is read back.
//!
//! The quirks:
//!
//! - Only one public driver has it, and nothing says whether the controller keeps
//!   what it gets (questions 5 and 1 of section 14). So it only gets lighting that
//!   stands still ([`candela_core::OutputMode::Still`]), at the pace of a device that
//!   may store each change ([`StillWear::MAY_STORE`]), a change counted as seven
//!   stored writes (one message per zone), and only the zones whose colour changed.
//!   Black is the off message.
//! - Which collection takes the reports isn't known (question 1). Candela opens the
//!   one whose output report, without a report id, has at least the 57 bytes of the
//!   zone message, and nothing when two of them do ([`open_only_lighting`]). On
//!   Windows each write is that report's length, zero-filled; elsewhere 58 bytes, as
//!   the description's buffer has it.
//! - Nothing goes out at start or stop: the last colours stay. No message hands the
//!   lighting back to the controller's own effect (7.1).
//! - A 30L with a HID LampArray collection is left to that standard's driver, as the
//!   laptops' are (`laptop_usb::LEAVE_LAMP_ARRAYS`).
//! - Only the direct and the off message for the powered-on state pass the
//!   allow-list ([`allowed`]): no static kind, no effects, no themes, no settings for
//!   the suspended state (section 11).

use crate::hid_lamparray::descriptor::Kind;
use crate::hid_util::{self, HidIo, classify};
use crate::laptop_usb::{open_only_lighting, refused, report_len};
use crate::read_only::describe;
use crate::{Opened, SupportedDevice};
use candela_core::sleep::{SleepLighting, SleepShow};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, Resend, Rgb,
    StillWear, ZoneInfo, ZoneLayout,
};
use hidapi::HidApi;
use std::time::Duration;

pub const DRIVER: &str = "hp_omen_30l";

const VID: u16 = 0x103C;
const PID: u16 = 0x84FD;

/// Opened by its ids alone (section 2.1); [`takes_zones`] picks the collection.
pub const SUPPORTED: &[SupportedDevice] = &[SupportedDevice {
    driver: DRIVER,
    vendor: "HP",
    name: "Omen 30L",
    vid: VID,
    pid: Some(PID),
    interface: None,
    usage_page: None,
    usage: None,
    collection: None,
    experimental: true,
}];

/// The zone message's buffer (section 4.1): the "no report id" byte and 57 bytes.
const LEN: usize = 58;

/// Offsets and values of section 4.1.
const VERSION: usize = 2;
const PROTOCOL: u8 = 0x12;
const KIND: usize = 3;
const DIRECT: u8 = 0x04;
const OFF: u8 = 0x05;
const COUNT: usize = 4;
const WHICH: usize = 5;
const SLOTS: usize = 8;
const SLOT_HEAD: u8 = 0x64;
const BRIGHTNESS: usize = 48;
const TYPE: usize = 49;
const ZONE: usize = 54;
const POWER: usize = 55;
const POWERED_ON: u8 = 0x01;
/// Full brightness, 100 %: the colours carry Candela's dimming.
const FULL: u8 = 0x64;

/// Section 9, by zone number.
const ZONES: [&str; 7] = [
    "OMEN logo",
    "Light bar",
    "Front fan",
    "CPU cooler",
    "Front bottom fan",
    "Front middle fan",
    "Front top fan",
];

/// The least time between two colours: a device that may store each one.
const EVERY: Duration = Duration::from_secs(1);

const NOTE: &str = "Untested. Still colours only: whether the controller saves them isn't known. \
     Keeps the last colours when Candela stops. OMEN Gaming Hub must not set the lighting at the \
     same time.";

/// Zone `zone` (1–7) in `colour` at `brightness` (0–100): the direct message.
fn direct(zone: u8, colour: Rgb, brightness: u8) -> [u8; LEN] {
    let mut r = [0u8; LEN];
    r[VERSION] = PROTOCOL;
    r[KIND] = DIRECT;
    r[COUNT] = 1;
    r[WHICH] = 1;
    let at = SLOTS + 4 * usize::from(zone - 1);
    r[at..at + 4].copy_from_slice(&[SLOT_HEAD, colour.r, colour.g, colour.b]);
    r[BRIGHTNESS] = brightness;
    r[TYPE] = DIRECT;
    r[ZONE] = zone;
    r[POWER] = POWERED_ON;
    r
}

/// Zone `zone` off.
fn off(zone: u8) -> [u8; LEN] {
    let mut r = [0u8; LEN];
    r[VERSION] = PROTOCOL;
    r[KIND] = OFF;
    r[ZONE] = zone;
    r[POWER] = POWERED_ON;
    r
}

/// The allow-list (sections 6 and 11): the direct message or the off message of one
/// zone 1–7, for the powered-on state, no theme and no speed, brightness 100 at most,
/// exactly as [`direct`] and [`off`] build them, then zeros up to `len`. Nothing else.
fn allowed(report: &[u8], len: usize) -> bool {
    if report.len() != len || len < LEN || report[LEN..].iter().any(|&b| b != 0) {
        return false;
    }
    let zone = report[ZONE];
    if !(1..=ZONES.len() as u8).contains(&zone) {
        return false;
    }
    let msg = &report[..LEN];
    match msg[KIND] {
        DIRECT => {
            let at = SLOTS + 4 * usize::from(zone - 1);
            let colour = Rgb::new(msg[at + 1], msg[at + 2], msg[at + 3]);
            msg[BRIGHTNESS] <= FULL && msg == direct(zone, colour, msg[BRIGHTNESS])
        }
        OFF => msg == off(zone),
        _ => false,
    }
}

struct Omen<I> {
    io: I,
    info: DeviceInfo,
    /// Each write's length: the collection's output report on Windows, else [`LEN`].
    len: usize,
    zones: Vec<ZoneInfo>,
    /// What each zone was last set to; `None`: not known.
    shown: [Option<Rgb>; 7],
}

impl<I: HidIo> Omen<I> {
    fn new(io: I, info: DeviceInfo, len: usize) -> Self {
        Self {
            io,
            info,
            len,
            zones: ZONES
                .iter()
                .map(|name| ZoneInfo::new(*name, 1, ZoneLayout::Single))
                .collect(),
            shown: [None; 7],
        }
    }

    /// The only write: a zone message, zero-filled to the write's length.
    fn send(&mut self, msg: &[u8; LEN]) -> DeviceResult<()> {
        let mut report = msg.to_vec();
        report.resize(self.len, 0);
        if !allowed(&report, self.len) {
            let why = refused(&report, "not a zone message of section 6");
            tracing::error!("{}: {why}", self.info.name);
            return Err(DeviceError::Protocol(why));
        }
        self.io.write(&report).map_err(classify)?;
        Ok(())
    }
}

impl<I: HidIo> Device for Omen<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::still(EVERY).with_note(NOTE)
    }

    /// Nothing goes out before there is a colour (7.1).
    fn start(&mut self) -> DeviceResult<()> {
        self.shown = [None; 7];
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if colors.len() != ZONES.len() {
            return Err(DeviceError::Protocol(format!(
                "expected {} colours, got {}",
                ZONES.len(),
                colors.len()
            )));
        }
        for (i, &want) in colors.iter().enumerate() {
            if self.shown[i] == Some(want) {
                continue;
            }
            let zone = i as u8 + 1;
            self.shown[i] = None;
            if want == Rgb::BLACK {
                self.send(&off(zone))?;
            } else {
                self.send(&direct(zone, want, FULL))?;
            }
            self.shown[i] = Some(want);
        }
        Ok(())
    }

    /// Never the same colours again: each one may be stored.
    fn resend(&self) -> Resend {
        Resend::NEVER
    }

    fn forget_shown(&mut self) {
        self.shown = [None; 7];
    }

    /// It may store each change (section 8, question 5), and one change is up to one
    /// message per zone, each of which it may store: seven writes.
    fn still_wear(&self) -> StillWear {
        StillWear::MAY_STORE.costing(ZONES.len() as u32)
    }

    /// Nothing for the sleep: every colour may be stored, and the settings for the
    /// suspended state are forbidden (section 11).
    fn sleep_lighting(&self) -> SleepLighting {
        SleepLighting::none(NOTE_SLEEP)
    }

    fn show_sleep(&mut self, _: &SleepShow<'_>) -> DeviceResult<()> {
        Err(DeviceError::Unsupported(
            "it may save every colour, so nothing is sent for the sleep".into(),
        ))
    }

    /// The last colours stay (7.1).
    fn stop(&mut self) -> DeviceResult<()> {
        self.shown = [None; 7];
        Ok(())
    }
}

const NOTE_SLEEP: &str = "It may save every colour it is sent, so it keeps its colours while the \
     PC sleeps.";

/// The collection that takes the zone message (question 1): an output report without
/// a report id of the message's length at least. Gives that report's length.
fn takes_zones(descriptor: &[u8]) -> Result<usize, String> {
    match report_len(descriptor, Kind::Output, 0) {
        Some(n) if n >= LEN => Ok(n),
        Some(n) => Err(format!(
            "its output report has {} bytes, fewer than the zone message's {}",
            n - 1,
            LEN - 1
        )),
        None => Err("it has no output report without a report id".into()),
    }
}

/// Opens the one collection that takes the zone message; sends nothing.
pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, entry: &'static SupportedDevice) -> Opened {
    (open_omen(api, info, entry), Vec::new())
}

fn open_omen(
    api: &HidApi,
    info: &hidapi::DeviceInfo,
    entry: &'static SupportedDevice,
) -> Result<Box<dyn Device>, String> {
    let may = |i: &hidapi::DeviceInfo| (i.vendor_id(), i.product_id()) == (VID, PID);
    if !may(info) {
        return Err(format!(
            "{DRIVER}: {:04x}:{:04x} isn't the Omen 30L's controller; Candela sends nothing to it",
            info.vendor_id(),
            info.product_id()
        ));
    }
    let (io, found, declared) = open_only_lighting(api, info, may, takes_zones)?;
    let len = if cfg!(windows) { declared } else { LEN };
    let id = hid_util::device_id(DRIVER, &found);
    let info = describe(&found, id, (entry.vendor, entry.name), DeviceKind::Controller, DRIVER);
    Ok(Box::new(Omen::new(io, info, len)))
}

/// Against the golden packets 1 to 4 of section 13 and the forbidden list of section 11.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::hid_util::MockIo;
    use crate::laptop_usb::tests::descriptor;
    use crate::read_only::testing::test_info;

    /// Golden packets 1 to 4, as the description prints them.
    const G1: &str = "00 00 12 04 01 01 00 00 64 FF 00 00 00 00 00 00
        00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
        00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
        64 04 00 00 00 00 01 01 00 00";
    const G2: &str = "00 00 12 04 01 01 00 00 00 00 00 00 00 00 00 00
        00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
        64 00 80 FF 00 00 00 00 00 00 00 00 00 00 00 00
        64 04 00 00 00 00 07 01 00 00";
    const G3: &str = "00 00 12 04 01 01 00 00 00 00 00 00 00 00 00 00
        64 FF FF FF 00 00 00 00 00 00 00 00 00 00 00 00
        00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
        32 04 00 00 00 00 03 01 00 00";
    const G4: &str = "00 00 12 05 00 00 00 00 00 00 00 00 00 00 00 00
        00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
        00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
        00 00 00 00 00 00 02 01 00 00";

    fn hex(s: &str) -> Vec<u8> {
        s.split_whitespace()
            .map(|b| u8::from_str_radix(b, 16).unwrap())
            .collect()
    }

    fn omen(len: usize) -> (Omen<MockIo>, MockIo) {
        let io = MockIo::new();
        (Omen::new(io.clone(), test_info(DRIVER), len), io)
    }

    fn sent(io: &MockIo) -> Vec<Vec<u8>> {
        assert!(io.features().is_empty() && io.control_outputs().is_empty());
        let out = io.writes();
        io.clear();
        out
    }

    #[test]
    fn golden_packets_1_to_4_are_what_the_driver_builds() {
        assert_eq!(direct(1, Rgb::new(0xFF, 0, 0), FULL).to_vec(), hex(G1));
        assert_eq!(direct(7, Rgb::new(0x00, 0x80, 0xFF), FULL).to_vec(), hex(G2));
        assert_eq!(direct(3, Rgb::WHITE, 0x32).to_vec(), hex(G3));
        assert_eq!(off(2).to_vec(), hex(G4));
        for g in [G1, G2, G3, G4] {
            assert_eq!(hex(g).len(), LEN);
            assert!(allowed(&hex(g), LEN), "{g}");
        }
    }

    #[test]
    fn only_the_zones_that_changed_go_out_and_black_is_off() {
        let (mut d, io) = omen(LEN);
        d.start().unwrap();
        assert!(sent(&io).is_empty(), "nothing at start");
        let red = Rgb::new(0xFF, 0, 0);
        let mut frame = [Rgb::BLACK; 7];
        frame[0] = red;
        frame[6] = Rgb::new(0x00, 0x80, 0xFF);
        d.write_frame(&frame).unwrap();
        let out = sent(&io);
        assert_eq!(out.len(), 7);
        assert_eq!(out[0], hex(G1));
        assert_eq!(out[1], hex(G4));
        assert_eq!(out[6], hex(G2));
        // The same again: nothing; one zone: one message.
        d.write_frame(&frame).unwrap();
        assert!(sent(&io).is_empty());
        frame[2] = Rgb::WHITE;
        d.write_frame(&frame).unwrap();
        assert_eq!(sent(&io), [direct(3, Rgb::WHITE, FULL).to_vec()]);
        // After a failed write that zone goes again.
        io.fail_writes(1);
        frame[3] = red;
        assert!(d.write_frame(&frame).is_err());
        sent(&io);
        d.write_frame(&frame).unwrap();
        assert_eq!(sent(&io), [direct(4, red, FULL).to_vec()]);
        // Forgotten: all seven again.
        d.forget_shown();
        d.write_frame(&frame).unwrap();
        assert_eq!(sent(&io).len(), 7);
        assert!(d.write_frame(&frame[1..]).is_err(), "the wrong number of colours");
        d.stop().unwrap();
        assert!(sent(&io).is_empty(), "nothing at stop");
    }

    /// The lead's decision: still colours only, at the pace of a device that may store.
    #[test]
    fn still_colours_only_at_the_pace_of_a_device_that_may_store() {
        let (mut d, io) = omen(LEN);
        let caps = d.capabilities();
        assert_eq!(caps.output.still(), Some(EVERY));
        assert!(caps.output.max_fps().is_none() && caps.keepalive_ms.is_none());
        // One change is up to seven zone messages, each of which may be stored: it
        // counts as seven (changed with the review of 2026-12-24: it counted one).
        assert_eq!(d.still_wear(), StillWear::MAY_STORE.costing(7));
        assert!(!d.still_wear().stores && d.still_wear().writes == 7);
        assert_eq!(d.resend(), Resend::NEVER);
        assert!(!d.sleep_lighting().any());
        assert!(d.show_sleep(&SleepShow::Off).is_err());
        assert!(sent(&io).is_empty());
        let zones: Vec<&str> = d.zones().iter().map(|z| z.name.as_str()).collect();
        assert_eq!(zones, ZONES);
        assert!(d.zones().iter().all(|z| z.led_count == 1));
    }

    /// `open` refuses a 30L with a LampArray collection (`open_lighting`), so the
    /// LampArray driver must be free to take it (added with the review of 2026-12-24:
    /// before, nobody lit such a one).
    #[test]
    fn a_30l_that_speaks_lamp_array_is_left_to_that_driver() {
        assert!(crate::laptop_usb::LEAVE_LAMP_ARRAYS.contains(&DRIVER));
        assert!(!crate::claimed(VID, PID, &[]));
        let matcher = crate::Matcher::new(&[]);
        let on = |page, usage| crate::Interface::new(VID, PID, 0, page, usage, "/dev/hidraw1");
        assert_eq!(matcher.find(&on(0x59, 1)).unwrap().entry.driver, crate::hid_lamparray::DRIVER);
        assert_eq!(matcher.find(&on(0xFF00, 1)).unwrap().entry.driver, DRIVER);
    }

    /// On Windows the write is the collection's output report, zero-filled.
    #[test]
    fn writes_have_the_collections_length_on_windows() {
        let (mut d, io) = omen(65);
        d.write_frame(&[Rgb::new(0xFF, 0, 0); 7]).unwrap();
        let out = sent(&io);
        assert!(out.iter().all(|w| w.len() == 65 && w[LEN..].iter().all(|&b| b == 0)));
        assert_eq!(out[0][..LEN], hex(G1)[..]);
    }

    #[test]
    fn section_11_nothing_but_the_direct_and_off_messages_goes_out() {
        let good = hex(G1);
        // Any one byte changed: only the colour, or the brightness up to 100, passes
        // (another zone leaves the colour in the wrong slot).
        for at in 0..LEN {
            for b in (0..=255u8).filter(|&b| b != good[at]) {
                let mut r = good.clone();
                r[at] = b;
                let colour = (9..12).contains(&at);
                let bright = at == BRIGHTNESS && b <= FULL;
                assert_eq!(allowed(&r, LEN), colour || bright, "byte {at} = {b:02X}");
            }
        }
        let off2 = hex(G4);
        for at in 0..LEN {
            for b in (0..=255u8).filter(|&b| b != off2[at]) {
                let mut r = off2.clone();
                r[at] = b;
                let zone = at == ZONE && (1..=7).contains(&b);
                assert_eq!(allowed(&r, LEN), zone, "off: byte {at} = {b:02X}");
            }
        }
        // The kinds of section 11: static (01, type 02), the effects (06–0A, type
        // 0A), the suspended state, the themes, a speed.
        for kind in [0x01, 0x02, 0x03, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0xFF] {
            let mut r = good.clone();
            r[KIND] = kind;
            assert!(!allowed(&r, LEN), "kind {kind:02X}");
            for ty in [0x02, 0x0A] {
                r[TYPE] = ty;
                assert!(!allowed(&r, LEN));
            }
        }
        let mut stat = vec![0u8; LEN];
        stat[VERSION] = PROTOCOL;
        stat[KIND] = 0x01;
        stat[COUNT] = 1;
        stat[WHICH] = 1;
        stat[SLOTS..SLOTS + 3].copy_from_slice(&[0xFF, 0, 0]);
        stat[BRIGHTNESS] = FULL;
        stat[TYPE] = 0x02;
        stat[ZONE] = 1;
        stat[POWER] = POWERED_ON;
        assert!(!allowed(&stat, LEN), "the static kind");
        for (at, b) in [(POWER, 0x02), (56, 0x01), (56, 0x05), (57, 0x01)] {
            let mut r = good.clone();
            r[at] = b;
            assert!(!allowed(&r, LEN), "byte {at} = {b:02X}");
            let mut r = off2.clone();
            r[at] = b;
            assert!(!allowed(&r, LEN), "off: byte {at} = {b:02X}");
        }
        // Brightness above 100; zones 0 and 8 on; two slots filled.
        for b in 0x65..=0xFF {
            let mut r = good.clone();
            r[BRIGHTNESS] = b;
            assert!(!allowed(&r, LEN));
        }
        for zone in [0u8, 8, 9, 0xFF] {
            let mut r = off2.clone();
            r[ZONE] = zone;
            assert!(!allowed(&r, LEN), "zone {zone}");
        }
        let mut two = good.clone();
        two[12..16].copy_from_slice(&[0x64, 1, 2, 3]);
        assert!(!allowed(&two, LEN));
        // Other lengths, a report id in front, bytes after the message.
        assert!(!allowed(&good[..LEN - 1], LEN));
        assert!(!allowed(&good[1..], LEN - 1));
        let mut long = good.clone();
        long.resize(65, 0);
        assert!(allowed(&long, 65) && !allowed(&long, LEN));
        long[60] = 1;
        assert!(!allowed(&long, 65));
        // And the driver can't send one: refused before the device sees it.
        let (mut d, io) = omen(LEN);
        let mut wrong = direct(1, Rgb::WHITE, FULL);
        wrong[POWER] = 0x02;
        assert!(d.send(&wrong).is_err());
        assert!(d.send(&direct(1, Rgb::WHITE, 0x65)).is_err());
        assert!(sent(&io).is_empty());
    }

    /// Question 1: the collection with an output report of 57 data bytes at least,
    /// without a report id.
    #[test]
    fn the_zone_messages_collection_is_the_one_with_a_long_enough_output_report() {
        let [e] = SUPPORTED else { panic!() };
        assert_eq!((e.vid, e.pid, e.interface, e.usage_page), (VID, Some(PID), None, None));
        assert!(e.experimental);
        assert_eq!(takes_zones(&descriptor(Kind::Output, None, 57)), Ok(58));
        assert_eq!(takes_zones(&descriptor(Kind::Output, None, 64)), Ok(65));
        assert!(takes_zones(&descriptor(Kind::Output, None, 56)).is_err());
        assert!(takes_zones(&descriptor(Kind::Output, Some(1), 64)).is_err());
        assert!(takes_zones(&descriptor(Kind::Feature, None, 64)).is_err());
        assert!(takes_zones(&descriptor(Kind::Input, None, 64)).is_err());
    }
}

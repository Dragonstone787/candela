//! The light ring on the back of LG's UltraGear 27GN950 and 38GL950G monitors: 48 LEDs,
//! live.
//!
//! **Experimental.** Nobody has run it on a real monitor yet. Built from
//! `docs/protocols/monitor-lighting.md`, part C (section numbers in comments are its),
//! and Candela's own code alone. Only one source drives the 38GL950G: it gets the same
//! messages and ring as the 27GN950 (question 5).
//!
//! The protocol in short: output reports without a report id, a 00 and 64 bytes. A
//! message is `53 43`, a command, `02`, how many data bytes follow, the data, the XOR of
//! all of that, `45 44`; a message longer than 64 bytes goes out in pieces of 64, each
//! in a report of its own. Two messages are sent: the PC-driven mode (command `CA`,
//! data `03 08`) once at the start, and the 48 colours (command `C1`) in three reports.
//! Nothing is read.
//!
//! The quirks:
//!
//! - The monitor seems to leave the PC-driven mode by itself once the colours stop
//!   (section 12), so the last colours go out again after half a second without a
//!   frame (section 7.C).
//! - A colour value of 00 can crash it: every value goes out as at least 01, and black
//!   is `01 01 01` (section 4.C).
//! - At stop, one last frame in black, then nothing: the monitor goes back to its own
//!   lighting by itself (section 7.C). Whether the PC-driven mode survives a power cycle
//!   isn't known (question 4); it is sent at every start.
//! - Its own modes, the slot colours and the lighting on, off and level messages may be
//!   kept by the monitor (section 11): only the two messages pass [`allowed`], and only
//!   whole.
//! - The ring's drawing follows the description's: LED 0 at the top just left of the
//!   middle, then anticlockwise (section 9). Whether that is seen from the back or the
//!   front isn't known.

use crate::SupportedDevice;
use crate::hid_util::{self, HidIo, classify};
use crate::read_only::describe;
use candela_core::sleep::{NOTE_FALLS_BACK, SleepLighting};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, Rgb, ZoneInfo,
    ZoneLayout,
};
use hidapi::HidApi;
use std::time::Duration;

pub const DRIVER: &str = "lg_monitor";
const VENDOR: &str = "LG";

const fn entry(pid: u16, name: &'static str, interface: i32, usage_page: u16) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: VENDOR,
        name,
        vid: 0x043E,
        pid: Some(pid),
        interface: Some(interface),
        usage_page: Some(usage_page),
        usage: Some(0x01),
        collection: None,
        experimental: true,
    }
}

/// The 38GL950G, which only one source drives (question 5).
const ONE_SOURCE: u16 = 0x9A57;

/// Section 2.C, exactly: the 38GL950G on interface 0 or, as its source also takes it,
/// with no interface number.
pub const SUPPORTED: &[SupportedDevice] = &[
    entry(0x9A8A, "UltraGear 27GN950", 1, 0xFF01),
    entry(ONE_SOURCE, "UltraGear 38GL950G", 0, 0xFF00),
    entry(ONE_SOURCE, "UltraGear 38GL950G", -1, 0xFF00),
];

const NOTE_ONE_SOURCE: &str = "This model is known from one source only.";

const LEDS: usize = 48;
/// At most so many frames a second (section 8, the reader's choice).
const MAX_FPS: f32 = 20.0;
/// The service sends a keepalive after half the time a device says it waits, so this
/// gives the half second of section 7.C.
const WAITS: Duration = Duration::from_millis(1000);

/// A report as hidapi takes it: a 00 for "no report id", then a piece of 64 bytes.
const REPORT: usize = 65;
const PIECE: usize = REPORT - 1;
type Report = [u8; REPORT];

const MODE: u8 = 0xCA;
const COLOURS: u8 = 0xC1;
/// The data of the mode message: the PC drives the lighting (section 4.C).
const PC_DRIVEN: [u8; 2] = [0x03, 0x08];
const END: [u8; 2] = [0x45, 0x44];
/// The colour message's data: 00, then red, green and blue of each LED (section 4.C).
const COLOUR_DATA: usize = 1 + 3 * LEDS;

/// A message (section 4.C): start, command, 02, length, data, XOR, end.
fn message(command: u8, data: &[u8]) -> Vec<u8> {
    let mut m = vec![0x53, 0x43, command, 0x02, data.len() as u8];
    m.extend_from_slice(data);
    m.push(xor(&m));
    m.extend(END);
    m
}

fn xor(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0, |sum, b| sum ^ b)
}

/// A message in reports: pieces of 64 bytes, the last filled with zeros (section 3.C).
fn reports(message: &[u8]) -> Vec<Report> {
    message
        .chunks(PIECE)
        .map(|piece| {
            let mut r = [0; REPORT];
            r[1..=piece.len()].copy_from_slice(piece);
            r
        })
        .collect()
}

/// The colours message for one frame; no value under 01 (section 4.C).
fn colour_reports(colors: &[Rgb]) -> Vec<Report> {
    let mut data = Vec::with_capacity(COLOUR_DATA);
    data.push(0x00);
    for c in colors {
        data.extend([c.r, c.g, c.b].map(|v| v.max(1)));
    }
    reports(&message(COLOURS, &data))
}

/// The allow-list (sections 6 and 11): the PC-driven mode and the colours of the 48
/// LEDs, each whole in its reports, with the right length, checksum, end and zeros
/// after it, and no colour value under 01. Never another mode, a slot colour, the
/// lighting on, off or level messages, or a read.
fn allowed(out: &[Report]) -> bool {
    if out.iter().any(|r| r[0] != 0x00) {
        return false;
    }
    let m: Vec<u8> = out.iter().flat_map(|r| r[1..].iter().copied()).collect();
    // The header says which message it is, and so how long.
    let len = match m.get(..5) {
        Some(&[0x53, 0x43, MODE, 0x02, 0x02]) => 10,
        Some(&[0x53, 0x43, COLOURS, 0x02, 0x91]) => 5 + COLOUR_DATA + 3,
        _ => return false,
    };
    if out.len() != len.div_ceil(PIECE) {
        return false;
    }
    let data = match m[2] {
        MODE => m[5..7] == PC_DRIVEN,
        _ => m[5] == 0x00 && m[6..5 + COLOUR_DATA].iter().all(|&v| v >= 1),
    };
    data && m[len - 3] == xor(&m[..len - 3])
        && m[len - 2..len] == END
        && m[len..].iter().all(|&b| b == 0)
}

/// The ring as the description draws it (section 9.C): LED 0 at the top just left of
/// the middle, then anticlockwise, the gap between LED 47 and LED 0 at the top.
fn ring() -> Vec<[f32; 2]> {
    (0..LEDS)
        .map(|i| {
            let a = (i as f32 + 0.5) * std::f32::consts::TAU / LEDS as f32;
            [0.5 - 0.5 * a.sin(), 0.5 - 0.5 * a.cos()]
        })
        .collect()
}

struct Monitor<I> {
    io: I,
    info: DeviceInfo,
    zones: [ZoneInfo; 1],
    /// The PC-driven mode went out: frames, keepalives and the last black may follow.
    started: bool,
    /// The last colours sent, for the keepalive.
    last: Option<Vec<Report>>,
    /// Only one source drives this model (question 5): its notes say so.
    one_source: bool,
}

impl<I: HidIo> Monitor<I> {
    fn new(io: I, info: DeviceInfo) -> Self {
        Self {
            io,
            info,
            zones: [ZoneInfo::new("Ring", LEDS, ZoneLayout::Points { points: ring() })],
            started: false,
            last: None,
            one_source: false,
        }
    }

    /// The only write: a whole message, once [`allowed`] passed it.
    fn send(&mut self, out: &[Report]) -> DeviceResult<()> {
        if !allowed(out) {
            let head: Vec<String> = out
                .iter()
                .flat_map(|r| r.iter().skip(1).take(8))
                .take(8)
                .map(|b| format!("{b:02X}"))
                .collect();
            let why = format!("not on the allow-list: {}…", head.join(" "));
            tracing::error!("{}: {why}", self.info.name);
            return Err(DeviceError::Protocol(why));
        }
        for r in out {
            self.io.write(r).map_err(classify)?;
        }
        Ok(())
    }
}

impl<I: HidIo> Device for Monitor<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        let caps = Capabilities::live(MAX_FPS)
            .with_keepalive(WAITS)
            .with_note("Untested.")
            .with_note("Goes back to its own lighting soon after Candela stops.");
        if self.one_source { caps.with_note(NOTE_ONE_SOURCE) } else { caps }
    }

    /// The PC-driven mode, once (section 7.C).
    fn start(&mut self) -> DeviceResult<()> {
        self.started = false;
        self.last = None;
        self.send(&reports(&message(MODE, &PC_DRIVEN)))?;
        self.started = true;
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if colors.len() != LEDS {
            return Err(DeviceError::Protocol(
                "a frame of the wrong length for this monitor".into(),
            ));
        }
        let out = colour_reports(colors);
        self.send(&out)?;
        self.last = Some(out);
        Ok(())
    }

    /// The last colours again (section 7.C); nothing before the first frame.
    fn keepalive(&mut self) -> DeviceResult<()> {
        match self.last.take() {
            Some(out) if self.started => {
                let sent = self.send(&out);
                self.last = Some(out);
                sent
            }
            _ => Ok(()),
        }
    }

    fn sleep_lighting(&self) -> SleepLighting {
        SleepLighting::none(NOTE_FALLS_BACK)
    }

    /// One last frame in black, then nothing (section 7.C).
    fn stop(&mut self) -> DeviceResult<()> {
        self.last = None;
        if !std::mem::take(&mut self.started) {
            return Ok(());
        }
        self.send(&colour_reports(&[Rgb::BLACK; LEDS]))
    }
}

/// Opens the lighting collection that matched; sends nothing.
pub fn open(
    api: &HidApi,
    info: &hidapi::DeviceInfo,
    entry: &'static SupportedDevice,
) -> Result<Box<dyn Device>, String> {
    let d = checked(info.vendor_id(), info.product_id(), entry, || {
        let io = hid_util::open_device(api, info)?;
        let id = hid_util::device_id(DRIVER, info);
        Ok((io, describe(info, id, (VENDOR, entry.name), DeviceKind::Display, DRIVER)))
    })?;
    Ok(Box::new(d))
}

/// Each id only as itself: a device rule that points another id at one of these
/// monitors is refused before `open` is called, so nothing is opened or sent.
fn checked<I: HidIo>(
    vid: u16,
    pid: u16,
    entry: &SupportedDevice,
    open: impl FnOnce() -> Result<(I, DeviceInfo), String>,
) -> Result<Monitor<I>, String> {
    if !(entry.vid == vid && entry.pid == Some(pid) && SUPPORTED.contains(entry)) {
        return Err(format!("{DRIVER}: opens each id only as itself"));
    }
    let (io, meta) = open()?;
    let mut d = Monitor::new(io, meta);
    d.one_source = pid == ONE_SOURCE;
    Ok(d)
}

/// Against the golden packets of section 13 and the forbidden list of section 11.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::hid_util::MockIo;
    use crate::read_only::testing::{packet, test_info};

    /// GC1: the PC-driven mode.
    const GC1: &str = "00 53 43 CA 02 02 03 08 D1 45 44";

    fn monitor() -> (MockIo, Monitor<MockIo>) {
        let io = MockIo::new();
        (io.clone(), Monitor::new(io, test_info(DRIVER)))
    }

    /// What went out since the last look; output reports only.
    fn sent(io: &MockIo) -> Vec<Vec<u8>> {
        assert!(io.features().is_empty() && io.control_outputs().is_empty());
        let out = io.writes();
        io.clear();
        out
    }

    /// GC2: LED 1 red (FF 01 01), the other 47 at 01 01 01, in three reports.
    fn gc2() -> Vec<Vec<u8>> {
        let mut one = packet("00 53 43 C1 02 91 00 FF 01 01", REPORT);
        one[10..].fill(0x01);
        let mut two = vec![0x01; REPORT];
        two[0] = 0x00;
        let mut three = packet("00", REPORT);
        three[1..23].fill(0x01);
        three[23..26].copy_from_slice(&[0xBC, 0x45, 0x44]);
        vec![one, two, three]
    }

    fn red_first() -> Vec<Rgb> {
        let mut frame = vec![Rgb::BLACK; LEDS];
        frame[0] = Rgb::new(0xFF, 0, 0);
        frame
    }

    #[test]
    fn a_session_matches_the_golden_packets() {
        let (io, mut d) = monitor();
        d.start().unwrap();
        assert_eq!(sent(&io), [packet(GC1, REPORT)]);
        // Black and 00 go out as 01: GC2.
        d.write_frame(&red_first()).unwrap();
        assert_eq!(sent(&io), gc2());
        // Its checksum, worked out: 53 ⊕ 43 ⊕ CA ⊕ 02 ⊕ 02 ⊕ 03 ⊕ 08.
        assert_eq!(xor(&[0x53, 0x43, 0xCA, 0x02, 0x02, 0x03, 0x08]), 0xD1);
        // At stop the last frame is black, 01 01 01 on every LED, then nothing more.
        d.stop().unwrap();
        let out = sent(&io);
        assert_eq!(out.len(), 3);
        let m: Vec<u8> = out.iter().flat_map(|r| r[1..].to_vec()).collect();
        assert_eq!(m[..6], [0x53, 0x43, 0xC1, 0x02, 0x91, 0x00]);
        assert!(m[6..150].iter().all(|&v| v == 0x01));
        assert_eq!(m[150..153], [xor(&m[..150]), 0x45, 0x44]);
        d.keepalive().unwrap();
        d.stop().unwrap();
        assert!(sent(&io).is_empty());
    }

    #[test]
    fn colours_go_out_in_order_and_never_as_00() {
        let (io, mut d) = monitor();
        d.start().unwrap();
        io.clear();
        let frame: Vec<Rgb> = (0..LEDS as u8).map(|i| Rgb::new(i, 100 + i, 200)).collect();
        d.write_frame(&frame).unwrap();
        let m: Vec<u8> = sent(&io).iter().flat_map(|r| r[1..].to_vec()).collect();
        for (k, c) in frame.iter().enumerate() {
            assert_eq!(m[6 + 3 * k..9 + 3 * k], [c.r.max(1), c.g, c.b], "LED {k}");
        }
        assert!(d.write_frame(&frame[1..]).is_err() && d.write_frame(&[]).is_err());
        assert!(sent(&io).is_empty());
    }

    #[test]
    fn the_last_colours_go_out_again_after_half_a_second() {
        let (io, mut d) = monitor();
        let caps = d.capabilities();
        assert_eq!(caps.output.max_fps(), Some(MAX_FPS));
        // The service sends a keepalive after half of this: 500 ms (section 8).
        assert_eq!(caps.keepalive_ms, Some(1000));
        // Nothing before the start, nor before the first frame.
        d.keepalive().unwrap();
        d.start().unwrap();
        io.clear();
        d.keepalive().unwrap();
        assert!(sent(&io).is_empty());
        d.write_frame(&red_first()).unwrap();
        io.clear();
        d.keepalive().unwrap();
        d.keepalive().unwrap();
        assert_eq!(sent(&io), [gc2(), gc2()].concat());
        // Off and dimmed wouldn't last: the monitor goes back to its own lighting.
        assert!(!d.sleep_lighting().any());
        // The 38GL950G says that it has one source.
        assert!(!caps.notes.iter().any(|n| n == NOTE_ONE_SOURCE));
        d.one_source = true;
        assert!(d.capabilities().notes.iter().any(|n| n == NOTE_ONE_SOURCE));
    }

    #[test]
    fn a_failed_start_sends_nothing_at_stop() {
        let (io, mut d) = monitor();
        io.fail_writes(1);
        assert!(d.start().is_err());
        io.clear();
        d.keepalive().unwrap();
        d.stop().unwrap();
        assert!(sent(&io).is_empty());
    }

    /// A message of section 11's shape: start, command, 02, length, data, XOR, end.
    fn shaped(command: u8, data: &[u8]) -> Vec<Report> {
        reports(&message(command, data))
    }

    #[test]
    fn nothing_but_the_two_messages_can_go_out() {
        let mode = shaped(MODE, &PC_DRIVEN);
        let colours = colour_reports(&red_first());
        assert!(allowed(&mode) && allowed(&colours));
        // Section 11: the built-in modes (every mode but 08), the slot colours, the
        // lighting on at every level, off, and the reads 52 and CE.
        for mm in (0..=255u8).filter(|&m| m != 0x08) {
            assert!(!allowed(&shaped(MODE, &[0x03, mm])), "mode {mm:02X}");
        }
        for ss in 0..=255u8 {
            assert!(!allowed(&shaped(0xCD, &[ss, 0x12, 0x34, 0x56])), "slot {ss:02X}");
            assert!(!allowed(&shaped(0xCF, &[0x01, ss])), "level {ss:02X}");
        }
        assert!(!allowed(&shaped(0xCF, &[0x02, 0x00])));
        for read in [0x52, 0xCE] {
            assert!(!allowed(&shaped(read, &[])) && !allowed(&shaped(read, &[0x00])));
            assert!(!allowed(&shaped(read, &PC_DRIVEN)));
        }
        // Every other command in the shape of the two.
        for command in (0..=255u8).filter(|&c| c != MODE && c != COLOURS) {
            assert!(!allowed(&shaped(command, &PC_DRIVEN)), "{command:02X}");
            let data = [&[0x00][..], &[0x01; 3 * LEDS][..]].concat();
            assert!(!allowed(&shaped(command, &data)), "{command:02X}");
        }
        // Any one byte changed, in any report, is refused, a colour value too while the
        // checksum is the old one; with its checksum, a colour value may change, not to 00.
        for good in [&mode, &colours] {
            for (n, at) in (0..good.len()).flat_map(|n| (0..REPORT).map(move |at| (n, at))) {
                for b in (0..=255u8).filter(|&b| b != good[n][at]) {
                    let mut out = good.clone();
                    out[n][at] = b;
                    assert!(!allowed(&out), "report {n} byte {at} = {b:02X}");
                    // The message's own offset of this byte, past the report's 00.
                    let place = (n * PIECE + at).wrapping_sub(1);
                    let colour = good.len() == 3 && at > 0 && (6..150).contains(&place);
                    if colour {
                        let mut m: Vec<u8> = out.iter().flat_map(|r| r[1..].to_vec()).collect();
                        m[150] = xor(&m[..150]);
                        let fixed = reports(&m[..153]);
                        assert_eq!(allowed(&fixed), b != 0, "report {n} byte {at} = {b:02X}");
                    }
                }
            }
        }
        // A piece missing, one more, a longer report, an empty list.
        assert!(!allowed(&colours[..2]) && !allowed(&[&colours[..], &[[0; REPORT]]].concat()));
        assert!(!allowed(&[&mode[..], &[[0; REPORT]]].concat()) && !allowed(&[]));
        // And the driver asks: refused before the monitor sees it.
        let (io, mut d) = monitor();
        assert!(d.send(&shaped(MODE, &[0x03, 0x01])).is_err());
        assert!(d.send(&shaped(0xCF, &[0x02, 0x00])).is_err());
        assert!(sent(&io).is_empty());
    }

    #[test]
    fn the_ring_is_drawn_as_the_description_draws_it() {
        let [z] = &Monitor::new(MockIo::new(), test_info(DRIVER)).zones;
        let ZoneLayout::Points { points } = &z.layout else { panic!() };
        assert_eq!((z.led_count, points.len()), (LEDS, LEDS));
        let near = |p: [f32; 2], x: f32, y: f32| (p[0] - x).abs() < 0.05 && (p[1] - y).abs() < 0.05;
        // LED 1 top, just left of the middle; 13 left; 25 bottom; 37 right; 48 top, right.
        assert!(near(points[0], 0.47, 0.0) && points[0][0] < 0.5);
        assert!(near(points[12], 0.0, 0.5) && near(points[24], 0.5, 1.0));
        assert!(near(points[36], 1.0, 0.5) && near(points[47], 0.53, 0.0) && points[47][0] > 0.5);
        assert!(points.iter().flatten().all(|v| (0.0..=1.0).contains(v)));
    }

    #[test]
    fn only_the_lighting_collections_are_matched() {
        let ids: Vec<_> = SUPPORTED
            .iter()
            .map(|e| (e.vid, e.pid, e.interface, e.usage_page, e.usage, e.experimental))
            .collect();
        assert_eq!(
            ids,
            [
                (0x043E, Some(0x9A8A), Some(1), Some(0xFF01), Some(0x01), true),
                (0x043E, Some(0x9A57), Some(0), Some(0xFF00), Some(0x01), true),
                (0x043E, Some(0x9A57), Some(-1), Some(0xFF00), Some(0x01), true),
            ]
        );
        // The 38GL950G also without an interface number, but on no other interface and
        // in no other collection.
        let i = |pid, number, page, usage| crate::Interface::new(0x043E, pid, number, page, usage, "x");
        assert!(SUPPORTED[1].matches_interface(&i(0x9A57, 0, 0xFF00, 1)));
        assert!(SUPPORTED[2].matches_interface(&i(0x9A57, -1, 0xFF00, 1)));
        assert!(!SUPPORTED.iter().any(|e| e.matches_interface(&i(0x9A57, 1, 0xFF00, 1))));
        assert!(!SUPPORTED.iter().any(|e| e.matches_interface(&i(0x9A57, -1, 0xFF01, 1))));
        assert!(!SUPPORTED.iter().any(|e| e.matches_interface(&i(0x9A8A, 0, 0xFF01, 1))));
        assert!(!SUPPORTED.iter().any(|e| e.matches_interface(&i(0x9A8A, 1, 0xFF00, 1))));
        assert!(!SUPPORTED.iter().any(|e| e.matches_interface(&i(0x9A8A, 1, 0xFF01, 2))));
    }

    #[test]
    fn a_device_rules_entry_for_another_id_is_refused() {
        let io = MockIo::new();
        let opened = std::cell::Cell::new(0);
        let try_open = |vid, pid, entry| {
            checked(vid, pid, entry, || {
                opened.set(opened.get() + 1);
                Ok((io.clone(), test_info(DRIVER)))
            })
            .map(|_| ())
        };
        // Each table row opens its own ids, the 38GL950G with its note.
        for e in SUPPORTED {
            assert_eq!(try_open(e.vid, e.pid.unwrap_or(0), e), Ok(()));
        }
        assert_eq!(opened.get(), SUPPORTED.len());
        // A rule-built entry: a row's copy with the rule's ids, kept as detection keeps
        // it. Refused for those ids and for the row's; nor does a row open another
        // row's id or another maker's. Nothing is opened, nothing is sent.
        let rule: &'static SupportedDevice = Box::leak(Box::new(SupportedDevice {
            pid: Some(0x9A00),
            ..SUPPORTED[0]
        }));
        let refused = Err(format!("{DRIVER}: opens each id only as itself"));
        assert_eq!(try_open(0x043E, 0x9A00, rule), refused);
        assert_eq!(try_open(0x043E, 0x9A8A, rule), refused);
        assert_eq!(try_open(0x043E, 0x9A57, &SUPPORTED[0]), refused);
        assert_eq!(try_open(0x1234, 0x9A8A, &SUPPORTED[0]), refused);
        assert_eq!(opened.get(), SUPPORTED.len());
        assert!(io.writes().is_empty() && io.features().is_empty());
        let d = checked(0x043E, ONE_SOURCE, &SUPPORTED[2], || Ok((io.clone(), test_info(DRIVER))));
        let d = d.unwrap();
        assert!(d.one_source);
    }
}

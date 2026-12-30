//! The light on the stand of Cooler Master's GM27-FQS ARGB and GM34-CWQ ARGB monitors:
//! 47 LEDs, live.
//!
//! **Experimental.** Nobody has run it on a real monitor yet. Built from
//! `docs/protocols/monitor-lighting.md`, part E (section numbers in comments are its),
//! and Candela's own code alone.
//!
//! The protocol in short: output reports with report id 00, 65 bytes. One switches the
//! software mode on (`80 07 02 02 00 01`) or off (the same with 00 last); a frame is
//! seven reports, the first `00 07 02 02 01 80` and 58 colour bytes, the next five
//! their number and 63 bytes each, the last `86` and 63 bytes: red, green and blue of
//! the 47 LEDs, then zeros. Nothing is read.
//!
//! The quirks:
//!
//! - The light has a micro-USB cable of its own to the PC (section 12).
//! - At the start the software mode goes on, at stop off again; then the monitor is
//!   expected to show its own effect (question 6).
//! - Frames go out only when a colour changed; no keepalive (sections 7.E and 8).
//! - Its built-in effects and the custom mode store themselves (section 11): only the
//!   two switches and the colours pass [`allowed`].

use crate::SupportedDevice;
use crate::hid_util::{self, HidIo, classify};
use crate::read_only::describe;
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, Resend, Rgb,
    ZoneInfo, ZoneLayout,
};
use hidapi::HidApi;

pub const DRIVER: &str = "cooler_master_monitor";
const VENDOR: &str = "Cooler Master";

const fn entry(pid: u16, name: &'static str) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: VENDOR,
        name,
        vid: 0x2516,
        pid: Some(pid),
        interface: Some(0),
        usage_page: Some(0xFF00),
        usage: Some(0x01),
        collection: None,
        experimental: true,
    }
}

/// Section 2.E, exactly.
pub const SUPPORTED: &[SupportedDevice] = &[
    entry(0x01BB, "GM27-FQS ARGB"),
    entry(0x01BF, "GM34-CWQ ARGB"),
];

const LEDS: usize = 47;
/// At most so many frames a second (section 8, the reader's choice).
const MAX_FPS: f32 = 20.0;

/// A report with its id, 00.
const REPORT: usize = 65;
type Report = [u8; REPORT];

/// The software mode on and off (section 4.E), from the report id on.
const SOFTWARE_ON: [u8; 7] = [0x00, 0x80, 0x07, 0x02, 0x02, 0x00, 0x01];
const SOFTWARE_OFF: [u8; 7] = [0x00, 0x80, 0x07, 0x02, 0x02, 0x00, 0x00];
/// The start of a frame's first report; the colours follow.
const FIRST: [u8; 7] = [0x00, 0x00, 0x07, 0x02, 0x02, 0x01, 0x80];
/// A frame's reports and its colour bytes: 58 in the first, 63 in each other.
const PARTS: usize = 7;
const IN_FIRST: usize = REPORT - FIRST.len();
const IN_OTHERS: usize = REPORT - 2;
const COLOUR_BYTES: usize = IN_FIRST + (PARTS - 1) * IN_OTHERS;
/// The last report's number: 6 with the top bit.
const LAST: u8 = 0x86;

fn padded(head: &[u8]) -> Report {
    let mut r = [0; REPORT];
    r[..head.len()].copy_from_slice(head);
    r
}

/// The seven reports of a frame (section 4.E).
fn frame_reports(colors: &[Rgb]) -> Vec<Report> {
    let mut bytes = [0u8; COLOUR_BYTES];
    for (t, c) in bytes.chunks_mut(3).zip(colors) {
        t.copy_from_slice(&[c.r, c.g, c.b]);
    }
    let mut out = vec![padded(&FIRST)];
    out[0][FIRST.len()..].copy_from_slice(&bytes[..IN_FIRST]);
    for (piece, n) in bytes[IN_FIRST..].chunks(IN_OTHERS).zip(1..) {
        let mut r = padded(&[0x00, number(n)]);
        r[2..].copy_from_slice(piece);
        out.push(r);
    }
    out
}

/// The number a frame's report `n` starts with, after the report id (section 4.E).
fn number(n: usize) -> u8 {
    if n + 1 == PARTS { LAST } else { n as u8 }
}

/// The allow-list (sections 6 and 11): the software mode on or off, or a whole frame:
/// its seven reports in order, each with its own start, and zeros after the 47th LED's
/// blue. Never a built-in effect, its off, or the custom mode.
fn allowed(out: &[Report]) -> bool {
    match out {
        [r] => *r == padded(&SOFTWARE_ON) || *r == padded(&SOFTWARE_OFF),
        [first, rest @ ..] if out.len() == PARTS => {
            let bytes = first[FIRST.len()..].iter().chain(rest.iter().flat_map(|r| &r[2..]));
            first[..FIRST.len()] == FIRST
                && rest.iter().zip(1..).all(|(r, n)| r[..2] == [0x00, number(n)])
                && bytes.skip(3 * LEDS).all(|&b| b == 0)
        }
        _ => false,
    }
}

struct Monitor<I> {
    io: I,
    info: DeviceInfo,
    zones: [ZoneInfo; 1],
    /// The software mode went on: frames and the switch off may follow.
    started: bool,
}

impl<I: HidIo> Monitor<I> {
    fn new(io: I, info: DeviceInfo) -> Self {
        Self {
            io,
            info,
            zones: [ZoneInfo::new("Stand", LEDS, ZoneLayout::Linear)],
            started: false,
        }
    }

    /// The only write: a switch or a whole frame, once [`allowed`] passed it.
    fn send(&mut self, out: &[Report]) -> DeviceResult<()> {
        if !allowed(out) {
            let head: Vec<String> = out.iter().flatten().take(8).map(|b| format!("{b:02X}")).collect();
            let why = format!("not on the allow-list: {}… ({} reports)", head.join(" "), out.len());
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
        Capabilities::live(MAX_FPS).with_note("Untested.")
    }

    /// The software mode on (section 7.E).
    fn start(&mut self) -> DeviceResult<()> {
        self.started = false;
        self.send(&[padded(&SOFTWARE_ON)])?;
        self.started = true;
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if colors.len() != LEDS {
            return Err(DeviceError::Protocol(
                "a frame of the wrong length for this monitor".into(),
            ));
        }
        self.send(&frame_reports(colors))
    }

    /// Only when a colour changed (section 8).
    fn resend(&self) -> Resend {
        Resend::NEVER
    }

    /// The software mode off (section 7.E).
    fn stop(&mut self) -> DeviceResult<()> {
        if !std::mem::take(&mut self.started) {
            return Ok(());
        }
        self.send(&[padded(&SOFTWARE_OFF)])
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
    Ok(Monitor::new(io, meta))
}

/// Against the golden packets of section 13 and the forbidden list of section 11.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::hid_util::MockIo;
    use crate::read_only::testing::{packet, test_info};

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

    /// GE2: all 47 LEDs at R 10, G 20, B 30.
    fn ge2() -> Vec<Vec<u8>> {
        let rgb = |r: &mut Vec<u8>, from: usize, to: usize, start: usize| {
            for (k, b) in r[from..=to].iter_mut().enumerate() {
                *b = [0x10, 0x20, 0x30][(start + k) % 3];
            }
        };
        let mut out = vec![packet("00 00 07 02 02 01 80", REPORT)];
        rgb(&mut out[0], 7, 64, 0);
        let mut one = packet("00 01 20 30", REPORT);
        rgb(&mut one, 4, 64, 0);
        let mut two = packet("00 02 20 30", REPORT);
        rgb(&mut two, 4, 21, 0);
        out.extend([one, two]);
        out.extend(["00 03", "00 04", "00 05", "00 86"].map(|h| packet(h, REPORT)));
        out
    }

    #[test]
    fn a_session_matches_the_golden_packets() {
        let (io, mut d) = monitor();
        d.start().unwrap();
        // GE1.
        assert_eq!(sent(&io), [packet("00 80 07 02 02 00 01", REPORT)]);
        d.write_frame(&[Rgb::new(0x10, 0x20, 0x30); LEDS]).unwrap();
        assert_eq!(sent(&io), ge2());
        d.stop().unwrap();
        assert_eq!(sent(&io), [packet("00 80 07 02 02 00 00", REPORT)]);
        d.stop().unwrap();
        assert!(sent(&io).is_empty());
        assert_eq!(COLOUR_BYTES, 436);
    }

    #[test]
    fn colours_go_out_in_wire_order() {
        let (io, mut d) = monitor();
        let frame: Vec<Rgb> = (0..LEDS as u8).map(|i| Rgb::new(i, i + 100, 255 - i)).collect();
        d.write_frame(&frame).unwrap();
        let out = sent(&io);
        assert_eq!(out.len(), PARTS);
        let bytes: Vec<u8> = out[0][7..].iter().chain(out[1..].iter().flat_map(|r| &r[2..])).copied().collect();
        assert_eq!(bytes.len(), COLOUR_BYTES);
        for (k, c) in frame.iter().enumerate() {
            assert_eq!(bytes[3 * k..3 * k + 3], [c.r, c.g, c.b], "LED {k}");
        }
        assert!(bytes[3 * LEDS..].iter().all(|&b| b == 0));
        assert!(d.write_frame(&frame[1..]).is_err() && d.write_frame(&[]).is_err());
        assert!(sent(&io).is_empty());
        assert_eq!(d.resend(), Resend::NEVER);
        assert!(d.capabilities().keepalive_ms.is_none());
    }

    #[test]
    fn a_failed_start_sends_no_switch_off() {
        let (io, mut d) = monitor();
        io.fail_writes(1);
        assert!(d.start().is_err());
        io.clear();
        d.stop().unwrap();
        assert!(sent(&io).is_empty());
    }

    #[test]
    fn nothing_but_the_switches_and_the_colours_can_go_out() {
        let frame = frame_reports(&[Rgb::new(0x10, 0x20, 0x30); LEDS]);
        let (on, off) = (padded(&SOFTWARE_ON), padded(&SOFTWARE_OFF));
        assert!(allowed(&frame) && allowed(&[on]) && allowed(&[off]));
        let one = |hex: &str| -> Vec<Report> { vec![packet(hex, REPORT).try_into().unwrap()] };
        // Section 11: the built-in effects with every mode, their off, the custom mode.
        for mm in 0..=255u8 {
            assert!(!allowed(&one(&format!("00 80 0B 02 02 {mm:02X} 08"))));
            assert!(!allowed(&one(&format!("00 80 0F 02 02 {mm:02X}"))));
        }
        assert!(!allowed(&one("00 00 10 02 02 80")) && !allowed(&one("00 00 10 02 02 80 FF 00 00")));
        let mut custom = frame.clone();
        custom[0][..7].copy_from_slice(&[0x00, 0x00, 0x10, 0x02, 0x02, 0x80, 0x00]);
        assert!(!allowed(&custom));
        // Every report id and command alone, with nothing after them.
        for id in 0..=255u8 {
            for c in 0..=255u8 {
                assert!(!allowed(&one(&format!("{id:02X} {c:02X}"))), "{id:02X} {c:02X}");
            }
        }
        // Any one byte changed: only the colour bytes of the 47 LEDs are free.
        for (n, at) in (0..PARTS).flat_map(|n| (0..REPORT).map(move |at| (n, at))) {
            for b in (0..=255u8).filter(|&b| b != frame[n][at]) {
                let mut out = frame.clone();
                out[n][at] = b;
                let place = match n {
                    0 => at.checked_sub(FIRST.len()),
                    _ => at.checked_sub(2).map(|k| IN_FIRST + (n - 1) * IN_OTHERS + k),
                };
                let colour = place.is_some_and(|p| p < 3 * LEDS);
                assert_eq!(allowed(&out), colour, "report {n} byte {at} = {b:02X}");
            }
        }
        for (good, other) in [(on, off), (off, on)] {
            for at in 0..REPORT {
                for b in (0..=255u8).filter(|&b| b != good[at]) {
                    let mut r = good;
                    r[at] = b;
                    assert_eq!(allowed(&[r]), r == other, "byte {at} = {b:02X}");
                }
            }
        }
        // A report missing, one more, the reports out of order, two switches at once.
        assert!(!allowed(&frame[..6]) && !allowed(&[&frame[..], &[frame[6]]].concat()));
        let mut swapped = frame.clone();
        swapped.swap(3, 4);
        assert!(!allowed(&swapped) && !allowed(&[on, off]) && !allowed(&[]));
        assert!(!allowed(&[&[on][..], &frame[1..]].concat()));
        // And the driver asks: refused before the monitor sees it.
        let (io, mut d) = monitor();
        assert!(d.send(&one("00 80 0B 02 02 01 08")).is_err());
        assert!(d.send(&frame[..1]).is_err());
        assert!(sent(&io).is_empty());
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
                (0x2516, Some(0x01BB), Some(0), Some(0xFF00), Some(0x01), true),
                (0x2516, Some(0x01BF), Some(0), Some(0xFF00), Some(0x01), true),
            ]
        );
        // Cooler Master's other devices stay with their own driver.
        for e in crate::cooler_master::SUPPORTED {
            assert!(!SUPPORTED.iter().any(|m| m.pid == e.pid), "{}", e.name);
        }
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
        for e in SUPPORTED {
            assert_eq!(try_open(e.vid, e.pid.unwrap_or(0), e), Ok(()));
        }
        assert_eq!(opened.get(), SUPPORTED.len());
        // A rule-built entry: a row's copy with the rule's ids, kept as detection keeps
        // it. Refused for those ids and for the row's; nor does a row open the other
        // row's id or another maker's. Nothing is opened, nothing is sent.
        let rule: &'static SupportedDevice = Box::leak(Box::new(SupportedDevice {
            pid: Some(0x01BC),
            ..SUPPORTED[0]
        }));
        let refused = Err(format!("{DRIVER}: opens each id only as itself"));
        assert_eq!(try_open(0x2516, 0x01BC, rule), refused);
        assert_eq!(try_open(0x2516, 0x01BB, rule), refused);
        assert_eq!(try_open(0x2516, 0x01BF, &SUPPORTED[0]), refused);
        assert_eq!(try_open(0x1234, 0x01BB, &SUPPORTED[0]), refused);
        assert_eq!(opened.get(), SUPPORTED.len());
        assert!(io.writes().is_empty() && io.features().is_empty());
    }
}

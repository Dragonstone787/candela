//! The lighting of MSI's monitors that all come with one USB id, `1462:3FA4`: a row of 7
//! to 24 LEDs, live.
//!
//! **Experimental.** Nobody has run it on a real monitor yet. Built from
//! `docs/protocols/monitor-lighting.md`, part D (section numbers in comments are its),
//! and Candela's own code alone.
//!
//! The protocol in short: an output report `01 B0` asks the monitor which layout it
//! has; it answers `01 5A ?? vv`, `vv` the version. Then each frame is one feature
//! report: report `72`, 168 bytes, for the versions of table 9.D, or the older report
//! `71`, 78 bytes, with nine LEDs. Both carry a byte that would store the frame in the
//! monitor's flash: it is always 00.
//!
//! The quirks:
//!
//! - The version picks the layout, the count and the order (section 7.D). Only what
//!   the description allows is opened: a version of table 9.D, one of the older
//!   layout's, or no answer at all within half a second (the older layout). Every
//!   other version, and an answer of another form, leaves the monitor alone, with the
//!   reason in the log.
//! - The monitor holds each feature report for tens of milliseconds, and reports back
//!   to back can choke it: 5 ms of silence after each one, at most 10 frames a second
//!   (section 8).
//! - On the models whose first slot is the rightmost LED, the colours go out
//!   reversed, so Candela's LED 0 is on the left (section 9.D). The circle and the C
//!   shape are drawn as a row.
//! - The report's first colour (the effect's colour 1) is the first slot's; the
//!   monitor paints from the per-LED colours (flag 80), so it shouldn't show
//!   (question 10).
//! - At stop, one last frame in black: nothing hands the lighting back (section 7.D).
//!   The monitor very likely shows its own effect again after a power cycle, as
//!   nothing was stored.
//! - Its own effects, the store byte, the other program's text query and the report
//!   0x30 can't go out: only the query and the colours of the monitor's layout pass
//!   [`allowed`], whole.

use crate::SupportedDevice;
use crate::hid_util::{self, HidIo, classify};
use crate::read_only::{answer, describe, drain};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, Rgb, ZoneInfo,
    ZoneLayout,
};
use hidapi::HidApi;
use std::time::Duration;

pub const DRIVER: &str = "msi_monitor";
const VENDOR: &str = "MSI";
/// MSI's vendor id, which its boards, coolers and power supplies use too, and the one
/// product id of these monitors (section 2.D).
const VID: u16 = 0x1462;
const PID: u16 = 0x3FA4;

pub const SUPPORTED: &[SupportedDevice] = &[SupportedDevice {
    driver: DRIVER,
    vendor: VENDOR,
    name: "Gaming monitors (MAG, MPG, NXG)",
    vid: VID,
    pid: Some(PID),
    interface: Some(0),
    usage_page: Some(0x0001),
    usage: Some(0x0000),
    collection: None,
    experimental: true,
}];

/// At most so many frames a second (section 8, the reader's choice).
const MAX_FPS: f32 = 10.0;
/// Silence after each feature report (section 8).
const AFTER: Duration = Duration::from_millis(5);
/// How long the version's answer may take (section 8).
const WAIT: Duration = Duration::from_millis(500);

/// The version query (section 4.D): output report 01, 64 bytes with the id.
const QUERY: [u8; 2] = [0x01, 0xB0];
const QUERY_LEN: usize = 64;

/// Report 72 (section 4.D) and its parts: two control blocks, two colour arrays of 24
/// slots (the monitor paints from the second), the store byte.
const NEW: u8 = 0x72;
const NEW_LEN: usize = 168;
const BLOCK: usize = 11;
const BLOCK_1: usize = 1;
const BLOCK_2: usize = BLOCK_1 + BLOCK;
const ARRAY_1: usize = BLOCK_2 + BLOCK;
const ARRAY_2: usize = ARRAY_1 + 3 * SLOTS;
const SLOTS: usize = 24;

/// The older report 71 (section 4.D): two fixed blocks, nine filler triples, nine LEDs,
/// the store byte.
const OLD: u8 = 0x71;
const OLD_LEN: usize = 78;
const OLD_BLOCK: [u8; BLOCK] = [0x01, 0x00, 0x00, 0x00, 0x01, 0x64, 0x00, 0x00, 0x00, 0x00, 0x00];
const FILLER: usize = 1 + 2 * BLOCK;
const OLD_COLOURS: usize = FILLER + 27;
const OLD_LEDS: usize = 9;

/// A control block of report 72 for live colours (section 4.D): mode 01, colour 1,
/// speed 00, brightness 64 (Candela scales the colours itself), colour 2 black, flag
/// 80 (paint from the per-LED colours), 00.
fn block(first: [u8; 3]) -> [u8; BLOCK] {
    let [r, g, b] = first;
    [0x01, r, g, b, 0x00, 0x64, 0x00, 0x00, 0x00, 0x80, 0x00]
}

/// Which report a monitor takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Layout {
    /// Report 72 with `leds` slots used; `reversed`: slot 0 is the rightmost LED.
    New { leds: usize, reversed: bool },
    /// Report 71: nine LEDs, in wire order.
    Old,
}

impl Layout {
    fn leds(self) -> usize {
        match self {
            Layout::New { leds, .. } => leds,
            Layout::Old => OLD_LEDS,
        }
    }
}

/// Table 9.D: the version, the LEDs, whether slot 0 is the rightmost, the model the
/// description names. The circle (8) and the C shape (42) are rows here.
const MODELS: &[(u8, usize, bool, &str)] = &[
    (5, 12, true, "MAG 272R"),
    (8, 24, false, "MAG 301CR"),
    (10, 9, false, "MAG 273R"),
    (12, 9, false, "MAG 271VCR"),
    (14, 14, false, "NXG253R"),
    (17, 8, true, "MAG 2x5R"),
    (20, 12, false, "MAG 301RF"),
    (21, 18, false, "MPG 341QR"),
    (22, 24, false, "MPG 321QRF"),
    (24, 12, false, "MAG 321QR"),
    (25, 24, false, "MPG 321UR"),
    (28, 9, false, "MAG 273CQR"),
    (29, 24, true, "MAG 401QR"),
    (30, 21, true, "MAG 325CQRF"),
    (32, 7, false, "MAG 274QRF"),
    (33, 7, false, "MPG 274URF QD"),
    (34, 9, false, "MPG 271QRX QD-OLED or MPG 322URX"),
    (36, 9, false, "MPG 275CQRXF"),
    (37, 22, false, "MPG 345CQRD"),
    (38, 20, false, "MAG 325CQRF QD E2"),
    (39, 8, true, "MPG 321CURX QD-OLED"),
    (40, 12, false, "MAG 322URDF E16"),
    (41, 14, true, "MPG 242R X60N"),
    (42, 22, false, "MPG 274URDFW E16"),
    (43, 21, false, "MPG 346CQRF X24"),
    (44, 9, false, "MPG 271QR QD-OLED X50"),
    (46, 9, false, "MPG 341CQR QD-OLED X36"),
];

/// The versions of the older layout (section 7.D).
const OLD_VERSIONS: &[u8] = &[1, 3, 4, 6, 7];

/// The versions the description leaves out, and why (section 7.D).
const LEFT_OUT: &[(u8, &str)] = &[
    (2, "its entry in the source is malformed"),
    (11, "it drives two runs of LEDs, and how they split isn't known"),
    (13, "it drives two runs of LEDs, and how they split isn't known"),
    (15, "it drives two runs of LEDs, and how they split isn't known"),
    (31, "it needs report 0x30, which isn't described"),
    (47, "it needs report 0x30, which isn't described"),
];

/// Nothing hands the light back at stop (section 7.D).
const STAYS_OFF: &str = "Its light stays off when Candela stops, until the monitor was without power once.";

/// The layout and the model's name for a version (section 7.D); `None`: no answer.
fn choose(version: Option<u8>) -> Result<(Layout, String), String> {
    let Some(v) = version else {
        return Ok((Layout::Old, "monitor".into()));
    };
    if let Some(&(_, leds, reversed, model)) = MODELS.iter().find(|m| m.0 == v) {
        return Ok((Layout::New { leds, reversed }, model.into()));
    }
    if OLD_VERSIONS.contains(&v) {
        return Ok((Layout::Old, "monitor".into()));
    }
    let why = LEFT_OUT
        .iter()
        .find(|l| l.0 == v)
        .map_or("it isn't in the description's table", |l| l.1);
    Err(format!("it reports layout version {v}: {why}; Candela sends it nothing more"))
}

/// The report for one frame: report 72 or 71, the store byte 00.
fn frame_report(layout: Layout, colors: &[Rgb]) -> Vec<u8> {
    match layout {
        Layout::New { leds, reversed } => {
            let mut r = vec![0; NEW_LEN];
            r[0] = NEW;
            for (i, c) in colors.iter().enumerate() {
                let slot = if reversed { leds - 1 - i } else { i };
                r[ARRAY_2 + 3 * slot..ARRAY_2 + 3 * slot + 3].copy_from_slice(&[c.r, c.g, c.b]);
            }
            let first = block([r[ARRAY_2], r[ARRAY_2 + 1], r[ARRAY_2 + 2]]);
            r[BLOCK_1..BLOCK_2].copy_from_slice(&first);
            r[BLOCK_2..ARRAY_1].copy_from_slice(&first);
            r
        }
        Layout::Old => {
            let mut r = vec![0; OLD_LEN];
            r[0] = OLD;
            r[BLOCK_1..BLOCK_2].copy_from_slice(&OLD_BLOCK);
            r[BLOCK_2..FILLER].copy_from_slice(&OLD_BLOCK);
            for t in r[FILLER..OLD_COLOURS].chunks_mut(3) {
                t[0] = 0xFF;
            }
            for (t, c) in r[OLD_COLOURS..OLD_LEN - 1].chunks_mut(3).zip(colors) {
                t.copy_from_slice(&[c.r, c.g, c.b]);
            }
            r
        }
    }
}

/// What may go out.
#[derive(Clone, Copy, Debug)]
enum Out<'a> {
    /// An output report: the version query.
    Output(&'a [u8]),
    /// A feature report: a frame.
    Feature(&'a [u8]),
}

/// The allow-list (sections 6 and 11): before the layout is known, the version query;
/// after it, the colours in the monitor's own layout, whole, with its exact length, the
/// control blocks of live colours, zeros where nothing is used and the store byte 00.
/// Not a feature report the HID layer would cut (`longest`, Windows).
fn allowed(out: Out<'_>, layout: Option<Layout>, longest: Option<usize>) -> bool {
    let zeros = |b: &[u8]| b.iter().all(|&b| b == 0);
    match (out, layout) {
        (Out::Output(r), None) => r.len() == QUERY_LEN && r[..2] == QUERY && zeros(&r[2..]),
        (Out::Feature(r), Some(Layout::New { leds, .. })) => {
            longest.is_none_or(|n| r.len() <= n)
                && r.len() == NEW_LEN
                && r[0] == NEW
                && r[BLOCK_1..BLOCK_2] == block([r[ARRAY_2], r[ARRAY_2 + 1], r[ARRAY_2 + 2]])
                && r[BLOCK_2..ARRAY_1] == r[BLOCK_1..BLOCK_2]
                && zeros(&r[ARRAY_1..ARRAY_2])
                // The unused slots and the store byte.
                && zeros(&r[ARRAY_2 + 3 * leds..])
        }
        (Out::Feature(r), Some(Layout::Old)) => {
            longest.is_none_or(|n| r.len() <= n)
                && r.len() == OLD_LEN
                && r[0] == OLD
                && r[BLOCK_1..BLOCK_2] == OLD_BLOCK
                && r[BLOCK_2..FILLER] == OLD_BLOCK
                && r[FILLER..OLD_COLOURS].chunks(3).all(|t| t == [0xFF, 0x00, 0x00])
                && r[OLD_LEN - 1] == 0x00
        }
        _ => false,
    }
}

/// The monitor's interface, behind the allow-list.
struct Port<I> {
    io: I,
    /// `None` until the version picked it.
    layout: Option<Layout>,
    /// The longest feature report the HID layer sends whole ([`HidIo::feature_report_len`]).
    longest: Option<usize>,
}

impl<I: HidIo> Port<I> {
    /// The only write.
    fn send(&mut self, out: Out<'_>) -> DeviceResult<()> {
        if !allowed(out, self.layout, self.longest) {
            let (Out::Output(r) | Out::Feature(r)) = out;
            let head: Vec<String> = r.iter().take(8).map(|b| format!("{b:02X}")).collect();
            let why = format!("not on the allow-list: {}… ({} bytes)", head.join(" "), r.len());
            tracing::error!("MSI monitor: {why}");
            return Err(DeviceError::Protocol(why));
        }
        match out {
            Out::Output(r) => self.io.write(r).map(drop).map_err(classify),
            Out::Feature(r) => {
                let sent = self.io.send_feature_report(r).map_err(classify);
                std::thread::sleep(AFTER);
                sent
            }
        }
    }

    /// The layout version (7.D): what waited is dropped, then the query, then up to
    /// half a second for the answer. `None`: no answer. An answer of another form
    /// refuses the monitor (question 11).
    fn version(&mut self) -> Result<Option<u8>, String> {
        drain(&mut self.io).map_err(|e| format!("reading it failed: {e}"))?;
        let mut query = [0; QUERY_LEN];
        query[..2].copy_from_slice(&QUERY);
        self.send(Out::Output(&query))
            .map_err(|e| format!("asking its layout version failed: {e}"))?;
        let got = answer(&mut self.io, WAIT, |r| match r {
            [0x01, 0x5A, _, v, ..] => Some(Ok(*v)),
            [0x01, ..] => {
                let head: Vec<String> = r.iter().take(4).map(|b| format!("{b:02X}")).collect();
                Some(Err(head.join(" ")))
            }
            _ => None,
        });
        match got {
            Ok(Ok(v)) => Ok(Some(v)),
            Ok(Err(head)) => Err(format!(
                "it answered the version query with {head}…, not as described; Candela sends it \
                 nothing more"
            )),
            Err(DeviceError::Timeout) => Ok(None),
            Err(e) => Err(format!("reading its layout version failed: {e}")),
        }
    }
}

struct Monitor<I> {
    port: Port<I>,
    layout: Layout,
    info: DeviceInfo,
    zones: [ZoneInfo; 1],
    /// A frame went out since the start: the last black may follow.
    lit: bool,
}

impl<I: HidIo> Monitor<I> {
    /// Asks the version and picks the layout (section 7.D); sends nothing else.
    fn open(mut io: I, mut info: DeviceInfo) -> Result<Self, String> {
        let longest = io.feature_report_len();
        let mut port = Port { io, layout: None, longest };
        // Why it is left alone goes to the log too, with the version.
        let warn = |why: &String| tracing::warn!("{}: {why}", info.name);
        let version = port.version().inspect_err(warn)?;
        let (layout, model) = choose(version).inspect_err(warn)?;
        port.layout = Some(layout);
        info.name = format!("{VENDOR} {model}");
        // Among the technical facts (as its firmware), not in its name.
        info.firmware = Some(match version {
            Some(v) => format!("layout version {v}"),
            None => "older layout, no version".into(),
        });
        Ok(Self {
            port,
            layout,
            info,
            zones: [ZoneInfo::new("Light", layout.leds(), ZoneLayout::Linear)],
            lit: false,
        })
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
        Capabilities::live(MAX_FPS).with_note("Untested.").with_note(STAYS_OFF)
    }

    /// Nothing to send (section 7.D).
    fn start(&mut self) -> DeviceResult<()> {
        self.lit = false;
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if colors.len() != self.layout.leds() {
            return Err(DeviceError::Protocol(
                "a frame of the wrong length for this monitor".into(),
            ));
        }
        self.port.send(Out::Feature(&frame_report(self.layout, colors)))?;
        self.lit = true;
        Ok(())
    }

    /// One last frame in black, if Candela lit it (section 7.D).
    fn stop(&mut self) -> DeviceResult<()> {
        if !std::mem::take(&mut self.lit) {
            return Ok(());
        }
        let black = vec![Rgb::BLACK; self.layout.leds()];
        self.port.send(Out::Feature(&frame_report(self.layout, &black)))
    }
}

/// Opens the lighting collection that matched and asks its layout version.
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

/// Each id only as itself: a device rule that points another id at these monitors is
/// refused before `open` is called, so nothing is opened and no query is sent.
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
    Monitor::open(io, meta)
}

/// Against the golden packets of section 13 and the forbidden list of section 11.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::hid_util::MockIo;
    use crate::read_only::testing::{Answering, packet, test_info};

    type Rule = Box<dyn FnMut(&[u8]) -> Vec<Vec<u8>> + Send>;

    /// A monitor that answers the version query with `answer` (none: silent), after a
    /// report another program's query left waiting.
    fn monitor(answer: Option<&str>) -> (MockIo, Result<Monitor<Answering<Rule>>, String>) {
        let (mock, io) = answering(answer);
        (mock, Monitor::open(io, test_info(DRIVER)))
    }

    fn answering(answer: Option<&str>) -> (MockIo, Answering<Rule>) {
        let mock = MockIo::new();
        mock.push_reply(packet("01 5A 00 05", 64));
        let answer = answer.map(|a| packet(a, 64));
        let rule: Rule = Box::new(move |r: &[u8]| match (&answer, r.first()) {
            (Some(a), Some(0x01)) => vec![a.clone()],
            _ => Vec::new(),
        });
        (mock.clone(), Answering { mock, rule })
    }

    /// A handle on Windows, which puts every feature report into a buffer of the
    /// interface's longest and pads it with zeros (`hid_util`'s `fit`).
    struct Windows(Answering<Rule>, usize);

    impl HidIo for Windows {
        fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
            self.0.write(data)
        }

        fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
            self.0.read_timeout(buf, timeout_ms)
        }

        fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
            let mut report = data.to_vec();
            report.resize(self.1, 0);
            self.0.send_feature_report(&report)
        }

        fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
            self.0.get_feature_report(buf)
        }

        fn feature_report_len(&mut self) -> Option<usize> {
            Some(self.1)
        }
    }

    /// GD4: LEDs 0x00 40 80, filler FF 00 00.
    fn gd4() -> Vec<u8> {
        let mut gd4 = packet(
            "71 01 00 00 00 01 64 00 00 00 00 00 01 00 00 00 01 64 00 00 00 00 00",
            OLD_LEN,
        );
        for t in gd4[23..50].chunks_mut(3) {
            t[0] = 0xFF;
        }
        for t in gd4[50..77].chunks_mut(3) {
            t.copy_from_slice(&[0x00, 0x40, 0x80]);
        }
        gd4
    }

    fn opened(answer: Option<&str>) -> (MockIo, Monitor<Answering<Rule>>) {
        let (mock, d) = monitor(answer);
        let d = d.unwrap();
        assert_eq!(mock.writes(), [packet("01 B0", 64)], "GD1");
        assert!(mock.features().is_empty());
        mock.clear();
        (mock, d)
    }

    /// GD2's colours: LED 0 red, LED 1 green, LED 2 blue, the others white.
    fn gd2_colours(n: usize) -> Vec<Rgb> {
        let mut c = vec![Rgb::new(255, 255, 255); n];
        c[..3].copy_from_slice(&[Rgb::new(255, 0, 0), Rgb::new(0, 255, 0), Rgb::new(0, 0, 255)]);
        c
    }

    fn gd2() -> Vec<u8> {
        let mut r = packet(
            "72 01 FF 00 00 00 64 00 00 00 80 00 01 FF 00 00 00 64 00 00 00 80 00",
            NEW_LEN,
        );
        r[95..104].copy_from_slice(&[0xFF, 0, 0, 0, 0xFF, 0, 0, 0, 0xFF]);
        r[104..122].fill(0xFF);
        r
    }

    #[test]
    fn version_34_gets_the_golden_report() {
        let (mock, mut d) = opened(Some("01 5A 00 22"));
        assert_eq!(d.layout, Layout::New { leds: 9, reversed: false });
        assert_eq!(d.total_leds(), 9);
        assert_eq!(d.info.name, "MSI MPG 271QRX QD-OLED or MPG 322URX");
        d.start().unwrap();
        assert!(mock.writes().is_empty() && mock.features().is_empty(), "nothing at start");
        let began = std::time::Instant::now();
        d.write_frame(&gd2_colours(9)).unwrap();
        assert!(began.elapsed() >= AFTER, "5 ms of silence after it");
        assert_eq!(mock.features(), [gd2()]);
        assert!(mock.writes().is_empty() && mock.control_outputs().is_empty());
        assert!(d.write_frame(&gd2_colours(8)).is_err() && d.write_frame(&[]).is_err());
        assert_eq!(mock.features().len(), 1);
    }

    #[test]
    fn right_to_left_models_get_their_colours_reversed() {
        // GD3: version 5, 12 LEDs, slot 0 the rightmost.
        let (mock, mut d) = opened(Some("01 5A 00 05"));
        assert_eq!(d.layout, Layout::New { leds: 12, reversed: true });
        let frame: Vec<Rgb> = (0..12u8).map(|i| Rgb::new(i + 1, 0x10, 0x20)).collect();
        d.write_frame(&frame).unwrap();
        let [r] = &mock.features()[..] else { panic!() };
        assert_eq!(r[128..131], [1, 0x10, 0x20], "LED 0 in slot 11");
        assert_eq!(r[95..98], [12, 0x10, 0x20], "LED 11 in slot 0");
        // Colour 1 of both blocks is slot 0's (question 10).
        assert_eq!(r[1..12], block([12, 0x10, 0x20]));
        assert_eq!(r[12..23], r[1..12]);
        assert!(r[23..95].iter().chain(&r[131..]).all(|&b| b == 0));
    }

    #[test]
    fn without_an_answer_the_older_layout_gets_the_golden_report() {
        let (mock, mut d) = opened(None);
        assert_eq!(d.layout, Layout::Old);
        assert_eq!(d.info.name, format!("{VENDOR} monitor"));
        assert_eq!(d.info.firmware.as_deref(), Some("older layout, no version"));
        assert!(d.capabilities().notes.iter().any(|n| n == STAYS_OFF));
        d.write_frame(&[Rgb::new(0x00, 0x40, 0x80); 9]).unwrap();
        assert_eq!(mock.features(), [gd4()]);
        // The versions of the older layout too.
        for v in OLD_VERSIONS {
            let (_, d) = opened(Some(&format!("01 5A 00 {v:02X}")));
            assert_eq!((d.layout, d.total_leds()), (Layout::Old, 9));
            assert_eq!(d.info.name, format!("{VENDOR} monitor"));
            assert_eq!(d.info.firmware, Some(format!("layout version {v}")));
        }
    }

    #[test]
    fn the_older_report_padded_to_a_longer_windows_length_still_goes_out_whole() {
        // On Windows the longest feature report is report 72's or longer: report 71
        // passes and goes out padded, its 78 bytes first, zeros after them. The
        // version is read as on Linux; the query is an output report, not padded.
        for (answer, longest) in [(None, NEW_LEN), (Some("01 5A 00 03"), NEW_LEN), (None, 256)] {
            let (mock, io) = answering(answer);
            let mut d = Monitor::open(Windows(io, longest), test_info(DRIVER)).unwrap();
            let firmware = answer.map_or("older layout, no version", |_| "layout version 3");
            assert_eq!((d.layout, d.info.firmware.as_deref()), (Layout::Old, Some(firmware)));
            assert_eq!(mock.writes(), [packet("01 B0", QUERY_LEN)]);
            d.write_frame(&[Rgb::new(0x00, 0x40, 0x80); 9]).unwrap();
            d.stop().unwrap();
            let black = frame_report(Layout::Old, &[Rgb::BLACK; 9]);
            let sent = mock.features();
            assert_eq!(sent.len(), 2);
            for (report, whole) in sent.iter().zip([gd4(), black]) {
                assert_eq!(report.len(), longest);
                assert_eq!(&report[..OLD_LEN], &whole[..]);
                assert!(report[OLD_LEN..].iter().all(|&b| b == 0));
            }
        }
        // Report 72 at exactly its length goes out as it is.
        let (mock, io) = answering(Some("01 5A 00 22"));
        let mut d = Monitor::open(Windows(io, NEW_LEN), test_info(DRIVER)).unwrap();
        d.write_frame(&gd2_colours(9)).unwrap();
        assert_eq!(mock.features(), [gd2()]);
    }

    #[test]
    fn every_version_of_the_table_is_opened_with_its_count() {
        for &(v, leds, reversed, _) in MODELS {
            let (_, d) = opened(Some(&format!("01 5A 7F {v:02X}")));
            assert_eq!(d.layout, Layout::New { leds, reversed }, "version {v}");
            assert_eq!(d.info.firmware, Some(format!("layout version {v}")));
            assert!(d.capabilities().notes.iter().any(|n| n == STAYS_OFF));
        }
        assert_eq!(MODELS.len(), 27);
        assert!(MODELS.iter().all(|m| (7..=SLOTS).contains(&m.1)));
    }

    #[test]
    fn other_versions_and_other_answers_are_left_alone() {
        let known = |v: u8| MODELS.iter().any(|m| m.0 == v) || OLD_VERSIONS.contains(&v);
        for v in (0..=255u8).filter(|&v| !known(v)) {
            let (mock, d) = monitor(Some(&format!("01 5A 00 {v:02X}")));
            let Err(why) = d else { panic!("version {v} opened") };
            assert!(why.contains(&format!("version {v}:")), "{why}");
            assert_eq!(mock.writes(), [packet("01 B0", 64)]);
            assert!(mock.features().is_empty());
        }
        let (_, d) = monitor(Some("01 5A 00 0B"));
        assert!(d.err().unwrap().contains("two runs"));
        let (_, d) = monitor(Some("01 5A 00 2F"));
        assert!(d.err().unwrap().contains("0x30"));
        // An answer of another form (question 11), or one too short to hold a version.
        for other in ["01 00 00 22", "01 A5 00 22", "01 5A 00"] {
            let mock = MockIo::new();
            let reply = packet(other, other.split(' ').count());
            let rule: Rule = Box::new(move |_: &[u8]| vec![reply.clone()]);
            let d = Monitor::open(Answering { mock: mock.clone(), rule }, test_info(DRIVER));
            assert!(d.err().unwrap().contains("not as described"), "{other}");
            assert!(mock.features().is_empty());
        }
        // Reports that aren't the answer are passed over.
        let mock = MockIo::new();
        let rule: Rule = Box::new(|_: &[u8]| vec![packet("02 5A 00 05", 64), packet("01 5A 00 0A", 64)]);
        let d = Monitor::open(Answering { mock, rule }, test_info(DRIVER)).unwrap();
        assert_eq!(d.layout, Layout::New { leds: 9, reversed: false });
    }

    #[test]
    fn the_last_frame_is_black_and_only_after_candelas_own() {
        let (mock, mut d) = opened(Some("01 5A 00 22"));
        d.start().unwrap();
        d.stop().unwrap();
        assert!(mock.features().is_empty(), "never lit: its own lighting stays");
        d.start().unwrap();
        d.write_frame(&gd2_colours(9)).unwrap();
        mock.clear();
        d.stop().unwrap();
        let black = frame_report(d.layout, &[Rgb::BLACK; 9]);
        assert_eq!(mock.features(), std::slice::from_ref(&black));
        assert_eq!(black[..23], packet("72 01 00 00 00 00 64 00 00 00 80 00 01 00 00 00 00 64 00 00 00 80 00", 23));
        assert!(black[23..].iter().all(|&b| b == 0));
        d.stop().unwrap();
        assert_eq!(mock.features().len(), 1);
    }

    /// The forbidden messages of section 11 and every byte changed.
    #[test]
    fn nothing_but_the_query_and_the_layouts_colours_can_go_out() {
        let new = Some(Layout::New { leds: 9, reversed: false });
        let old = Some(Layout::Old);
        let query = packet("01 B0", QUERY_LEN);
        let good_new = gd2();
        let good_old = frame_report(Layout::Old, &[Rgb::new(1, 2, 3); 9]);
        assert!(allowed(Out::Output(&query), None, None));
        assert!(allowed(Out::Feature(&good_new), new, None));
        assert!(allowed(Out::Feature(&good_old), old, None));
        // The query only before the layout is known, the colours only after it, each in
        // its own layout.
        assert!(!allowed(Out::Output(&query), new, None) && !allowed(Out::Output(&query), old, None));
        assert!(!allowed(Out::Feature(&good_new), None, None) && !allowed(Out::Feature(&good_new), old, None));
        assert!(!allowed(Out::Feature(&good_old), None, None) && !allowed(Out::Feature(&good_old), new, None));
        assert!(!allowed(Out::Output(&good_new), new, None) && !allowed(Out::Feature(&query), None, None));
        // The store byte, in both layouts.
        let mut store = good_new.clone();
        store[NEW_LEN - 1] = 0x01;
        assert!(!allowed(Out::Feature(&store), new, None));
        let mut store = good_old.clone();
        store[OLD_LEN - 1] = 0x01;
        assert!(!allowed(Out::Feature(&store), old, None));
        // Built-in effects: every mode but 01, in either block, in both layouts.
        for mode in (0..=255u8).filter(|&m| m != 0x01) {
            for at in [BLOCK_1, BLOCK_2] {
                let (mut n, mut o) = (good_new.clone(), good_old.clone());
                n[at] = mode;
                o[at] = mode;
                assert!(!allowed(Out::Feature(&n), new, None) && !allowed(Out::Feature(&o), old, None));
            }
        }
        // The other program's text query, and the 0x30 report in any length.
        let text = packet("01 35 38 30 30 31 34 30 0D", QUERY_LEN);
        assert!(!allowed(Out::Output(&text), None, None) && !allowed(Out::Feature(&text), new, None));
        for len in 1..=200 {
            let mut r = vec![0; len];
            r[0] = 0x30;
            for l in [None, new, old] {
                assert!(!allowed(Out::Feature(&r), l, None) && !allowed(Out::Output(&r), l, None));
            }
        }
        // A byte more or less.
        for (good, l) in [(&good_new, new), (&good_old, old), (&query, None)] {
            let longer = [&good[..], &[0]].concat();
            for r in [&good[..good.len() - 1], &longer[..]] {
                let out = if l.is_none() { Out::Output(r) } else { Out::Feature(r) };
                assert!(!allowed(out, l, None), "{} bytes", r.len());
            }
        }
        // Any one byte changed: only a colour of a used slot (not slot 0's alone, which
        // colour 1 repeats), or of the older layout's nine LEDs.
        for (good, l, free) in [
            (&good_new, new, ARRAY_2 + 3..ARRAY_2 + 27),
            (&good_old, old, OLD_COLOURS..OLD_LEN - 1),
        ] {
            for at in 0..good.len() {
                for b in (0..=255u8).filter(|&b| b != good[at]) {
                    let mut r = good.clone();
                    r[at] = b;
                    assert_eq!(allowed(Out::Feature(&r), l, None), free.contains(&at), "{l:?} byte {at} = {b:02X}");
                }
            }
        }
        for at in 2..QUERY_LEN {
            let mut r = query.clone();
            r[at] = 0x01;
            assert!(!allowed(Out::Output(&r), None, None), "byte {at}");
        }
        // Slot 0 with colour 1 together is a colour change.
        let mut r = good_new.clone();
        for at in [ARRAY_2, BLOCK_1 + 1, BLOCK_2 + 1] {
            r[at] = 0x12;
        }
        assert!(allowed(Out::Feature(&r), new, None));
        // Windows: a report longer than the collection's longest would go out cut.
        assert!(allowed(Out::Feature(&good_new), new, Some(NEW_LEN)));
        assert!(!allowed(Out::Feature(&good_new), new, Some(NEW_LEN - 1)));
        assert!(!allowed(Out::Feature(&good_old), old, Some(64)));
        // And the driver asks: refused before the monitor sees it.
        let (mock, mut d) = opened(Some("01 5A 00 22"));
        assert!(d.port.send(Out::Feature(&store)).is_err());
        assert!(d.port.send(Out::Output(&text)).is_err());
        assert!(mock.features().is_empty() && mock.writes().is_empty());
    }

    #[test]
    fn only_this_driver_takes_the_monitors_id_and_it_takes_no_other() {
        let [e] = SUPPORTED else { panic!() };
        assert_eq!((e.vid, e.pid, e.interface, e.usage_page, e.usage), (VID, Some(PID), Some(0), Some(1), Some(0)));
        assert!(e.experimental);
        // MSI's ids (1462, and 0DB0 for its newer boards, coolers and power supplies)
        // in every other driver's table: never this one, nor every product of the vendor.
        let mut others = 0;
        for d in crate::DRIVERS.iter().filter(|d| d.id != DRIVER) {
            for o in d.devices {
                assert!(!(o.vid == VID && o.pid.is_none_or(|p| p == PID)), "{} {}", d.id, o.name);
                if [VID, 0x0DB0].contains(&o.vid) {
                    others += 1;
                    // This driver takes none of theirs.
                    let i = crate::Interface::new(o.vid, o.pid.unwrap_or(0), 0, 0x0001, 0x0000, "x");
                    assert!(!e.matches_interface(&i), "{} {}", d.id, o.name);
                }
            }
        }
        assert!(others > 10, "{others}");
        // Detection's own matcher finds this driver's entry alone for the monitor.
        let monitor = crate::Interface::new(VID, PID, 0, 0x0001, 0x0000, "x");
        let takers: Vec<_> =
            crate::supported_devices().into_iter().filter(|o| o.matches_interface(&monitor)).map(|o| o.driver).collect();
        assert_eq!(takers, [DRIVER]);
        assert!(crate::claimed(VID, PID, &[]));
        // The boards' driver refuses it whatever matched it (a device rule too).
        let board = &crate::msi_mystic_light::SUPPORTED[0];
        let found = crate::msi_mystic_light::Found {
            vid: VID,
            pid: PID,
            usage_page: 0x0001,
            serial: None,
            id: "x",
        };
        let why = crate::msi_mystic_light::identify(&found, board).err().unwrap();
        assert!(why.contains("never opened"), "{why}");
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
        // A rule-built entry: the row's copy with the rule's ids, kept as detection
        // keeps it. Refused for those ids and for the row's, as is another maker's id:
        // nothing is opened, not even the query is sent.
        let rule: &'static SupportedDevice = Box::leak(Box::new(SupportedDevice {
            pid: Some(0x3FA5),
            ..SUPPORTED[0]
        }));
        let refused = Err(format!("{DRIVER}: opens each id only as itself"));
        assert_eq!(try_open(VID, 0x3FA5, rule), refused);
        assert_eq!(try_open(VID, PID, rule), refused);
        assert_eq!(try_open(0x1234, PID, &SUPPORTED[0]), refused);
        assert_eq!(opened.get(), 0);
        assert!(io.writes().is_empty() && io.features().is_empty());
        // The row itself opens and asks its layout (silent here: the older layout).
        assert_eq!(try_open(VID, PID, &SUPPORTED[0]), Ok(()));
        assert_eq!(opened.get(), 1);
        assert_eq!(io.writes(), [packet("01 B0", QUERY_LEN)]);
    }
}

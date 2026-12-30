//! The screens on two kinds of Thermaltake coolers: the RC Pro's of 3.9 inches
//! (`264A:232A`, 480×128) and the round one of 2.1 inches on the Toughliquid Ultra and
//! the Floe RC Ultra (`264A:2328`, 480×480). Live pictures only; nothing is stored on
//! them.
//!
//! **Experimental**, untested on real hardware. Built from sections 7.5 and 7.7 of
//! `docs/protocols/thermaltake.md` alone.
//!
//! - **One HID interface with report ids:** feature reports of 64 bytes, and output
//!   report 02 of 1024 bytes for the pictures.
//! - **Start:** two reads, and nothing is sent. The version (`0A`) has to be 1.0.5.4,
//!   the only firmware whose handling of the messages is known, and the size (`07`)
//!   the one above. Any other screen is closed and left alone.
//! - **A picture** is a JPEG in at most 60 packets, numbered from 0, the last one
//!   marked. One that is too large is made again in a lower quality.
//! - **Sign of life** (`03 15`) once a second while the picture stays the same. Five
//!   seconds after the last message the screen shows its own picture again, so giving
//!   it back takes no message.
//! - **Brightness** (`03 0C`) is the screen's own. It keeps it until its power is cut,
//!   so 100 goes out at the end if Candela set another.
//! - **After a failed write** the screen is closed, and opened and identified again 5 s
//!   later at the earliest. It is never reset.
//!
//! [`Link::send`] is the only write, and [`Model::allows`] stands in front of it: those
//! three messages are all that goes out. Other settings (`03` with anything else) and
//! what `02` without `09` sends (firmware, stored pictures) rewrite the flash or worse.
//!
//! The temperature in report `0F` isn't read: that it is the water's isn't sure
//! (section 14 of the description).

use super::{DRIVER, HOLDERS, listed};
use crate::clock::{Clock, SystemClock};
use crate::device::{LcdDevice, LcdShape};
use crate::drivers::SupportedLcd;
use crate::drivers::picture_screen::{
    PictureLink, PictureScreen, Traits, hold_off, wait_before_opening,
};
use crate::drivers::thermalright_screens::{Painter, Panel, Pixels};
use crate::transport::hid::{find_again, open_error, physical_key, stable_id};
use candela_core::{DeviceError, DeviceResult};
use candela_drivers::hid_lamparray::descriptor::{self, Kind};
use candela_drivers::hid_util::{self, HidIo};
use hidapi::{DeviceInfo, HidApi};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A packet of a picture and a feature report, each with its report id.
const PACKET: usize = 1024;
const FEATURE: usize = 64;
/// In front of the JPEG bytes in a packet.
const HEAD: usize = 8;
const PIECE: usize = PACKET - HEAD;
/// The screen has room for 64 waiting packets.
const PACKETS_MAX: usize = 60;

const PICTURE: [u8; 3] = [0x02, 0x09, 0x00];
const BRIGHTNESS: [u8; 2] = [0x03, 0x0C];
const SIGN_OF_LIFE: [u8; 2] = [0x03, 0x15];

/// The reports that are asked for: a closed list. Reading them changes nothing.
const VERSION: u8 = 0x0A;
const SIZE: u8 = 0x07;

const KNOWN_VERSION: &str = "1.0.5.4";

const LIFE_EVERY: Duration = Duration::from_secs(1);
/// From a failed write, or the last opening, to the next opening.
const REOPEN_GAP: Duration = Duration::from_secs(5);

/// One kind of cooler screen.
pub struct Model {
    pid: u16,
    panel: Panel,
    shape: LcdShape,
    /// What follows the percentage in its brightness message, before the zeros.
    after_percent: &'static [u8],
    /// Its manufacturer, product and HID usage. The round screen's aren't described
    /// (section 14): its reports, version and size have to do.
    listing: Option<(&'static str, &'static str, (u16, u16))>,
    notes: &'static [&'static str],
}

const JPEG: Pixels = Pixels::Jpeg {
    limit: PACKETS_MAX * PIECE,
};
const QUIT_FIRST: &str = "Quit Thermaltake's TT RGB PLUS first: it uses the same screen.";

const RC_PRO: Model = Model {
    pid: 0x232A,
    panel: Panel::new("", (480, 128), JPEG, 0),
    shape: LcdShape::Rectangle,
    after_percent: &[],
    listing: Some(("Thermaltake", "RC Pro", (0x000C, 0x0001))),
    notes: &[QUIT_FIRST],
};

const ROUND: Model = Model {
    pid: 0x2328,
    panel: Panel::new("", (480, 480), JPEG, 0),
    shape: LcdShape::Round,
    after_percent: &[0, 0, 0, 0, 0xE0, 0x01, 0xE0, 0x01, 0x04, 0x05],
    listing: None,
    notes: &[
        QUIT_FIRST,
        "If the picture is upside down, set Rotation to 180.",
    ],
};

/// A feature report: `start`, then zeros.
fn feature(start: &[u8]) -> [u8; FEATURE] {
    let mut report = [0; FEATURE];
    report[..start.len()].copy_from_slice(start);
    report
}

/// A JPEG as the packets that carry it.
fn packets(jpeg: &[u8]) -> Vec<[u8; PACKET]> {
    let pieces = jpeg.chunks(PIECE);
    let total = pieces.len();
    pieces
        .enumerate()
        .map(|(number, piece)| {
            let mut p = [0; PACKET];
            p[..3].copy_from_slice(&PICTURE);
            p[3] = u8::from(number + 1 == total);
            p[4..6].copy_from_slice(&(piece.len() as u16).to_le_bytes());
            p[6..HEAD].copy_from_slice(&(number as u16).to_le_bytes());
            p[HEAD..HEAD + piece.len()].copy_from_slice(piece);
            p
        })
        .collect()
}

/// Whether `report` is a packet as [`packets`] makes them.
fn is_packet(report: &[u8]) -> bool {
    let Some((head, data)) = report.split_first_chunk::<HEAD>() else {
        return false;
    };
    let last = head[3] == 1;
    let len = usize::from(u16::from_le_bytes([head[4], head[5]]));
    let number = usize::from(u16::from_le_bytes([head[6], head[7]]));
    report.len() == PACKET
        && head[..3] == PICTURE
        && head[3] <= 1
        && (len == PIECE || last && (1..PIECE).contains(&len))
        && number < PACKETS_MAX
        && data[len..].iter().all(|b| *b == 0)
}

impl Model {
    pub fn of(pid: u16) -> Option<&'static Model> {
        [&RC_PRO, &ROUND].into_iter().find(|m| m.pid == pid)
    }

    fn brightness(&self, percent: u8) -> [u8; FEATURE] {
        feature(&[&BRIGHTNESS[..], &[percent], self.after_percent].concat())
    }

    /// The allow-list, on the bytes as they go out: packets of a picture, the sign of
    /// life, and this screen's brightness.
    fn allows(&self, report: &[u8]) -> bool {
        let brightness = |percent: u8| percent <= 100 && report == self.brightness(percent);
        is_packet(report)
            || report == feature(&SIGN_OF_LIFE)
            || report.get(2).is_some_and(|b| brightness(*b))
    }

    /// Whether an interface with the screen's USB ids is listed as the screen's.
    fn is_listed_as(&self, maker: Option<&str>, product: Option<&str>, usage: (u16, u16)) -> bool {
        let found = (
            maker.unwrap_or("").trim(),
            product.unwrap_or("").trim(),
            usage,
        );
        self.listing.is_none_or(|l| l == found)
    }

    fn traits(&self) -> Traits {
        Traits {
            max_fps: 10.0,
            default_fps: 2.0,
            // The sign of life keeps a picture, but doesn't bring it back should the
            // screen have gone over to its own.
            repeat: Duration::from_secs(30),
            tick: LIFE_EVERY,
            has_device_mode: true,
            can_turn_off: false,
            stops_readings: false,
            notes: self.notes,
        }
    }
}

type Opener = Box<dyn FnMut() -> DeviceResult<Box<dyn HidIo>> + Send>;

/// The way to one screen.
struct Link {
    /// The screen's id, for [`wait_before_opening`].
    id: String,
    model: &'static Model,
    opener: Opener,
    clock: Arc<dyn Clock>,
    hid: Option<Box<dyn HidIo>>,
    /// When the last picture or setting went out.
    sent_at: Option<Instant>,
    /// Candela set another brightness than 100.
    dimmed: bool,
}

impl Link {
    fn new(id: String, model: &'static Model, opener: Opener, clock: Arc<dyn Clock>) -> Self {
        Self {
            id,
            model,
            opener,
            clock,
            hid: None,
            sent_at: None,
            dimmed: false,
        }
    }

    /// The only write.
    fn send(&mut self, report: &[u8]) -> DeviceResult<()> {
        if !self.model.allows(report) {
            let start = &report[..report.len().min(HEAD)];
            return Err(DeviceError::Protocol(format!(
                "refusing to send {start:02x?}"
            )));
        }
        let hid = self.hid.as_mut().ok_or(DeviceError::Disconnected)?;
        let sent = if report[0] == PICTURE[0] {
            // Its count says nothing: on Windows it is 0 for a write that ended at once.
            hid.write(report).map(|_| ())
        } else {
            hid.send_feature_report(report)
        };
        if let Err(e) = sent {
            tracing::warn!("a write to the cooler's screen failed ({e})");
            self.hid = None;
            hold_off(&self.id, self.clock.as_ref());
            return Err(DeviceError::Disconnected);
        }
        self.sent_at = Some(self.clock.now());
        Ok(())
    }

    /// The only read: feature report `id`.
    fn ask(&mut self, id: u8) -> DeviceResult<[u8; FEATURE]> {
        if ![VERSION, SIZE].contains(&id) {
            return Err(DeviceError::Protocol(format!("refusing to read {id:02x}")));
        }
        let hid = self.hid.as_mut().ok_or(DeviceError::Disconnected)?;
        let mut answer = feature(&[id]);
        hid.get_feature_report(&mut answer)?;
        if answer[0] != id {
            return Err(DeviceError::Protocol(format!(
                "report {:02x} came for {id:02x}",
                answer[0]
            )));
        }
        Ok(answer)
    }

    /// Whether it is a screen whose handling of the messages is known.
    fn identify(&mut self) -> DeviceResult<()> {
        let answer = self.ask(VERSION)?;
        let version = answer[6..].split(|b| *b == 0).next().unwrap_or_default();
        if version != KNOWN_VERSION.as_bytes() {
            return Err(DeviceError::Unsupported(format!(
                "firmware {:?}; Candela knows only {KNOWN_VERSION}",
                String::from_utf8_lossy(version)
            )));
        }
        let answer = self.ask(SIZE)?;
        let at = |i: usize| u32::from(u16::from_le_bytes([answer[i], answer[i + 1]]));
        let (size, wanted) = (
            (at(7), at(9)),
            (self.model.panel.width, self.model.panel.height),
        );
        if size != wanted {
            return Err(DeviceError::Unsupported(format!(
                "a screen of {}×{} instead of {}×{}",
                size.0, size.1, wanted.0, wanted.1
            )));
        }
        Ok(())
    }
}

impl PictureLink for Link {
    fn open(&mut self) -> DeviceResult<()> {
        (self.hid, self.sent_at) = (None, None);
        wait_before_opening(&self.id, REOPEN_GAP, self.clock.as_ref());
        self.hid = Some((self.opener)()?);
        self.identify().inspect_err(|_| self.hid = None)
    }

    fn show(&mut self, payload: &[u8]) -> DeviceResult<()> {
        self.model
            .panel
            .check_payload(payload)
            .map_err(DeviceError::Protocol)?;
        for packet in packets(payload) {
            self.send(&packet)?;
        }
        Ok(())
    }

    fn backlight(&mut self, percent: u8) -> DeviceResult<bool> {
        let percent = percent.min(100);
        self.send(&self.model.brightness(percent))?;
        self.dimmed = percent < 100;
        Ok(true)
    }

    fn sign_of_life(&mut self) -> DeviceResult<()> {
        let now = self.clock.now();
        let due = |t: Instant| now.saturating_duration_since(t) >= LIFE_EVERY;
        if self.sent_at.is_some_and(due) {
            self.send(&feature(&SIGN_OF_LIFE))?;
        }
        Ok(())
    }

    fn firmware(&self) -> Option<String> {
        self.hid.is_some().then(|| KNOWN_VERSION.into())
    }

    fn close(&mut self) {
        if self.dimmed && self.hid.is_some() {
            // A failure is in the log by then, and nothing more can be done.
            let _ = self.send(&self.model.brightness(100));
        }
        (self.hid, self.dimmed) = (None, false);
    }
}

/// Whether a report descriptor has the described reports. No longer one may be there:
/// Windows sends every report in the length of the longest.
fn has_known_reports(desc: &[u8]) -> bool {
    let fields = descriptor::parse(desc).unwrap_or_default();
    let longest = |kind: Kind, id: Option<u8>| {
        let of = fields
            .iter()
            .filter(|f| f.kind == kind && id.is_none_or(|id| f.report == id));
        of.map(|f| 1 + f.end().div_ceil(8) as usize).max()
    };
    longest(Kind::Feature, None) == Some(FEATURE)
        && longest(Kind::Output, None) == Some(PACKET)
        && longest(Kind::Output, Some(PICTURE[0])) == Some(PACKET)
}

/// Opens the interface of `unit` that is the screen's, by its listing and its reports.
/// Only report descriptors are read.
fn open_interface(api: &HidApi, unit: &str, model: &Model) -> DeviceResult<Box<dyn HidIo>> {
    let is_the_screen = |d: &&DeviceInfo| {
        let usage = (d.usage_page(), d.usage());
        physical_key(d) == unit
            && model.is_listed_as(d.manufacturer_string(), d.product_string(), usage)
    };
    let mut why = DeviceError::Unsupported("not the HID interface Candela knows".into());
    for info in api.device_list().filter(is_the_screen) {
        match hid_util::open_device(api, info) {
            Ok(hid) => {
                let mut desc = vec![0; 4096];
                let read = hid.get_report_descriptor(&mut desc);
                if read.is_ok_and(|n| has_known_reports(&desc[..n])) {
                    return Ok(Box::new(hid));
                }
            }
            Err(e) => why = open_error(e, HOLDERS),
        }
    }
    Err(why)
}

/// Lists a matched screen; it is opened when it is started.
pub fn open(
    info: &DeviceInfo,
    entry: &'static SupportedLcd,
    model: &'static Model,
) -> Box<dyn LcdDevice> {
    let id = stable_id(DRIVER, info);
    let wanted = id.clone();
    let opener = move || {
        let (api, found) = find_again(|d| entry.matches_hid(d) && stable_id(DRIVER, d) == wanted)?;
        open_interface(&api, &physical_key(&found), model)
    };
    let clock = Arc::new(SystemClock);
    let link = Link::new(id, model, Box::new(opener), clock.clone());
    Box::new(PictureScreen::new(
        listed(info, entry, model.shape),
        link,
        Painter::new(model.panel),
        model.traits(),
        clock,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::LcdMode;
    use crate::drivers::picture_screen::{padded, test_info};
    use crate::encode::jpeg_info;
    use crate::frame::Frame;
    use crate::transport::mock::MockBus;
    use candela_drivers::hid_util::MockIo;
    use serde_json::json;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};

    const MODELS: [&Model; 2] = [&RC_PRO, &ROUND];

    // The answers of section 13; the round screen's size after section 7.5.
    const GOOD_VERSION: &str = "0A 0C 00 00 00 00 31 2E 30 2E 35 2E 34";
    const WIDE_SIZE: &str = "07 00 00 00 00 00 00 E0 01 80 00 04 05";
    const ROUND_SIZE: &str = "07 00 00 00 00 00 00 E0 01 E0 01 04 05";

    fn good_size(model: &Model) -> &'static str {
        if model.pid == RC_PRO.pid {
            WIDE_SIZE
        } else {
            ROUND_SIZE
        }
    }

    /// Section 13's brightness messages with another percentage, in hex.
    fn brightness(model: &Model, percent: &str) -> Vec<u8> {
        let size = if model.pid == RC_PRO.pid {
            ""
        } else {
            "00 00 00 00 E0 01 E0 01 04 05"
        };
        padded(&format!("03 0C {percent} {size}"), 64)
    }

    fn life() -> Vec<u8> {
        padded("03 15", 64)
    }

    /// The drivers' mock, plus which reports were asked for, and writes that fail.
    #[derive(Clone, Default)]
    struct Screen {
        io: MockIo,
        asked: Arc<Mutex<Vec<u8>>>,
        broken: Arc<AtomicBool>,
    }

    impl Screen {
        fn taken(&self) -> DeviceResult<()> {
            match self.broken.load(Ordering::SeqCst) {
                true => Err(DeviceError::Timeout),
                false => Ok(()),
            }
        }
    }

    impl HidIo for Screen {
        fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
            self.io.write(data)?;
            // As Windows counts a write that ended at once.
            self.taken().map(|()| 0)
        }
        fn read_timeout(&mut self, _: &mut [u8], _: i32) -> DeviceResult<usize> {
            panic!("the screen says nothing by itself");
        }
        fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
            self.io.send_feature_report(data)?;
            self.taken()
        }
        fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
            assert_eq!(buf.len(), 64);
            self.asked.lock().unwrap().push(buf[0]);
            self.io.get_feature_report(buf)
        }
    }

    struct Rig {
        model: &'static Model,
        screen: Screen,
        bus: MockBus,
        id: String,
    }

    impl Rig {
        fn new(model: &'static Model) -> Self {
            Self {
                model,
                screen: Screen::default(),
                bus: MockBus::new(),
                id: test_info(DRIVER).id,
            }
        }

        /// A new driver for the screen, as after each rescan.
        fn lcd(&self) -> PictureScreen<Link> {
            let screen = self.screen.clone();
            let opener = move || Ok(Box::new(screen.clone()) as Box<dyn HidIo>);
            let clock = self.bus.clock();
            let link = Link::new(self.id.clone(), self.model, Box::new(opener), clock.clone());
            let painter = Painter::new(self.model.panel);
            let info = test_info(DRIVER);
            PictureScreen::new(info, link, painter, self.model.traits(), clock)
        }

        /// The answers for the next opening.
        fn answers(&self, version: &[u8], size: &[u8]) {
            self.screen.io.push_feature_reply(version);
            self.screen.io.push_feature_reply(size);
        }

        fn started(&self) -> PictureScreen<Link> {
            let mut d = self.lcd();
            self.start(&mut d);
            d
        }

        fn start(&self, d: &mut PictureScreen<Link>) {
            let size = padded(good_size(self.model), 64);
            self.answers(&padded(GOOD_VERSION, 64), &size);
            d.start().unwrap();
        }

        fn frame(&self) -> Frame {
            let panel = &self.model.panel;
            Frame::solid(panel.width, panel.height, [200, 40, 90])
        }

        /// Black and white at random: about the largest JPEG of its size.
        fn noise(&self) -> Frame {
            let (w, h) = (self.model.panel.width, self.model.panel.height);
            let mut n = 0x1234_5678u32;
            let mut next = || {
                n ^= n << 13;
                n ^= n >> 17;
                n ^= n << 5;
                [0, 255][n as usize & 1]
            };
            let pixels = (0..w * h).flat_map(|_| {
                let v = next();
                [v, v, v, 255]
            });
            Frame::from_rgba(w, h, pixels.collect()).unwrap()
        }

        fn asked(&self) -> Vec<u8> {
            std::mem::take(&mut *self.screen.asked.lock().unwrap())
        }

        /// What went out since last time, in order: `true` for feature reports.
        fn sent(&self) -> Vec<(bool, Vec<u8>)> {
            let sent = self.screen.io.sequence();
            self.screen.io.clear();
            sent
        }

        fn pass(&self, d: Duration) {
            self.bus.clock().sleep(d);
        }

        fn break_writes(&self, broken: bool) {
            self.screen.broken.store(broken, Ordering::SeqCst);
        }
    }

    /// The JPEG that `sent` carries: whole, in order, and nothing else.
    fn picture(sent: &[(bool, Vec<u8>)]) -> Vec<u8> {
        let mut jpeg = Vec::new();
        for (i, (is_feature, p)) in sent.iter().enumerate() {
            let is_last = i + 1 == sent.len();
            assert!(!is_feature && p.len() == 1024);
            assert_eq!(p[..4], [0x02, 0x09, 0x00, u8::from(is_last)]);
            assert_eq!(p[6..8], [i as u8, 0]);
            let len = usize::from(p[4]) + 256 * usize::from(p[5]);
            assert!(len == 1016 || is_last && len < 1016);
            jpeg.extend(&p[8..8 + len]);
            assert!(p[8 + len..].iter().all(|b| *b == 0));
        }
        jpeg
    }

    #[test]
    fn the_messages_match_the_golden_packets() {
        let rig = Rig::new(&ROUND);
        rig.started().set_brightness(80).unwrap();
        let golden = padded("03 0C 50 00 00 00 00 E0 01 E0 01 04 05", 64);
        assert_eq!(rig.sent(), [(true, golden)]);

        let rig = Rig::new(&RC_PRO);
        let mut d = rig.started();
        d.set_brightness(50).unwrap();
        assert_eq!(rig.sent(), [(true, padded("03 0C 32", 64))]);
        d.set_mode(&LcdMode::Live).unwrap();
        rig.pass(Duration::from_secs(1));
        d.keepalive().unwrap();
        assert_eq!(rig.sent(), [(true, padded("03 15", 64))]);

        for p in packets(&[0x11; 1500]) {
            d.link().send(&p).unwrap();
        }
        let mut first = padded("02 09 00 00 F8 03 00 00", 8);
        first.resize(1024, 0x11);
        let mut second = padded("02 09 00 01 E4 01 01 00", 8);
        second.resize(8 + 484, 0x11);
        second.resize(1024, 0);
        assert_eq!(rig.sent(), [(false, first), (false, second)]);
    }

    #[test]
    fn a_start_only_reads_the_version_and_the_size() {
        for model in MODELS {
            let rig = Rig::new(model);
            let mut d = rig.started();
            assert_eq!(rig.asked(), [0x0A, 0x07]);
            assert_eq!(d.info().firmware.as_deref(), Some("1.0.5.4"));
            let size = (d.info().width, d.info().height);
            assert_eq!(size, (model.panel.width, model.panel.height));
            // No mode chosen yet, and none left at the end.
            rig.pass(Duration::from_secs(9));
            d.keepalive().unwrap();
            d.stop().unwrap();
            assert!(rig.sent().is_empty() && rig.asked().is_empty());
        }
    }

    #[test]
    fn a_screen_with_another_version_or_size_gets_nothing() {
        let version = |text: &[u8]| {
            let mut v = padded("0A 0C 00 00 00 00", 6);
            v.extend(text);
            v.resize(64, 0);
            v
        };
        let good = version(b"1.0.5.4");
        assert_eq!(good, padded(GOOD_VERSION, 64));
        let size = |text: &str| padded(text, 64);
        for model in MODELS {
            let own = size(good_size(model));
            let other = MODELS.iter().find(|m| m.pid != model.pid).unwrap();
            let mut unknown = vec![
                (good.clone(), size(good_size(other))),
                (good.clone(), size("07 00 00 00 00 00 00 80 00 E0 01 04 05")),
                (good.clone(), size("07 00 00 00 00 00 00 E0 01 40 01 04 05")),
                (good.clone(), size("07")),
                // An answer to another question.
                (good.clone(), size("0F 00 00 00 00 00 00 E0 01 E0 01 04 05")),
                (size("07 0C 00 00 00 00 31 2E 30 2E 35 2E 34"), own.clone()),
            ];
            let texts: [&[u8]; 9] = [
                b"1.0.5.3",
                b"1.0.5.5",
                b"1.0.5.40",
                b"1.0.5.4 ",
                b" 1.0.5.4",
                b"1.0.5",
                b"1.0.5.4b",
                b"\xFF\xFF",
                b"",
            ];
            unknown.extend(texts.map(|t| (version(t), own.clone())));
            for (v, s) in unknown {
                let rig = Rig::new(model);
                rig.answers(&v, &s);
                assert_left_alone(&rig);
            }
            // One that doesn't answer, at all or the second time.
            let rig = Rig::new(model);
            assert_left_alone(&rig);
            rig.screen.io.push_feature_reply(good.clone());
            assert_left_alone(&rig);
        }
        let rig = Rig::new(&RC_PRO);
        rig.answers(&version(b"1.0.6.0"), &size(WIDE_SIZE));
        assert_eq!(
            rig.lcd().start().unwrap_err().to_string(),
            "not supported: firmware \"1.0.6.0\"; Candela knows only 1.0.5.4"
        );
        let rig = Rig::new(&RC_PRO);
        rig.answers(&good, &size(ROUND_SIZE));
        assert_eq!(
            rig.lcd().start().unwrap_err().to_string(),
            "not supported: a screen of 480×480 instead of 480×128"
        );
    }

    /// Whatever is tried with a screen that didn't start, nothing goes out.
    fn assert_left_alone(rig: &Rig) {
        let mut d = rig.lcd();
        assert!(d.start().is_err());
        assert!(d.link().hid.is_none(), "closed again");
        assert!(d.show_frame(&rig.frame()).is_err());
        assert!(d.set_brightness(50).is_err());
        d.keepalive().unwrap();
        d.stop().unwrap();
        assert!(rig.sent().is_empty());
    }

    #[test]
    fn every_picture_fits_in_sixty_packets() {
        for model in MODELS {
            let rig = Rig::new(model);
            let mut d = rig.started();
            for frame in [rig.frame(), rig.noise()] {
                d.show_frame(&frame).unwrap();
                let sent = rig.sent();
                assert!((1..=60).contains(&sent.len()), "{} packets", sent.len());
                let jpeg = picture(&sent);
                assert_eq!(jpeg[..2], [0xFF, 0xD8]);
                let info = jpeg_info(&jpeg).unwrap();
                let size = (u32::from(info.width), u32::from(info.height));
                assert_eq!(size, (model.panel.width, model.panel.height));
                assert!(info.baseline);
            }
            // The largest that may go out, and one byte more.
            let most = packets(&[0x11; 60_960]);
            assert_eq!(most.len(), 60);
            assert!(most.iter().all(|p| model.allows(p)));
            assert_eq!(
                most[59][3], 1,
                "the last packet is marked though it is full"
            );
            let more = packets(&[0x11; 60_961]);
            assert!(!model.allows(&more[60]));
            let own = d.painter().payload(&rig.frame()).unwrap();
            let large = [&own[..], &vec![0; 60_961 - own.len()]].concat();
            let other = MODELS.iter().find(|m| m.pid != model.pid).unwrap();
            let not_its_size = Rig::new(other);
            let foreign = not_its_size.lcd().painter().payload(&not_its_size.frame());
            for bad in [large, foreign.unwrap(), vec![], vec![0x11; 1500]] {
                assert!(d.link().show(&bad).is_err());
            }
            assert!(rig.sent().is_empty(), "not even the first packets");
        }
    }

    #[test]
    fn the_picture_can_be_turned_by_180_degrees() {
        let rig = Rig::new(&ROUND);
        let mut d = rig.started();
        // Its upper half is red.
        let half = 480 * 240;
        let red = [255, 0, 0, 255].repeat(half);
        let rgba = [red, [0, 0, 0, 255].repeat(half)].concat();
        let frame = Frame::from_rgba(480, 480, rgba).unwrap();
        d.show_frame(&frame.rotated(180)).unwrap();
        let turned = rig.sent();
        d.show_frame(&frame).unwrap();
        assert_ne!(rig.sent(), turned);
        // The one it shows goes out again, turned.
        d.set_option("rotation", &json!("180")).unwrap();
        assert_eq!(rig.sent(), turned);
        d.show_frame(&frame).unwrap();
        assert_eq!(rig.sent(), turned);
        assert_eq!((d.info().width, d.info().height), (480, 480));
    }

    #[test]
    fn brightness_goes_back_to_100_at_the_end_if_candela_changed_it() {
        for model in MODELS {
            let rig = Rig::new(model);
            let mut d = rig.started();
            d.show_frame(&rig.frame()).unwrap();
            let bright = rig.sent();
            d.stop().unwrap();
            assert!(rig.sent().is_empty(), "never set");

            rig.start(&mut d);
            d.set_brightness(50).unwrap();
            d.set_brightness(0).unwrap();
            let set = [
                (true, brightness(model, "32")),
                (true, brightness(model, "00")),
            ];
            assert_eq!(rig.sent(), set);
            // The picture itself stays as bright as it was.
            d.show_frame(&rig.frame()).unwrap();
            assert_eq!(rig.sent(), bright);
            // The screen keeps it in its own mode and over a sleep of the PC.
            d.set_mode(&LcdMode::Device).unwrap();
            rig.start(&mut d);
            assert!(rig.sent().is_empty());
            d.stop().unwrap();
            assert_eq!(rig.sent(), [(true, brightness(model, "64"))]);
            d.stop().unwrap();
            assert!(rig.sent().is_empty(), "closed");

            // Back at 100 already; more counts as 100.
            rig.start(&mut d);
            d.set_brightness(50).unwrap();
            d.set_brightness(200).unwrap();
            let set = [
                (true, brightness(model, "32")),
                (true, brightness(model, "64")),
            ];
            assert_eq!(rig.sent(), set);
            d.stop().unwrap();
            assert!(rig.sent().is_empty());
        }
    }

    #[test]
    fn a_still_picture_is_kept_by_a_sign_of_life_once_a_second() {
        let rig = Rig::new(&RC_PRO);
        let mut d = rig.started();
        // The service looks after it twice a second.
        let half = Duration::from_millis(500);
        d.set_mode(&LcdMode::Live).unwrap();
        d.keepalive().unwrap();
        assert!(rig.sent().is_empty(), "no picture to keep yet");
        d.show_frame(&rig.frame()).unwrap();
        let shown = rig.sent();
        for _ in 0..58 {
            rig.pass(half);
            d.keepalive().unwrap();
        }
        assert_eq!(rig.sent(), vec![(true, life()); 29]);
        // Every 30 s the picture itself.
        rig.pass(2 * half);
        d.keepalive().unwrap();
        let mut both = vec![(true, life())];
        both.extend(shown);
        assert_eq!(rig.sent(), both);
        // One that changes needs none.
        for _ in 0..20 {
            d.show_frame(&rig.frame()).unwrap();
            rig.pass(half);
            d.keepalive().unwrap();
        }
        assert!(rig.sent().iter().all(|(is_feature, _)| !is_feature));
    }

    #[test]
    fn it_gets_ten_pictures_a_second_at_most() {
        let rig = Rig::new(&ROUND);
        let mut d = rig.started();
        let live = d.capabilities().live.unwrap();
        assert_eq!((live.default_fps, live.max_fps), (2.0, 10.0));
        let before = rig.bus.elapsed();
        for _ in 0..11 {
            d.show_frame(&rig.frame()).unwrap();
        }
        let took = rig.bus.elapsed() - before;
        assert!(took >= Duration::from_millis(999), "{took:?}");
    }

    #[test]
    fn its_own_picture_comes_back_without_a_message() {
        let rig = Rig::new(&ROUND);
        let mut d = rig.started();
        assert!(d.capabilities().has_device_mode && !d.capabilities().can_turn_off);
        assert!(d.set_mode(&LcdMode::Off).is_err());
        d.show_frame(&rig.frame()).unwrap();
        let shown = rig.sent();
        d.set_mode(&LcdMode::Device).unwrap();
        for _ in 0..60 {
            rig.pass(Duration::from_secs(1));
            d.keepalive().unwrap();
        }
        assert!(rig.sent().is_empty(), "any message would keep the picture");
        // The next picture brings Candela's back by itself.
        d.show_frame(&rig.frame()).unwrap();
        assert_eq!(rig.sent(), shown);
    }

    #[test]
    fn after_a_failed_write_it_is_closed_and_identified_again_five_seconds_later() {
        type Step = fn(&mut PictureScreen<Link>, &Rig) -> DeviceResult<()>;
        let steps: [Step; 3] = [
            |d, rig| d.show_frame(&rig.frame()),
            |d, _| d.set_brightness(30),
            |d, _| d.keepalive(),
        ];
        for step in steps {
            let rig = Rig::new(&ROUND);
            let mut d = rig.started();
            d.set_brightness(50).unwrap();
            d.show_frame(&rig.frame()).unwrap();
            rig.pass(Duration::from_secs(20));
            rig.sent();
            rig.asked();
            rig.break_writes(true);
            assert!(matches!(step(&mut d, &rig), Err(DeviceError::Disconnected)));
            let failed = rig.bus.elapsed();
            assert_eq!(rig.sent().len(), 1, "nothing after the one that failed");
            assert!(d.link().hid.is_none());
            // Mended or not: nothing goes out before it was identified again.
            rig.break_writes(false);
            assert!(d.show_frame(&rig.frame()).is_err());
            d.stop().unwrap();
            assert!(rig.sent().is_empty());
            rig.pass(Duration::from_secs(1));
            let mut d = rig.started();
            assert_eq!(rig.bus.elapsed() - failed, Duration::from_secs(5));
            assert_eq!(rig.asked(), [0x0A, 0x07]);
            d.show_frame(&rig.frame()).unwrap();
        }
    }

    #[test]
    fn nothing_but_the_three_messages_can_go_out() {
        for model in MODELS {
            let rig = Rig::new(model);
            let mut d = rig.started();
            rig.asked();
            let link = d.link();
            let mut refused = |report: &[u8]| {
                let start = &report[..report.len().min(8)];
                let answer = link.send(report);
                assert!(
                    matches!(answer, Err(DeviceError::Protocol(_))),
                    "{start:02x?}"
                );
            };
            let packet = |i: usize| packets(&[0x11; 1500])[i].to_vec();
            for n in 0..=255u8 {
                // Section 11: every setting but the two, bare or with an argument...
                for argument in ["", "01", "32", "64 00 00 00 00 E0 01 E0 01 04 05"] {
                    if n != 0x0C && n != 0x15 {
                        refused(&padded(&format!("03 {n:02x} {argument}"), 64));
                    }
                    // ...every other feature report...
                    if n != 0x03 {
                        refused(&padded(&format!("{n:02x} 0C {argument}"), 64));
                        refused(&padded(&format!("{n:02x} 15 {argument}"), 64));
                    }
                }
                // ...and report 02 for anything but live pictures, or another report.
                for i in [0, 1] {
                    let mut p = packet(i);
                    p[1] = n;
                    if n != 0x09 {
                        refused(&p);
                    }
                    p[..2].copy_from_slice(&[n, 0x09]);
                    if n != 0x02 {
                        refused(&p);
                    }
                }
                if n > 100 {
                    refused(&brightness(model, &format!("{n:02x}")));
                }
            }
            // What section 7.7 says of another program's start.
            for len in [6, 64, 1024] {
                refused(&padded("FF FF EA FF FF FF", len));
            }
            refused(&[]);
            // The brightness message of the other screen.
            let other = MODELS.iter().find(|m| m.pid != model.pid).unwrap();
            refused(&brightness(other, "32"));
            // Allowed ones with a byte changed (but the picture's own), cut or longer.
            let zeros = 8 + 484..1024;
            for (good, places) in [
                (life(), (0..64).collect::<Vec<_>>()),
                (brightness(model, "32"), (0..64).collect()),
                (packet(0), (0..8).collect()),
                (packet(1), (0..8).chain(zeros).collect()),
            ] {
                assert!(model.allows(&good));
                for i in places {
                    let mut bad = good.clone();
                    bad[i] ^= 0x80;
                    refused(&bad);
                }
                refused(&good[..good.len() - 1]);
                refused(&[&good[..], &[0]].concat());
            }
            // A short packet that isn't the last, an empty one, and the 61st.
            for head in [
                "02 09 00 00 E4 01 01 00",
                "02 09 00 01 00 00 01 00",
                "02 09 00 01 E4 01 3C 00",
            ] {
                refused(&padded(head, 1024));
            }
            for id in 0..=255u8 {
                let is_known = id == 0x0A || id == 0x07;
                assert!(is_known || matches!(d.link().ask(id), Err(DeviceError::Protocol(_))));
            }
            assert!(rig.sent().is_empty() && rig.asked().is_empty());
        }
    }

    #[test]
    fn a_whole_session_sends_only_the_three_messages() {
        for model in MODELS {
            let rig = Rig::new(model);
            let mut d = rig.started();
            d.set_brightness(70).unwrap();
            d.show_frame(&rig.noise()).unwrap();
            d.set_option("rotation", &json!("180")).unwrap();
            for _ in 0..40 {
                rig.pass(Duration::from_secs(1));
                d.keepalive().unwrap();
            }
            d.set_mode(&LcdMode::Device).unwrap();
            d.show_frame(&rig.frame()).unwrap();
            rig.start(&mut d);
            d.show_frame(&rig.frame()).unwrap();
            d.stop().unwrap();
            let sent = rig.sent();
            assert_eq!(sent.last(), Some(&(true, brightness(model, "64"))));
            for (is_feature, report) in sent {
                if is_feature {
                    let known = [life(), brightness(model, "46"), brightness(model, "64")];
                    assert!(known.contains(&report), "{report:02x?}");
                } else {
                    assert_eq!(
                        (report.len(), &report[..3]),
                        (1024, &[0x02, 0x09, 0x00][..])
                    );
                }
            }
            assert_eq!(rig.asked(), [0x0A, 0x07, 0x0A, 0x07]);
        }
    }

    #[test]
    fn only_an_interface_with_the_described_reports_is_taken() {
        // Reports as (id, feature report?, bytes after the id).
        let has = |reports: &[(u8, bool, u16)]| {
            let mut d = vec![0x05, 0x0C, 0x09, 0x01, 0xA1, 0x01];
            d.extend([0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08]);
            for (id, is_feature, len) in reports {
                let [lo, hi] = len.to_le_bytes();
                let kind = if *is_feature { 0xB1 } else { 0x91 };
                d.extend([0x85, *id, 0x96, lo, hi, 0x09, 0x02, kind, 0x02]);
            }
            d.push(0xC0);
            has_known_reports(&d)
        };
        let pictures = (0x02, false, 1023);
        let settings = (0x03, true, 63);
        assert!(has(&[pictures, settings]));
        assert!(has(&[
            settings,
            (0x07, true, 63),
            (0x0A, true, 63),
            pictures
        ]));
        assert!(!has(&[pictures]));
        assert!(!has(&[settings]));
        assert!(!has(&[(0x02, false, 1024), settings]));
        assert!(!has(&[(0x02, false, 63), settings]));
        assert!(!has(&[pictures, (0x03, true, 64)]));
        assert!(!has(&[pictures, (0x03, true, 31)]));
        // The size under another report, or a longer one beside them.
        assert!(!has(&[(0x05, false, 1023), settings]));
        assert!(!has(&[pictures, settings, (0x05, false, 2047)]));
        assert!(!has(&[pictures, settings, (0x08, true, 255)]));
        assert!(!has_known_reports(&[]) && !has_known_reports(&[0x96, 0x40]));
    }

    #[test]
    fn the_rc_pro_is_told_by_its_names_and_usage() {
        let known = (0x000C, 0x0001);
        let is = |maker, product, usage| RC_PRO.is_listed_as(Some(maker), Some(product), usage);
        assert!(is("Thermaltake", "RC Pro", known));
        assert!(is("Thermaltake ", "RC Pro ", known));
        assert!(!is("Thermaltake", "RC", known));
        assert!(!is("Another", "RC Pro", known));
        assert!(!is("Thermaltake", "RC Pro", (0xFF06, 0x0001)));
        assert!(!RC_PRO.is_listed_as(None, None, known));
        // Nothing is described for the round one.
        assert!(ROUND.is_listed_as(None, None, (0xFF00, 0x0001)));
    }
}

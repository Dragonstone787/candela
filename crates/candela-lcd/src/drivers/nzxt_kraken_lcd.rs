//! NZXT Kraken screens: the Kraken Z53/Z63/Z73 (`1e71:3008`), the Kraken 2023
//! (`300e`), the Kraken 2023 Elite (`300c`), the Kraken 2024 Elite (`3012`) and the
//! Kraken 2024 Plus (`3014`). Never the Kraken Plus 360 RGB (`3016`): no public
//! driver has it (third check, part 2, question 28).
//!
//! **Experimental**: built from a written description of the protocol alone
//! (`docs/protocols/nzxt-2.md`, Candela's clean-room process; the sections named
//! here are its sections) and checked on mocks only.
//!
//! What each cooler gets (sections 1.1, 1.2 and 2.2):
//! - Every one: its screen information is read (`30 01`, section 10), and it offers
//!   its built-in liquid-temperature screen ([`LcdMode::Device`], `38 01 02 00`).
//! - S1, the Kraken Z and the Kraken 2023 on firmware 1.x: nothing more. Their
//!   pictures go into slots of a picture memory that may be flash. A Kraken 2023
//!   whose firmware version can't be read counts as S1.
//! - S2, the Kraken 2023 on firmware 2.x and the Kraken 2024 Plus: live frames of
//!   type 06 (16-bit colour, high byte first), the first after a start or a wake
//!   sent twice (7.2).
//! - S3, the Kraken 2023 Elite on firmware 2.x and the Kraken 2024 Elite: live
//!   frames of the raw type 09 (blue, green, red), as NZXT CAM streams them.
//!   **Left out: the compressed type 08 (Q565)**, which needs an encoder of its own
//!   and the screen switched to "show slot 0" (`38 01 04 00`) first. A 2023 Elite
//!   on another firmware than 2.x gets its built-in screen only: the description
//!   knows its direct paths on 2.x only (its question 3).
//! - Live frames only when the screen information gives the size of the table in
//!   2.1 and the frame interface opens (7.1 step 3); otherwise the built-in screen
//!   only, and the screen's notes say why.
//!
//! **The direct paths are not proven to keep nothing.** The evidence points to
//! working memory (1.1), but nobody has done the power-cut test of section 14,
//! question 1. The project lead accepted them as live paths, behind the
//! experimental flag like every screen, until that test says otherwise; should it
//! find a frame kept after a power cut, these coolers get their built-in screen
//! only, as S1 does.
//!
//! Frames are turned and dimmed here, in software (the `rotation` option, which
//! starts from the screen's own orientation byte, and the brightness), so the
//! screen's own setting, `30 02`, which it probably keeps, is never sent (11.2).
//!
//! Transport (section 3): requests and replies on the vendor HID collection FF00:01
//! (64-byte reports; the Kraken 2024 coolers' are 512 bytes, written whole on
//! Windows), frame data on the bulk OUT endpoint 02 of the vendor interface 0 of
//! the same USB device, as the ASUS screen's driver does. Only an interface 0 of
//! the vendor class is claimed, so the HID interface is never taken from the
//! system. The cooler's cooling and lighting driver (`candela_drivers::nzxt`) has
//! the same collection open: each handle gets every input report in a queue of its
//! own, and each driver skips the other's replies. This one throws away what was
//! queued before a request, then waits for the one reply the request names and
//! skips everything else: the statuses these coolers send unasked, `FF xx`
//! acknowledgements and refusals, and the cooling driver's replies.
//!
//! The cooling and lighting driver's messages that must not meet frame data go out
//! between frames (7.3 step 5): a frame holds its unit's lock
//! ([`candela_drivers::nzxt::frame_lock`]) from its start to the answer to its end,
//! and that driver takes the lock for each of them: the 2024 Plus's `26 14`, the 2024
//! Elite's per-LED sets (part 2, question 31) and the duty tables of the coolers
//! whose screens are streamed (part 1, question 28). Before it takes the lock, a
//! frame lets a duty table that waits for it go first
//! ([`candela_drivers::nzxt::let_tables_through`], 50 ms at most), and when it lets
//! the lock go it notes the time ([`candela_drivers::nzxt::frame_ended`]): the 2024
//! Elite's sets wait half a second after it.
//!
//! Sequences (section 7): live mode starts with a cancel (`36 03`), and on S3 the
//! built-in screen (`38 01 02 00`); each frame throws away queued reports, starts
//! (`36 01 00 01 <type>`, answered `37 01` with byte 14 = 01; 15 on S2 means an
//! unfinished transfer: cancel and start again, once), sends a 20-byte header and
//! the data on bulk, and ends (`36 02`, answered `37 02` with byte 14 = 01). A start
//! refused or not answered within a second, or an end not taken: the stream stops,
//! the screen goes back to its built-in screen, and no frame goes out until live
//! mode is chosen again. No keepalive is known (7.4): the last frame goes out again
//! after a second without a new one all the same. Stop (7.5): a cancel if a
//! transfer may be unfinished, then the built-in screen.
//!
//! Never (section 11): slots and everything touching them, stored pictures, screen
//! modes other than the liquid temperature, `36 04`, `30 02`, firmware, USB resets,
//! the bootloaders `1e71:3011` and `3015`, the Kraken Plus 360 RGB. Two gates make
//! sure. `Gate::check_hid`, right before the only HID write, lets out the requests
//! above and nothing else, each in its turn. `Gate::check_bulk`, right before the
//! only bulk write, lets out a header only of this screen's live type and frame size
//! after the cooler accepted that frame's start, then exactly that much data. The
//! slot types 01 and 02, and 08, can't go out at all.
//!
//! The screen and its cooler are two devices in Candela: switching the cooler off
//! leaves the screen as it is.

use super::SupportedLcd;
use super::rgb565::rgb565_at;
use crate::clock::{Clock, SystemClock};
use crate::device::{
    FrameFormat, LcdCapabilities, LcdDevice, LcdInfo, LcdMode, LcdShape, LiveCaps,
};
use crate::frame::{Fit, Frame};
use crate::transport::hid::{HidapiIo, physical_key, stable_id};
use crate::transport::usb::NusbBulk;
use crate::transport::{BulkIo, HidIo};
use candela_core::{DeviceError, DeviceOption, DeviceResult, OptionKind};
use candela_drivers::nzxt::{frame_ended, frame_lock, let_tables_through};
use hidapi::HidApi;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Driver name used in [`SupportedLcd::driver`].
pub const DRIVER: &str = "nzxt_kraken_lcd";

const HOLDERS: &str = "NZXT CAM may hold the cooler; quit it and retry";

const NZXT: u16 = 0x1E71;
/// The vendor collection the requests go to (section 3).
const USAGE_PAGE: u16 = 0xFF00;
const USAGE: u16 = 0x0001;

/// The vendor interface with the bulk OUT endpoint 02 (section 3).
const FRAME_INTERFACE: u8 = 0;
const VENDOR_CLASS: u8 = 0xFF;
const BULK_OUT: u8 = 0x02;

const fn entry(pid: u16, name: &'static str) -> SupportedLcd {
    SupportedLcd {
        driver: DRIVER,
        vendor: "NZXT",
        name,
        vid: NZXT,
        pid,
        hid_interface: None,
        usb_bulk: false,
        experimental: true,
    }
}

/// Devices handled by this driver (part 2, section 2.1). Never the Krakens'
/// bootloaders, `1e71:3011` and `3015` (2.3, 2.4), nor the Kraken Plus 360 RGB,
/// `3016` (question 28).
pub const SUPPORTED: &[SupportedLcd] = &[
    entry(0x3008, "Kraken Z53/Z63/Z73"),
    entry(0x300E, "Kraken 2023"),
    entry(0x300C, "Kraken 2023 Elite"),
    entry(0x3012, "Kraken 2024 Elite"),
    entry(0x3014, "Kraken 2024 Plus"),
];

/// Whether `info` is the vendor collection FF00:01, the only one opened: detection
/// matches these coolers on it, as their cooling driver does.
pub fn is_control(info: &hidapi::DeviceInfo) -> bool {
    is_control_usage(info.usage_page(), info.usage())
}

fn is_control_usage(page: u16, usage: u16) -> bool {
    (page, usage) == (USAGE_PAGE, USAGE)
}

/// How a cooler's screen takes pictures (sections 1.1 and 2.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Family {
    /// Kraken Z: S1 on every firmware.
    Z,
    /// Kraken 2023: S1 on firmware 1.x, S2 on 2.x.
    K2023,
    /// Kraken 2023 Elite: S3, with direct paths known on firmware 2.x.
    Elite2023,
    /// Kraken 2024 Elite: S3.
    Elite2024,
    /// Kraken 2024 Plus: S2.
    Plus2024,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Model {
    pid: u16,
    family: Family,
    /// Width and height in pixels, from the table in 2.1.
    side: u32,
    /// Its reports are 512 bytes (section 3).
    long: bool,
}

const fn model(pid: u16, family: Family, side: u32, long: bool) -> Model {
    Model {
        pid,
        family,
        side,
        long,
    }
}

const MODELS: &[Model] = &[
    model(0x3008, Family::Z, 320, false),
    model(0x300E, Family::K2023, 240, false),
    model(0x300C, Family::Elite2023, 640, false),
    model(0x3012, Family::Elite2024, 640, true),
    model(0x3014, Family::Plus2024, 240, true),
];

fn find(pid: u16) -> Option<&'static Model> {
    MODELS.iter().find(|m| m.pid == pid)
}

/// Whether Candela may open the frame interface (USB interface 0) of the cooler with
/// this product id: never the Kraken Z's, which has no direct path ([`S1_NOTE`]).
/// The System page's WinUSB check goes by it.
pub fn may_use_frame_interface(pid: u16) -> bool {
    find(pid).is_some_and(|m| m.family != Family::Z)
}

/// A direct path for live frames (sections 4.2 and 4.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Path {
    /// Type 06, S2: 5 bits red, 6 green, 5 blue, high byte first.
    Rgb565,
    /// Type 09, S3: blue, green, red.
    Bgr,
}

impl Path {
    /// The picture type in the bulk header.
    fn kind(self) -> u8 {
        match self {
            Path::Rgb565 => 0x06,
            Path::Bgr => 0x09,
        }
    }

    fn frame_bytes(self, side: u32) -> usize {
        let pixel = match self {
            Path::Rgb565 => 2,
            Path::Bgr => 3,
        };
        side as usize * side as usize * pixel
    }
}

const S1_NOTE: &str = "Its pictures would go into the cooler's picture memory, which may be \
     flash, so Candela shows its built-in liquid-temperature screen only.";

/// The live path of `model` on `firmware` (major, minor, patch), or why it has none
/// (sections 1.1 and 2.2).
fn path_of(model: &Model, firmware: Option<[u8; 3]>) -> Result<Path, String> {
    let major = firmware.map(|f| f[0]);
    let unknown = |n: u8| {
        // Not described: no pictures, the safest (a question in section 14).
        format!(
            "Candela doesn't know how its screen takes pictures on firmware {n}.x, so it \
             shows its built-in liquid-temperature screen only."
        )
    };
    let unread = "Its firmware version couldn't be read, so Candela can't tell how its screen \
                  takes pictures: it shows its built-in liquid-temperature screen only.";
    match model.family {
        Family::Z => Err(S1_NOTE.into()),
        Family::K2023 => match major {
            Some(2) => Ok(Path::Rgb565),
            Some(1) => Err(S1_NOTE.into()),
            Some(n) => Err(unknown(n)),
            None => Err(unread.into()),
        },
        // Its direct paths are described on firmware 2.x only (question 3).
        Family::Elite2023 => match major {
            Some(2) => Ok(Path::Bgr),
            Some(n) => Err(unknown(n)),
            None => Err(unread.into()),
        },
        Family::Elite2024 => Ok(Path::Bgr),
        Family::Plus2024 => Ok(Path::Rgb565),
    }
}

// ---- Messages (sections 4.1, 4.2 and 6) ----

const REPORT: usize = 64;
const LONG_REPORT: usize = 512;
/// Reads take a whole report; the meaningful part is the first 64 bytes.
const READ_LEN: usize = 1024;

const FIRMWARE: [u8; 2] = [0x10, 0x01];
const FIRMWARE_REPLY: [u8; 2] = [0x11, 0x01];
const SCREEN: [u8; 2] = [0x30, 0x01];
const SCREEN_REPLY: [u8; 2] = [0x31, 0x01];
/// The built-in liquid-temperature screen: mode 02, slot 00.
const BUILT_IN: [u8; 4] = [0x38, 0x01, 0x02, 0x00];
const BUILT_IN_REPLY: [u8; 2] = [0x39, 0x01];
const CANCEL: [u8; 2] = [0x36, 0x03];
const CANCEL_REPLY: [u8; 2] = [0x37, 0x03];
/// A direct transfer's start, without its type.
const START: [u8; 4] = [0x36, 0x01, 0x00, 0x01];
const START_REPLY: [u8; 2] = [0x37, 0x01];
const END: [u8; 2] = [0x36, 0x02];
const END_REPLY: [u8; 2] = [0x37, 0x02];

/// Byte 14 of the screen replies: the result (section 5).
const RESULT: usize = 14;
const ACCEPTED: u8 = 0x01;
/// A start's result on S2 when an earlier transfer was never finished.
const UNFINISHED: u8 = 0x15;

/// The bulk header's fixed marker (4.2).
const MARKER: [u8; 12] = [
    0x12, 0xFA, 0x01, 0xE8, 0xAB, 0xCD, 0xEF, 0x98, 0x76, 0x54, 0x32, 0x10,
];
const HEADER_LEN: usize = 20;

fn start(path: Path) -> [u8; 5] {
    let [a, b, c, d] = START;
    [a, b, c, d, path.kind()]
}

/// The 20-byte header of a picture of `kind` with `len` data bytes (4.2).
fn header(kind: u8, len: usize) -> [u8; HEADER_LEN] {
    let mut h = [0u8; HEADER_LEN];
    h[..12].copy_from_slice(&MARKER);
    h[12] = kind;
    h[16..].copy_from_slice(&(len as u32).to_le_bytes());
    h
}

fn result(reply: &[u8]) -> Option<u8> {
    reply.get(RESULT).copied()
}

/// The screen information (`31 01`, section 10).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ScreenInfo {
    width: u16,
    height: u16,
    /// The screen's own brightness, %.
    brightness: u8,
    /// The screen's own orientation, 0–3 in steps of 90°.
    orientation: u8,
}

fn parse_screen(reply: &[u8]) -> Option<ScreenInfo> {
    if reply.len() < 27 || reply[..2] != SCREEN_REPLY {
        return None;
    }
    Some(ScreenInfo {
        width: u16::from_le_bytes([reply[20], reply[21]]),
        height: u16::from_le_bytes([reply[22], reply[23]]),
        brightness: reply[24],
        orientation: reply[26],
    })
}

/// The firmware version from `11 01`, bytes 17–19 (part 1).
fn parse_firmware(reply: &[u8]) -> Option<[u8; 3]> {
    (reply.len() >= 20 && reply[..2] == FIRMWARE_REPLY).then(|| [reply[17], reply[18], reply[19]])
}

/// One frame's data on `path`, rows from the top, each from the left (4.3), dimmed
/// to `brightness` %. Type 06 takes 16 bits a pixel, dithered by place.
fn encode(frame: &Frame, path: Path, brightness: u8) -> Vec<u8> {
    let b = u16::from(brightness.min(100));
    let dim = |v: u8| ((u16::from(v) * b + 50) / 100) as u8;
    let pixels = frame.rgba().chunks_exact(4);
    match path {
        Path::Rgb565 => {
            let w = frame.width().max(1) as usize;
            let mut out = Vec::with_capacity(pixels.len() * 2);
            for (i, p) in pixels.enumerate() {
                let v = rgb565_at([dim(p[0]), dim(p[1]), dim(p[2])], i % w, i / w);
                out.extend(v.to_be_bytes());
            }
            out
        }
        Path::Bgr => {
            let mut out = Vec::with_capacity(pixels.len() * 3);
            for p in pixels {
                out.extend([dim(p[2]), dim(p[1]), dim(p[0])]);
            }
            out
        }
    }
}

// ---- The gates ----

/// Where a frame is, as the gate sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// No frame under way.
    Idle,
    /// A start went out; the cooler's answer is awaited.
    Started,
    /// The cooler accepted the start: the header may go out.
    Accepted,
    /// The header went out: this much data may follow.
    Data(usize),
    /// The data is out: the end may go out.
    Sent,
}

/// Checks every HID report and every bulk transfer right before it goes out.
///
/// HID: the requests of section 6 this driver uses, exactly as given and filled
/// with zeros to the report length, and nothing else: the firmware version
/// (`10 01`), the screen information (`30 01`) and the built-in screen
/// (`38 01 02 00`) while no frame is under way; and with a live path, the cancel
/// (`36 03`) at any time, a start of this screen's live type while no frame is
/// under way, and the end once all of the frame's data went out.
///
/// Bulk: nothing without a live path; a header of this screen's live type and
/// frame size, and only after the cooler accepted the frame's start; then exactly
/// the data the header announced.
#[derive(Debug)]
struct Gate {
    report_len: usize,
    /// The live picture type and frame size, `None` when no frame may go out.
    live: Option<(u8, usize)>,
    step: Step,
}

impl Gate {
    fn new(report_len: usize) -> Self {
        Self {
            report_len,
            live: None,
            step: Step::Idle,
        }
    }

    fn check_hid(&mut self, report: &[u8]) -> Result<(), String> {
        if report.len() != self.report_len {
            return Err(refused(
                report,
                "of another length than the cooler's reports",
            ));
        }
        let is =
            |msg: &[u8]| report[..msg.len()] == *msg && report[msg.len()..].iter().all(|&b| b == 0);
        let idle = self.step == Step::Idle;
        if (is(&FIRMWARE) || is(&SCREEN) || is(&BUILT_IN)) && idle {
            return Ok(());
        }
        let Some((kind, _)) = self.live else {
            return Err(refused(
                report,
                "not one of the requests this screen may get",
            ));
        };
        if is(&CANCEL) {
            self.step = Step::Idle;
            return Ok(());
        }
        let [a, b, c, d] = START;
        if is(&[a, b, c, d, kind]) && idle {
            self.step = Step::Started;
            return Ok(());
        }
        if is(&END) && self.step == Step::Sent {
            self.step = Step::Idle;
            return Ok(());
        }
        Err(refused(
            report,
            "not one of the requests this screen may get now",
        ))
    }

    /// The cooler answered the start: `reply` opens the way to the header if it is
    /// `37 01` with the result 01, after a start.
    fn accepted(&mut self, reply: &[u8]) -> bool {
        let yes = self.step == Step::Started
            && reply.len() > RESULT
            && reply[..2] == START_REPLY
            && reply[RESULT] == ACCEPTED;
        if yes {
            self.step = Step::Accepted;
        }
        yes
    }

    fn check_bulk(&mut self, data: &[u8]) -> Result<(), String> {
        let Some((kind, size)) = self.live else {
            return Err("frame data refused: this screen gets no frames".into());
        };
        match self.step {
            Step::Accepted if data == header(kind, size) => {
                self.step = Step::Data(size);
                Ok(())
            }
            Step::Accepted => Err(format!(
                "frame data refused: only a header of type {kind:02X} for {size} bytes may go \
                 out now, not {:02X?}",
                &data[..data.len().min(HEADER_LEN)]
            )),
            Step::Data(left) if !data.is_empty() && data.len() <= left => {
                let left = left - data.len();
                self.step = if left == 0 {
                    Step::Sent
                } else {
                    Step::Data(left)
                };
                Ok(())
            }
            Step::Data(left) => Err(format!(
                "frame data refused: {} bytes where {left} are left of the frame",
                data.len()
            )),
            step => Err(format!(
                "frame data refused: no frame's start was accepted ({step:?})"
            )),
        }
    }
}

fn refused(report: &[u8], why: &str) -> String {
    let end = report.iter().rposition(|&b| b != 0).map_or(1, |i| i + 1);
    format!(
        "{DRIVER}: request refused, {why}: {:02X?} ({} bytes)",
        &report[..end.min(16)],
        report.len()
    )
}

// ---- The driver ----

/// How long a reply may take (a second, as for a frame's start, 7.3).
const REPLY_WAIT: Duration = Duration::from_secs(1);
/// A frame's end: CAM's capture saw up to about 1.1 s (section 8).
const END_WAIT: Duration = Duration::from_secs(2);
/// One read while waiting for a reply.
const POLL: Duration = Duration::from_millis(50);
/// Reads that throw away what was queued before a request.
const DRAIN_READ: Duration = Duration::from_millis(1);
const DRAIN_MAX: usize = 64;
/// Other reports skipped while waiting for one reply, at most (statuses come
/// continuously on some of these coolers, section 3).
const SKIP_MAX: usize = 2000;
/// CAM's own transfer size for raw S3 frames (section 3); the device doesn't seem
/// to care how the data is split.
const CHUNK: usize = 245_760;
const BULK_TIMEOUT: Duration = Duration::from_secs(2);
/// Candela's caps (section 8).
const MAX_FPS: f32 = 20.0;
const DEFAULT_FPS: f32 = 10.0;
/// No keepalive is known (7.4): the last frame goes again after this all the same.
const RESEND_AFTER: Duration = Duration::from_secs(1);
const KEEPALIVE_MS: u32 = 1000;

type BulkOpener = Box<dyn FnOnce() -> DeviceResult<Box<dyn BulkIo>> + Send>;

/// Who the screen is, as detection knows it.
struct Meta {
    id: String,
    name: &'static str,
    location: String,
    serial: Option<String>,
    /// The key of its USB device ([`physical_key`]), shared with the cooler's
    /// lighting driver ([`frame_lock`]).
    unit: String,
}

/// An open Kraken screen.
pub struct KrakenLcd {
    info: LcdInfo,
    model: &'static Model,
    hid: Box<dyn HidIo>,
    bulk: Option<Box<dyn BulkIo>>,
    clock: Arc<dyn Clock>,
    gate: Gate,
    report_len: usize,
    /// The live path, when frames can go out.
    path: Option<Path>,
    /// Why no frames go out, when they can't.
    why_not: Option<String>,
    /// The unit's frame lock, shared with the cooler's lighting driver.
    lock: Arc<Mutex<()>>,
    /// The key of its USB device, as [`Meta::unit`].
    unit: String,
    screen: Option<ScreenInfo>,
    mode: Option<LcdMode>,
    /// Degrees clockwise.
    rotation: u16,
    /// The rotation the screen's own orientation byte gives.
    rotation_default: u16,
    /// Candela's own brightness for its frames, %.
    brightness: u8,
    /// The next frame is the first since a start or a wake: twice on S2.
    first: bool,
    /// A start went out and its transfer wasn't finished or cancelled.
    unfinished: bool,
    /// The last frame shown, sent again after a second without a new one.
    last: Option<Frame>,
    last_sent: Option<Instant>,
    /// The rotation or brightness changed since the last frame went out.
    dirty: bool,
    /// The stream stopped after a refused frame: why.
    stopped: Option<String>,
}

impl KrakenLcd {
    /// Opens the screen over any transport (7.1): throws away queued reports, reads
    /// the firmware version and the screen information, decides the live path, and
    /// opens the frame interface if there is one. `windows` decides the report
    /// length of the 2024 coolers (section 3).
    fn connect(
        model: &'static Model,
        hid: Box<dyn HidIo>,
        open_bulk: BulkOpener,
        clock: Arc<dyn Clock>,
        meta: Meta,
        windows: bool,
    ) -> DeviceResult<Self> {
        let report_len = if model.long && windows {
            LONG_REPORT
        } else {
            REPORT
        };
        let info = LcdInfo {
            id: meta.id,
            name: meta.name.into(),
            vendor: "NZXT".into(),
            driver: DRIVER.into(),
            location: meta.location,
            serial: meta.serial,
            firmware: None,
            width: model.side,
            height: model.side,
            // The description gives these screens' sizes and calls the Kraken Z's
            // round; for the others it doesn't say (a question in section 14). A
            // round layout keeps everything in sight on a square screen too.
            shape: LcdShape::Round,
        };
        let mut s = Self {
            info,
            model,
            hid,
            bulk: None,
            clock,
            gate: Gate::new(report_len),
            report_len,
            path: None,
            why_not: None,
            lock: frame_lock(&meta.unit),
            unit: meta.unit,
            screen: None,
            mode: None,
            rotation: 0,
            rotation_default: 0,
            brightness: 100,
            first: true,
            unfinished: false,
            last: None,
            last_sent: None,
            dirty: false,
            stopped: None,
        };
        let firmware = s
            .request(&FIRMWARE, FIRMWARE_REPLY, REPLY_WAIT)?
            .as_deref()
            .and_then(parse_firmware);
        s.info.firmware = firmware.map(|[a, b, c]| format!("{a}.{b}.{c}"));
        s.screen = s
            .request(&SCREEN, SCREEN_REPLY, REPLY_WAIT)?
            .as_deref()
            .and_then(parse_screen);
        if let Some(screen) = s.screen {
            // Candela's rotation starts from the screen's own orientation (4.3).
            s.rotation_default = if screen.orientation <= 3 {
                u16::from(screen.orientation) * 90
            } else {
                0
            };
            s.rotation = s.rotation_default;
        }
        let side = model.side;
        let path = path_of(model, firmware).and_then(|path| match s.screen {
            None => Err(
                "It didn't send its screen information, so Candela can't check the \
                         screen's size: it shows its built-in liquid-temperature screen only."
                    .to_string(),
            ),
            Some(sc) if (u32::from(sc.width), u32::from(sc.height)) != (side, side) => {
                Err(format!(
                    "It reports a {} × {} screen where Candela expects {side} × {side}, so it gets \
                 no pictures: it shows its built-in liquid-temperature screen only.",
                    sc.width, sc.height
                ))
            }
            Some(_) => Ok(path),
        });
        let path = path.and_then(|path| match open_bulk() {
            Ok(bulk) => {
                s.bulk = Some(bulk);
                Ok(path)
            }
            Err(e) => {
                // Not when another program has it: then it has WinUSB.
                let in_use = e.to_string().contains(crate::transport::usb::IN_USE);
                let hint = if windows && !in_use {
                    " On Windows that interface needs the WinUSB driver."
                } else {
                    ""
                };
                Err(format!(
                    "Its frame interface (USB interface 0) can't be opened ({e}), so it shows \
                     its built-in liquid-temperature screen only.{hint}"
                ))
            }
        });
        match path {
            Ok(path) => {
                s.gate.live = Some((path.kind(), path.frame_bytes(side)));
                s.path = Some(path);
            }
            Err(why) => {
                tracing::info!("{}: {why}", s.info.name);
                s.why_not = Some(why);
            }
        }
        Ok(s)
    }

    /// The only HID write: the request zero-filled to the report length, through
    /// the gate.
    fn send(&mut self, msg: &[u8]) -> DeviceResult<()> {
        let mut report = vec![0u8; self.report_len];
        report[..msg.len()].copy_from_slice(msg);
        if let Err(why) = self.gate.check_hid(&report) {
            tracing::error!("{why}");
            return Err(DeviceError::Protocol(why));
        }
        self.hid.write(&report)
    }

    /// The only bulk write, through the gate.
    fn bulk_write(&mut self, data: &[u8]) -> DeviceResult<()> {
        if let Err(why) = self.gate.check_bulk(data) {
            tracing::error!("{DRIVER}: {why}");
            return Err(DeviceError::Protocol(why));
        }
        let bulk = self
            .bulk
            .as_mut()
            .ok_or_else(|| DeviceError::Unsupported("no frame interface".into()))?;
        let n = bulk.write(BULK_OUT, data, BULK_TIMEOUT)?;
        if n != data.len() {
            return Err(DeviceError::Io(format!(
                "frame data cut off after {n} of {} bytes",
                data.len()
            )));
        }
        Ok(())
    }

    /// Throws away the reports queued on this handle.
    fn drain(&mut self) {
        let mut buf = vec![0u8; READ_LEN];
        for _ in 0..DRAIN_MAX {
            if self.hid.read(&mut buf, DRAIN_READ).is_err() {
                break;
            }
        }
    }

    /// Waits up to `wait` for the reply starting with `head`, skipping every other
    /// report (statuses, `FF xx`, the cooling driver's replies). `None` when it
    /// didn't come.
    fn await_reply(&mut self, head: [u8; 2], wait: Duration) -> DeviceResult<Option<Vec<u8>>> {
        let deadline = self.clock.now() + wait;
        let mut buf = vec![0u8; READ_LEN];
        for _ in 0..SKIP_MAX {
            let left = deadline.saturating_duration_since(self.clock.now());
            if left.is_zero() {
                break;
            }
            match self.hid.read(&mut buf, left.min(POLL)) {
                Ok(n) if n >= 2 && buf[..2] == head => return Ok(Some(buf[..n].to_vec())),
                Ok(_) | Err(DeviceError::Timeout) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(None)
    }

    /// Throws away what was queued, sends `msg` and waits for its reply.
    fn request(
        &mut self,
        msg: &[u8],
        reply: [u8; 2],
        wait: Duration,
    ) -> DeviceResult<Option<Vec<u8>>> {
        self.drain();
        self.send(msg)?;
        self.await_reply(reply, wait)
    }

    /// Cancels any transfer in progress (`36 03`), then clears the frame endpoint's
    /// halt: with no transfer left, a pipe that stalled takes the next frame again.
    fn cancel(&mut self) -> DeviceResult<()> {
        match self.request(&CANCEL, CANCEL_REPLY, REPLY_WAIT)? {
            Some(_) => {
                self.unfinished = false;
                if let Some(Err(e)) = self.bulk.as_mut().map(|b| b.clear_halt(BULK_OUT)) {
                    tracing::debug!("{}: clearing the frame endpoint: {e}", self.info.name);
                }
                Ok(())
            }
            None => Err(DeviceError::Protocol(
                "the cooler didn't answer the cancel of a transfer".into(),
            )),
        }
    }

    /// The built-in liquid-temperature screen (`38 01 02 00`).
    fn built_in(&mut self) -> DeviceResult<()> {
        match self
            .request(&BUILT_IN, BUILT_IN_REPLY, REPLY_WAIT)?
            .as_deref()
            .and_then(result)
        {
            Some(ACCEPTED) => Ok(()),
            Some(r) => Err(DeviceError::Protocol(format!(
                "the cooler refused its built-in screen (result {r:02X})"
            ))),
            None => Err(DeviceError::Protocol(
                "the cooler didn't answer the switch to its built-in screen".into(),
            )),
        }
    }

    /// Stops the stream and goes back to the built-in screen (7.3 step 2); no frame
    /// goes out until live mode is chosen again. Returns the error that says so.
    fn fall_back(&mut self, why: &str) -> DeviceError {
        tracing::warn!(
            "{}: {why}; it shows its built-in liquid-temperature screen again",
            self.info.name
        );
        if let Err(e) = self.cancel() {
            tracing::warn!("{}: {e}", self.info.name);
        }
        if let Err(e) = self.built_in() {
            tracing::warn!("{}: {e}", self.info.name);
        }
        self.mode = Some(LcdMode::Device);
        self.last = None;
        self.stopped = Some(why.to_string());
        DeviceError::Protocol(format!(
            "{why}; the screen shows its liquid temperature until live mode is chosen again"
        ))
    }

    /// A frame failed on the way with `e`: cancels its transfer, so the next frame
    /// starts afresh (the gate lets no start out before that). Nothing goes to an
    /// unplugged cooler.
    fn cut_off(&mut self, e: DeviceError) -> DeviceError {
        if !matches!(e, DeviceError::Disconnected)
            && let Err(c) = self.cancel()
        {
            tracing::warn!("{}: {c}", self.info.name);
        }
        e
    }

    /// One frame (7.3). Holds the unit's lock from its start to the answer to its
    /// end, so the cooling and lighting driver's `26 14`, per-LED sets and duty
    /// tables go out between frames. A duty table that waits for the lock goes
    /// first (50 ms at most), and the frame's end is noted before the lock goes,
    /// whatever became of the frame.
    fn frame(&mut self, path: Path, data: &[u8]) -> DeviceResult<()> {
        let_tables_through(&self.unit);
        let lock = Arc::clone(&self.lock);
        let _between_frames = lock.lock().unwrap_or_else(|e| e.into_inner());
        let sent = self.frame_held(path, data);
        frame_ended(&self.unit);
        sent
    }

    /// [`Self::frame`] while the unit's lock is held.
    fn frame_held(&mut self, path: Path, data: &[u8]) -> DeviceResult<()> {
        // The last frame was cut off, and its cancel didn't get through either.
        if self.unfinished {
            self.cancel()?;
        }
        // 15 on S2: an earlier transfer was never finished; cancel, start once more.
        let mut again = path == Path::Rgb565;
        loop {
            self.unfinished = true;
            let reply = match self.request(&start(path), START_REPLY, REPLY_WAIT) {
                Ok(reply) => reply,
                Err(e) => return Err(self.cut_off(e)),
            };
            match reply.as_deref().and_then(result) {
                Some(ACCEPTED) => {
                    self.gate.accepted(reply.as_deref().unwrap_or_default());
                    break;
                }
                Some(UNFINISHED) if again => {
                    again = false;
                    self.cancel()?;
                }
                Some(r) => {
                    return Err(
                        self.fall_back(&format!("the cooler refused a frame (result {r:02X})"))
                    );
                }
                None => {
                    return Err(
                        self.fall_back("the cooler didn't answer a frame's start within a second")
                    );
                }
            }
        }
        let head = header(path.kind(), data.len());
        let sent = self
            .bulk_write(&head)
            .and_then(|()| data.chunks(CHUNK).try_for_each(|c| self.bulk_write(c)));
        if let Err(e) = sent {
            return Err(self.cut_off(e));
        }
        let reply = match self.request(&END, END_REPLY, END_WAIT) {
            Ok(reply) => reply,
            Err(e) => return Err(self.cut_off(e)),
        };
        if reply.as_deref().and_then(result) != Some(ACCEPTED) {
            return Err(self.fall_back("the cooler didn't take the end of a frame"));
        }
        self.unfinished = false;
        Ok(())
    }

    /// Sends `frame` as it is to be shown: turned, dimmed and encoded for `path`;
    /// twice when it is the first on S2 since a start (7.2).
    fn send_frame(&mut self, path: Path, frame: &Frame) -> DeviceResult<()> {
        let side = self.model.side;
        let fitted;
        let mut f = frame;
        if f.width() != side || f.height() != side {
            fitted = f.resized(side, side, Fit::Cover);
            f = &fitted;
        }
        let turned;
        if self.rotation != 0 {
            turned = f.rotated(self.rotation);
            f = &turned;
        }
        let data = encode(f, path, self.brightness);
        let times = if self.first && path == Path::Rgb565 {
            2
        } else {
            1
        };
        for _ in 0..times {
            self.frame(path, &data)?;
        }
        self.first = false;
        self.dirty = false;
        self.last_sent = Some(self.clock.now());
        Ok(())
    }

    fn live(&self) -> DeviceResult<Path> {
        self.path.ok_or_else(|| {
            DeviceError::Unsupported(
                self.why_not
                    .clone()
                    .unwrap_or_else(|| "this screen gets no frames".into()),
            )
        })
    }
}

impl LcdDevice for KrakenLcd {
    fn info(&self) -> &LcdInfo {
        &self.info
    }

    fn capabilities(&self) -> LcdCapabilities {
        let mut notes = vec!["Experimental: not yet tested on real hardware.".to_string()];
        if self.path.is_some() {
            notes.push(
                "Candela streams frames the way NZXT CAM does, without the cooler's picture \
                 memory. That nothing of them stays after a power cut is likely, not yet tested."
                    .into(),
            );
            let own = self
                .screen
                .map(|s| format!(" (its brightness is {} %)", s.brightness))
                .unwrap_or_default();
            notes.push(format!(
                "Rotation and brightness apply to Candela's frames; the screen's own settings{own} \
                 stay as they are."
            ));
        }
        if let Some(why) = &self.why_not {
            notes.push(why.clone());
        }
        notes.push("The device mode shows the cooler's own liquid-temperature screen.".into());
        notes.push("NZXT CAM must not run at the same time.".into());
        let live = self.path.is_some();
        LcdCapabilities {
            live: live.then_some(LiveCaps {
                max_fps: MAX_FPS,
                default_fps: DEFAULT_FPS,
                format: FrameFormat::Raw,
            }),
            has_device_mode: true,
            brightness: live,
            keepalive_ms: live.then_some(KEEPALIVE_MS),
            notes,
            ..Default::default()
        }
    }

    fn start(&mut self) -> DeviceResult<()> {
        // Nothing goes out: live mode starts in `set_mode` (7.2). After a sleep,
        // the S2's first frame goes twice again (7.6).
        self.first = true;
        Ok(())
    }

    fn show_frame(&mut self, frame: &Frame) -> DeviceResult<()> {
        let path = self.live()?;
        if self.mode != Some(LcdMode::Live) {
            return Err(match &self.stopped {
                Some(why) => DeviceError::Protocol(format!(
                    "{why}; the screen shows its liquid temperature until live mode is chosen again"
                )),
                None => DeviceError::Unsupported("live mode isn't on".into()),
            });
        }
        self.send_frame(path, frame)?;
        self.last = Some(frame.clone());
        Ok(())
    }

    fn set_brightness(&mut self, percent: u8) -> DeviceResult<()> {
        self.live()?;
        let percent = percent.min(100);
        if percent != self.brightness {
            self.brightness = percent;
            self.dirty = true;
        }
        Ok(())
    }

    fn set_mode(&mut self, mode: &LcdMode) -> DeviceResult<()> {
        match mode {
            LcdMode::Live => {
                let path = self.live()?;
                // 7.2: cancel; on S3 the built-in screen too. Never on S2, where it
                // takes the screen back from streamed frames.
                self.cancel()?;
                if path == Path::Bgr {
                    self.built_in()?;
                }
                self.first = true;
                self.last = None;
                self.stopped = None;
            }
            LcdMode::Device => {
                if self.unfinished {
                    self.cancel()?;
                }
                self.built_in()?;
                self.last = None;
            }
            other => return Err(DeviceError::Unsupported(format!("mode {other:?}"))),
        }
        self.mode = Some(mode.clone());
        Ok(())
    }

    fn mode(&self) -> Option<LcdMode> {
        self.mode.clone()
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        let (Some(path), Some(frame)) = (self.path, self.last.take()) else {
            return Ok(());
        };
        let due = self.dirty
            || self
                .last_sent
                .is_none_or(|t| self.clock.now().saturating_duration_since(t) >= RESEND_AFTER);
        let r = if self.mode == Some(LcdMode::Live) && due {
            self.send_frame(path, &frame)
        } else {
            Ok(())
        };
        // A frame that fell back is gone; any other stays for the next keepalive.
        if self.mode == Some(LcdMode::Live) {
            self.last = Some(frame);
        }
        r
    }

    fn options(&self) -> Vec<DeviceOption> {
        if self.path.is_none() {
            return Vec::new();
        }
        vec![DeviceOption {
            key: "rotation".into(),
            label: "Rotation".into(),
            help: "Turns Candela's frames (degrees clockwise). It starts from the screen's own \
                   orientation, which stays as it is."
                .into(),
            kind: OptionKind::Choice {
                options: ["0", "90", "180", "270"].map(String::from).to_vec(),
            },
            value: self.rotation.to_string().into(),
            default: self.rotation_default.to_string().into(),
            group: None,
            on_device: false,
            for_now: false,
        }]
    }

    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        let opt = self
            .options()
            .into_iter()
            .find(|o| o.key == key)
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
        let v = opt.check(value)?;
        let rotation = v.as_str().and_then(|s| s.parse().ok()).unwrap_or(0);
        if rotation != self.rotation {
            self.rotation = rotation;
            self.dirty = true;
        }
        Ok(())
    }

    fn stop(&mut self) -> DeviceResult<()> {
        // 7.5: a cancel if a transfer may be unfinished, then the built-in screen.
        let cancelled = if self.unfinished {
            self.cancel()
        } else {
            Ok(())
        };
        let back = if self.mode == Some(LcdMode::Live) {
            self.built_in()
        } else {
            Ok(())
        };
        self.mode = None;
        self.last = None;
        self.first = true;
        cancelled.and(back)
    }
}

/// Of the USB devices `found`, the one that is the cooler whose HID collection has
/// the serial number `serial`: the only one with its ids, or else the only one with
/// that serial number. `None` when that can't be told.
fn pick<T>(
    found: Vec<T>,
    serial_of: impl Fn(&T) -> Option<&str>,
    serial: Option<&str>,
) -> Option<T> {
    if found.len() == 1 {
        return found.into_iter().next();
    }
    let serial = serial?;
    let mut same: Vec<T> = found
        .into_iter()
        .filter(|d| serial_of(d) == Some(serial))
        .collect();
    (same.len() == 1).then(|| same.remove(0))
}

/// The frame interface of the cooler (section 3): the vendor interface 0, with the
/// bulk OUT endpoint 02, of the same USB device as the HID collection.
fn frame_interface(vid: u16, pid: u16, serial: Option<&str>) -> DeviceResult<Box<dyn BulkIo>> {
    let found = crate::transport::usb::list(&[(vid, pid)])?;
    let dev = pick(found, |d| d.serial_number(), serial).ok_or_else(|| {
        DeviceError::Io("Candela can't tell which USB device is this cooler".into())
    })?;
    // Only the vendor interface is claimed: never the HID interface, which the
    // system and the cooling driver use.
    if !dev
        .interfaces()
        .any(|i| i.interface_number() == FRAME_INTERFACE && i.class() == VENDOR_CLASS)
    {
        return Err(DeviceError::Unsupported(
            "its USB interface 0 isn't the vendor interface frames go to".into(),
        ));
    }
    let bulk = NusbBulk::open(dev, FRAME_INTERFACE, false, &[BULK_OUT], HOLDERS)?;
    Ok(Box::new(bulk))
}

/// The model to open `entry` as: the device's own ids are the entry's, and the
/// collection is the vendor collection FF00:01.
fn admit(
    vid: u16,
    pid: u16,
    page: u16,
    usage: u16,
    entry: &SupportedLcd,
) -> DeviceResult<&'static Model> {
    let ids = format!("{vid:04x}:{pid:04x}");
    let model = find(pid)
        .filter(|_| vid == NZXT && entry.driver == DRIVER && (entry.vid, entry.pid) == (vid, pid))
        .ok_or_else(|| {
            DeviceError::Unsupported(format!("{DRIVER}: {ids} isn't one of its screens"))
        })?;
    if !is_control_usage(page, usage) {
        return Err(DeviceError::Unsupported(format!(
            "{DRIVER}: {ids}: only the vendor collection FF00:01 is opened, not {page:04X}:{usage:02X}"
        )));
    }
    Ok(model)
}

/// Opens the vendor collection FF00:01 of a supported Kraken.
pub fn open(
    api: &HidApi,
    info: &hidapi::DeviceInfo,
    entry: &'static SupportedLcd,
) -> DeviceResult<Box<dyn LcdDevice>> {
    let model = admit(
        info.vendor_id(),
        info.product_id(),
        info.usage_page(),
        info.usage(),
        entry,
    )?;
    let hid = HidapiIo::open(api, info, HOLDERS)?;
    let serial = info
        .serial_number()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let (vid, pid) = (entry.vid, entry.pid);
    let wanted = serial.clone();
    let open_bulk: BulkOpener = Box::new(move || frame_interface(vid, pid, wanted.as_deref()));
    let meta = Meta {
        id: stable_id(DRIVER, info),
        name: entry.name,
        location: info.path().to_string_lossy().into_owned(),
        serial,
        unit: physical_key(info),
    };
    let lcd = KrakenLcd::connect(
        model,
        Box::new(hid),
        open_bulk,
        Arc::new(SystemClock),
        meta,
        cfg!(windows),
    )?;
    Ok(Box::new(lcd))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport::mock::{Event, Fail, MockBus, Reply};
    use candela_drivers::nzxt::{TABLE_TURN, last_frame_end, table_waiting};
    use std::collections::VecDeque;
    use std::sync::TryLockError;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    fn meta(pid: u16) -> Meta {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        Meta {
            id: format!("{DRIVER}:1e71:{pid:04x}:test{n}"),
            name: "Test Kraken",
            location: format!("mock {n}"),
            serial: None,
            unit: format!("nzxt screen test unit {n}"),
        }
    }

    fn pad(msg: &[u8], len: usize) -> Vec<u8> {
        let mut r = vec![0u8; len];
        r[..msg.len()].copy_from_slice(msg);
        r
    }

    /// A 64-byte reply: `head`, and `result` at byte 14.
    fn reply(head: [u8; 2], result: u8) -> Vec<u8> {
        let mut r = pad(&head, 64);
        r[RESULT] = result;
        r
    }

    fn firmware_reply(v: [u8; 3]) -> Vec<u8> {
        let mut r = reply(FIRMWARE_REPLY, 0);
        r[17..20].copy_from_slice(&v);
        r
    }

    /// Golden packet 1, a 2024 Plus: 240 × 240, 60 %, orientation 3.
    fn plus_screen() -> Vec<u8> {
        let mut r = reply(SCREEN_REPLY, 0x01);
        r[20..28].copy_from_slice(&[0xF0, 0x00, 0xF0, 0x00, 0x3C, 0x01, 0x03, 0x30]);
        r
    }

    /// Golden packet 1, a 2024 Elite: 640 × 640, 100 %, orientation 0.
    fn elite_screen() -> Vec<u8> {
        let mut r = reply(SCREEN_REPLY, 0x05);
        r[16] = 0x80;
        r[19] = 0x10;
        r[20..28].copy_from_slice(&[0x80, 0x02, 0x80, 0x02, 0x64, 0x01, 0x00, 0xFF]);
        r
    }

    fn screen_of(side: u16, brightness: u8, orientation: u8) -> Vec<u8> {
        let mut r = reply(SCREEN_REPLY, 0x01);
        r[20..22].copy_from_slice(&side.to_le_bytes());
        r[22..24].copy_from_slice(&side.to_le_bytes());
        r[24] = brightness;
        r[25] = 0x01;
        r[26] = orientation;
        r
    }

    /// Part 1's status, which these coolers send unasked.
    fn status() -> Vec<u8> {
        let mut r = pad(&[0x75, 0x02], 64);
        r[15] = 0x1F;
        r[16] = 0x06;
        r
    }

    /// An `FF xx` reply echoing `request` at bytes 14–15 (section 3).
    fn ff(kind: u8, request: [u8; 2]) -> Vec<u8> {
        let mut r = pad(&[0xFF, kind], 64);
        r[14..16].copy_from_slice(&request);
        r
    }

    /// What the mock cooler answers.
    struct Script {
        firmware: Option<[u8; 3]>,
        screen: Option<Vec<u8>>,
        /// The results of the next starts, ends and cancels (`None`: no answer);
        /// 01 once these are used up.
        starts: VecDeque<Option<u8>>,
        ends: VecDeque<Option<u8>>,
        cancels: VecDeque<Option<u8>>,
        /// What the cooling side puts before every answer.
        noise: Vec<Vec<u8>>,
    }

    fn script(pid: u16) -> Script {
        let m = find(pid).unwrap();
        let firmware = match m.family {
            Family::Z => [1, 4, 2],
            Family::K2023 => [2, 0, 1],
            Family::Elite2023 => [2, 1, 0],
            Family::Elite2024 => [1, 2, 0],
            Family::Plus2024 => [1, 0, 0],
        };
        Script {
            firmware: Some(firmware),
            screen: Some(screen_of(m.side as u16, 100, 0)),
            starts: VecDeque::new(),
            ends: VecDeque::new(),
            cancels: VecDeque::new(),
            noise: Vec::new(),
        }
    }

    fn play(bus: &MockBus, script: Script) {
        let s = Mutex::new(script);
        bus.respond(move |e| {
            let Event::HidWrite(r) = e else {
                return Vec::new();
            };
            let mut s = s.lock().unwrap();
            let next = |q: &mut VecDeque<Option<u8>>| q.pop_front().unwrap_or(Some(ACCEPTED));
            let answer = match (r[0], r[1]) {
                (0x10, 0x01) => s.firmware.map(firmware_reply),
                (0x30, 0x01) => s.screen.clone(),
                (0x36, 0x03) => next(&mut s.cancels).map(|x| reply(CANCEL_REPLY, x)),
                (0x38, 0x01) => Some(reply(BUILT_IN_REPLY, ACCEPTED)),
                (0x36, 0x01) => next(&mut s.starts).map(|x| reply(START_REPLY, x)),
                (0x36, 0x02) => next(&mut s.ends).map(|x| reply(END_REPLY, x)),
                _ => None,
            };
            s.noise
                .iter()
                .cloned()
                .chain(answer)
                .map(Reply::Hid)
                .collect()
        });
    }

    fn connect_with(
        pid: u16,
        script: Script,
        windows: bool,
        bulk: Result<(), &'static str>,
    ) -> (KrakenLcd, MockBus) {
        let bus = MockBus::new();
        play(&bus, script);
        let b = bus.clone();
        let open_bulk: BulkOpener = Box::new(move || match bulk {
            Ok(()) => Ok(Box::new(b.bulk()) as Box<dyn BulkIo>),
            Err(why) => Err(DeviceError::Io(why.into())),
        });
        let lcd = KrakenLcd::connect(
            find(pid).unwrap(),
            Box::new(bus.hid()),
            open_bulk,
            bus.clock(),
            meta(pid),
            windows,
        )
        .unwrap();
        (lcd, bus)
    }

    fn lcd(pid: u16) -> (KrakenLcd, MockBus) {
        connect_with(pid, script(pid), false, Ok(()))
    }

    /// A frame of `side` whose first pixels are `first`, the rest black.
    fn frame(side: u32, first: &[[u8; 3]]) -> Frame {
        let mut rgba = vec![0u8; side as usize * side as usize * 4];
        for (i, p) in first.iter().enumerate() {
            rgba[i * 4..i * 4 + 3].copy_from_slice(p);
            rgba[i * 4 + 3] = 255;
        }
        Frame::from_rgba(side, side, rgba).unwrap()
    }

    fn bulk(bus: &MockBus) -> Vec<Vec<u8>> {
        bus.bulk_writes()
            .into_iter()
            .map(|(ep, d)| {
                assert_eq!(ep, BULK_OUT);
                d
            })
            .collect()
    }

    fn start_of(kind: u8) -> Vec<u8> {
        pad(&[0x36, 0x01, 0x00, 0x01, kind], 64)
    }

    // ---- The table, and what is opened ----

    /// Changed in the third check (part 2, question 28): six Krakens with the Kraken
    /// Plus 360 RGB, which no public driver has; five now.
    #[test]
    fn the_table_holds_the_five_krakens_and_never_their_bootloaders_nor_the_plus_360() {
        let pids: Vec<u16> = SUPPORTED.iter().map(|e| e.pid).collect();
        assert_eq!(pids, [0x3008, 0x300E, 0x300C, 0x3012, 0x3014]);
        for e in SUPPORTED {
            assert_eq!((e.driver, e.vid), (DRIVER, NZXT));
            assert!(e.experimental && !e.usb_bulk);
            assert!(find(e.pid).is_some());
        }
        for never in [0x3011, 0x3015, 0x3016] {
            assert!(SUPPORTED.iter().all(|e| e.pid != never) && find(never).is_none());
        }
    }

    #[test]
    fn only_the_vendor_collection_of_a_kraken_is_opened_and_only_as_itself() {
        let entry = &SUPPORTED[3];
        assert_eq!(
            admit(NZXT, 0x3012, 0xFF00, 0x01, entry).unwrap().pid,
            0x3012
        );
        // Another collection, another id, another maker, the bootloader.
        assert!(admit(NZXT, 0x3012, 0x0001, 0x06, entry).is_err());
        assert!(admit(NZXT, 0x3012, 0xFF00, 0x02, entry).is_err());
        assert!(admit(NZXT, 0x3014, 0xFF00, 0x01, entry).is_err());
        assert!(admit(0x1E72, 0x3012, 0xFF00, 0x01, entry).is_err());
        assert!(admit(NZXT, 0x3011, 0xFF00, 0x01, entry).is_err());
        assert!(is_control_usage(0xFF00, 0x0001) && !is_control_usage(0xFF00, 0x0002));
    }

    #[test]
    fn the_frame_interface_is_the_one_cooler_or_the_one_with_its_serial_number() {
        fn serial<'a>(d: &'a (u8, Option<&'static str>)) -> Option<&'a str> {
            d.1
        }
        assert_eq!(pick(vec![(1, None)], serial, None), Some((1, None)));
        assert_eq!(
            pick(vec![(1, Some("A"))], serial, Some("B")),
            Some((1, Some("A")))
        );
        let two = vec![(1, Some("A")), (2, Some("B"))];
        assert_eq!(pick(two.clone(), serial, Some("B")), Some((2, Some("B"))));
        // Two coolers and no serial number, or one shared: can't tell, none.
        assert_eq!(pick(two, serial, None), None);
        assert_eq!(
            pick(vec![(1, Some("A")), (2, Some("A"))], serial, Some("A")),
            None
        );
        assert_eq!(
            pick(Vec::<(u8, Option<&str>)>::new(), serial, Some("A")),
            None
        );
    }

    // ---- Golden packets of section 13 ----

    #[test]
    fn golden_1_screen_information() {
        assert_eq!(
            parse_screen(&plus_screen()),
            Some(ScreenInfo {
                width: 240,
                height: 240,
                brightness: 60,
                orientation: 3
            })
        );
        assert_eq!(
            parse_screen(&elite_screen()),
            Some(ScreenInfo {
                width: 640,
                height: 640,
                brightness: 100,
                orientation: 0
            })
        );
        assert_eq!(parse_screen(&reply(SCREEN_REPLY, 1)[..26]), None);
        assert_eq!(parse_screen(&reply(BUILT_IN_REPLY, 1)), None);
        // The 2024 Plus: Candela's rotation starts at 270°, from its orientation.
        let mut sc = script(0x3014);
        sc.screen = Some(plus_screen());
        let (l, _) = connect_with(0x3014, sc, false, Ok(()));
        assert_eq!(l.info().firmware.as_deref(), Some("1.0.0"));
        assert_eq!((l.info().width, l.info().height), (240, 240));
        let rotation = &l.options()[0];
        assert_eq!(
            (rotation.value.as_str(), rotation.default.as_str()),
            (Some("270"), Some("270"))
        );
        assert!(
            l.capabilities()
                .notes
                .iter()
                .any(|n| n.contains("its brightness is 60 %"))
        );
        // The 2024 Elite: 0°.
        let mut sc = script(0x3012);
        sc.screen = Some(elite_screen());
        let (l, _) = connect_with(0x3012, sc, false, Ok(()));
        assert_eq!(l.options()[0].value, "0");
        assert!(l.capabilities().live.is_some());
    }

    #[test]
    fn golden_2_and_3_the_built_in_screen_and_the_cancel() {
        for windows in [false, true] {
            let (mut l, bus) = connect_with(0x3012, script(0x3012), windows, Ok(()));
            let len = if windows { 512 } else { 64 };
            bus.clear_events();
            l.set_mode(&LcdMode::Device).unwrap();
            assert_eq!(bus.hid_writes(), [pad(&[0x38, 0x01, 0x02, 0x00], len)]);
            bus.clear_events();
            l.set_mode(&LcdMode::Live).unwrap();
            assert_eq!(
                bus.hid_writes(),
                [pad(&[0x36, 0x03], len), pad(&[0x38, 0x01, 0x02, 0x00], len)]
            );
        }
    }

    #[test]
    fn golden_4_an_s2_frame_and_the_first_after_a_start_twice() {
        let (mut l, bus) = lcd(0x3014);
        assert_eq!(
            bus.hid_writes(),
            [pad(&[0x10, 0x01], 64), pad(&[0x30, 0x01], 64)]
        );
        bus.clear_events();
        // S2's start: the cancel alone, never the liquid-temperature mode (7.2).
        l.set_mode(&LcdMode::Live).unwrap();
        assert_eq!(bus.hid_writes(), [pad(&[0x36, 0x03], 64)]);
        bus.clear_events();
        let f = frame(
            240,
            &[
                [255, 0, 0],
                [0, 255, 0],
                [0, 0, 255],
                [255, 255, 255],
                [128, 128, 128],
            ],
        );
        l.show_frame(&f).unwrap();
        let one_frame = [start_of(0x06), pad(&[0x36, 0x02], 64)];
        assert_eq!(
            bus.hid_writes(),
            [one_frame.clone(), one_frame.clone()].concat()
        );
        let header = [
            0x12, 0xFA, 0x01, 0xE8, 0xAB, 0xCD, 0xEF, 0x98, 0x76, 0x54, 0x32, 0x10, 0x06, 0x00,
            0x00, 0x00, 0x00, 0xC2, 0x01, 0x00,
        ];
        let b = bulk(&bus);
        assert_eq!(b.len(), 4);
        for pair in b.chunks(2) {
            assert_eq!(pair[0], header);
            assert_eq!(pair[1].len(), 115_200);
            assert_eq!(
                pair[1][..10],
                [0xF8, 0x00, 0x07, 0xE0, 0x00, 0x1F, 0xFF, 0xFF, 0x84, 0x10]
            );
            assert!(pair[1][10..].iter().all(|&x| x == 0));
        }
        // The next frame once.
        bus.clear_events();
        l.show_frame(&f).unwrap();
        assert_eq!(bus.hid_writes(), one_frame);
        assert_eq!(bulk(&bus).len(), 2);
    }

    #[test]
    fn golden_5_an_s3_raw_frame() {
        let (mut l, bus) = lcd(0x3012);
        l.set_mode(&LcdMode::Live).unwrap();
        bus.clear_events();
        l.show_frame(&frame(640, &[[255, 0, 0], [0, 0, 255]]))
            .unwrap();
        assert_eq!(bus.hid_writes(), [start_of(0x09), pad(&[0x36, 0x02], 64)]);
        let b = bulk(&bus);
        assert_eq!(
            b[0],
            [
                0x12, 0xFA, 0x01, 0xE8, 0xAB, 0xCD, 0xEF, 0x98, 0x76, 0x54, 0x32, 0x10, 0x09, 0x00,
                0x00, 0x00, 0x00, 0xC0, 0x12, 0x00
            ]
        );
        // The data in CAM's transfers of 245,760 bytes, 1,228,800 in all; once.
        assert_eq!(
            b[1..].iter().map(Vec::len).collect::<Vec<_>>(),
            [245_760; 5]
        );
        assert_eq!(b[1][..6], [0x00, 0x00, 0xFF, 0xFF, 0x00, 0x00]);
        assert!(
            b[1][6..]
                .iter()
                .chain(b[2..].iter().flatten())
                .all(|&x| x == 0)
        );
    }

    /// Changed in the third check (part 2, question 28): golden packet 15, the Kraken
    /// Plus 360 RGB's frame, was sent here, with its skipped starts and its 30-byte
    /// header. No public driver has that cooler, so its screen is never opened.
    #[test]
    fn golden_15_the_kraken_plus_360_s_screen_is_never_opened() {
        assert!(find(0x3016).is_none());
        for entry in SUPPORTED {
            assert!(admit(NZXT, 0x3016, 0xFF00, 0x01, entry).is_err());
        }
    }

    // ---- Generations, sizes and the frame interface (sections 2.2 and 7.1) ----

    #[test]
    fn each_cooler_gets_the_path_of_its_generation() {
        for (pid, firmware, kind) in [
            (0x3008, Some([1, 4, 2]), None),
            (0x3008, Some([2, 0, 0]), None),
            (0x300E, Some([1, 1, 0]), None),
            (0x300E, Some([2, 0, 1]), Some(0x06)),
            (0x300E, Some([3, 0, 0]), None),
            (0x300E, None, None),
            (0x300C, Some([2, 1, 0]), Some(0x09)),
            (0x300C, Some([1, 0, 4]), None),
            (0x300C, None, None),
            (0x3012, Some([1, 2, 0]), Some(0x09)),
            (0x3012, None, Some(0x09)),
            (0x3014, Some([1, 0, 0]), Some(0x06)),
            (0x3014, None, Some(0x06)),
        ] {
            let mut sc = script(pid);
            sc.firmware = firmware;
            let opened = Arc::new(AtomicBool::new(false));
            let bus = MockBus::new();
            play(&bus, sc);
            let (b, o) = (bus.clone(), Arc::clone(&opened));
            let l = KrakenLcd::connect(
                find(pid).unwrap(),
                Box::new(bus.hid()),
                Box::new(move || {
                    o.store(true, Ordering::Relaxed);
                    Ok(Box::new(b.bulk()) as Box<dyn BulkIo>)
                }),
                bus.clock(),
                meta(pid),
                false,
            )
            .unwrap();
            let what = format!("{pid:04x} on {firmware:?}");
            assert_eq!(l.path.map(Path::kind), kind, "{what}");
            assert_eq!(l.gate.live.map(|(k, _)| k), kind, "{what}");
            // The frame interface is opened only for a live path.
            assert_eq!(opened.load(Ordering::Relaxed), kind.is_some(), "{what}");
            let caps = l.capabilities();
            assert_eq!(caps.live.is_some(), kind.is_some(), "{what}");
            assert!(caps.has_device_mode && !caps.can_turn_off, "{what}");
            assert_eq!(caps.brightness, kind.is_some(), "{what}");
            if kind.is_none() {
                assert!(l.why_not.is_some() && l.options().is_empty(), "{what}");
            }
        }
    }

    #[test]
    fn a_screen_of_another_size_or_without_its_information_gets_no_frames() {
        let mut sc = script(0x3012);
        sc.screen = Some(screen_of(480, 100, 0));
        let (mut l, bus) = connect_with(0x3012, sc, false, Ok(()));
        assert!(l.capabilities().live.is_none());
        assert!(
            l.capabilities()
                .notes
                .iter()
                .any(|n| n.contains("480 × 480"))
        );
        assert!(matches!(
            l.set_mode(&LcdMode::Live),
            Err(DeviceError::Unsupported(_))
        ));
        assert!(l.show_frame(&frame(640, &[])).is_err());
        l.set_mode(&LcdMode::Device).unwrap();
        assert!(bus.bulk_writes().is_empty());
        let mut sc = script(0x3014);
        sc.screen = None;
        let (l, _) = connect_with(0x3014, sc, false, Ok(()));
        assert!(l.capabilities().live.is_none());
        assert!(
            l.capabilities()
                .notes
                .iter()
                .any(|n| n.contains("screen information"))
        );
        // A square of another side.
        let mut sc = script(0x3014);
        let mut wide = screen_of(240, 100, 0);
        wide[20..22].copy_from_slice(&320u16.to_le_bytes());
        sc.screen = Some(wide);
        assert!(connect_with(0x3014, sc, false, Ok(())).0.path.is_none());
    }

    #[test]
    fn without_its_frame_interface_a_cooler_offers_its_built_in_screen() {
        for windows in [false, true] {
            let (mut l, bus) =
                connect_with(0x3014, script(0x3014), windows, Err("permission denied"));
            let caps = l.capabilities();
            assert!(caps.live.is_none() && caps.has_device_mode);
            let why = l.why_not.clone().unwrap();
            assert!(why.contains("permission denied"), "{why}");
            assert_eq!(why.contains("WinUSB"), windows, "{why}");
            assert!(caps.notes.contains(&why));
            l.set_mode(&LcdMode::Device).unwrap();
            assert!(
                matches!(l.set_mode(&LcdMode::Live), Err(DeviceError::Unsupported(w)) if w == why)
            );
            assert!(bus.hid_writes().iter().all(|w| w[0] != 0x36));
        }
    }

    #[test]
    fn a_frame_interface_another_program_holds_isnt_blamed_on_winusb() {
        let held = "opening USB device: in use by another program (NZXT CAM may hold the cooler; \
                    quit it and retry)";
        assert!(held.contains(crate::transport::usb::IN_USE));
        let (l, _) = connect_with(0x3014, script(0x3014), true, Err(held));
        let why = l.why_not.clone().unwrap();
        assert!(why.contains("in use by another program") && why.contains("NZXT CAM"), "{why}");
        assert!(!why.contains("WinUSB"), "{why}");
    }

    #[test]
    fn only_the_kraken_z_never_needs_its_frame_interface() {
        let users: Vec<u16> =
            SUPPORTED.iter().map(|e| e.pid).filter(|&p| may_use_frame_interface(p)).collect();
        assert_eq!(users, [0x300E, 0x300C, 0x3012, 0x3014]);
        assert!(!may_use_frame_interface(0x3011), "a bootloader is no model");
    }

    #[test]
    fn s1_coolers_get_reads_and_their_built_in_screen_only() {
        for pid in [0x3008, 0x300E] {
            let mut sc = script(pid);
            sc.firmware = Some([1, 1, 0]);
            let (mut l, bus) = connect_with(pid, sc, false, Ok(()));
            let caps = l.capabilities();
            assert!(caps.live.is_none() && !caps.brightness && caps.keepalive_ms.is_none());
            assert!(caps.notes.iter().any(|n| n.contains("may be flash")));
            assert!(matches!(
                l.set_mode(&LcdMode::Live),
                Err(DeviceError::Unsupported(_))
            ));
            assert!(matches!(
                l.show_frame(&frame(240, &[])),
                Err(DeviceError::Unsupported(_))
            ));
            assert!(l.set_brightness(50).is_err());
            assert!(l.set_mode(&LcdMode::Off).is_err());
            l.set_mode(&LcdMode::Device).unwrap();
            l.keepalive().unwrap();
            l.stop().unwrap();
            assert_eq!(
                bus.hid_writes(),
                [
                    pad(&[0x10, 0x01], 64),
                    pad(&[0x30, 0x01], 64),
                    pad(&BUILT_IN, 64)
                ]
            );
            assert_eq!(l.info().shape, LcdShape::Round);
        }
    }

    // ---- Replies on the shared collection (section 3) ----

    #[test]
    fn the_replies_are_found_among_statuses_acknowledgements_and_the_coolings_replies() {
        let mut sc = script(0x3014);
        // Before every answer: statuses, acknowledgements to the cooling and
        // lighting messages, the cooling driver's replies.
        sc.noise = vec![
            status(),
            ff(0x01, [0x72, 0x01]),
            ff(0x01, [0x26, 0x14]),
            pad(&[0x21, 0x03], 64),
            pad(&[0x75, 0x01], 64),
            ff(0x02, [0x32, 0x02]),
        ];
        let (mut l, bus) = connect_with(0x3014, sc, false, Ok(()));
        assert!(l.capabilities().live.is_some());
        l.set_mode(&LcdMode::Live).unwrap();
        // A stale, refused answer queued before a start is thrown away first.
        bus.push_hid(reply(START_REPLY, 0x05));
        bus.push_hid(status());
        l.show_frame(&frame(240, &[])).unwrap();
        assert_eq!(bulk(&bus).len(), 4);
        // Not even 200 statuses in a row hide an answer.
        let mut sc = script(0x3012);
        sc.noise = vec![status(); 200];
        let (mut l, bus) = connect_with(0x3012, sc, false, Ok(()));
        l.set_mode(&LcdMode::Live).unwrap();
        l.show_frame(&frame(640, &[])).unwrap();
        assert_eq!(bulk(&bus).len(), 6);
    }

    // ---- Failures (7.3) ----

    #[test]
    fn an_unfinished_transfer_on_s2_is_cancelled_and_started_again_once() {
        let mut sc = script(0x3014);
        sc.starts = VecDeque::from([Some(UNFINISHED)]);
        let (mut l, bus) = connect_with(0x3014, sc, false, Ok(()));
        l.set_mode(&LcdMode::Live).unwrap();
        bus.clear_events();
        l.show_frame(&frame(240, &[])).unwrap();
        let end = pad(&[0x36, 0x02], 64);
        assert_eq!(
            bus.hid_writes(),
            [
                start_of(0x06),
                pad(&CANCEL, 64),
                start_of(0x06),
                end.clone(),
                start_of(0x06),
                end
            ]
        );
        // Twice: the stream stops, back to the built-in screen.
        let mut sc = script(0x3014);
        sc.starts = VecDeque::from([Some(UNFINISHED), Some(UNFINISHED)]);
        let (mut l, bus) = connect_with(0x3014, sc, false, Ok(()));
        l.set_mode(&LcdMode::Live).unwrap();
        bus.clear_events();
        assert!(l.show_frame(&frame(240, &[])).is_err());
        assert_eq!(
            bus.hid_writes(),
            [
                start_of(0x06),
                pad(&CANCEL, 64),
                start_of(0x06),
                pad(&CANCEL, 64),
                pad(&BUILT_IN, 64)
            ]
        );
        assert!(bus.bulk_writes().is_empty());
        // 15 on S3 isn't retried.
        let mut sc = script(0x3012);
        sc.starts = VecDeque::from([Some(UNFINISHED)]);
        let (mut l, bus) = connect_with(0x3012, sc, false, Ok(()));
        l.set_mode(&LcdMode::Live).unwrap();
        bus.clear_events();
        assert!(l.show_frame(&frame(640, &[])).is_err());
        assert_eq!(
            bus.hid_writes(),
            [start_of(0x09), pad(&CANCEL, 64), pad(&BUILT_IN, 64)]
        );
    }

    #[test]
    fn a_refused_or_unanswered_start_falls_back_until_live_mode_is_chosen_again() {
        for (pid, answer) in [(0x3012, Some(0x05)), (0x3014, None), (0x300C, Some(0x00))] {
            let mut sc = script(pid);
            sc.starts = VecDeque::from([answer]);
            let (mut l, bus) = connect_with(pid, sc, false, Ok(()));
            let side = find(pid).unwrap().side;
            l.set_mode(&LcdMode::Live).unwrap();
            bus.clear_events();
            let t0 = bus.elapsed();
            let err = l.show_frame(&frame(side, &[])).unwrap_err().to_string();
            assert!(err.contains("liquid temperature"), "{err}");
            if answer.is_none() {
                assert!(bus.elapsed() - t0 >= REPLY_WAIT);
            }
            let w = bus.hid_writes();
            assert_eq!(w[w.len() - 2..], [pad(&CANCEL, 64), pad(&BUILT_IN, 64)]);
            assert_eq!(l.mode(), Some(LcdMode::Device));
            // No frame goes out, not even from the keepalive…
            bus.clear_events();
            assert!(l.show_frame(&frame(side, &[])).is_err());
            l.keepalive().unwrap();
            assert!(bus.hid_writes().is_empty() && bus.bulk_writes().is_empty());
            // …until live mode is chosen again.
            l.set_mode(&LcdMode::Live).unwrap();
            l.show_frame(&frame(side, &[])).unwrap();
            assert!(!bus.bulk_writes().is_empty());
        }
    }

    #[test]
    fn an_end_not_taken_falls_back_too() {
        for answer in [None, Some(0x05)] {
            let mut sc = script(0x3012);
            sc.ends = VecDeque::from([answer]);
            let (mut l, bus) = connect_with(0x3012, sc, false, Ok(()));
            l.set_mode(&LcdMode::Live).unwrap();
            bus.clear_events();
            assert!(l.show_frame(&frame(640, &[])).is_err());
            let w = bus.hid_writes();
            assert_eq!(
                w,
                [
                    start_of(0x09),
                    pad(&END, 64),
                    pad(&CANCEL, 64),
                    pad(&BUILT_IN, 64)
                ]
            );
            assert_eq!(l.mode(), Some(LcdMode::Device));
        }
    }

    #[test]
    fn a_transfer_cut_off_is_cancelled_and_the_next_frame_starts_afresh() {
        let (mut l, bus) = lcd(0x3014);
        l.set_mode(&LcdMode::Live).unwrap();
        bus.clear_events();
        bus.fail_bulk_writes(1, Fail::Stall);
        assert!(l.show_frame(&frame(240, &[])).is_err());
        assert_eq!(bus.hid_writes(), [start_of(0x06), pad(&CANCEL, 64)]);
        assert_eq!(l.mode(), Some(LcdMode::Live));
        // A short write too.
        bus.clear_events();
        bus.fail_bulk_writes(1, Fail::Short(10));
        assert!(l.show_frame(&frame(240, &[])).is_err());
        assert_eq!(bus.hid_writes()[1..], [pad(&CANCEL, 64)]);
        // Then frames go again, the first after the start still twice.
        bus.clear_events();
        l.show_frame(&frame(240, &[])).unwrap();
        assert_eq!(bulk(&bus).len(), 4);
        // Unplugged: no cancel, the error goes up as it is.
        bus.clear_events();
        bus.fail_bulk_writes(1, Fail::Disconnected);
        assert!(matches!(
            l.show_frame(&frame(240, &[])),
            Err(DeviceError::Disconnected)
        ));
        assert_eq!(bus.hid_writes(), [start_of(0x06)]);
    }

    #[test]
    fn a_failed_start_or_end_message_costs_one_frame() {
        // The start doesn't get out: cancelled, and the next frame goes.
        let (mut l, bus) = lcd(0x3012);
        l.set_mode(&LcdMode::Live).unwrap();
        bus.clear_events();
        bus.fail_hid_writes(1, Fail::Timeout);
        assert!(l.show_frame(&frame(640, &[])).is_err());
        assert_eq!(bus.hid_writes(), [start_of(0x09), pad(&CANCEL, 64)]);
        assert_eq!(l.mode(), Some(LcdMode::Live));
        l.show_frame(&frame(640, &[])).unwrap();
        // The cancel fails too: it goes again before the next frame's start.
        bus.clear_events();
        bus.fail_hid_writes(2, Fail::Timeout);
        assert!(l.show_frame(&frame(640, &[])).is_err());
        l.show_frame(&frame(640, &[])).unwrap();
        assert_eq!(
            bus.hid_writes(),
            [
                start_of(0x09),
                pad(&CANCEL, 64),
                pad(&CANCEL, 64),
                start_of(0x09),
                pad(&END, 64)
            ]
        );
        // The end doesn't get out.
        let b = bus.clone();
        let mut armed = true;
        bus.respond(move |e| match e {
            Event::BulkWrite { data, .. } => {
                if data.len() != HEADER_LEN && std::mem::take(&mut armed) {
                    b.fail_hid_writes(1, Fail::Timeout);
                }
                Vec::new()
            }
            Event::HidWrite(r) => vec![Reply::Hid(match r[1] {
                0x03 => reply(CANCEL_REPLY, ACCEPTED),
                0x01 => reply(START_REPLY, ACCEPTED),
                _ => reply(END_REPLY, ACCEPTED),
            })],
            _ => Vec::new(),
        });
        bus.clear_events();
        assert!(l.show_frame(&frame(640, &[])).is_err());
        assert_eq!(
            bus.hid_writes(),
            [start_of(0x09), pad(&END, 64), pad(&CANCEL, 64)]
        );
        l.show_frame(&frame(640, &[])).unwrap();
        // Unplugged: no cancel.
        bus.clear_events();
        bus.fail_hid_writes(1, Fail::Disconnected);
        assert!(matches!(
            l.show_frame(&frame(640, &[])),
            Err(DeviceError::Disconnected)
        ));
        assert_eq!(bus.hid_writes(), [start_of(0x09)]);
    }

    #[test]
    fn a_halt_of_the_frame_endpoint_is_cleared_once_the_transfer_is_cancelled() {
        let writes = |bus: &MockBus| -> Vec<Event> {
            bus.events()
                .into_iter()
                .filter(|e| !matches!(e, Event::HidRead { .. }))
                .collect()
        };
        let (mut l, bus) = lcd(0x3014);
        bus.clear_events();
        let cancel_then_clear = [
            Event::HidWrite(pad(&CANCEL, 64)),
            Event::ClearHalt(BULK_OUT),
        ];
        // At the start of the live mode (a halt left from before), after its cancel.
        l.set_mode(&LcdMode::Live).unwrap();
        assert_eq!(writes(&bus), cancel_then_clear);
        // After a stall.
        bus.clear_events();
        bus.fail_bulk_writes(1, Fail::Stall);
        assert!(l.show_frame(&frame(240, &[])).is_err());
        let w = writes(&bus);
        assert_eq!(w[w.len() - 2..], cancel_then_clear);
        // Frames that go well clear nothing.
        bus.clear_events();
        l.show_frame(&frame(240, &[])).unwrap();
        assert!(!writes(&bus).contains(&Event::ClearHalt(BULK_OUT)));
    }

    // ---- The gates (section 11) ----

    fn gate(live: Option<Path>, side: u32, len: usize) -> Gate {
        let mut g = Gate::new(len);
        g.live = live.map(|p| (p.kind(), p.frame_bytes(side)));
        g
    }

    /// Opens the way to a header: a start, and the cooler's acceptance.
    fn accepted_gate(path: Path, side: u32) -> Gate {
        let mut g = gate(Some(path), side, 64);
        g.check_hid(&start_of(path.kind())).unwrap();
        assert!(g.accepted(&reply(START_REPLY, ACCEPTED)));
        g
    }

    #[test]
    fn the_hid_gate_lets_out_the_requests_of_section_6_and_nothing_else() {
        for (live, side) in [
            (None, 320),
            (Some(Path::Rgb565), 240),
            (Some(Path::Bgr), 640),
        ] {
            for len in [64, 512] {
                // Every two-byte request: only the reads, and with a live path the cancel.
                for a in 0..=255u8 {
                    for b in 0..=255u8 {
                        let mut g = gate(live, side, len);
                        let ok = g.check_hid(&pad(&[a, b], len)).is_ok();
                        let want = [a, b] == FIRMWARE
                            || [a, b] == SCREEN
                            || ([a, b] == CANCEL && live.is_some());
                        assert_eq!(ok, want, "{a:02X} {b:02X} with {live:?}");
                    }
                }
                // The screen commands with every value of their argument bytes.
                for x in 0..=255u8 {
                    for y in [0x00, 0x01, 0x02, 0x04, 0x06, 0x08, 0x09, 0xFF] {
                        let mut g = gate(live, side, len);
                        assert_eq!(
                            g.check_hid(&pad(&[0x38, 0x01, x, y], len)).is_ok(),
                            (x, y) == (0x02, 0x00),
                            "38 01 {x:02X} {y:02X}"
                        );
                        let mut g = gate(live, side, len);
                        let start_ok = g.check_hid(&pad(&[0x36, 0x01, 0x00, y, x], len)).is_ok();
                        assert_eq!(
                            start_ok,
                            y == 0x01 && live.is_some_and(|p| p.kind() == x),
                            "36 01 00 {y:02X} {x:02X}"
                        );
                        let mut g = gate(live, side, len);
                        assert!(
                            g.check_hid(&pad(&[0x36, 0x01, x, y], len)).is_err()
                                || (x, y) == (0x00, 0x01)
                        );
                        let mut g = gate(live, side, len);
                        assert!(
                            g.check_hid(&pad(&[0x30, x, y], len)).is_ok()
                                == ((x, y) == (0x01, 0x00))
                        );
                    }
                }
                // Reports of the other length never pass.
                let other = if len == 64 { 512 } else { 64 };
                let mut g = gate(live, side, len);
                assert!(g.check_hid(&pad(&FIRMWARE, other)).is_err());
                assert!(g.check_hid(&pad(&FIRMWARE, len + 1)).is_err());
                // Anything after the message's bytes: refused.
                let mut r = pad(&BUILT_IN, len);
                r[len - 1] = 1;
                assert!(g.check_hid(&r).is_err());
            }
        }
    }

    #[test]
    fn the_hid_gate_keeps_a_frames_steps_in_order() {
        let mut g = gate(Some(Path::Bgr), 640, 64);
        // The end only after the data; nothing but the cancel while a frame is under way.
        assert!(g.check_hid(&pad(&END, 64)).is_err());
        g.check_hid(&start_of(0x09)).unwrap();
        for m in [
            &start_of(0x09),
            &pad(&END, 64),
            &pad(&BUILT_IN, 64),
            &pad(&SCREEN, 64),
            &pad(&FIRMWARE, 64),
        ] {
            assert!(g.clone_step_check(m).is_err(), "{:02X?}", &m[..5]);
        }
        assert!(g.accepted(&reply(START_REPLY, ACCEPTED)));
        assert!(g.check_hid(&pad(&END, 64)).is_err());
        g.check_bulk(&header(0x09, 1_228_800)).unwrap();
        g.check_bulk(&vec![0; 1_228_800]).unwrap();
        g.check_hid(&pad(&END, 64)).unwrap();
        assert_eq!(g.step, Step::Idle);
        g.check_hid(&pad(&BUILT_IN, 64)).unwrap();
        // The cancel at any step, and after it a new start.
        g.check_hid(&start_of(0x09)).unwrap();
        g.check_hid(&pad(&CANCEL, 64)).unwrap();
        g.check_hid(&start_of(0x09)).unwrap();
    }

    impl Gate {
        /// Checks `report` on a copy, leaving this gate as it is.
        fn clone_step_check(&self, report: &[u8]) -> Result<(), String> {
            let mut g = Gate {
                report_len: self.report_len,
                live: self.live,
                step: self.step,
            };
            g.check_hid(report)
        }
    }

    #[test]
    fn section_11_never_passes_the_hid_gate() {
        let forbidden: &[&[u8]] = &[
            // Slots: query, create, delete, write into, show.
            &[0x30, 0x04, 0x00],
            &[0x30, 0x04, 0x0F],
            &[0x32, 0x01, 0x00],
            &[0x32, 0x01, 0x03, 0x00, 0x10],
            &[0x32, 0x02, 0x00],
            &[0x32, 0x02, 0x0F],
            &[0x36, 0x01, 0x02],
            &[0x36, 0x01, 0x05, 0x01, 0x09],
            &[0x36, 0x01, 0x00, 0x00],
            &[0x36, 0x01, 0x00, 0x00, 0x01],
            &[0x36, 0x01, 0x00, 0x01, 0x01],
            &[0x36, 0x01, 0x00, 0x01, 0x02],
            &[0x36, 0x01, 0x00, 0x01, 0x08],
            &[0x36, 0x02, 0x03],
            &[0x38, 0x01, 0x04, 0x00],
            &[0x38, 0x01, 0x04, 0x05],
            // Unknown screen modes and commands, the screen's settings.
            &[0x38, 0x01, 0x00, 0x00],
            &[0x38, 0x01, 0x01, 0x02],
            &[0x38, 0x01, 0x05, 0x00],
            &[0x36, 0x04],
            &[0x30, 0x02, 0x01, 0x64, 0x00, 0x00, 0x01, 0x00],
            &[0x30, 0x02, 0x01, 0x32],
            &[0x30, 0x02, 0x00, 0x00, 0x00, 0x00, 0x1E],
            // Lighting, effects, hub starts, duty tables, part 1's start and status.
            &[0x26, 0x04, 0x01, 0x00],
            &[0x26, 0x06, 0x01, 0x00, 0x01],
            &[0x26, 0x14, 0x01, 0x01],
            &[0x2A, 0x04, 0x01, 0x01],
            &[0x22, 0x10, 0x01, 0x00],
            &[0x22, 0x11, 0x01, 0x00],
            &[0x22, 0xA0, 0x01, 0x00],
            &[0x66, 0x01],
            &[0x60, 0x03],
            &[0x72, 0x01, 0x00, 0x00, 0x1E],
            &[0x72, 0x02, 0x00, 0x00, 0x1E],
            &[0x70, 0x02, 0x01, 0xB8, 0x0B],
            &[0x74, 0x01],
            &[0x10, 0x02],
            &[0x20, 0x03],
        ];
        for (live, side) in [
            (None, 320),
            (Some(Path::Rgb565), 240),
            (Some(Path::Bgr), 640),
        ] {
            for len in [64, 512] {
                for m in forbidden {
                    // Idle, and at every step of a frame.
                    let mut g = gate(live, side, len);
                    assert!(g.check_hid(&pad(m, len)).is_err(), "{m:02X?}");
                    if let Some(p) = live {
                        let mut g = accepted_gate(p, side);
                        g.report_len = len;
                        assert!(g.check_hid(&pad(m, len)).is_err(), "{m:02X?}");
                        g.check_bulk(&header(p.kind(), p.frame_bytes(side)))
                            .unwrap();
                        assert!(g.check_hid(&pad(m, len)).is_err(), "{m:02X?}");
                        g.check_bulk(&vec![0; p.frame_bytes(side)]).unwrap();
                        assert!(g.check_hid(&pad(m, len)).is_err(), "{m:02X?}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_bulk_gate_lets_out_a_header_only_after_an_accepted_start_and_never_a_slot_type() {
        let size = Path::Bgr.frame_bytes(640);
        // No live path: nothing at all.
        let mut g = gate(None, 640, 64);
        assert!(g.check_bulk(&header(0x09, size)).is_err());
        // No start, or a start not accepted (yet, or refused): no header.
        let mut g = gate(Some(Path::Bgr), 640, 64);
        assert!(g.check_bulk(&header(0x09, size)).is_err());
        g.check_hid(&start_of(0x09)).unwrap();
        assert!(g.check_bulk(&header(0x09, size)).is_err());
        for refusal in [
            reply(START_REPLY, 0x05),
            reply(START_REPLY, UNFINISHED),
            reply(END_REPLY, ACCEPTED),
            reply(START_REPLY, ACCEPTED)[..14].to_vec(),
        ] {
            assert!(!g.accepted(&refusal));
            assert!(g.check_bulk(&header(0x09, size)).is_err());
        }
        // Accepted: only this screen's type and size, as 20 bytes.
        for kind in [0x01, 0x02, 0x05, 0x06, 0x08, 0x00, 0xFF] {
            let mut g = accepted_gate(Path::Bgr, 640);
            assert!(
                g.check_bulk(&header(kind, size)).is_err(),
                "type {kind:02X}"
            );
        }
        for (kind, n) in [(0x01, 1000), (0x02, 409_600), (0x08, 8_616)] {
            let mut g = accepted_gate(Path::Bgr, 640);
            assert!(g.check_bulk(&header(kind, n)).is_err(), "type {kind:02X}");
        }
        let mut g = accepted_gate(Path::Bgr, 640);
        assert!(g.check_bulk(&header(0x09, size - 1)).is_err());
        assert!(g.check_bulk(&pad(&header(0x09, size), 512)).is_err());
        assert!(g.check_bulk(&vec![0; size]).is_err());
        g.check_bulk(&header(0x09, size)).unwrap();
        // Then exactly the data announced, in any split; no second header.
        assert!(g.check_bulk(&[]).is_err());
        assert!(g.check_bulk(&vec![0; size + 1]).is_err());
        g.check_bulk(&vec![0; CHUNK]).unwrap();
        assert!(
            g.check_bulk(&header(0x09, size)).is_ok(),
            "20 bytes of data are data"
        );
        g.check_bulk(&vec![0; size - CHUNK - HEADER_LEN]).unwrap();
        assert!(g.check_bulk(&[0]).is_err());
        assert!(g.check_bulk(&header(0x09, size)).is_err());
        // S2: type 06 and 115,200 bytes only.
        let mut g = accepted_gate(Path::Rgb565, 240);
        assert!(
            g.check_bulk(&header(0x09, Path::Bgr.frame_bytes(240)))
                .is_err()
        );
        let mut g = accepted_gate(Path::Rgb565, 240);
        g.check_bulk(&header(0x06, 115_200)).unwrap();
        g.check_bulk(&vec![0; 115_200]).unwrap();
        assert_eq!(g.step, Step::Sent);
    }

    #[test]
    fn every_write_of_every_sequence_is_one_of_section_6() {
        for pid in [0x3008, 0x300E, 0x300C, 0x3012, 0x3014] {
            for windows in [false, true] {
                let len = if find(pid).unwrap().long && windows {
                    512
                } else {
                    64
                };
                let mut sc = script(pid);
                sc.starts =
                    VecDeque::from([Some(ACCEPTED), Some(UNFINISHED), Some(ACCEPTED), None]);
                let (mut l, bus) = connect_with(pid, sc, windows, Ok(()));
                let side = l.info().width;
                let _ = l.set_mode(&LcdMode::Device);
                let _ = l.set_mode(&LcdMode::Live);
                for _ in 0..4 {
                    let _ = l.show_frame(&frame(side, &[[1, 2, 3]]));
                }
                let _ = l.set_mode(&LcdMode::Live);
                let _ = l.show_frame(&frame(side, &[]));
                bus.clock().sleep(RESEND_AFTER);
                let _ = l.keepalive();
                let _ = l.set_brightness(30);
                let _ = l.set_mode(&LcdMode::Off);
                let _ = l.set_mode(&LcdMode::BuiltinWallpaper { index: 0 });
                let _ = l.set_mode(&LcdMode::FlashImage { slot: 0 });
                let _ = l.stop();
                let kind = l.path.map(Path::kind);
                let mut allowed = vec![pad(&FIRMWARE, len), pad(&SCREEN, len), pad(&BUILT_IN, len)];
                if let Some(k) = kind {
                    allowed.extend([
                        pad(&CANCEL, len),
                        pad(&[0x36, 0x01, 0x00, 0x01, k], len),
                        pad(&END, len),
                    ]);
                }
                for w in bus.hid_writes() {
                    assert!(allowed.contains(&w), "{pid:04x}: {:02X?}", &w[..8]);
                }
                let size = kind.map(|_| l.path.unwrap().frame_bytes(side));
                for b in bulk(&bus) {
                    let (Some(k), Some(size)) = (kind, size) else {
                        panic!("{pid:04x}: frame data without a live path");
                    };
                    assert!(
                        b == header(k, size) || (b.len() <= CHUNK && b.len() != HEADER_LEN),
                        "{pid:04x}"
                    );
                }
            }
        }
    }

    // ---- Sharing the cooler with its lighting (7.3 step 5) ----

    #[test]
    fn a_frame_holds_its_units_lock_from_its_start_to_its_end() {
        let bus = MockBus::new();
        let m = meta(0x3012);
        let unit = m.unit.clone();
        play(&bus, script(0x3012));
        let held = Arc::new(Mutex::new(Vec::new()));
        // Record, at every write, whether the unit's lock is taken.
        let (h, u) = (Arc::clone(&held), unit.clone());
        let inner = Mutex::new(script(0x3012));
        bus.respond(move |e| {
            let taken = matches!(frame_lock(&u).try_lock(), Err(TryLockError::WouldBlock));
            let what = match e {
                Event::HidWrite(r) => format!("{:02X} {:02X}", r[0], r[1]),
                Event::BulkWrite { .. } => "bulk".into(),
                _ => return Vec::new(),
            };
            h.lock().unwrap().push((what, taken));
            let Event::HidWrite(r) = e else {
                return Vec::new();
            };
            let s = inner.lock().unwrap();
            let answer = match (r[0], r[1]) {
                (0x10, 0x01) => s.firmware.map(firmware_reply),
                (0x30, 0x01) => s.screen.clone(),
                (0x36, 0x03) => Some(reply(CANCEL_REPLY, ACCEPTED)),
                (0x38, 0x01) => Some(reply(BUILT_IN_REPLY, ACCEPTED)),
                (0x36, 0x01) => Some(reply(START_REPLY, ACCEPTED)),
                (0x36, 0x02) => Some(reply(END_REPLY, ACCEPTED)),
                _ => None,
            };
            answer.into_iter().map(Reply::Hid).collect()
        });
        let b = bus.clone();
        let mut l = KrakenLcd::connect(
            find(0x3012).unwrap(),
            Box::new(bus.hid()),
            Box::new(move || Ok(Box::new(b.bulk()) as Box<dyn BulkIo>)),
            bus.clock(),
            m,
            false,
        )
        .unwrap();
        l.set_mode(&LcdMode::Live).unwrap();
        l.show_frame(&frame(640, &[])).unwrap();
        let log = held.lock().unwrap().clone();
        let in_frame: Vec<bool> = log
            .iter()
            .filter(|(w, _)| matches!(w.as_str(), "36 01" | "36 02" | "bulk"))
            .map(|(_, t)| *t)
            .collect();
        assert_eq!(in_frame.len(), 8);
        assert!(in_frame.iter().all(|t| *t), "{log:?}");
        // Free between frames: the cooling and lighting driver's messages get through.
        assert!(
            log.iter()
                .filter(|(w, _)| w == "36 03" || w == "38 01")
                .all(|(_, t)| !t)
        );
        assert!(frame_lock(&unit).try_lock().is_ok());
        assert!(last_frame_end(&unit).is_some(), "its end is noted");
    }

    /// Review of the third check (part 1, question 28; part 2, question 31): before a
    /// frame takes the lock, a duty table that waits for it goes first, 50 ms at most;
    /// and the frame's end is noted when it lets the lock go, as the 2024 Elite's
    /// colours wait half a second after it.
    #[test]
    fn a_frame_lets_a_waiting_duty_table_go_first_and_notes_its_end() {
        let bus = MockBus::new();
        play(&bus, script(0x3012));
        let m = meta(0x3012);
        let unit = m.unit.clone();
        let b = bus.clone();
        let mut l = KrakenLcd::connect(
            find(0x3012).unwrap(),
            Box::new(bus.hid()),
            Box::new(move || Ok(Box::new(b.bulk()) as Box<dyn BulkIo>)),
            bus.clock(),
            m,
            false,
        )
        .unwrap();
        l.set_mode(&LcdMode::Live).unwrap();
        assert!(last_frame_end(&unit).is_none());
        // Taken before the flag: the frame can't start before TABLE_TURN after it,
        // however busy the machine is.
        let started = Instant::now();
        table_waiting(&unit);
        l.show_frame(&frame(640, &[])).unwrap();
        let took = started.elapsed();
        assert!(took >= TABLE_TURN, "{took:?}");
        let ended = last_frame_end(&unit).expect("its end is noted");
        assert!(ended >= started + TABLE_TURN);
        // The next frame's end is noted too.
        l.show_frame(&frame(640, &[[255, 255, 255]])).unwrap();
        assert!(last_frame_end(&unit).unwrap() > ended);
    }

    #[test]
    fn a_frame_waits_while_the_cooling_and_lighting_driver_holds_the_lock() {
        let bus = MockBus::new();
        play(&bus, script(0x3012));
        let m = meta(0x3012);
        let lock = frame_lock(&m.unit);
        let b = bus.clone();
        let mut l = KrakenLcd::connect(
            find(0x3012).unwrap(),
            Box::new(bus.hid()),
            Box::new(move || Ok(Box::new(b.bulk()) as Box<dyn BulkIo>)),
            bus.clock(),
            m,
            false,
        )
        .unwrap();
        l.set_mode(&LcdMode::Live).unwrap();
        bus.clear_events();
        let lighting = lock.lock().unwrap();
        let screen = std::thread::spawn(move || {
            l.show_frame(&frame(640, &[])).unwrap();
            l
        });
        std::thread::sleep(Duration::from_millis(50));
        assert!(
            bus.hid_writes().is_empty(),
            "no frame while its colours or a duty table go out"
        );
        drop(lighting);
        screen.join().unwrap();
        assert_eq!(bus.hid_writes(), [start_of(0x09), pad(&END, 64)]);
    }

    // ---- Rotation, brightness, keepalive, stop and wake ----

    #[test]
    fn frames_are_turned_and_dimmed_in_software() {
        let mut sc = script(0x3014);
        sc.screen = Some(plus_screen());
        let (mut l, bus) = connect_with(0x3014, sc, false, Ok(()));
        l.set_mode(&LcdMode::Live).unwrap();
        // Orientation 3: turned 270° clockwise, the top-left pixel goes bottom-left.
        bus.clear_events();
        l.show_frame(&frame(240, &[[255, 0, 0]])).unwrap();
        let data = &bulk(&bus)[1];
        let bottom_left = 239 * 240 * 2;
        assert_eq!(data[bottom_left..bottom_left + 2], [0xF8, 0x00]);
        assert_eq!(data[..2], [0x00, 0x00]);
        // The user's rotation instead, and half brightness: white becomes mid grey.
        l.set_option("rotation", &serde_json::json!("0")).unwrap();
        l.set_brightness(50).unwrap();
        bus.clear_events();
        l.show_frame(&frame(240, &[[255, 255, 255]])).unwrap();
        assert_eq!(bulk(&bus)[1][..2], [0x84, 0x10]);
        assert!(l.set_option("rotation", &serde_json::json!("45")).is_err());
        // Never the screen's own setting (`30 02`).
        assert!(bus.hid_writes().iter().all(|w| w[0] != 0x30));
        // Frames of another size are fitted.
        bus.clear_events();
        l.show_frame(&Frame::solid(480, 480, [255, 255, 255]))
            .unwrap();
        assert_eq!(bulk(&bus)[1].len(), 115_200);
    }

    #[test]
    fn the_last_frame_goes_again_after_a_second_without_a_new_one() {
        let (mut l, bus) = lcd(0x3012);
        assert_eq!(l.capabilities().keepalive_ms, Some(1000));
        l.keepalive().unwrap();
        l.set_mode(&LcdMode::Live).unwrap();
        l.show_frame(&frame(640, &[[255, 255, 255]])).unwrap();
        bus.clear_events();
        l.keepalive().unwrap();
        assert!(bus.hid_writes().is_empty());
        bus.clock().sleep(RESEND_AFTER);
        l.keepalive().unwrap();
        assert_eq!(bus.hid_writes(), [start_of(0x09), pad(&END, 64)]);
        assert_eq!(bulk(&bus)[1][..3], [0xFF, 0xFF, 0xFF]);
        // A new brightness shows at once.
        bus.clear_events();
        l.set_brightness(0).unwrap();
        l.keepalive().unwrap();
        assert_eq!(bulk(&bus)[1][..3], [0, 0, 0]);
        // Not outside live mode.
        l.set_mode(&LcdMode::Device).unwrap();
        bus.clear_events();
        bus.clock().sleep(RESEND_AFTER);
        l.keepalive().unwrap();
        assert!(bus.hid_writes().is_empty());
    }

    #[test]
    fn stop_cancels_what_may_be_unfinished_and_shows_the_built_in_screen() {
        // After whole frames: the built-in screen only.
        let (mut l, bus) = lcd(0x3012);
        l.set_mode(&LcdMode::Live).unwrap();
        l.show_frame(&frame(640, &[])).unwrap();
        bus.clear_events();
        l.stop().unwrap();
        assert_eq!(bus.hid_writes(), [pad(&BUILT_IN, 64)]);
        assert_eq!(l.mode(), None);
        // A transfer cut off whose cancel went unanswered: cancel again first.
        let mut sc = script(0x3014);
        sc.cancels = VecDeque::from([Some(ACCEPTED), None]);
        let (mut l, bus) = connect_with(0x3014, sc, false, Ok(()));
        l.set_mode(&LcdMode::Live).unwrap();
        bus.fail_bulk_writes(1, Fail::Timeout);
        assert!(l.show_frame(&frame(240, &[])).is_err());
        bus.clear_events();
        l.stop().unwrap();
        assert_eq!(bus.hid_writes(), [pad(&CANCEL, 64), pad(&BUILT_IN, 64)]);
        // Showing the built-in screen already: nothing.
        let (mut l, bus) = lcd(0x300E);
        l.set_mode(&LcdMode::Device).unwrap();
        bus.clear_events();
        l.stop().unwrap();
        assert!(bus.hid_writes().is_empty());
    }

    #[test]
    fn after_a_stop_and_a_start_the_first_s2_frame_goes_twice_again() {
        let (mut l, bus) = lcd(0x300E);
        l.set_mode(&LcdMode::Live).unwrap();
        l.show_frame(&frame(240, &[])).unwrap();
        l.show_frame(&frame(240, &[])).unwrap();
        l.stop().unwrap();
        l.start().unwrap();
        assert_eq!(l.mode(), None);
        bus.clear_events();
        l.set_mode(&LcdMode::Live).unwrap();
        l.show_frame(&frame(240, &[])).unwrap();
        assert_eq!(bulk(&bus).len(), 4);
        // On S3 never twice.
        let (mut l, bus) = lcd(0x3012);
        l.set_mode(&LcdMode::Live).unwrap();
        l.start().unwrap();
        bus.clear_events();
        l.show_frame(&frame(640, &[])).unwrap();
        assert_eq!(bus.hid_writes().len(), 2);
    }

    #[test]
    fn the_2024_coolers_write_whole_512_byte_reports_on_windows() {
        for (pid, windows, len) in [
            (0x3012, true, 512),
            (0x3014, true, 512),
            (0x3012, false, 64),
            (0x3014, false, 64),
            (0x300C, true, 64),
            (0x300E, true, 64),
            (0x3008, true, 64),
        ] {
            let (mut l, bus) = connect_with(pid, script(pid), windows, Ok(()));
            let side = l.info().width;
            l.set_mode(&LcdMode::Device).unwrap();
            let _ = l.set_mode(&LcdMode::Live);
            let _ = l.show_frame(&frame(side, &[]));
            let _ = l.stop();
            let w = bus.hid_writes();
            assert!(w.len() >= 3);
            assert!(w.iter().all(|r| r.len() == len), "{pid:04x}");
        }
    }

    #[test]
    fn show_frame_needs_live_mode() {
        let (mut l, bus) = lcd(0x3012);
        assert!(matches!(
            l.show_frame(&frame(640, &[])),
            Err(DeviceError::Unsupported(_))
        ));
        l.set_mode(&LcdMode::Device).unwrap();
        assert!(l.show_frame(&frame(640, &[])).is_err());
        assert!(bus.bulk_writes().is_empty());
    }
}

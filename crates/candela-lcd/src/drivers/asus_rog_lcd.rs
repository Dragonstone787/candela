//! ASUS ROG motherboard LCD: the separate 5-inch 720×1280 panel of the ROG Crosshair
//! X870E Extreme (USB `0b05:1c83`, an STM32H7 with 64 MB SPI flash).
//!
//! **Experimental**: written from the protocol as documented by the community
//! X870E-LCD-Tool (protocol facts only, no code) and verified on mocks only.
//!
//! Protocol:
//! - Control: HID interface 1, 65-byte output reports with report id `0xEC`, a 5 ms
//!   pause after each. Acknowledgements arrive as input reports with id `0xEE`.
//!   - `DC`: sync, sent before every mode change.
//!   - `51 00` off, `51 11 00 n` built-in wallpaper, `51 11 01 n` flash image,
//!     `51 14 00 n` built-in animation, `51 21` hardware monitor.
//!   - `52 00 L 00 T`: hardware-monitor layout (`L`: 0 single, 1 dual, 2 triple,
//!     4 multi) and theme `T`.
//!   - `53 n label value`: slot `n` strings, label in bytes 3..20, value in 21..64.
//!     The host supplies both strings, so any value can be shown.
//!   - `5C 01 .. v .. v 14 .. v s`: brightness `v` (bytes 5, 9, 15) and the
//!     "standby wallpaper" flag `s` in byte 16, which the panel must store (it acts
//!     on it while the PC is off), so it is a setting here, brightness writes are
//!     coalesced, and a report the panel already got in this run of the service is
//!     never sent again ([`SENT`]): not when the screen is opened again after a
//!     rescan, a reconnect or a pause, only when the value changes. The first one
//!     after the service starts does go out, as nothing can read what the panel
//!     holds.
//! - Pictures in the panel's flash
//!   ([docs/protocols/asus-rog-lcd-upload.md](../../../../docs/protocols/asus-rog-lcd-upload.md)),
//!   only on the user's request, as every write wears the flash:
//!   - Storing: `71 01 01` and `F1` announce a picture, `72 01 01 n` opens slot `n`,
//!     `73 01` begins the data, `7F 02` gives the JPEG's length, then the JPEG goes to
//!     bulk endpoint `02` in blocks of 4096 bytes, the next one only after the panel's
//!     `EE 14`. `73 FF` ends the data, `72 01 00` closes the slot, `DC`.
//!   - Erasing: open the slot, `73 03`, close it, `DC`.
//!   - Every answer the description lists is waited for, and one that doesn't come ends
//!     the work: it is the only sign that the panel follows. Without the first one the
//!     slot isn't even opened, so nothing was written. A slot that was opened is closed
//!     again whatever happens; if that can't be sent, at the next keepalive, stop or
//!     start ([`LEFT_OPEN`]).
//!   - A failed write leaves the slot's content unknown, so a panel that showed this
//!     slot is switched to built-in wallpaper 0.
//!
//! Stock firmware has no usable live path. Its only RAM-only image path, mode `0x20`
//! with raw 3.7 MB BGRA frames announced by `7F 03`, is the one that tears and
//! exhausts the panel's heap on firmware 0109; the community fix is a firmware patch.
//! This driver never sends `0x20` or `7F 03` to stock firmware, never patches a file,
//! and refuses the update-mode and firmware commands (`10`, `20`, `2F`, `8C`, `7F 01`)
//! at the lowest level. Live features are the built-in hardware-monitor layouts.
//!
//! Live pictures ([`stream`]): only on an Extreme that Candela's own firmware update
//! put the community's patched firmware on (the service's record; the panel can't
//! tell), never on the Glacial. Then `DC`, `51 20` enters the live mode; each frame
//! is `7F 03 00 40 38 00` (answered `EC 7F 00` within 500 ms) and 3 686 400 bytes of
//! BGRA on the bulk endpoint, at least 200 ms apart; `DC`, `51 11 00 00` leaves it on
//! any other mode, stop, error or drop. In the live mode only sync, frames and
//! leaving go out: brightness waits until the panel has left it, and the pictures
//! are darkened to it meanwhile ([`Frame::dimmed`]). So that the two never add up,
//! the panel gets 100 % just before it enters the live mode (unless it has that
//! already) and the brightness wanted once it has left it. After a failed
//! frame the live mode is entered again the same way (`DC`, `51 20`), when the
//! service asks, but never sooner than [`LIVE_RETRY_MIN`].
//!
//! Firmware: [`firmware`] rewrites the Extreme's panel firmware (never the
//! Glacial's) with ASUS's stock 0109 or the community's patched 0109, on the user's
//! explicit request only. It is a separate operation with a gate of its own, run
//! while this driver is closed; those commands never go through this driver.

use super::SupportedLcd;
use crate::clock::{Clock, SystemClock};
use crate::device::{
    FlashImageCaps, FlashWriteConsent, HwMonitorCaps, HwMonitorLayout, HwSlot,
    LcdCapabilities, LcdDevice, LcdInfo, LcdMode, truncate_utf8,
};
use crate::encode::{JpegEncoder, JpegSettings, Subsampling};
use crate::frame::{Fit, Frame};
use crate::transport::hid::{HidapiIo, physical_key};
use candela_drivers::hid_util::usb_key;
use crate::transport::usb::NusbBulk;
use crate::transport::{BulkIo, HidIo};
use candela_core::{DeviceError, DeviceOption, DeviceResult, OptionKind};
use hidapi::HidApi;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub mod firmware;
pub mod stream;

/// Driver name used in [`SupportedLcd::driver`].
pub const DRIVER: &str = "asus_rog_lcd";

const HOLDERS: &str = "Armoury Crate / LiveDash may hold the panel; quit it and retry";

/// Devices handled by this driver.
pub const SUPPORTED: &[SupportedLcd] = &[
    SupportedLcd {
        driver: DRIVER,
        vendor: "ASUS",
        name: "ROG Crosshair X870E Extreme LCD",
        vid: 0x0b05,
        pid: 0x1c83,
        hid_interface: Some(1),
        usb_bulk: false,
        experimental: true,
    },
    // Same panel and protocol according to the community tool; unverified.
    SupportedLcd {
        driver: DRIVER,
        vendor: "ASUS",
        name: "ROG Crosshair X870E Glacial LCD",
        vid: 0x0b05,
        pid: 0x1d93,
        hid_interface: Some(1),
        usb_bulk: false,
        experimental: true,
    },
];

pub const WIDTH: u32 = 720;
pub const HEIGHT: u32 = 1280;

const REPORT_ID: u8 = 0xEC;
const REPORT_LEN: usize = 65;
const BULK_OUT: u8 = 0x02;
/// First byte of the panel's answers.
const ACK_ID: u8 = 0xEE;
/// Bytes of one bulk block of a stored picture (and of a firmware image).
const CHUNK: usize = 4096;

const CMD_SET_MODE: u8 = 0x51;
const CMD_HW_LAYOUT: u8 = 0x52;
const CMD_HW_SLOT: u8 = 0x53;
const CMD_BRIGHTNESS: u8 = 0x5C;
const CMD_SYNC: u8 = 0xDC;
const CMD_SIZE: u8 = 0x7F;
const CMD_COMING: u8 = 0x71;
const CMD_COMING_REST: u8 = 0xF1;
const CMD_SLOT: u8 = 0x72;
const CMD_DATA: u8 = 0x73;

/// Kind byte of `7F`: a picture for a flash slot.
const SIZE_PICTURE: u8 = 0x02;

const MODE_OFF: u8 = 0x00;
const MODE_IMAGE: u8 = 0x11;
const MODE_ANIMATION: u8 = 0x14;
const MODE_HW_MONITOR: u8 = 0x21;
const SOURCE_BUILTIN: u8 = 0x00;
const SOURCE_FLASH: u8 = 0x01;

const BUILTIN_WALLPAPERS: u8 = 6;
const BUILTIN_ANIMATIONS: u8 = 2;
/// Flash slots exposed. The community tool shows 4-5; stay with the slots it uses.
const FLASH_SLOTS: u8 = 4;
const THEMES: [u8; 4] = [1, 2, 3, 4];
const LABEL_MAX: usize = 17;
const VALUE_MAX: usize = 43;

/// Pause after every HID report.
const PACKET_GAP: Duration = Duration::from_millis(5);
/// Brightness writes carry the stored standby flag: at most one per second.
const BRIGHTNESS_MIN_GAP: Duration = Duration::from_secs(1);

/// The brightness report (level, standby flag) each panel (by id) got last in this
/// run of the service, so a driver opened again for it knows what it has.
static SENT: std::sync::Mutex<Vec<(String, (u8, bool))>> = std::sync::Mutex::new(Vec::new());

fn sent_to(id: &str) -> Option<(u8, bool)> {
    let sent = SENT.lock().unwrap_or_else(|e| e.into_inner());
    sent.iter().find(|(i, _)| i == id).map(|(_, v)| *v)
}

fn note_sent(id: &str, report: (u8, bool)) {
    let mut sent = SENT.lock().unwrap_or_else(|e| e.into_inner());
    sent.retain(|(i, _)| i != id);
    sent.push((id.to_string(), report));
}

/// Panels (by id) with a flash slot that couldn't be closed after its upload or erase:
/// the next keepalive, stop or start closes it. Kept outside the driver, as on Windows a
/// message that times out closes the connection, and only the next driver can send
/// again.
static LEFT_OPEN: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

fn is_left_open(id: &str) -> bool {
    LEFT_OPEN.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|i| i == id)
}

fn note_left_open(id: &str, open: bool) {
    let mut left = LEFT_OPEN.lock().unwrap_or_else(|e| e.into_inner());
    left.retain(|i| i != id);
    if open {
        left.push(id.to_string());
    }
}

const SLOT_MIN_GAP: Duration = Duration::from_millis(250);
/// Unchanged slots are re-sent this often, in case the panel restarted.
const SLOT_REFRESH: Duration = Duration::from_secs(5);
/// After a failed live picture the live mode is entered again no sooner than this.
/// The service decides when to try (its pauses grow, and it stops after ten tries);
/// this is only the driver's own floor, so nothing can hammer the panel.
pub const LIVE_RETRY_MIN: Duration = Duration::from_secs(20);
/// Minimum time between two flash writes.
const FLASH_MIN_GAP: Duration = Duration::from_secs(10);
/// Largest JPEG uploaded to a slot.
const MAX_JPEG: usize = 1 << 20;

/// Pause after a message of an upload or erase that has no answer: known to be enough,
/// and nothing shorter is. There are only a handful, so it costs a quarter of a second.
const SETTLE: Duration = Duration::from_millis(50);
/// How long the panel may take for an answer that isn't about a whole slot: it needs
/// far less than a second, so only a panel that hangs uses this up, and only once.
const QUICK_ANSWER: Duration = Duration::from_secs(5);
/// How long erasing and storing the last of a picture may take. The panel needs
/// seconds, how many isn't known; ten seconds and more are nothing unusual for erasing
/// a few megabytes of such memory. Giving up early would close the slot while the panel
/// still writes.
const SLOW_ANSWER: Duration = Duration::from_secs(30);
/// How long all blocks of a picture (256 at most) may take together, so a panel that
/// answers each one slowly can't hold the driver. With the other limits an upload ends
/// within the two minutes the service waits for it.
const DATA_LIMIT: Duration = Duration::from_secs(60);
/// The panel counts as silent when nothing came for this long: what is queued comes at
/// once, and a report on its way needs a few milliseconds.
const DRAIN_READ: Duration = Duration::from_millis(20);
/// Discarding old reports ends after this long, also if the panel never falls silent.
const DRAIN_LIMIT: Duration = Duration::from_millis(200);

/// An answer of the panel: the bytes after `EE` (the kind, one more, the state), as far
/// as the description gives them; `None` where it leaves one open.
type Answer = &'static [Option<u8>];
const PICTURE_EXPECTED: Answer = &[Some(0x12)];
const DATA_BEGUN: Answer = &[Some(0x13), None, Some(0x01)];
const PICTURE_STORED: Answer = &[Some(0x13), Some(0x00), Some(0xFF)];
const SLOT_ERASED: Answer = &[Some(0x13), None, Some(0x03)];
const BLOCK_WRITTEN: Answer = &[Some(0x14)];

/// JPEG settings the panel's hardware decoder accepts.
pub const JPEG: JpegSettings = JpegSettings {
    quality: 90,
    subsampling: Subsampling::S420,
    jfif_component_ids: true,
    max_bytes: Some(MAX_JPEG),
};

/// A built-in hardware-monitor layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HwLayout {
    Single,
    Dual,
    Triple,
    Multi,
}

impl HwLayout {
    const ALL: [HwLayout; 4] = [Self::Single, Self::Dual, Self::Triple, Self::Multi];

    pub fn id(self) -> &'static str {
        match self {
            Self::Single => "single",
            Self::Dual => "dual",
            Self::Triple => "triple",
            Self::Multi => "multi",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|l| l.id() == id)
    }

    /// The layout byte in `52 00 L 00 T`.
    pub fn code(self) -> u8 {
        match self {
            Self::Single => 0,
            Self::Dual => 1,
            Self::Triple => 2,
            Self::Multi => 4,
        }
    }

    pub fn slots(self) -> usize {
        match self {
            Self::Single => 1,
            Self::Dual => 2,
            Self::Triple => 3,
            Self::Multi => 5,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Single => "Single (1 large dial)",
            Self::Dual => "Dual (2 gauges)",
            Self::Triple => "Triple (3 gauges)",
            Self::Multi => "Multi (5 gauges, theme 3)",
        }
    }
}

fn report(cmd: u8, args: &[u8]) -> [u8; REPORT_LEN] {
    let mut p = [0u8; REPORT_LEN];
    p[0] = REPORT_ID;
    p[1] = cmd;
    p[2..2 + args.len()].copy_from_slice(args);
    p
}

/// Packet builders: plain functions so tests can check every byte.
pub mod packets {
    use super::*;

    pub fn sync() -> [u8; REPORT_LEN] {
        report(CMD_SYNC, &[])
    }

    pub fn off() -> [u8; REPORT_LEN] {
        report(CMD_SET_MODE, &[MODE_OFF])
    }

    pub fn builtin_wallpaper(index: u8) -> [u8; REPORT_LEN] {
        report(CMD_SET_MODE, &[MODE_IMAGE, SOURCE_BUILTIN, index])
    }

    pub fn flash_image(slot: u8) -> [u8; REPORT_LEN] {
        report(CMD_SET_MODE, &[MODE_IMAGE, SOURCE_FLASH, slot])
    }

    pub fn animation(index: u8) -> [u8; REPORT_LEN] {
        report(CMD_SET_MODE, &[MODE_ANIMATION, 0x00, index])
    }

    pub fn hw_monitor() -> [u8; REPORT_LEN] {
        report(CMD_SET_MODE, &[MODE_HW_MONITOR])
    }

    pub fn hw_layout(layout: HwLayout, theme: u8) -> [u8; REPORT_LEN] {
        report(CMD_HW_LAYOUT, &[0x00, layout.code(), 0x00, theme])
    }

    /// Slot strings, cut at character boundaries to fit their fields.
    pub fn hw_slot(slot: u8, label: &str, value: &str) -> [u8; REPORT_LEN] {
        let mut p = report(CMD_HW_SLOT, &[slot]);
        let l = truncate_utf8(label, LABEL_MAX).as_bytes();
        p[3..3 + l.len()].copy_from_slice(l);
        let v = truncate_utf8(value, VALUE_MAX).as_bytes();
        p[21..21 + v.len()].copy_from_slice(v);
        p
    }

    pub fn brightness(level: u8, standby_wallpaper: bool) -> [u8; REPORT_LEN] {
        let v = level.min(100);
        let mut p = report(CMD_BRIGHTNESS, &[0x01]);
        p[5] = v;
        p[9] = v;
        p[10] = 0x14;
        p[15] = v;
        p[16] = if standby_wallpaper { 0x14 } else { 0x00 };
        p
    }

    /// A picture for a flash slot is coming.
    pub fn picture_coming() -> [u8; REPORT_LEN] {
        report(CMD_COMING, &[0x01, 0x01])
    }

    /// The second half of [`picture_coming`].
    pub fn picture_coming_rest() -> [u8; REPORT_LEN] {
        report(CMD_COMING_REST, &[])
    }

    /// Makes a slot writable, until [`close_slot`].
    pub fn open_slot(slot: u8) -> [u8; REPORT_LEN] {
        report(CMD_SLOT, &[0x01, 0x01, slot])
    }

    pub fn close_slot() -> [u8; REPORT_LEN] {
        report(CMD_SLOT, &[0x01, 0x00])
    }

    pub fn begin_data() -> [u8; REPORT_LEN] {
        report(CMD_DATA, &[0x01])
    }

    /// The JPEG's own length, without the last block's filling.
    pub fn picture_length(bytes: u32) -> [u8; REPORT_LEN] {
        let [a, b, c, d] = bytes.to_le_bytes();
        report(CMD_SIZE, &[SIZE_PICTURE, a, b, c, d])
    }

    pub fn end_data() -> [u8; REPORT_LEN] {
        report(CMD_DATA, &[0xFF])
    }

    /// Erases the open slot.
    pub fn erase_slot() -> [u8; REPORT_LEN] {
        report(CMD_DATA, &[0x03, 0x00])
    }
}

/// Where the live mode stands for [`check_report_in`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Live {
    /// Not a panel recorded as patched (or the Glacial's): never live.
    Forbidden,
    /// A recorded patched Extreme, not in the live mode: it may be entered.
    Allowed,
    /// In the live mode: frames, sync and leaving only.
    Active,
}

/// The lowest-level safety net for a panel that is never live (tests).
#[cfg(test)]
fn check_report(p: &[u8], flash_session: bool) -> DeviceResult<()> {
    check_report_in(p, flash_session, Live::Forbidden)
}

/// Whether `p` is, in every byte, one of the messages that store or erase a picture:
/// a slot Candela offers, a length a picture can have.
fn is_flash_message(p: &[u8]) -> bool {
    let fixed = [
        packets::picture_coming(),
        packets::picture_coming_rest(),
        packets::close_slot(),
        packets::begin_data(),
        packets::end_data(),
        packets::erase_slot(),
    ];
    let length = u32::from_le_bytes([p[3], p[4], p[5], p[6]]);
    fixed.iter().any(|m| p == m)
        || (0..FLASH_SLOTS).any(|n| *p == packets::open_slot(n))
        || ((1..=MAX_JPEG as u32).contains(&length) && *p == packets::picture_length(length))
}

/// The lowest-level safety net: only these commands ever reach the panel, the
/// flash-writing ones only inside an explicit flash operation (and there nothing
/// else but sync), the live mode only on a panel recorded as patched, and in the live
/// mode nothing but sync, a frame announcement of exactly one frame and leaving to a
/// normal mode.
fn check_report_in(p: &[u8], flash_session: bool, live: Live) -> DeviceResult<()> {
    let refuse = |why: &str| {
        Err(DeviceError::Protocol(format!(
            "refusing to send {:02x?}: {why}",
            &p[..p.len().min(4)]
        )))
    };
    if p.len() != REPORT_LEN || p[0] != REPORT_ID {
        return refuse("malformed report");
    }
    if live == Live::Active {
        return match p[1] {
            CMD_SYNC => Ok(()),
            CMD_SET_MODE => match p[2] {
                MODE_OFF | MODE_IMAGE | MODE_ANIMATION | MODE_HW_MONITOR => Ok(()),
                _ => refuse("not a mode to leave the live mode for"),
            },
            CMD_SIZE if *p == stream::packets::announce_frame() => Ok(()),
            _ => refuse("not sent in the live mode"),
        };
    }
    if flash_session {
        return if *p == packets::sync() || is_flash_message(p) {
            Ok(())
        } else {
            refuse("not part of storing or erasing a picture")
        };
    }
    match p[1] {
        CMD_SET_MODE => match p[2] {
            MODE_OFF | MODE_IMAGE | MODE_ANIMATION | MODE_HW_MONITOR => Ok(()),
            stream::MODE_LIVE if live == Live::Allowed => Ok(()),
            _ => refuse("mode not supported on stock firmware"),
        },
        CMD_HW_LAYOUT | CMD_HW_SLOT | CMD_BRIGHTNESS | CMD_SYNC => Ok(()),
        _ => refuse("not in the supported command set (bootloader and firmware commands are never sent)"),
    }
}

/// What to show when Candela stops while the panel depends on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OnStop {
    Wallpaper,
    Animation,
    Off,
    Keep,
}

impl OnStop {
    const CHOICES: [(&'static str, OnStop); 4] = [
        ("Built-in wallpaper", OnStop::Wallpaper),
        ("Built-in animation", OnStop::Animation),
        ("Screen off", OnStop::Off),
        ("Leave as is", OnStop::Keep),
    ];

    fn label(self) -> &'static str {
        Self::CHOICES
            .iter()
            .find(|(_, v)| *v == self)
            .map(|(l, _)| *l)
            .unwrap_or("Built-in wallpaper")
    }
}

/// What became of a slot when storing or erasing stopped with an error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SlotNow {
    /// Stopped before anything could change in it.
    Untouched,
    /// Stopped on the way: it may hold the old picture, a part of the new one, nothing.
    Unknown,
    /// The picture was stored or erased; only what comes after that failed.
    Done,
}

/// Why storing or erasing a picture stopped.
#[derive(Debug)]
struct Stopped {
    error: DeviceError,
    slot: SlotNow,
}

/// Any error outside [`AsusRogLcd::with_open_slot`]: the slot wasn't opened yet.
impl From<DeviceError> for Stopped {
    fn from(error: DeviceError) -> Self {
        Self { error, slot: SlotNow::Untouched }
    }
}

impl Stopped {
    /// The error for the user, with what it means for the slot.
    fn into_error(self) -> DeviceError {
        add_note(
            self.error,
            match self.slot {
                SlotNow::Untouched => "nothing was written to the slot",
                SlotNow::Unknown => {
                    "what the slot holds now is unknown: store a picture in it again, or erase it"
                }
                SlotNow::Done => "the slot itself was written or erased as asked",
            },
        )
    }
}

/// `e` with its text changed. An unplugged panel stays `Disconnected`, which tells the
/// service to open it afresh.
fn reword(e: DeviceError, f: impl FnOnce(&str) -> String) -> DeviceError {
    match e {
        DeviceError::Disconnected => e,
        DeviceError::Io(text) => DeviceError::Io(f(&text)),
        DeviceError::Unsupported(text) => DeviceError::Unsupported(f(&text)),
        DeviceError::NotAnswering(text) => DeviceError::NotAnswering(f(&text)),
        DeviceError::Protocol(text) => DeviceError::Protocol(f(&text)),
        DeviceError::Timeout => DeviceError::Protocol(f(&e.to_string())),
    }
}

/// `e` with the step it happened in.
fn in_step(step: &str, e: DeviceError) -> DeviceError {
    reword(e, |text| format!("{step}: {text}"))
}

/// `e` with something more to say.
fn add_note(e: DeviceError, note: &str) -> DeviceError {
    reword(e, |text| format!("{text}; {note}"))
}

/// Whether an input report is the answer waited for.
fn is_answer(report: &[u8], wanted: Answer) -> bool {
    report.len() > wanted.len()
        && report[0] == ACK_ID
        && wanted.iter().zip(&report[1..]).all(|(w, got)| w.is_none_or(|w| w == *got))
}

/// The kind and state of an answer, and its first bytes, for errors.
fn describe_answer(report: &[u8]) -> String {
    let kind = report.get(1).map_or("none".into(), |b| format!("{b:02X}"));
    let state = report.get(3).map_or("none".into(), |b| format!("{b:02X}"));
    format!("kind {kind}, state {state} ({:02X?})", &report[..report.len().min(8)])
}

type BulkOpener = Box<dyn FnMut() -> DeviceResult<Box<dyn BulkIo>> + Send>;

/// An open ASUS ROG LCD.
pub struct AsusRogLcd {
    info: LcdInfo,
    hid: Box<dyn HidIo>,
    open_bulk: BulkOpener,
    clock: Arc<dyn Clock>,
    mode: Option<LcdMode>,
    layout: Option<HwLayout>,
    brightness: u8,
    standby_wallpaper: bool,
    /// The brightness report the panel has: sent by this driver, or by an earlier
    /// one for the same panel in this run of the service ([`SENT`]).
    brightness_sent: Option<(u8, bool)>,
    /// A brightness was set since this driver was opened, so a changed standby flag
    /// goes out with it (before that the flag is only kept, as options are before
    /// `start`).
    brightness_set: bool,
    brightness_written_at: Option<Instant>,
    brightness_pending: bool,
    on_stop: OnStop,
    slots: Vec<HwSlot>,
    slots_sent: Vec<Option<HwSlot>>,
    slots_written_at: Option<Instant>,
    slots_refreshed_at: Option<Instant>,
    flash_session: bool,
    flash_written_at: Option<Instant>,
    /// Candela's record says this Extreme runs the patched (streaming) firmware.
    patched: bool,
    /// In the live mode now.
    live: bool,
    /// Started again while live (the PC slept): whether the panel is still in the
    /// live mode is unknown, so it is entered again before the next frame.
    live_stale: bool,
    /// The bulk interface, held while live.
    live_bulk: Option<Box<dyn BulkIo>>,
    /// When streaming last stopped after an error: the live mode is entered again
    /// no sooner than [`LIVE_RETRY_MIN`] after it.
    live_failed_at: Option<Instant>,
    /// Live pictures sent on this connection (for the log).
    frames_sent: u64,
    frame_sent_at: Option<Instant>,
}

impl AsusRogLcd {
    /// Builds a driver over any transports (tests use [`crate::transport::mock`]).
    /// `open_bulk` is called only for flash operations; the bulk interface is
    /// released again afterwards.
    pub fn new(
        info: LcdInfo,
        hid: Box<dyn HidIo>,
        open_bulk: BulkOpener,
        clock: Arc<dyn Clock>,
    ) -> Self {
        let brightness_sent = sent_to(&info.id);
        Self {
            info,
            hid,
            open_bulk,
            clock,
            mode: None,
            layout: None,
            brightness: 100,
            standby_wallpaper: false,
            brightness_sent,
            brightness_set: false,
            brightness_written_at: None,
            brightness_pending: false,
            on_stop: OnStop::Wallpaper,
            slots: Vec::new(),
            slots_sent: Vec::new(),
            slots_written_at: None,
            slots_refreshed_at: None,
            flash_session: false,
            flash_written_at: None,
            patched: false,
            live: false,
            live_stale: false,
            live_bulk: None,
            live_failed_at: None,
            frames_sent: 0,
            frame_sent_at: None,
        }
    }

    /// Offers live pictures if `recorded` (the service's record says Candela put the
    /// patched firmware on this panel) and it is the Extreme's panel; never on the
    /// Glacial's.
    pub fn with_patched_firmware(mut self, recorded: bool) -> Self {
        self.patched = recorded && firmware::is_extreme(&self.info);
        self
    }

    fn live_state(&self) -> Live {
        match (self.live && !self.live_stale, self.patched) {
            (true, _) => Live::Active,
            (false, true) => Live::Allowed,
            (false, false) => Live::Forbidden,
        }
    }

    fn send(&mut self, p: &[u8; REPORT_LEN]) -> DeviceResult<()> {
        check_report_in(p, self.flash_session, self.live_state())?;
        self.hid.write(p)?;
        self.clock.sleep(PACKET_GAP);
        Ok(())
    }

    /// Discards the input reports from before now, so none of them is taken for the
    /// answer to the next message. A read that fails ends it too: the message that
    /// follows fails the same way and says why.
    fn drain(&mut self) {
        let end = self.clock.now() + DRAIN_LIMIT;
        let mut buf = [0u8; REPORT_LEN];
        while self.clock.now() < end {
            let Ok(n) = self.hid.read(&mut buf, DRAIN_READ) else {
                return;
            };
            if self.flash_session {
                tracing::debug!("{}: old report discarded: {:02x?}", self.info.name, &buf[..n.min(8)]);
            }
        }
    }

    /// Waits up to `limit` for one answer. Another report never counts as it, and never
    /// ends the wait either: it may be an old one, and what other states mean isn't
    /// described. Waiting on also gives a panel that is still writing the time to
    /// finish before its slot is closed. The error says what came instead. Gives the
    /// answer's first bytes.
    fn wait_answer(&mut self, wanted: Answer, limit: Duration) -> DeviceResult<[u8; 4]> {
        let end = self.clock.now() + limit;
        let mut buf = [0u8; REPORT_LEN];
        let mut instead: Option<String> = None;
        let mut others = 0;
        loop {
            let left = end.saturating_duration_since(self.clock.now());
            if left.is_zero() {
                let secs = limit.as_secs();
                return Err(DeviceError::Protocol(match instead {
                    None => format!("the panel didn't answer within {secs} s"),
                    Some(got) => format!("not the answer expected within {secs} s; the panel answered {got}"),
                }));
            }
            // One read for all of the time left: it ends at once when the panel goes.
            let got = match self.hid.read(&mut buf, left) {
                Ok(n) => &buf[..n],
                Err(DeviceError::Timeout) => continue,
                Err(e) => return Err(e),
            };
            if is_answer(got, wanted) {
                let mut start = [0u8; 4];
                start.iter_mut().zip(got).for_each(|(to, from)| *to = *from);
                return Ok(start);
            }
            // The error names an answer of the awaited kind if one came, else the first.
            if got.first() == Some(&ACK_ID) && (instead.is_none() || is_answer(got, &wanted[..1])) {
                instead = Some(describe_answer(got));
            }
            // A few are enough for the log, should the panel send them all the time.
            others += 1;
            if others <= 8 {
                tracing::debug!("{}: another report while waiting: {:02x?}", self.info.name, &got[..got.len().min(8)]);
            }
        }
    }

    /// The end of a step that began at `began`: how long it took goes to the log, its
    /// name into an error.
    fn step_end(&self, step: &str, began: Instant, r: DeviceResult<()>) -> DeviceResult<()> {
        let ms = self.clock.now().saturating_duration_since(began).as_millis();
        match &r {
            Ok(()) => tracing::debug!("{}: {step}: {ms} ms", self.info.name),
            Err(e) => tracing::debug!("{}: {step}: failed after {ms} ms: {e}", self.info.name),
        }
        r.map_err(|e| in_step(step, e))
    }

    /// Sends a message that has no answer and gives the panel time for it.
    fn tell(&mut self, step: &str, message: &[u8; REPORT_LEN]) -> DeviceResult<()> {
        let began = self.clock.now();
        let r = self.send(message);
        if r.is_ok() {
            self.clock.sleep(SETTLE);
        }
        self.step_end(step, began, r)
    }

    /// Sends a message and waits for its answer. Old reports are discarded right before
    /// it, each time: a late answer from an earlier try must not pass for this one.
    fn ask(&mut self, step: &str, message: &[u8; REPORT_LEN], wanted: Answer, limit: Duration) -> DeviceResult<()> {
        self.drain();
        let began = self.clock.now();
        let r = self.send(message).and_then(|()| self.wait_answer(wanted, limit));
        if let Ok(answer) = &r {
            // With the byte the description leaves open, for its open questions.
            tracing::debug!("{}: {step}: the panel answered {answer:02x?}", self.info.name);
        }
        self.step_end(step, began, r.map(|_| ()))
    }

    fn set_mode_report(&mut self, p: [u8; REPORT_LEN]) -> DeviceResult<()> {
        self.send(&packets::sync())?;
        self.send(&p)
    }

    fn write_brightness(&mut self) -> DeviceResult<()> {
        // Not in the live mode: what the panel does with it there is unknown. It
        // goes out once the panel has left it.
        if self.live {
            self.brightness_pending = true;
            return Ok(());
        }
        let want = (self.brightness, self.standby_wallpaper);
        if self.brightness_sent == Some(want) {
            self.brightness_pending = false;
            return Ok(());
        }
        let now = self.clock.now();
        if self
            .brightness_written_at
            .is_some_and(|t| now.duration_since(t) < BRIGHTNESS_MIN_GAP)
        {
            self.brightness_pending = true;
            return Ok(());
        }
        self.send(&packets::brightness(want.0, want.1))?;
        self.brightness_sent = Some(want);
        note_sent(&self.info.id, want);
        self.brightness_written_at = Some(now);
        self.brightness_pending = false;
        Ok(())
    }

    fn flush_slots(&mut self) -> DeviceResult<()> {
        let Some(layout) = self.layout else {
            return Ok(());
        };
        if !matches!(self.mode, Some(LcdMode::HardwareMonitor { .. })) {
            return Ok(());
        }
        let now = self.clock.now();
        if self
            .slots_written_at
            .is_some_and(|t| now.duration_since(t) < SLOT_MIN_GAP)
        {
            return Ok(());
        }
        let refresh = self
            .slots_refreshed_at
            .is_none_or(|t| now.duration_since(t) >= SLOT_REFRESH);
        self.slots_sent.resize(layout.slots(), None);
        let mut wrote = false;
        for i in 0..layout.slots() {
            let want = self.slots.get(i).cloned().unwrap_or_default();
            if !refresh && self.slots_sent[i].as_ref() == Some(&want) {
                continue;
            }
            self.send(&packets::hw_slot(i as u8, &want.label, &want.value))?;
            self.slots_sent[i] = Some(want);
            wrote = true;
        }
        if wrote {
            self.slots_written_at = Some(now);
        }
        if refresh {
            self.slots_refreshed_at = Some(now);
        }
        Ok(())
    }

    fn check_flash_allowed(&self, slot: u8) -> DeviceResult<()> {
        if slot >= FLASH_SLOTS {
            return Err(DeviceError::Unsupported(format!(
                "flash slot {slot} (slots are 0..{FLASH_SLOTS})"
            )));
        }
        if let Some(t) = self.flash_written_at {
            let since = self.clock.now().duration_since(t);
            if since < FLASH_MIN_GAP {
                return Err(DeviceError::Unsupported(format!(
                    "another flash write so soon; wait {} s",
                    (FLASH_MIN_GAP - since).as_secs() + 1
                )));
            }
        }
        Ok(())
    }

    /// Opens the bulk interface and clears a halt an earlier transfer left on its
    /// endpoint, which closing the interface doesn't. Only for the start of an upload
    /// or of the live mode, when no transfer is under way.
    fn fresh_bulk(&mut self) -> DeviceResult<Box<dyn BulkIo>> {
        let mut bulk = (self.open_bulk)()?;
        if let Err(e) = bulk.clear_halt(BULK_OUT) {
            tracing::debug!("{}: clearing the bulk endpoint: {e}", self.info.name);
        }
        Ok(bulk)
    }

    /// Stores a JPEG in a flash slot (docs/protocols/asus-rog-lcd-upload.md). Only
    /// inside [`Self::flash_operation`].
    fn upload(&mut self, slot: u8, jpeg: &[u8]) -> Result<(), Stopped> {
        if jpeg.is_empty() || jpeg.len() > MAX_JPEG {
            return Err(DeviceError::Unsupported(format!(
                "a picture of {} bytes (1 to {MAX_JPEG})",
                jpeg.len()
            ))
            .into());
        }
        // Before any message, so a bulk interface that can't be had (another program
        // holds it) leaves the panel as it was.
        let mut bulk = self.fresh_bulk()?;
        // Unanswered, nothing more is sent: the slot is still shut, and no way to take
        // the announcement back is described.
        self.ask("announcing the picture", &packets::picture_coming(), PICTURE_EXPECTED, QUICK_ANSWER)?;
        self.tell("announcing the picture, second part", &packets::picture_coming_rest())?;
        self.with_open_slot(slot, |s| {
            s.ask("beginning the data", &packets::begin_data(), DATA_BEGUN, QUICK_ANSWER)?;
            s.tell("giving the length", &packets::picture_length(jpeg.len() as u32))?;
            s.send_blocks(&mut *bulk, jpeg)?;
            s.ask("ending the data", &packets::end_data(), PICTURE_STORED, SLOW_ANSWER)
        })
    }

    /// Erases a flash slot (docs/protocols/asus-rog-lcd-upload.md). Only inside
    /// [`Self::flash_operation`].
    fn erase(&mut self, slot: u8) -> Result<(), Stopped> {
        self.with_open_slot(slot, |s| {
            s.ask("erasing the slot", &packets::erase_slot(), SLOT_ERASED, SLOW_ANSWER)
        })
    }

    /// Opens a slot, does `work` and closes the slot again, whatever happened.
    fn with_open_slot(
        &mut self,
        slot: u8,
        work: impl FnOnce(&mut Self) -> DeviceResult<()>,
    ) -> Result<(), Stopped> {
        let opened = self.tell("opening the slot", &packets::open_slot(slot));
        let (done, slot) = match opened {
            Ok(()) => match work(self) {
                Ok(()) => (Ok(()), SlotNow::Done),
                e => (e, SlotNow::Unknown),
            },
            e => (e, SlotNow::Untouched),
        };
        // Also if opening failed: the panel may have got it all the same. An upload cut
        // off isn't ended (`73 FF`) before, which would store half a picture.
        let closed = self.close_slot();
        let error = match (done, closed) {
            (Ok(()), Ok(())) => return Ok(()),
            (Err(e), Ok(())) | (Ok(()), Err(e)) => e,
            // The first error is the cause, so it stays in front; if the panel has gone
            // since, the next call finds that out.
            (Err(e), Err(DeviceError::Protocol(then) | DeviceError::Io(then))) => add_note(e, &then),
            (Err(e), Err(then)) => add_note(e, &then.to_string()),
        };
        Err(Stopped { error, slot })
    }

    /// Closes the open slot and syncs. Only this message makes the slot read-only
    /// again, so one that can't be sent is remembered ([`LEFT_OPEN`]).
    fn close_slot(&mut self) -> DeviceResult<()> {
        let closed = self.tell("closing the slot", &packets::close_slot());
        note_left_open(&self.info.id, closed.is_err());
        closed.map_err(|e| add_note(e, "it may still be open, so this is tried again"))?;
        self.tell("the sync at the end", &packets::sync())
    }

    /// Closes a slot that couldn't be closed after its upload or erase. Not in the live
    /// mode, where only frames go out: then once the panel has left it.
    fn close_left_open(&mut self) -> DeviceResult<()> {
        if self.live || !is_left_open(&self.info.id) {
            return Ok(());
        }
        tracing::info!("{}: closing the flash slot that was left open", self.info.name);
        self.flash_session = true;
        let r = self.close_slot();
        self.flash_session = false;
        r
    }

    /// Sends the JPEG block by block, each one once the panel has written the one
    /// before. A block that fails is not sent again: the panel may have got all or a
    /// part of it, and would write it twice.
    fn send_blocks(&mut self, bulk: &mut dyn BulkIo, jpeg: &[u8]) -> DeviceResult<()> {
        let began = self.clock.now();
        let all = jpeg.len().div_ceil(CHUNK);
        let mut slowest = (Duration::ZERO, 0);
        for (i, part) in jpeg.chunks(CHUNK).enumerate() {
            let sent = self.clock.now();
            let step = || format!("block {} of {all}", i + 1);
            if sent.saturating_duration_since(began) >= DATA_LIMIT {
                let slow = format!("the panel took more than {} s for the ones before", DATA_LIMIT.as_secs());
                return self.step_end(&step(), began, Err(DeviceError::Protocol(slow)));
            }
            let mut block = [0u8; CHUNK];
            block[..part.len()].copy_from_slice(part);
            if let Err(e) = self.send_block(bulk, &block) {
                return self.step_end(&step(), sent, Err(e));
            }
            let took = self.clock.now().saturating_duration_since(sent);
            slowest = slowest.max((took, i + 1));
        }
        let (took, which) = slowest;
        let step = format!("{all} blocks (the slowest, number {which}, {} ms)", took.as_millis());
        self.step_end(&step, began, Ok(()))
    }

    fn send_block(&mut self, bulk: &mut dyn BulkIo, block: &[u8; CHUNK]) -> DeviceResult<()> {
        // The panel has room for it, so the transfer needn't wait for the flash.
        let n = bulk.write(BULK_OUT, block, QUICK_ANSWER).map_err(|e| in_step("sending it", e))?;
        if n != CHUNK {
            return Err(DeviceError::Io(format!("only {n} of {CHUNK} bytes sent")));
        }
        self.wait_answer(BLOCK_WRITTEN, QUICK_ANSWER).map(|_| ())
    }

    /// Enters the live mode: sync, `51 20`, then 100 ms and an empty queue. The bulk
    /// interface is opened first, so a failure there leaves the panel as it was.
    fn enter_live(&mut self) -> DeviceResult<()> {
        if !self.patched {
            return Err(DeviceError::Unsupported(
                "live pictures need the streaming firmware, installed through Candela \
                 (Panel firmware); Candela never sends them to stock firmware"
                    .into(),
            ));
        }
        if self.live && !self.live_stale {
            return Ok(());
        }
        if let Some(t) = self.live_failed_at {
            let since = self.clock.now().saturating_duration_since(t);
            if since < LIVE_RETRY_MIN {
                return Err(DeviceError::Unsupported(format!(
                    "live pictures stopped after an error; they are tried again no sooner than {} s after it",
                    LIVE_RETRY_MIN.as_secs()
                )));
            }
        }
        // The one held from before a sleep: only one can be open.
        self.live_bulk = None;
        let bulk = self.fresh_bulk()?;
        // The pictures carry the brightness while live: the panel's own is 100 %
        // meanwhile (it keeps what it was sent last, the wanted value at the last stop
        // too). The wanted one goes out once the panel has left the mode.
        let full = (100, self.standby_wallpaper);
        if self.brightness_sent != Some(full) {
            self.send(&packets::brightness(full.0, full.1))?;
            self.brightness_sent = Some(full);
            note_sent(&self.info.id, full);
            self.brightness_written_at = Some(self.clock.now());
        }
        self.brightness_pending = self.brightness_sent != Some((self.brightness, self.standby_wallpaper));
        self.send(&packets::sync())?;
        let entered = self.send(&stream::packets::enter_live());
        // Live from here, even if that write failed: the panel may have got it.
        self.live_bulk = Some(bulk);
        self.live = true;
        self.live_stale = false;
        self.layout = None;
        self.mode = Some(LcdMode::Live);
        self.frame_sent_at = None;
        if let Err(e) = entered {
            let _ = self.leave_live();
            return Err(e);
        }
        self.clock.sleep(stream::ENTER_PAUSE);
        self.drain();
        if self.live_failed_at.take().is_some() {
            tracing::info!("{}: live pictures on again (streaming firmware)", self.info.name);
        } else {
            tracing::info!("{}: live pictures on (streaming firmware)", self.info.name);
        }
        Ok(())
    }

    /// Leaves the live mode for built-in wallpaper 0 (sync, `51 11 00 00`), as the
    /// description's source does. Not live afterwards even if that failed.
    fn leave_live(&mut self) -> DeviceResult<()> {
        if !self.live {
            return Ok(());
        }
        self.live_bulk = None;
        let r = self
            .send(&packets::sync())
            .and_then(|()| self.send(&packets::builtin_wallpaper(0)));
        self.live = false;
        self.live_stale = false;
        self.mode = Some(LcdMode::BuiltinWallpaper { index: 0 });
        // The wanted brightness, now that the pictures don't carry it (else at the
        // next keepalive, once the gap between two writes has passed).
        if r.is_ok() && self.brightness_pending {
            let _ = self.write_brightness();
        }
        r
    }

    /// Waits up to 500 ms for `EC 7F 00`; other reports are stale and skipped.
    fn wait_frame_ready(&mut self) -> DeviceResult<()> {
        let deadline = self.clock.now() + stream::ANNOUNCE_WAIT;
        let mut buf = [0u8; REPORT_LEN];
        loop {
            let left = deadline.saturating_duration_since(self.clock.now());
            if left.is_zero() {
                return Err(DeviceError::Timeout);
            }
            match self.hid.read(&mut buf, left) {
                Ok(n) if n >= 3 && buf[0] == REPORT_ID && buf[1] == CMD_SIZE => {
                    return if buf[2] == 0x00 {
                        Ok(())
                    } else {
                        Err(DeviceError::Protocol(format!(
                            "the panel refused the frame (status {:#04x})",
                            buf[2]
                        )))
                    };
                }
                Ok(_) | Err(DeviceError::Timeout) => {}
                Err(e) => return Err(e),
            }
        }
    }

    /// One frame: empty the queue, announce it, wait for the go-ahead, send it.
    fn send_frame(&mut self, data: &[u8]) -> DeviceResult<()> {
        if data.len() != stream::FRAME_LEN {
            return Err(DeviceError::Protocol(format!(
                "refusing a frame of {} bytes (one frame is {})",
                data.len(),
                stream::FRAME_LEN
            )));
        }
        self.drain();
        self.send(&stream::packets::announce_frame())?;
        // An unplugged panel stays `Disconnected`, so the service opens it afresh.
        self.wait_frame_ready().map_err(|e| match e {
            DeviceError::Disconnected => e,
            e => DeviceError::Protocol(format!("frame not accepted: {e}")),
        })?;
        let bulk = self
            .live_bulk
            .as_mut()
            .ok_or_else(|| DeviceError::Protocol("not in the live mode".into()))?;
        let n = bulk.write(BULK_OUT, data, stream::FRAME_TIMEOUT)?;
        if n != data.len() {
            return Err(DeviceError::Io(format!(
                "frame: only {n} of {} bytes sent",
                data.len()
            )));
        }
        Ok(())
    }

    /// Runs `f` on a slot with flash commands unlocked, locking them again afterwards.
    fn flash_operation(
        &mut self,
        slot: u8,
        f: impl FnOnce(&mut Self) -> Result<(), Stopped>,
    ) -> DeviceResult<()> {
        let began = self.clock.now();
        self.flash_session = true;
        let r = f(self);
        self.flash_session = false;
        // After a failure too: an answer that is only late has come by the next try,
        // where it is discarded.
        self.flash_written_at = Some(self.clock.now());
        let ms = self.clock.now().saturating_duration_since(began).as_millis();
        let Err(stopped) = r else {
            tracing::debug!("{}: flash slot {slot}: done after {ms} ms", self.info.name);
            return Ok(());
        };
        let unknown = stopped.slot == SlotNow::Unknown;
        let e = stopped.into_error();
        tracing::warn!("{}: flash slot {slot}: stopped after {ms} ms: {e}", self.info.name);
        // A broken picture can crash the panel's decoder, so a slot that may hold one
        // isn't left on show.
        if unknown && self.mode == Some(LcdMode::FlashImage { slot }) && !matches!(e, DeviceError::Disconnected) {
            let _ = self.set_mode(&LcdMode::BuiltinWallpaper { index: 0 });
        }
        Err(e)
    }
}

impl LcdDevice for AsusRogLcd {
    fn info(&self) -> &LcdInfo {
        &self.info
    }

    fn capabilities(&self) -> LcdCapabilities {
        LcdCapabilities {
            live: self.patched.then(stream::live_caps),
            hw_monitor: Some(HwMonitorCaps {
                layouts: HwLayout::ALL
                    .into_iter()
                    .map(|l| HwMonitorLayout {
                        id: l.id().into(),
                        name: l.name().into(),
                        slots: l.slots() as u8,
                        themes: if l == HwLayout::Multi { vec![3] } else { Vec::new() },
                        default_slots: Vec::new(),
                    })
                    .collect(),
                themes: THEMES.to_vec(),
                label_max_bytes: LABEL_MAX,
                value_max_bytes: VALUE_MAX,
                max_update_hz: 2.0,
            }),
            builtin_wallpapers: BUILTIN_WALLPAPERS,
            builtin_animations: BUILTIN_ANIMATIONS,
            flash_images: Some(FlashImageCaps {
                slots: FLASH_SLOTS,
                width: WIDTH,
                height: HEIGHT,
            }),
            can_turn_off: true,
            has_device_mode: false,
            brightness: true,
            stops_readings: false,
            keepalive_ms: Some(500),
            notes: vec![
                "Experimental: not yet tested on real hardware.".into(),
                if self.patched {
                    "Live pictures: Candela installed the streaming firmware on this panel. \
                     A few pictures a second at most."
                        .into()
                } else {
                    "No live frames on stock firmware; use the built-in hardware monitor, \
                     which shows any label and value Candela sends."
                        .into()
                },
                "Uploading an image writes the panel's flash memory: only on request.".into(),
                "On Windows, Armoury Crate (LiveDash) may hold the panel.".into(),
            ],
        }
    }

    fn start(&mut self) -> DeviceResult<()> {
        // No state query is known: just check the link and log whatever the panel
        // answers to a sync, for protocol notes from real hardware.
        self.drain();
        self.close_left_open()?;
        self.send(&packets::sync())?;
        let mut buf = [0u8; REPORT_LEN];
        if let Ok(n) = self.hid.read(&mut buf, Duration::from_millis(100)) {
            tracing::debug!("{}: reply to sync: {:02x?}", self.info.name, &buf[..n.min(16)]);
        }
        // Started again while live, after a sleep: the panel shows whatever it
        // restored, so the live mode is entered from the beginning.
        self.live_stale = self.live;
        Ok(())
    }

    fn set_brightness(&mut self, percent: u8) -> DeviceResult<()> {
        self.brightness = percent.min(100);
        self.brightness_set = true;
        self.write_brightness()
    }

    fn set_mode(&mut self, mode: &LcdMode) -> DeviceResult<()> {
        if *mode == LcdMode::Live {
            return self.enter_live();
        }
        // Another mode: leave the live mode the described way first.
        self.leave_live()?;
        match mode {
            LcdMode::Off => self.set_mode_report(packets::off())?,
            LcdMode::BuiltinWallpaper { index } if *index < BUILTIN_WALLPAPERS => {
                self.set_mode_report(packets::builtin_wallpaper(*index))?
            }
            LcdMode::BuiltinAnimation { index } if *index < BUILTIN_ANIMATIONS => {
                self.set_mode_report(packets::animation(*index))?
            }
            LcdMode::FlashImage { slot } if *slot < FLASH_SLOTS => {
                self.set_mode_report(packets::flash_image(*slot))?
            }
            LcdMode::HardwareMonitor { layout, theme } => {
                let l = HwLayout::from_id(layout).ok_or_else(|| {
                    DeviceError::Unsupported(format!("hardware-monitor layout {layout:?}"))
                })?;
                if !THEMES.contains(theme) {
                    return Err(DeviceError::Unsupported(format!("theme {theme}")));
                }
                // The multi layout only exists in theme 3.
                let theme = if l == HwLayout::Multi { 3 } else { *theme };
                self.send(&packets::sync())?;
                self.send(&packets::hw_layout(l, theme))?;
                self.send(&packets::hw_monitor())?;
                self.layout = Some(l);
                self.slots_sent.clear();
                self.slots_written_at = None;
                self.slots_refreshed_at = None;
                self.mode = Some(LcdMode::HardwareMonitor {
                    layout: l.id().into(),
                    theme,
                });
                return self.flush_slots();
            }
            other => return Err(DeviceError::Unsupported(format!("mode {other:?}"))),
        }
        self.layout = None;
        self.mode = Some(mode.clone());
        Ok(())
    }

    fn mode(&self) -> Option<LcdMode> {
        self.mode.clone()
    }

    fn show_frame(&mut self, frame: &Frame) -> DeviceResult<()> {
        if !self.live || self.live_stale {
            return Err(DeviceError::Unsupported(if self.patched {
                "live frames: not in the live mode".into()
            } else {
                "live frames need the streaming firmware installed through Candela".into()
            }));
        }
        // The panel is at 100 % while live: the picture carries the brightness.
        let dimmed;
        let frame = if self.brightness < 100 {
            dimmed = frame.dimmed(self.brightness);
            &dimmed
        } else {
            frame
        };
        let data = stream::to_bgra(frame).ok_or_else(|| {
            DeviceError::Unsupported(format!("frames must be {WIDTH}×{HEIGHT}"))
        })?;
        if let Some(t) = self.frame_sent_at {
            let since = self.clock.now().saturating_duration_since(t);
            if since < stream::FRAME_GAP {
                self.clock.sleep(stream::FRAME_GAP - since);
            }
        }
        let started = self.clock.now();
        let r = self.send_frame(&data);
        self.frame_sent_at = Some(self.clock.now());
        let took = self.frame_sent_at.unwrap_or(started).saturating_duration_since(started);
        self.frames_sent += 1;
        // How long frames take on the wire: the first, then every 100th (debug log).
        if self.frames_sent == 1 || self.frames_sent.is_multiple_of(100) {
            tracing::debug!("{}: frame {} took {} ms", self.info.name, self.frames_sent, took.as_millis());
        }
        if let Err(e) = r {
            tracing::warn!(
                "{}: live picture {} failed after {} ms ({e}); back to the built-in wallpaper, live pictures are tried again after a pause",
                self.info.name,
                self.frames_sent,
                took.as_millis()
            );
            // Stop at once, leave the mode once (whatever that gives), report. The
            // caller enters the live mode again after a pause (no sooner than
            // `LIVE_RETRY_MIN`), with the same commands as the first time.
            self.live_failed_at = Some(self.clock.now());
            let _ = self.leave_live();
            return Err(e);
        }
        Ok(())
    }

    fn set_hw_monitor_slots(&mut self, slots: &[HwSlot]) -> DeviceResult<()> {
        self.slots = slots
            .iter()
            .map(|s| {
                HwSlot::new(
                    truncate_utf8(&s.label, LABEL_MAX),
                    truncate_utf8(&s.value, VALUE_MAX),
                )
            })
            .collect();
        self.flush_slots()
    }

    fn write_image_to_flash(
        &mut self,
        slot: u8,
        image: &Frame,
        _consent: FlashWriteConsent,
    ) -> DeviceResult<()> {
        self.check_flash_allowed(slot)?;
        self.leave_live()?;
        let fitted = image.resized(WIDTH, HEIGHT, Fit::Cover);
        let jpeg = JpegEncoder::new(JPEG).encode(&fitted)?;
        tracing::info!(
            "{}: writing a {}-byte image to flash slot {slot}",
            self.info.name,
            jpeg.len()
        );
        self.flash_operation(slot, |s| s.upload(slot, &jpeg))?;
        self.set_mode(&LcdMode::FlashImage { slot })
            .map_err(|e| in_step("the picture is stored, but showing it failed", e))
    }

    fn erase_flash_image(&mut self, slot: u8, _consent: FlashWriteConsent) -> DeviceResult<()> {
        self.check_flash_allowed(slot)?;
        self.leave_live()?;
        tracing::info!("{}: erasing flash slot {slot}", self.info.name);
        self.flash_operation(slot, |s| s.erase(slot))?;
        self.set_mode(&LcdMode::BuiltinWallpaper { index: 0 })
            .map_err(|e| in_step("the slot is erased, but showing the wallpaper failed", e))
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        self.close_left_open()?;
        if self.brightness_pending {
            self.write_brightness()?;
        }
        self.flush_slots()
    }

    fn live_refresh(&self) -> Option<Duration> {
        self.patched.then_some(stream::LIVE_REFRESH)
    }

    fn options(&self) -> Vec<DeviceOption> {
        vec![
            DeviceOption::boolean(
                "standby_wallpaper",
                "Wallpaper in sleep",
                "Keep the default wallpaper lit on standby power while the PC sleeps or is off. \
                 Probably stored in the panel, so it is only sent with brightness changes.",
                self.standby_wallpaper,
                false,
            ),
            DeviceOption {
                key: "on_stop".into(),
                label: "When Candela stops".into(),
                help: "What the panel shows when Candela exits while it shows the hardware \
                       monitor (its values would freeze)."
                    .into(),
                kind: OptionKind::Choice {
                    options: OnStop::CHOICES.iter().map(|(l, _)| l.to_string()).collect(),
                },
                value: self.on_stop.label().into(),
                default: OnStop::Wallpaper.label().into(),
                group: None,
                on_device: false,
                for_now: false,
            },
        ]
    }

    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        let opt = self
            .options()
            .into_iter()
            .find(|o| o.key == key)
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
        let v = opt.check(value)?;
        match key {
            "standby_wallpaper" => {
                let on = v.as_bool().unwrap_or(false);
                if on != self.standby_wallpaper {
                    self.standby_wallpaper = on;
                    // Only reaches the panel once a brightness was set this session.
                    if self.brightness_set {
                        self.write_brightness()?;
                    }
                }
            }
            "on_stop" => {
                let label = v.as_str().unwrap_or_default();
                self.on_stop = OnStop::CHOICES
                    .iter()
                    .find(|(l, _)| *l == label)
                    .map(|(_, o)| *o)
                    .unwrap_or(OnStop::Wallpaper);
            }
            _ => unreachable!("checked above"),
        }
        Ok(())
    }

    fn stop(&mut self) -> DeviceResult<()> {
        // Live: always left for wallpaper 0, then whatever else the user chose.
        let was_live = self.live;
        let left = self.leave_live();
        // The last chance: an open slot stays writable without Candela too.
        let _ = self.close_left_open();
        if self.brightness_pending {
            self.brightness_written_at = None;
            let _ = self.write_brightness();
        }
        if was_live {
            match self.on_stop {
                OnStop::Animation => self.set_mode(&LcdMode::BuiltinAnimation { index: 0 })?,
                OnStop::Off => self.set_mode(&LcdMode::Off)?,
                OnStop::Wallpaper | OnStop::Keep => {}
            }
            return left;
        }
        if self.mode.as_ref().is_some_and(LcdMode::needs_host) {
            match self.on_stop {
                OnStop::Wallpaper => self.set_mode(&LcdMode::BuiltinWallpaper { index: 0 })?,
                OnStop::Animation => self.set_mode(&LcdMode::BuiltinAnimation { index: 0 })?,
                OnStop::Off => self.set_mode(&LcdMode::Off)?,
                OnStop::Keep => {}
            }
        }
        Ok(())
    }
}

impl Drop for AsusRogLcd {
    /// Never leaves the panel in the live mode, also when the service drops the
    /// driver without stopping it (an error, an unplugged panel: then this fails
    /// quietly).
    fn drop(&mut self) {
        let _ = self.leave_live();
    }
}

/// Opens one matched HID interface (interface 1) of a supported panel.
pub fn open(
    api: &HidApi,
    info: &hidapi::DeviceInfo,
    entry: &'static SupportedLcd,
) -> DeviceResult<Box<dyn LcdDevice>> {
    let hid = HidapiIo::open(api, info, HOLDERS)?;
    let location = info.path().to_string_lossy().into_owned();
    let (vid, pid) = (entry.vid, entry.pid);
    let read = info.serial_number().map(str::trim).filter(|s| !s.is_empty());
    let extreme = (vid, pid) == (SUPPORTED[0].vid, SUPPORTED[0].pid);
    let units: std::collections::HashSet<String> = api
        .device_list()
        .filter(|d| (d.vendor_id(), d.product_id()) == (vid, pid))
        .map(physical_key)
        .collect();
    // "0b05:1c83:" and the USB device's instance id.
    let device = usb_key(info);
    let usb = device.as_deref().and_then(|k| k.splitn(3, ':').nth(2)).and_then(stream::usb_serial);
    let who = stream::identify(read, usb, &location, extreme && units.len() == 1);
    let serial = who.serial.clone();
    let serial_for_bulk = serial.clone();
    let open_bulk: BulkOpener = Box::new(move || {
        let found = crate::transport::usb::list(&[(vid, pid)])?;
        let pick = if found.len() == 1 {
            found.into_iter().next()
        } else {
            found
                .into_iter()
                .find(|d| d.serial_number().is_some() && d.serial_number() == serial_for_bulk.as_deref())
        };
        let dev = pick.ok_or_else(|| {
            DeviceError::Io("cannot find the panel's USB bulk interface (interface 0)".into())
        })?;
        let bulk = NusbBulk::open(dev, 0, false, &[BULK_OUT], HOLDERS)?;
        Ok(Box::new(bulk) as Box<dyn BulkIo>)
    });
    let release = info.release_number();
    let lcd_info = LcdInfo {
        id: format!("{DRIVER}:{vid:04x}:{pid:04x}:{}", who.tail),
        name: entry.name.into(),
        vendor: entry.vendor.into(),
        driver: DRIVER.into(),
        location,
        serial,
        // The USB device release number; often the panel firmware version (0109).
        firmware: (release != 0).then(|| format!("{release:04x}")),
        width: WIDTH,
        height: HEIGHT,
        shape: crate::device::LcdShape::Rectangle,
    };
    let patched = stream::recorded_patched(&lcd_info);
    // Never the serial number itself: logs are shared.
    tracing::info!(
        "{}: opened; serial number {}; {}",
        entry.name,
        match (usb, read) {
            (Some(u), Some(r)) if !r.eq_ignore_ascii_case(u) => "known to Windows (the panel itself gave another one)",
            (Some(_), _) => "known to Windows",
            (None, Some(_)) => "read",
            (None, None) if who.recalled => "not read this time, taken for the panel Candela knows",
            (None, None) => "not read, and no panel known from before",
        },
        stream::record_note(patched)
    );
    Ok(Box::new(
        AsusRogLcd::new(lcd_info, Box::new(hid), open_bulk, Arc::new(SystemClock))
            .with_patched_firmware(patched),
    ))
}

/// A panel that isn't open: every transfer fails, nothing goes out.
struct Closed;

impl HidIo for Closed {
    fn write(&mut self, _: &[u8]) -> DeviceResult<()> {
        Err(DeviceError::Disconnected)
    }
    fn read(&mut self, _: &mut [u8], _: Duration) -> DeviceResult<usize> {
        Err(DeviceError::Disconnected)
    }
}

/// The panel that should be there but wasn't found, or couldn't be opened at
/// `location` (`glacial`: the Glacial's), as far as it is known, for the service to
/// list with its settings: who it is, what it can do and its options. It is not
/// open, and nothing is ever sent through it.
pub fn absent(glacial: bool, location: Option<&str>) -> Box<dyn LcdDevice> {
    let entry = &SUPPORTED[usize::from(glacial)];
    let who = stream::identify(None, None, location.unwrap_or("/panel"), !glacial);
    let info = LcdInfo {
        id: format!("{DRIVER}:{:04x}:{:04x}:{}", entry.vid, entry.pid, who.tail),
        name: entry.name.into(),
        vendor: entry.vendor.into(),
        driver: DRIVER.into(),
        location: location.unwrap_or_default().into(),
        serial: who.serial,
        firmware: None,
        width: WIDTH,
        height: HEIGHT,
        shape: crate::device::LcdShape::Rectangle,
    };
    let patched = stream::recorded_patched(&info);
    let closed: BulkOpener = Box::new(|| Err(DeviceError::Disconnected));
    Box::new(AsusRogLcd::new(info, Box::new(Closed), closed, Arc::new(SystemClock)).with_patched_firmware(patched))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport::mock::{Event, Fail, MockBus, MockHid, Reply};

    /// A panel of its own for every test: what each got is remembered process-wide
    /// (see [`SENT`]).
    fn test_info() -> LcdInfo {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        LcdInfo {
            id: format!("asus_rog_lcd:test{n}"),
            name: "Test LCD".into(),
            vendor: "ASUS".into(),
            driver: DRIVER.into(),
            location: "mock".into(),
            serial: None,
            firmware: None,
            width: WIDTH,
            height: HEIGHT,
            shape: crate::device::LcdShape::Rectangle,
        }
    }

    fn lcd(bus: &MockBus) -> AsusRogLcd {
        let b = bus.clone();
        AsusRogLcd::new(
            test_info(),
            Box::new(bus.hid()),
            Box::new(move || Ok(Box::new(b.bulk()) as Box<dyn BulkIo>)),
            bus.clock(),
        )
    }

    fn hex(p: &[u8]) -> Vec<u8> {
        // Everything up to the last non-zero byte, for compact assertions.
        let end = p.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
        p[..end].to_vec()
    }

    #[test]
    fn exact_packet_bytes() {
        assert_eq!(hex(&packets::sync()), vec![0xEC, 0xDC]);
        assert_eq!(hex(&packets::off()), vec![0xEC, 0x51]);
        assert_eq!(packets::off().len(), 65);
        assert_eq!(hex(&packets::builtin_wallpaper(5)), vec![0xEC, 0x51, 0x11, 0x00, 0x05]);
        assert_eq!(hex(&packets::flash_image(2)), vec![0xEC, 0x51, 0x11, 0x01, 0x02]);
        assert_eq!(hex(&packets::animation(1)), vec![0xEC, 0x51, 0x14, 0x00, 0x01]);
        assert_eq!(hex(&packets::hw_monitor()), vec![0xEC, 0x51, 0x21]);
        assert_eq!(
            hex(&packets::hw_layout(HwLayout::Multi, 3)),
            vec![0xEC, 0x52, 0x00, 0x04, 0x00, 0x03]
        );
        let b = packets::brightness(150, true);
        assert_eq!(
            hex(&b),
            vec![0xEC, 0x5C, 0x01, 0, 0, 100, 0, 0, 0, 100, 0x14, 0, 0, 0, 0, 100, 0x14]
        );
        assert_eq!(packets::brightness(40, false)[16], 0x00);
    }

    #[test]
    fn slot_strings_fill_their_fields_and_cut_cleanly() {
        let p = packets::hw_slot(4, "GPU POWER", "512 W");
        assert_eq!(&p[..3], &[0xEC, 0x53, 4]);
        assert_eq!(&p[3..12], b"GPU POWER");
        assert_eq!(p[12..21], [0; 9]);
        assert_eq!(&p[21..26], b"512 W");
        let long = packets::hw_slot(0, "ABCDEFGHIJKLMNOPQRSTUV", &"9".repeat(60));
        assert_eq!(&long[3..20], b"ABCDEFGHIJKLMNOPQ");
        assert_eq!(long[20], 0, "label keeps its terminator");
        assert_eq!(&long[21..64], "9".repeat(43).as_bytes());
        assert_eq!(long[64], 0, "value keeps its terminator");
        // "℃" is three bytes; a cut inside it drops the whole character.
        let t = packets::hw_slot(0, "CPU", &format!("{}45.0\u{2103}", "x".repeat(37)));
        assert_eq!(&t[21..21 + 41], format!("{}45.0", "x".repeat(37)).as_bytes());
        assert_eq!(t[62], 0);
    }

    #[test]
    fn safety_net_refuses_dangerous_commands() {
        let ok = |p: &[u8; REPORT_LEN]| check_report(p, false).is_ok();
        assert!(ok(&packets::sync()));
        assert!(ok(&packets::hw_monitor()));
        // Bootloader entry, flash erase, device reset, bootloader info.
        for cmd in [0x10u8, 0x20, 0x2F, 0x8C, 0x00, 0xFF] {
            assert!(!ok(&report(cmd, &[0xAA, 0x41, 0x53])), "{cmd:#04x}");
            assert!(check_report(&report(cmd, &[]), true).is_err(), "{cmd:#04x}");
        }
        // Frame-stream mode and its frame announcement, firmware size announcement.
        assert!(!ok(&report(CMD_SET_MODE, &[0x20])));
        assert!(check_report(&report(CMD_SIZE, &[0x03]), true).is_err());
        assert!(check_report(&report(CMD_SIZE, &[0x01]), true).is_err());
        assert!(check_report(&[0xEC, 0x51], false).is_err());
    }

    #[test]
    fn flash_messages_only_pass_in_a_flash_session_and_only_as_described() {
        let passes = |lead: &[u8], session: bool| check_report(&golden(lead), session).is_ok();
        let mut described: Vec<Vec<u8>> = STORE[..7].iter().map(|m| m.to_vec()).collect();
        described.extend((0..4).map(|n| vec![0xEC, 0x72, 0x01, 0x01, n]));
        described.push(vec![0xEC, 0x73, 0x03]);
        for m in &described {
            assert!(passes(m, true), "{m:02x?}");
            assert!(!passes(m, false), "outside a session: {m:02x?}");
            assert!(check_report_in(&golden(m), false, Live::Allowed).is_err());
            assert!(check_report_in(&golden(m), true, Live::Active).is_err());
            // Any other byte in it that isn't zero as described.
            let mut other = golden(m);
            other[64] = 1;
            assert!(check_report(&other, true).is_err(), "{m:02x?}");
        }
        for m in [
            &[0xEC, 0x72, 0x01, 0x01, 4][..],
            &[0xEC, 0x72, 0x01, 0x02, 0],
            &[0xEC, 0x71, 0x01],
            &[0xEC, 0x73, 0x02],
            &[0xEC, 0x7F, 0x02],                         // a length of 0
            &[0xEC, 0x7F, 0x02, 0x01, 0x00, 0x10],       // more than a megabyte
            &[0xEC, 0x7F, 0x01, 0x70, 0x11, 0x01],       // a firmware image
            &[0xEC, 0x7F, 0x03, 0x00, 0x40, 0x38, 0x00], // a live frame
        ] {
            assert!(!passes(m, true), "{m:02x?}");
        }
        // Of all commands with one more byte these are the only ones, and nothing of
        // the update mode is among them.
        let mut left = Vec::new();
        for (cmd, arg) in (0..=255u8).flat_map(|c| (0..=255u8).map(move |a| (c, a))) {
            if passes(&[0xEC, cmd, arg], true) {
                left.push((cmd, arg));
            }
        }
        assert_eq!(left, [(0x72, 0x01), (0x73, 0x01), (0x73, 0x03), (0x73, 0xFF), (0xDC, 0x00), (0xF1, 0x00)]);
    }

    #[test]
    fn modes_send_sync_first_with_pacing() {
        let bus = MockBus::new();
        let mut l = lcd(&bus);
        l.set_mode(&LcdMode::BuiltinWallpaper { index: 2 }).unwrap();
        l.set_mode(&LcdMode::BuiltinAnimation { index: 1 }).unwrap();
        l.set_mode(&LcdMode::FlashImage { slot: 3 }).unwrap();
        l.set_mode(&LcdMode::Off).unwrap();
        let w: Vec<Vec<u8>> = bus.hid_writes().iter().map(|p| hex(p)).collect();
        assert_eq!(
            w,
            vec![
                vec![0xEC, 0xDC],
                vec![0xEC, 0x51, 0x11, 0x00, 0x02],
                vec![0xEC, 0xDC],
                vec![0xEC, 0x51, 0x14, 0x00, 0x01],
                vec![0xEC, 0xDC],
                vec![0xEC, 0x51, 0x11, 0x01, 0x03],
                vec![0xEC, 0xDC],
                vec![0xEC, 0x51],
            ]
        );
        // Every report is followed by the 5 ms gap.
        let ev = bus.events();
        for (i, e) in ev.iter().enumerate() {
            if matches!(e, Event::HidWrite(_)) {
                assert_eq!(ev[i + 1], Event::Sleep(PACKET_GAP));
            }
        }
        assert!(l.set_mode(&LcdMode::BuiltinWallpaper { index: 6 }).is_err());
        assert!(l.set_mode(&LcdMode::FlashImage { slot: 4 }).is_err());
        assert!(l.set_mode(&LcdMode::Live).is_err());
        assert!(l.set_mode(&LcdMode::Device).is_err());
        assert_eq!(l.mode(), Some(LcdMode::Off));
    }

    #[test]
    fn hardware_monitor_sends_layout_then_changed_slots() {
        let bus = MockBus::new();
        let mut l = lcd(&bus);
        l.set_hw_monitor_slots(&[HwSlot::new("CPU", "45 °C"), HwSlot::new("GPU", "61 °C")])
            .unwrap();
        assert!(bus.hid_writes().is_empty(), "nothing sent outside monitor mode");
        l.set_mode(&LcdMode::HardwareMonitor {
            layout: "dual".into(),
            theme: 2,
        })
        .unwrap();
        let w = bus.hid_writes();
        assert_eq!(hex(&w[0]), vec![0xEC, 0xDC]);
        assert_eq!(hex(&w[1]), vec![0xEC, 0x52, 0x00, 0x01, 0x00, 0x02]);
        assert_eq!(hex(&w[2]), vec![0xEC, 0x51, 0x21]);
        assert_eq!(w[3], packets::hw_slot(0, "CPU", "45 °C").to_vec());
        assert_eq!(w[4], packets::hw_slot(1, "GPU", "61 °C").to_vec());
        assert_eq!(w.len(), 5);
        bus.clear_events();
        // Too soon: held back, then sent by keepalive. Only the changed slot goes out.
        l.set_hw_monitor_slots(&[HwSlot::new("CPU", "46 °C"), HwSlot::new("GPU", "61 °C")])
            .unwrap();
        assert!(bus.hid_writes().is_empty());
        bus.clock().sleep(SLOT_MIN_GAP);
        l.keepalive().unwrap();
        assert_eq!(bus.hid_writes(), vec![packets::hw_slot(0, "CPU", "46 °C").to_vec()]);
        // Unchanged slots are refreshed every few seconds.
        bus.clear_events();
        bus.clock().sleep(SLOT_REFRESH);
        l.keepalive().unwrap();
        assert_eq!(bus.hid_writes().len(), 2);
        // Multi always uses theme 3; unknown layouts and themes are refused.
        l.set_mode(&LcdMode::HardwareMonitor {
            layout: "multi".into(),
            theme: 1,
        })
        .unwrap();
        assert_eq!(
            l.mode(),
            Some(LcdMode::HardwareMonitor {
                layout: "multi".into(),
                theme: 3
            })
        );
        assert!(
            l.set_mode(&LcdMode::HardwareMonitor {
                layout: "quad".into(),
                theme: 1
            })
            .is_err()
        );
        assert!(
            l.set_mode(&LcdMode::HardwareMonitor {
                layout: "single".into(),
                theme: 9
            })
            .is_err()
        );
    }

    #[test]
    fn brightness_is_coalesced_and_carries_the_standby_setting() {
        let bus = MockBus::new();
        let mut l = lcd(&bus);
        l.set_brightness(80).unwrap();
        l.set_brightness(60).unwrap();
        l.set_brightness(40).unwrap();
        assert_eq!(bus.hid_writes(), vec![packets::brightness(80, false).to_vec()]);
        l.keepalive().unwrap();
        assert_eq!(bus.hid_writes().len(), 1, "still within the 1 s gap");
        bus.clock().sleep(BRIGHTNESS_MIN_GAP);
        l.keepalive().unwrap();
        assert_eq!(bus.hid_writes()[1], packets::brightness(40, false).to_vec());
        // Same value again: nothing sent.
        bus.clock().sleep(BRIGHTNESS_MIN_GAP);
        l.set_brightness(40).unwrap();
        assert_eq!(bus.hid_writes().len(), 2);
        // The standby option rides on the brightness report.
        l.set_option("standby_wallpaper", &serde_json::json!(true)).unwrap();
        assert_eq!(bus.hid_writes()[2], packets::brightness(40, true).to_vec());
        assert!(l.set_option("standby_wallpaper", &serde_json::json!(3)).is_err());
    }

    #[test]
    fn a_panel_opened_again_gets_no_report_it_already_has() {
        let bus = MockBus::new();
        let info = test_info();
        let open = |bus: &MockBus| {
            let b = bus.clone();
            AsusRogLcd::new(
                info.clone(),
                Box::new(bus.hid()),
                Box::new(move || Ok(Box::new(b.bulk()) as Box<dyn BulkIo>)),
                bus.clock(),
            )
        };
        let mut l = open(&bus);
        l.set_option("standby_wallpaper", &serde_json::json!(true)).unwrap();
        l.set_brightness(70).unwrap();
        assert_eq!(bus.hid_writes(), vec![packets::brightness(70, true).to_vec()]);
        l.stop().unwrap();
        drop(l);
        // Opened again (a rescan, a reconnect): the saved settings are restored and
        // the same brightness set, and nothing goes out.
        bus.clear_events();
        let mut l = open(&bus);
        l.set_option("standby_wallpaper", &serde_json::json!(true)).unwrap();
        l.set_brightness(70).unwrap();
        bus.clock().sleep(BRIGHTNESS_MIN_GAP);
        l.keepalive().unwrap();
        assert!(bus.hid_writes().is_empty());
        // A change still does.
        l.set_brightness(60).unwrap();
        assert_eq!(bus.hid_writes(), vec![packets::brightness(60, true).to_vec()]);
        // Restoring a changed flag before a brightness is set sends nothing yet.
        bus.clear_events();
        let mut l = open(&bus);
        l.set_option("standby_wallpaper", &serde_json::json!(false)).unwrap();
        assert!(bus.hid_writes().is_empty());
        l.set_brightness(60).unwrap();
        assert_eq!(bus.hid_writes(), vec![packets::brightness(60, false).to_vec()]);
    }

    #[test]
    fn standby_option_alone_sends_nothing() {
        let bus = MockBus::new();
        let mut l = lcd(&bus);
        l.set_option("standby_wallpaper", &serde_json::json!(true)).unwrap();
        assert!(bus.hid_writes().is_empty());
        l.set_brightness(70).unwrap();
        assert_eq!(bus.hid_writes(), vec![packets::brightness(70, true).to_vec()]);
    }

    /* Storing and erasing a picture (docs/protocols/asus-rog-lcd-upload.md, section 13) */

    /// The messages that store a picture of 70,000 bytes in slot 2. Its 18 blocks go
    /// out between the fifth and the sixth.
    const STORE: [&[u8]; 8] = [
        &[0xEC, 0x71, 0x01, 0x01],
        &[0xEC, 0xF1],
        &[0xEC, 0x72, 0x01, 0x01, 0x02],
        &[0xEC, 0x73, 0x01],
        &[0xEC, 0x7F, 0x02, 0x70, 0x11, 0x01, 0x00],
        &[0xEC, 0x73, 0xFF],
        &[0xEC, 0x72, 0x01],
        &[0xEC, 0xDC],
    ];
    /// The messages that erase slot 2.
    const ERASE: [&[u8]; 4] = [&[0xEC, 0x72, 0x01, 0x01, 0x02], &[0xEC, 0x73, 0x03], &[0xEC, 0x72, 0x01], &[0xEC, 0xDC]];
    const CLOSE: [&[u8]; 2] = [&[0xEC, 0x72, 0x01], &[0xEC, 0xDC]];

    fn goldens(messages: &[&[u8]]) -> Vec<Vec<u8>> {
        messages.iter().map(|m| golden(m)).collect()
    }

    /// A picture's bytes; none is zero, so the filling shows.
    fn picture(len: usize) -> Vec<u8> {
        (0..len).map(|i| (i % 251) as u8 + 1).collect()
    }

    fn store(l: &mut AsusRogLcd, jpeg: &[u8]) -> DeviceResult<()> {
        l.flash_operation(2, |s| s.upload(2, jpeg))
    }

    fn erase(l: &mut AsusRogLcd) -> DeviceResult<()> {
        l.flash_operation(2, |s| s.erase(2))
    }

    /// What the test's panel answers instead of the described answer, if anything.
    type Instead = Option<Vec<Vec<u8>>>;

    /// A panel that answers as described, except where `instead` gives something.
    fn flash_panel(bus: &MockBus, mut instead: impl FnMut(&Event) -> Instead + Send + 'static) {
        bus.respond(move |e| {
            let answers = instead(e).unwrap_or_else(|| match e {
                Event::HidWrite(p) if p[1] == 0x71 => vec![vec![0xEE, 0x12]],
                Event::HidWrite(p) if p[1] == 0x73 && p[2] == 0xFF => vec![vec![0xEE, 0x13, 0x00, 0xFF]],
                // The byte the description leaves open holds something.
                Event::HidWrite(p) if p[1] == 0x73 => vec![vec![0xEE, 0x13, 0x5A, p[2]]],
                Event::BulkWrite { .. } => vec![vec![0xEE, 0x14]],
                _ => vec![],
            });
            answers.iter().map(|a| Reply::Hid(golden(a))).collect()
        });
    }

    /// `answers` to the message `lead` alone.
    fn answer_to(lead: &'static [u8], answers: Vec<Vec<u8>>) -> impl FnMut(&Event) -> Instead + Send + 'static {
        move |e| matches!(e, Event::HidWrite(p) if *p == golden(lead)).then(|| answers.clone())
    }

    /// `answers` to the block `nth` (from 1) alone.
    fn answer_to_block(nth: usize, answers: Vec<Vec<u8>>) -> impl FnMut(&Event) -> Instead + Send + 'static {
        let mut seen = 0;
        move |e| {
            seen += usize::from(matches!(e, Event::BulkWrite { .. }));
            (seen == nth && matches!(e, Event::BulkWrite { .. })).then(|| answers.clone())
        }
    }

    #[test]
    fn storing_and_erasing_golden_packets() {
        let packets = [
            packets::picture_coming(),
            packets::picture_coming_rest(),
            packets::open_slot(2),
            packets::begin_data(),
            packets::picture_length(70_000),
            packets::end_data(),
            packets::close_slot(),
            packets::sync(),
        ];
        assert_eq!(packets.map(|p| p.to_vec()).to_vec(), goldens(&STORE));
        assert_eq!(packets::erase_slot().to_vec(), golden(ERASE[1]));
    }

    #[test]
    fn a_picture_is_stored_in_the_described_order() {
        let bus = MockBus::new();
        flash_panel(&bus, |_| None);
        let mut l = lcd(&bus);
        let jpeg = picture(70_000);
        store(&mut l, &jpeg).unwrap();
        assert_eq!(bus.hid_writes(), goldens(&STORE));
        let blocks = bus.bulk_writes();
        assert_eq!(blocks.len(), 18);
        assert!(blocks.iter().all(|(endpoint, b)| *endpoint == 0x02 && b.len() == 4096));
        let last = &blocks[17].1;
        assert_eq!((&last[..368], &last[368..]), (&jpeg[17 * 4096..], &[0u8; 3728][..]));
        let sent: Vec<u8> = blocks.into_iter().flat_map(|(_, b)| b).collect();
        assert_eq!(sent[..70_000], jpeg);
        let ev = bus.events();
        assert_eq!(ev[0], Event::ClearHalt(BULK_OUT), "before any message");
        let at = |lead: &[u8]| ev.iter().position(|e| *e == Event::HidWrite(golden(lead))).unwrap();
        let is_block = |e: &Event| matches!(e, Event::BulkWrite { .. });
        assert!(at(STORE[4]) < ev.iter().position(is_block).unwrap());
        assert!(ev.iter().rposition(is_block).unwrap() < at(STORE[5]));
        for (i, e) in ev.iter().enumerate() {
            match e {
                // One block at a time: the panel's answer is read before anything else.
                Event::BulkWrite { .. } => {
                    assert!(matches!(&ev[i + 1], Event::HidRead { data: Some(d), .. } if d[..2] == [0xEE, 0x14]));
                }
                Event::HidWrite(p) => {
                    assert_eq!(ev[i + 1], Event::Sleep(PACKET_GAP));
                    let answered = [0x71, 0x73].contains(&p[1]);
                    assert_eq!(ev[i + 2] == Event::Sleep(SETTLE), !answered, "{:02x?}", &p[..4]);
                }
                _ => {}
            }
        }
        assert!(!l.flash_session && !is_left_open(&l.info.id));
    }

    #[test]
    fn a_picture_fills_whole_blocks_and_none_more() {
        for (len, blocks) in [(1, 1), (4095, 1), (4096, 1), (4097, 2), (8192, 2), (MAX_JPEG, 256)] {
            let bus = MockBus::new();
            flash_panel(&bus, |_| None);
            let jpeg = picture(len);
            store(&mut lcd(&bus), &jpeg).unwrap();
            let sent: Vec<u8> = bus.bulk_writes().into_iter().flat_map(|(_, b)| b).collect();
            assert_eq!(sent.len(), blocks * 4096, "{len}");
            assert_eq!(sent[..len], jpeg);
            assert!(sent[len..].iter().all(|b| *b == 0));
            assert_eq!(bus.hid_writes()[4][3..7], (len as u32).to_le_bytes(), "the length without the filling");
        }
        for len in [0, MAX_JPEG + 1] {
            let bus = MockBus::new();
            let e = store(&mut lcd(&bus), &picture(len)).unwrap_err();
            assert!(matches!(e, DeviceError::Unsupported(_)), "{e}");
            assert!(bus.events().is_empty(), "nothing sent");
        }
    }

    #[test]
    fn a_slot_is_erased_in_the_described_order() {
        let bus = MockBus::new();
        flash_panel(&bus, |_| None);
        erase(&mut lcd(&bus)).unwrap();
        assert_eq!(bus.hid_writes(), goldens(&ERASE));
        assert!(bus.bulk_writes().is_empty());
    }

    #[test]
    fn on_request_a_picture_is_stored_and_shown_and_erased_again() {
        let ask = FlashWriteConsent::from_user_action;
        let bus = MockBus::new();
        flash_panel(&bus, |_| None);
        let mut l = lcd(&bus);
        l.write_image_to_flash(2, &Frame::solid(300, 200, [200, 40, 10]), ask()).unwrap();
        let w = bus.hid_writes();
        let len = u32::from_le_bytes(w[4][3..7].try_into().unwrap()) as usize;
        let mut messages = goldens(&STORE);
        messages[4] = packets::picture_length(len as u32).to_vec();
        messages.extend(goldens(&[&[0xEC, 0xDC], &[0xEC, 0x51, 0x11, 0x01, 0x02]]));
        assert_eq!(w, messages);
        assert_eq!(l.mode(), Some(LcdMode::FlashImage { slot: 2 }));
        // A whole JPEG of 720 × 1280, then zeros.
        let sent: Vec<u8> = bus.bulk_writes().into_iter().flat_map(|(_, b)| b).collect();
        assert_eq!((&sent[..2], &sent[len - 2..len]), (&[0xFF, 0xD8][..], &[0xFF, 0xD9][..]));
        assert!(sent[len..].iter().all(|b| *b == 0));
        let sof = sent.windows(2).position(|w| w == [0xFF, 0xC0]).unwrap();
        assert_eq!(sent[sof + 5..sof + 9], [0x05, 0x00, 0x02, 0xD0]);
        // Not again right away, nor in a slot Candela doesn't offer.
        bus.clear_events();
        assert!(l.erase_flash_image(2, ask()).is_err());
        bus.clock().sleep(FLASH_MIN_GAP);
        assert!(l.erase_flash_image(4, ask()).is_err());
        assert!(l.write_image_to_flash(4, &Frame::solid(8, 8, [0, 0, 0]), ask()).is_err());
        assert!(bus.hid_writes().is_empty() && bus.bulk_writes().is_empty());
        l.erase_flash_image(2, ask()).unwrap();
        let mut messages = goldens(&ERASE);
        messages.extend(goldens(&LEAVE));
        assert_eq!(bus.hid_writes(), messages);
        assert_eq!(l.mode(), Some(LcdMode::BuiltinWallpaper { index: 0 }));
    }

    #[test]
    fn storing_a_picture_leaves_the_live_mode_first() {
        let bus = MockBus::new();
        flash_panel(&bus, |_| None);
        let mut l = live_lcd(&bus, "1c83", true);
        l.set_mode(&LcdMode::Live).unwrap();
        bus.clear_events();
        l.write_image_to_flash(2, &Frame::solid(8, 8, [1, 2, 3]), FlashWriteConsent::from_user_action()).unwrap();
        assert_eq!(bus.hid_writes()[..3], goldens(&[LEAVE[0], LEAVE[1], STORE[0]]));
        assert!(!bus.hid_writes().iter().any(|p| p[..3] == [0xEC, 0x51, 0x20] || p[..3] == [0xEC, 0x7F, 0x03]));
    }

    /// Stores 70,000 bytes on a panel that fails somewhere, and checks what went out
    /// before the slot was closed: `messages` and `blocks`. Gives the error.
    fn store_fails(
        instead: impl FnMut(&Event) -> Instead + Send + 'static,
        messages: &[&[u8]],
        blocks: usize,
        limit: Duration,
    ) -> String {
        let bus = MockBus::new();
        flash_panel(&bus, instead);
        let mut l = lcd(&bus);
        let e = store(&mut l, &picture(70_000)).unwrap_err();
        let mut want = goldens(messages);
        // From the third message on the slot is open.
        if messages.len() > 2 {
            want.extend(goldens(&CLOSE));
        }
        assert_eq!(bus.hid_writes(), want, "{e}");
        assert_eq!(bus.bulk_writes().len(), blocks, "{e}");
        assert!(bus.elapsed() < limit + Duration::from_secs(1), "{e}: {:?}", bus.elapsed());
        assert!(!l.flash_session && !is_left_open(&l.info.id));
        e.to_string()
    }

    #[test]
    fn a_missing_or_wrong_answer_stops_storing_and_closes_the_slot() {
        let says = |e: String, words: &[&str]| assert!(words.iter().all(|w| e.contains(w)), "{e}");
        const UNKNOWN: &str = "what the slot holds now is unknown";
        // The announcement: the slot isn't opened.
        let e = store_fails(answer_to(STORE[0], vec![]), &STORE[..1], 0, QUICK_ANSWER);
        says(e, &["announcing the picture", "didn't answer within 5 s", "nothing was written"]);
        let e = store_fails(answer_to(STORE[0], vec![vec![0xEE, 0x13, 0, 1]]), &STORE[..1], 0, QUICK_ANSWER);
        says(e, &["announcing the picture", "kind 13, state 01", "nothing was written"]);
        // Begin: no length, no data.
        let e = store_fails(answer_to(STORE[3], vec![]), &STORE[..4], 0, QUICK_ANSWER);
        says(e, &["beginning the data", "didn't answer within 5 s", UNKNOWN]);
        let e = store_fails(answer_to(STORE[3], vec![vec![0xEE, 0x13, 0, 2]]), &STORE[..4], 0, QUICK_ANSWER);
        says(e, &["beginning the data", "kind 13, state 02", UNKNOWN]);
        // A block: none after it, and what is there isn't stored as a picture.
        for nth in [1, 3, 18] {
            let e = store_fails(answer_to_block(nth, vec![]), &STORE[..5], nth, QUICK_ANSWER);
            says(e, &[&format!("block {nth} of 18"), "didn't answer within 5 s", UNKNOWN]);
        }
        let e = store_fails(answer_to_block(3, vec![vec![0xEE, 0x15]]), &STORE[..5], 3, QUICK_ANSWER);
        says(e, &["block 3 of 18", "kind 15, state 00"]);
        // The end: another state, or an odd byte where the description has a zero.
        let e = store_fails(answer_to(STORE[5], vec![]), &STORE[..6], 18, SLOW_ANSWER);
        says(e, &["ending the data", "didn't answer within 30 s", UNKNOWN]);
        for (answer, words) in [([0xEE, 0x13, 0x00, 0x02], "state 02"), ([0xEE, 0x13, 0x01, 0xFF], "EE, 13, 01, FF")] {
            let e = store_fails(answer_to(STORE[5], vec![answer.to_vec()]), &STORE[..6], 18, SLOW_ANSWER);
            says(e, &["ending the data", "kind 13", words, UNKNOWN]);
        }
    }

    #[test]
    fn a_missing_or_wrong_answer_to_erasing_closes_the_slot() {
        for (answers, words) in [(vec![], "didn't answer within 30 s"), (vec![vec![0xEE, 0x13, 0, 4]], "kind 13, state 04")] {
            let bus = MockBus::new();
            flash_panel(&bus, answer_to(ERASE[1], answers));
            let e = erase(&mut lcd(&bus)).unwrap_err().to_string();
            assert!(e.contains("erasing the slot") && e.contains(words) && e.contains("is unknown"), "{e}");
            assert_eq!(bus.hid_writes(), goldens(&ERASE));
        }
    }

    #[test]
    fn other_reports_never_count_as_an_answer_nor_end_the_wait() {
        // Every answer comes after two others.
        let bus = MockBus::new();
        flash_panel(&bus, |e| match e {
            Event::HidWrite(p) if p[1] == 0x73 => {
                let middle = if p[2] == 0xFF { 0x00 } else { 0x07 };
                Some(vec![vec![0xEC, 0xDC], vec![0xEE, 0x13, 0x00, 0x02], vec![0xEE, 0x13, middle, p[2]]])
            }
            Event::BulkWrite { .. } => Some(vec![vec![0xEE, 0x12], vec![0xEC, 0x14], vec![0xEE, 0x14]]),
            _ => None,
        });
        store(&mut lcd(&bus), &picture(70_000)).unwrap();
        assert_eq!(bus.hid_writes(), goldens(&STORE));
        // Old answers wait before the upload, and more come before the data begins:
        // still one block only for a panel that doesn't answer the first.
        let old = || vec![vec![0xEE, 0x12], vec![0xEE, 0x14], vec![0xEE, 0x14], vec![0xEE, 0x13, 0x00, 0xFF], vec![0xEE, 0x13, 0x00, 0x01]];
        let bus = MockBus::new();
        old().into_iter().for_each(|r| bus.push_hid(golden(&r)));
        flash_panel(&bus, move |e| match e {
            Event::HidWrite(p) if p[1] == 0xF1 => Some(old()),
            Event::BulkWrite { .. } => Some(vec![]),
            _ => None,
        });
        assert!(store(&mut lcd(&bus), &picture(70_000)).is_err());
        assert_eq!(bus.bulk_writes().len(), 1);
        // Nor do they stand in for the first answer.
        let bus = MockBus::new();
        old().into_iter().for_each(|r| bus.push_hid(golden(&r)));
        assert!(store(&mut lcd(&bus), &picture(70_000)).is_err());
        assert_eq!(bus.hid_writes(), goldens(&STORE[..1]));
    }

    #[test]
    fn a_block_that_fails_is_not_sent_again_and_the_slot_is_closed() {
        for (fail, words) in [
            (Fail::Short(512), "only 512 of 4096 bytes sent"),
            (Fail::Timeout, "timed out"),
            (Fail::Stall, "stalled"),
            (Fail::Disconnected, "device disconnected"),
        ] {
            let bus = MockBus::new();
            let b = bus.clone();
            let mut seen = 0;
            flash_panel(&bus, move |e| {
                if matches!(e, Event::BulkWrite { .. }) {
                    seen += 1;
                    if seen == 1 {
                        b.fail_bulk_writes(1, fail);
                    }
                }
                None
            });
            let e = store(&mut lcd(&bus), &picture(70_000)).unwrap_err();
            assert_eq!(matches!(e, DeviceError::Disconnected), fail == Fail::Disconnected, "{e}");
            assert!(e.to_string().contains(words), "{e}");
            assert!(fail == Fail::Disconnected || e.to_string().contains("block 2 of 18"), "{e}");
            assert_eq!(bus.bulk_writes().len(), 2);
            assert_eq!(bus.hid_writes(), goldens(&[&STORE[..5], &CLOSE[..]].concat()));
        }
    }

    /// The message `nth` (from 0) can't be sent.
    fn message_fails(bus: &MockBus, nth: usize, fail: Fail) {
        if nth == 0 {
            bus.fail_hid_writes(1, fail);
        }
        let (b, mut seen) = (bus.clone(), 0);
        flash_panel(bus, move |e| {
            if matches!(e, Event::HidWrite(_)) {
                seen += 1;
                if seen == nth {
                    b.fail_hid_writes(1, fail);
                }
            }
            None
        });
    }

    #[test]
    fn a_message_that_cannot_be_sent_stops_storing_and_closes_the_slot() {
        const STEPS: [&str; 8] = [
            "announcing the picture",
            "announcing the picture, second part",
            "opening the slot",
            "beginning the data",
            "giving the length",
            "ending the data",
            "closing the slot",
            "the sync at the end",
        ];
        for fail in [Fail::Timeout, Fail::Disconnected] {
            for (nth, step) in STEPS.iter().enumerate() {
                let bus = MockBus::new();
                message_fails(&bus, nth, fail);
                let mut l = lcd(&bus);
                let e = store(&mut l, &picture(70_000)).unwrap_err();
                if fail == Fail::Disconnected {
                    assert!(matches!(e, DeviceError::Disconnected), "{step}: {e}");
                } else {
                    let note = match nth {
                        0..=2 => "nothing was written",
                        3..=5 => "what the slot holds now is unknown",
                        _ => "written or erased as asked",
                    };
                    assert!(e.to_string().contains(&format!("{step}: timed out")) && e.to_string().contains(note), "{e}");
                }
                // Closed whenever it may have been opened.
                let mut want = goldens(&STORE[..=nth]);
                if (2..=5).contains(&nth) {
                    want.extend(goldens(&CLOSE));
                }
                assert_eq!(bus.hid_writes(), want, "{step}");
                assert_eq!(bus.bulk_writes().len(), if nth > 4 { 18 } else { 0 }, "{step}");
                assert_eq!(is_left_open(&l.info.id), nth == 6, "{step}");
                // Closing is the only thing that is tried again, and until it works.
                bus.clear_events();
                l.keepalive().unwrap();
                l.keepalive().unwrap();
                assert_eq!(bus.hid_writes(), if nth == 6 { goldens(&CLOSE) } else { vec![] }, "{step}");
            }
        }
    }

    #[test]
    fn a_slot_left_open_is_closed_after_the_live_mode_or_at_a_stop() {
        let bus = MockBus::new();
        message_fails(&bus, 6, Fail::Timeout);
        let mut l = live_lcd(&bus, "1c83", true);
        assert!(store(&mut l, &picture(70_000)).is_err());
        l.set_mode(&LcdMode::Live).unwrap();
        bus.clear_events();
        l.keepalive().unwrap();
        l.start().unwrap();
        assert_eq!(bus.hid_writes(), goldens(&[&[0xEC, 0xDC]]), "only the start's sync");
        l.set_mode(&LcdMode::Off).unwrap();
        bus.clear_events();
        l.keepalive().unwrap();
        assert_eq!(bus.hid_writes(), goldens(&CLOSE));
        // Or when Candela stops.
        let bus = MockBus::new();
        message_fails(&bus, 6, Fail::Timeout);
        let mut l = lcd(&bus);
        assert!(store(&mut l, &picture(70_000)).is_err());
        bus.clear_events();
        l.stop().unwrap();
        l.stop().unwrap();
        assert_eq!(bus.hid_writes(), goldens(&CLOSE), "once");
    }

    /// The HID side of a panel that is unplugged right after a message was sent.
    struct Unplugged {
        hid: MockHid,
        after: &'static [u8],
        gone: bool,
    }

    impl HidIo for Unplugged {
        fn write(&mut self, report: &[u8]) -> DeviceResult<()> {
            if self.gone {
                return Err(DeviceError::Disconnected);
            }
            self.gone = report == golden(self.after);
            self.hid.write(report)
        }
        fn read(&mut self, buf: &mut [u8], timeout: Duration) -> DeviceResult<usize> {
            if self.gone { Err(DeviceError::Disconnected) } else { self.hid.read(buf, timeout) }
        }
    }

    #[test]
    fn an_unplugged_panel_is_reported_at_once_and_its_slot_closed_when_it_is_back() {
        // While waiting for each of the answers (after the length: the first block's).
        for (after, storing, open) in [
            (STORE[0], true, false),
            (STORE[3], true, true),
            (STORE[4], true, true),
            (STORE[5], true, true),
            (ERASE[1], false, true),
        ] {
            let bus = MockBus::new();
            flash_panel(&bus, |_| None);
            let info = test_info();
            let (b, hid) = (bus.clone(), Unplugged { hid: bus.hid(), after, gone: false });
            let bulk: BulkOpener = Box::new(move || Ok(Box::new(b.bulk()) as Box<dyn BulkIo>));
            let mut l = AsusRogLcd::new(info.clone(), Box::new(hid), bulk, bus.clock());
            let e = if storing { store(&mut l, &picture(70_000)) } else { erase(&mut l) }.unwrap_err();
            assert!(matches!(e, DeviceError::Disconnected), "{e}");
            assert!(bus.elapsed() < Duration::from_secs(1), "no waiting for a panel that is gone");
            assert_eq!(bus.hid_writes().last(), Some(&golden(after)));
            // Plugged in again, or opened afresh by the service.
            bus.clear_events();
            let closed: BulkOpener = Box::new(|| Err(DeviceError::Disconnected));
            let mut again = AsusRogLcd::new(info, Box::new(bus.hid()), closed, bus.clock());
            again.start().unwrap();
            let mut want = goldens(if open { &CLOSE } else { &[] });
            want.push(golden(&[0xEC, 0xDC]));
            assert_eq!(bus.hid_writes(), want);
            bus.clear_events();
            again.start().unwrap();
            assert_eq!(bus.hid_writes().len(), 1, "closed once");
        }
    }

    #[test]
    fn a_slot_with_a_broken_picture_is_not_left_on_show() {
        // (the slot on show, the message without an answer, whether the panel is switched)
        for (shown, silent, switched) in [(2, STORE[5], true), (2, STORE[0], false), (1, STORE[5], false)] {
            let bus = MockBus::new();
            flash_panel(&bus, answer_to(silent, vec![]));
            let mut l = lcd(&bus);
            l.set_mode(&LcdMode::FlashImage { slot: shown }).unwrap();
            assert!(store(&mut l, &picture(70_000)).is_err());
            let w = bus.hid_writes();
            assert_eq!(w[w.len() - 2..] == goldens(&LEAVE), switched);
            let mode = if switched { LcdMode::BuiltinWallpaper { index: 0 } } else { LcdMode::FlashImage { slot: shown } };
            assert_eq!(l.mode(), Some(mode));
        }
    }

    #[test]
    fn a_stored_picture_that_cannot_be_shown_is_said_to_be_stored() {
        let bus = MockBus::new();
        message_fails(&bus, 8, Fail::Timeout);
        let mut l = lcd(&bus);
        let e = l.write_image_to_flash(2, &Frame::solid(8, 8, [1, 2, 3]), FlashWriteConsent::from_user_action()).unwrap_err();
        assert!(e.to_string().contains("the picture is stored, but showing it failed"), "{e}");
    }

    #[test]
    fn a_bulk_interface_that_cannot_be_had_leaves_the_panel_alone() {
        let bus = MockBus::new();
        let busy: BulkOpener = Box::new(|| Err(DeviceError::Io("interface busy".into())));
        let mut l = AsusRogLcd::new(test_info(), Box::new(bus.hid()), busy, bus.clock());
        let e = store(&mut l, &picture(70_000)).unwrap_err().to_string();
        assert!(e.contains("interface busy") && e.contains("nothing was written"), "{e}");
        assert!(bus.events().is_empty());
    }

    #[test]
    fn a_slow_or_noisy_panel_cannot_hold_the_driver() {
        // Every block takes a second, for the largest picture.
        let bus = MockBus::new();
        let clock = bus.clock();
        flash_panel(&bus, move |e| {
            if matches!(e, Event::BulkWrite { .. }) {
                clock.sleep(Duration::from_secs(1));
            }
            None
        });
        let e = store(&mut lcd(&bus), &picture(MAX_JPEG)).unwrap_err().to_string();
        assert!(e.contains("block 61 of 256") && e.contains("more than 60 s"), "{e}");
        assert_eq!(bus.bulk_writes().len(), 60);
        assert_eq!(bus.hid_writes()[5..], goldens(&CLOSE));
        // Every limit used up: still less than the 120 s the service waits.
        assert!(QUICK_ANSWER * 4 + DATA_LIMIT + SLOW_ANSWER < Duration::from_secs(115));

        /// Sends another report every millisecond.
        struct Noisy(MockHid, Arc<dyn Clock>);
        impl HidIo for Noisy {
            fn write(&mut self, report: &[u8]) -> DeviceResult<()> {
                self.0.write(report)
            }
            fn read(&mut self, buf: &mut [u8], _: Duration) -> DeviceResult<usize> {
                self.1.sleep(Duration::from_millis(1));
                buf[..4].copy_from_slice(&[0xEE, 0x99, 0x00, 0x42]);
                Ok(REPORT_LEN)
            }
        }
        let bus = MockBus::new();
        let b = bus.clone();
        let bulk: BulkOpener = Box::new(move || Ok(Box::new(b.bulk()) as Box<dyn BulkIo>));
        let mut l = AsusRogLcd::new(test_info(), Box::new(Noisy(bus.hid(), bus.clock())), bulk, bus.clock());
        let e = store(&mut l, &picture(70_000)).unwrap_err().to_string();
        assert!(e.contains("kind 99, state 42"), "{e}");
        assert!(bus.elapsed() < Duration::from_secs(6));
        assert_eq!(bus.hid_writes(), goldens(&STORE[..1]));
    }

    #[test]
    fn stop_leaves_the_monitor_for_a_device_mode() {
        let bus = MockBus::new();
        let mut l = lcd(&bus);
        l.set_mode(&LcdMode::FlashImage { slot: 0 }).unwrap();
        bus.clear_events();
        l.stop().unwrap();
        assert!(bus.hid_writes().is_empty(), "a stored image needs no host");
        l.set_mode(&LcdMode::HardwareMonitor {
            layout: "single".into(),
            theme: 1,
        })
        .unwrap();
        bus.clear_events();
        l.stop().unwrap();
        let hid: Vec<Vec<u8>> = bus.hid_writes().iter().map(|p| hex(p)).collect();
        assert_eq!(hid, vec![vec![0xEC, 0xDC], hex(&packets::builtin_wallpaper(0))]);
        l.set_option("on_stop", &serde_json::json!("Screen off")).unwrap();
        l.set_mode(&LcdMode::HardwareMonitor {
            layout: "single".into(),
            theme: 1,
        })
        .unwrap();
        bus.clear_events();
        l.stop().unwrap();
        assert_eq!(hex(&bus.hid_writes()[1]), vec![0xEC, 0x51]);
        assert!(l.set_option("on_stop", &serde_json::json!("Explode")).is_err());
    }

    #[test]
    fn start_drains_and_syncs() {
        let bus = MockBus::new();
        bus.push_hid(vec![0xEE, 0x99]);
        let mut l = lcd(&bus);
        l.start().unwrap();
        assert_eq!(bus.pending_hid(), 0);
        assert_eq!(bus.hid_writes(), vec![packets::sync().to_vec()]);
        let caps = l.capabilities();
        assert!(caps.live.is_none());
        assert_eq!(caps.hw_monitor.as_ref().unwrap().layouts.len(), 4);
        assert_eq!(caps.flash_images.as_ref().unwrap().slots, 4);
    }

    /* Live pictures (docs/protocols/asus-rog-lcd-streaming.md, section 13) */

    /// `lead` and zeros to 65, as section 13 writes a packet.
    fn golden(lead: &[u8]) -> Vec<u8> {
        let mut v = lead.to_vec();
        v.resize(REPORT_LEN, 0);
        v
    }

    fn panel_info(pid: &str, serial: Option<&str>) -> LcdInfo {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        LcdInfo {
            id: format!("asus_rog_lcd:0b05:{pid}:live{n}"),
            serial: serial.map(str::to_string),
            ..test_info()
        }
    }

    /// An Extreme (or, with `1d93`, a Glacial) built with the record's answer.
    fn live_lcd(bus: &MockBus, pid: &str, recorded: bool) -> AsusRogLcd {
        let b = bus.clone();
        AsusRogLcd::new(
            panel_info(pid, None),
            Box::new(bus.hid()),
            Box::new(move || Ok(Box::new(b.bulk()) as Box<dyn BulkIo>)),
            bus.clock(),
        )
        .with_patched_firmware(recorded)
    }

    /// A patched panel: it answers every frame announcement with `EC 7F 00`.
    fn streaming_panel(bus: &MockBus) {
        bus.respond(|e| match e {
            Event::HidWrite(p) if p[1] == CMD_SIZE && p[2] == stream::SIZE_FRAME => {
                vec![Reply::Hid(vec![REPORT_ID, CMD_SIZE, 0x00, 0x00, 0x10])]
            }
            _ => vec![],
        });
    }

    const ENTER: [&[u8]; 2] = [&[0xEC, 0xDC], &[0xEC, 0x51, 0x20]];
    const ANNOUNCE: &[u8] = &[0xEC, 0x7F, 0x03, 0x00, 0x40, 0x38, 0x00];
    const LEAVE: [&[u8]; 2] = [&[0xEC, 0xDC], &[0xEC, 0x51, 0x11, 0x00, 0x00]];

    #[test]
    fn a_panel_that_is_not_there_is_described_and_sent_nothing() {
        let mut d = absent(true, Some("/dev/hidraw3"));
        assert_eq!(d.info().id, "asus_rog_lcd:0b05:1d93:_dev_hidraw3");
        assert!(d.capabilities().live.is_none(), "never the Glacial's");
        assert!(matches!(d.start(), Err(DeviceError::Disconnected)));
        let d = absent(false, None);
        assert!(stream::is_extreme_id(&d.info().id));
        assert_eq!((d.info().width, d.options().len()), (WIDTH, 2));
    }

    #[test]
    fn live_golden_packets_and_frame_layout() {
        assert_eq!(packets::sync().to_vec(), golden(ENTER[0]));
        assert_eq!(stream::packets::enter_live().to_vec(), golden(ENTER[1]));
        assert_eq!(stream::packets::announce_frame().to_vec(), golden(ANNOUNCE));
        assert_eq!(packets::builtin_wallpaper(0).to_vec(), golden(LEAVE[1]));
        assert_eq!(stream::FRAME_LEN, 3_686_400);
        let black = stream::to_bgra(&Frame::solid(720, 1280, [0, 0, 0])).unwrap();
        assert_eq!(black.len(), stream::FRAME_LEN);
        assert!(black.chunks_exact(4).all(|p| p == [0x00, 0x00, 0x00, 0xFF]));
        let mut rgba = Frame::solid(720, 1280, [0, 0, 0]).into_rgba();
        let mut put = |x: usize, y: usize, rgb: [u8; 3]| {
            let i = (y * 720 + x) * 4;
            rgba[i..i + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], 0x80]);
        };
        put(1, 0, [0xFF, 0, 0]);
        put(0, 1, [0, 0xFF, 0]);
        put(719, 1279, [0, 0, 0xFF]);
        let f = stream::to_bgra(&Frame::from_rgba(720, 1280, rgba).unwrap()).unwrap();
        assert_eq!(&f[4..8], &[0x00, 0x00, 0xFF, 0xFF], "red at (1, 0), alpha FF");
        assert_eq!(&f[2880..2884], &[0x00, 0xFF, 0x00, 0xFF], "green at (0, 1)");
        assert_eq!(&f[3_686_396..], &[0xFF, 0x00, 0x00, 0xFF], "blue at (719, 1279)");
        assert!(stream::to_bgra(&Frame::solid(1280, 720, [0, 0, 0])).is_none());
    }

    #[test]
    fn live_frames_on_a_recorded_patched_extreme() {
        let bus = MockBus::new();
        streaming_panel(&bus);
        let mut l = live_lcd(&bus, "1c83", true);
        let live = l.capabilities().live.unwrap();
        assert!(live.max_fps <= 4.0 && live.default_fps <= live.max_fps);
        l.set_mode(&LcdMode::Live).unwrap();
        let full = packets::brightness(100, false).to_vec();
        assert_eq!(bus.hid_writes(), vec![full, golden(ENTER[0]), golden(ENTER[1])]);
        assert!(bus.sleeps().contains(&stream::ENTER_PAUSE));
        assert_eq!(l.mode(), Some(LcdMode::Live));
        bus.clear_events();
        let frame = Frame::solid(720, 1280, [10, 20, 30]);
        l.show_frame(&frame).unwrap();
        l.show_frame(&frame).unwrap();
        assert_eq!(bus.hid_writes(), vec![golden(ANNOUNCE), golden(ANNOUNCE)]);
        let ev = bus.events();
        let bulk: Vec<&Event> = ev.iter().filter(|e| matches!(e, Event::BulkWrite { .. })).collect();
        assert_eq!(bulk.len(), 2, "one transfer per frame");
        let want = stream::to_bgra(&frame).unwrap();
        for e in &bulk {
            let Event::BulkWrite { endpoint, data, timeout } = e else { unreachable!() };
            assert_eq!((*endpoint, *timeout), (BULK_OUT, stream::FRAME_TIMEOUT));
            assert_eq!(*data, want);
        }
        // The second frame waited for the 200 ms pause after the first one's data.
        let first = ev.iter().position(|e| matches!(e, Event::BulkWrite { .. })).unwrap();
        let paused: Duration = ev[first..]
            .iter()
            .take_while(|e| !matches!(e, Event::HidWrite(_)))
            .map(|e| match e {
                Event::Sleep(d) => *d,
                Event::HidRead { timeout, data: None } => *timeout,
                _ => Duration::ZERO,
            })
            .sum();
        assert!(paused >= stream::FRAME_GAP, "{paused:?}");
        // No brightness while live: it goes out after the panel has left the mode.
        bus.clear_events();
        l.set_brightness(40).unwrap();
        l.keepalive().unwrap();
        assert!(bus.hid_writes().is_empty());
        l.set_mode(&LcdMode::Off).unwrap();
        assert_eq!(
            bus.hid_writes(),
            vec![golden(LEAVE[0]), golden(LEAVE[1]), golden(&[0xEC, 0xDC]), golden(&[0xEC, 0x51])]
        );
        bus.clock().sleep(BRIGHTNESS_MIN_GAP);
        l.keepalive().unwrap();
        assert_eq!(bus.hid_writes().last().unwrap(), &packets::brightness(40, false).to_vec());
    }

    /// While live the pictures carry the brightness, at the panel's 100 %; the wanted
    /// value goes out once the panel has left the mode, and 100 % again before it
    /// enters it once more, so the two never add up.
    #[test]
    fn while_live_the_pictures_carry_the_brightness() {
        let bus = MockBus::new();
        streaming_panel(&bus);
        let mut l = live_lcd(&bus, "1c83", true);
        l.set_mode(&LcdMode::Live).unwrap();
        l.set_brightness(20).unwrap();
        bus.clear_events();
        let frame = Frame::solid(720, 1280, [200, 90, 90]);
        l.show_frame(&frame).unwrap();
        bus.clock().sleep(BRIGHTNESS_MIN_GAP);
        l.keepalive().unwrap();
        let brightness = |bus: &MockBus| bus.hid_writes().into_iter().filter(|w| w[1] == 0x5C).collect::<Vec<_>>();
        assert!(brightness(&bus).is_empty(), "the panel stays at 100 %");
        let sent: Vec<Vec<u8>> = bus
            .events()
            .into_iter()
            .filter_map(|e| match e {
                Event::BulkWrite { data, .. } => Some(data),
                _ => None,
            })
            .collect();
        assert_eq!(sent, [stream::to_bgra(&frame.dimmed(20)).unwrap()]);
        l.stop().unwrap();
        assert_eq!(brightness(&bus), [packets::brightness(20, false).to_vec()]);
        // Opened again: 100 % before the live mode, the pictures darkened again.
        let b = bus.clone();
        let bulk = move || Ok(Box::new(b.bulk()) as Box<dyn BulkIo>);
        let mut again = AsusRogLcd::new(l.info.clone(), Box::new(bus.hid()), Box::new(bulk), bus.clock())
            .with_patched_firmware(true);
        bus.clear_events();
        again.set_mode(&LcdMode::Live).unwrap();
        assert_eq!(bus.hid_writes()[0], packets::brightness(100, false).to_vec());
    }

    #[test]
    fn no_live_mode_without_the_record_or_on_the_glacial() {
        for (pid, recorded) in [("1c83", false), ("1d93", true), ("1d93", false)] {
            let bus = MockBus::new();
            streaming_panel(&bus);
            let mut l = live_lcd(&bus, pid, recorded);
            assert!(l.capabilities().live.is_none(), "{pid}");
            assert!(l.set_mode(&LcdMode::Live).is_err());
            assert!(l.show_frame(&Frame::solid(720, 1280, [0, 0, 0])).is_err());
            l.set_mode(&LcdMode::Off).unwrap();
            l.stop().unwrap();
            let sent = bus.hid_writes();
            assert!(!sent.iter().any(|p| p[1] == 0x51 && p[2] == 0x20), "{pid}: live mode sent");
            assert!(!sent.iter().any(|p| p[1] == 0x7F), "{pid}: frame announced");
            assert!(bus.bulk_writes().is_empty());
        }
        // The lowest level refuses both without the record, whatever the caller does.
        for p in [stream::packets::enter_live(), stream::packets::announce_frame()] {
            assert!(check_report_in(&p, false, Live::Forbidden).is_err());
            assert!(check_report_in(&p, true, Live::Forbidden).is_err());
        }
        assert!(check_report_in(&stream::packets::announce_frame(), false, Live::Allowed).is_err(), "not before entering");
        assert!(check_report_in(&stream::packets::enter_live(), false, Live::Allowed).is_ok());
    }

    #[test]
    fn the_record_names_the_extremes_panel_by_its_serial() {
        let extreme = |serial| panel_info("1c83", serial);
        stream::set_patched_panels(&[stream::panel_key(Some("ABC"))]);
        assert!(stream::recorded_patched(&extreme(Some("ABC"))));
        assert!(!stream::recorded_patched(&extreme(Some("XYZ"))));
        assert!(!stream::recorded_patched(&extreme(None)));
        assert!(!stream::recorded_patched(&panel_info("1d93", Some("ABC"))), "never the Glacial");
        // The only Extreme here, its serial number not readable this time: the one in
        // the record, with the id it had.
        const PATH: &str = r"\\?\HID#VID_0B05&PID_1C83&MI_01#8&1#{x}";
        for unread in [None, Some(""), Some("  ")] {
            let who = stream::identify(unread, None, PATH, true);
            assert_eq!((who.tail.as_str(), who.serial.as_deref(), who.recalled), ("ABC", Some("ABC"), true));
            assert!(stream::recorded_patched(&panel_info("1c83", who.serial.as_deref())));
            assert!(!stream::recorded_patched(&panel_info("1d93", who.serial.as_deref())));
        }
        // Another serial number, or two panels: not taken for it.
        for (read, only) in [(Some("XYZ"), true), (None, false)] {
            let who = stream::identify(read, None, PATH, only);
            assert!(!who.recalled && who.tail != "ABC");
            assert!(!stream::recorded_patched(&panel_info("1c83", who.serial.as_deref())));
        }
        // Windows' own serial number counts, whatever the panel answers and in
        // whichever case; with it, a stranger stays one.
        for read in [Some("garbage"), Some("ABC"), None] {
            let who = stream::identify(read, Some("abc"), PATH, true);
            assert_eq!((who.tail.as_str(), who.serial.as_deref(), who.recalled), ("ABC", Some("ABC"), false));
            assert!(stream::recorded_patched(&panel_info("1c83", who.serial.as_deref())));
            let who = stream::identify(read, Some("XYZ"), PATH, true);
            assert_eq!(who.serial.as_deref(), Some("XYZ"));
            assert!(!stream::recorded_patched(&panel_info("1c83", who.serial.as_deref())));
        }
        // A panel without a serial number: the one Extreme on the PC.
        stream::set_patched_panels(&[stream::panel_key(None)]);
        assert!(stream::recorded_patched(&extreme(None)));
        assert!(!stream::recorded_patched(&panel_info("1d93", None)));
        // Its serial number read later on: still that one.
        assert!(stream::recorded_patched(&extreme(Some("ABC"))));
        stream::set_patched_panels(&[]);
        assert!(!stream::recorded_patched(&extreme(None)));
    }

    #[test]
    fn the_serial_number_windows_noted_is_told_from_a_port() {
        assert_eq!(stream::usb_serial(r"USB\VID_0B05&PID_1C83\0123456789AB"), Some("0123456789AB"));
        assert_eq!(stream::usb_serial(r"usb\vid_0b05&pid_1c83\0123456789ab"), Some("0123456789ab"));
        for none in [r"USB\VID_0B05&PID_1C83\6&2E1C8B4&0&3", r"USB\VID_0B05&PID_1C83\", r"USB\VID_0B05&PID_1C83", "usb-0000:00:14.0-4.2", ""] {
            assert_eq!(stream::usb_serial(none), None, "{none}");
        }
    }

    #[test]
    fn in_the_live_mode_only_frames_sync_and_leaving_go_out() {
        let ok = |p: &[u8; REPORT_LEN]| check_report_in(p, true, Live::Active).is_ok();
        assert!(ok(&packets::sync()));
        assert!(ok(&packets::builtin_wallpaper(0)));
        assert!(ok(&stream::packets::announce_frame()));
        let mut other_len = stream::packets::announce_frame();
        other_len[3..7].copy_from_slice(&3_686_396u32.to_le_bytes());
        for p in [
            other_len,
            stream::packets::enter_live(),
            packets::brightness(50, false),
            packets::hw_slot(0, "CPU", "40"),
            packets::hw_layout(HwLayout::Single, 1),
            packets::picture_coming(),
            packets::picture_coming_rest(),
            packets::open_slot(0),
            packets::begin_data(),
            packets::picture_length(70_000),
            packets::end_data(),
            packets::close_slot(),
            packets::erase_slot(),
            firmware::packets::enter_update_mode(),
            firmware::packets::flash_info(),
            firmware::packets::erase_image(),
            firmware::packets::announce_image(),
            firmware::packets::reset(),
        ] {
            assert!(!ok(&p), "{:02x?}", &p[..4]);
        }
    }

    #[test]
    fn frames_of_another_length_are_never_announced() {
        let bus = MockBus::new();
        streaming_panel(&bus);
        let mut l = live_lcd(&bus, "1c83", true);
        l.set_mode(&LcdMode::Live).unwrap();
        bus.clear_events();
        for n in [3_686_396usize, 3_686_404] {
            assert!(l.send_frame(&vec![0u8; n]).is_err());
        }
        assert!(l.show_frame(&Frame::solid(360, 640, [0, 0, 0])).is_err());
        assert!(bus.events().is_empty(), "nothing sent");
        assert_eq!(l.mode(), Some(LcdMode::Live));
    }

    #[test]
    fn an_unanswered_announcement_or_a_short_frame_leaves_the_mode() {
        // No answer to the announcement: no data, the mode is left, no retry.
        let bus = MockBus::new();
        let mut l = live_lcd(&bus, "1c83", true);
        l.set_mode(&LcdMode::Live).unwrap();
        bus.clear_events();
        assert!(l.show_frame(&Frame::solid(720, 1280, [0, 0, 0])).is_err());
        assert_eq!(bus.hid_writes(), vec![golden(ANNOUNCE), golden(LEAVE[0]), golden(LEAVE[1])]);
        assert!(bus.bulk_writes().is_empty());
        assert_eq!(l.mode(), Some(LcdMode::BuiltinWallpaper { index: 0 }));
        bus.clear_events();
        let err = l.set_mode(&LcdMode::Live).unwrap_err();
        assert!(err.to_string().contains("no sooner than 20 s"), "{err}");
        assert!(bus.events().is_empty(), "not right away: nothing sent");
        // A frame cut short.
        let bus = MockBus::new();
        streaming_panel(&bus);
        let mut l = live_lcd(&bus, "1c83", true);
        l.set_mode(&LcdMode::Live).unwrap();
        bus.fail_bulk_writes(1, Fail::Short(4096));
        bus.clear_events();
        assert!(l.show_frame(&Frame::solid(720, 1280, [0, 0, 0])).is_err());
        assert_eq!(bus.hid_writes(), vec![golden(ANNOUNCE), golden(LEAVE[0]), golden(LEAVE[1])]);
        // The panel refuses the frame.
        let bus = MockBus::new();
        bus.respond(|e| match e {
            Event::HidWrite(p) if p[1] == CMD_SIZE => vec![Reply::Hid(vec![REPORT_ID, CMD_SIZE, 0x01])],
            _ => vec![],
        });
        let mut l = live_lcd(&bus, "1c83", true);
        l.set_mode(&LcdMode::Live).unwrap();
        let err = l.show_frame(&Frame::solid(720, 1280, [0, 0, 0])).unwrap_err();
        assert!(err.to_string().contains("refused"), "{err}");
        assert!(bus.bulk_writes().is_empty());
    }

    /// After a sleep the driver is started again while it thinks it is live. The panel
    /// may show its own screen by then: the live mode is entered from the beginning,
    /// and no frame goes out before.
    #[test]
    fn started_again_while_live_it_enters_the_live_mode_again() {
        let bus = MockBus::new();
        streaming_panel(&bus);
        let mut l = live_lcd(&bus, "1c83", true);
        l.start().unwrap();
        l.set_mode(&LcdMode::Live).unwrap();
        let frame = Frame::solid(720, 1280, [1, 2, 3]);
        l.show_frame(&frame).unwrap();
        l.start().unwrap();
        bus.clear_events();
        assert!(l.show_frame(&frame).is_err());
        l.set_brightness(40).unwrap();
        assert!(bus.hid_writes().is_empty(), "nothing before the live mode is back");
        l.set_mode(&LcdMode::Live).unwrap();
        assert_eq!(bus.hid_writes(), vec![golden(ENTER[0]), golden(ENTER[1])]);
        bus.clear_events();
        l.set_mode(&LcdMode::Live).unwrap();
        assert!(bus.hid_writes().is_empty(), "once");
        l.show_frame(&frame).unwrap();
        assert_eq!(bus.hid_writes(), vec![golden(ANNOUNCE)]);
        // Stopped before it was entered again: still left, whatever it shows.
        l.start().unwrap();
        bus.clear_events();
        l.stop().unwrap();
        assert_eq!(&bus.hid_writes()[..2], &[golden(LEAVE[0]), golden(LEAVE[1])]);
    }

    #[test]
    fn stopping_or_dropping_leaves_the_live_mode() {
        let bus = MockBus::new();
        streaming_panel(&bus);
        let mut l = live_lcd(&bus, "1c83", true);
        l.set_mode(&LcdMode::Live).unwrap();
        bus.clear_events();
        l.stop().unwrap();
        assert_eq!(bus.hid_writes(), vec![golden(LEAVE[0]), golden(LEAVE[1])]);
        let mut l = live_lcd(&bus, "1c83", true);
        l.set_mode(&LcdMode::Live).unwrap();
        bus.clear_events();
        drop(l);
        assert_eq!(bus.hid_writes(), vec![golden(LEAVE[0]), golden(LEAVE[1])]);
        // Switching to the hardware monitor leaves first, then sets it up.
        let mut l = live_lcd(&bus, "1c83", true);
        l.set_mode(&LcdMode::Live).unwrap();
        bus.clear_events();
        l.set_mode(&LcdMode::HardwareMonitor { layout: "single".into(), theme: 1 }).unwrap();
        assert_eq!(&bus.hid_writes()[..2], &[golden(LEAVE[0]), golden(LEAVE[1])]);
    }

    #[test]
    fn after_a_failed_frame_the_live_mode_is_entered_again_after_the_pause() {
        let bus = MockBus::new();
        // The panel answers announcements, but the second frame's data times out.
        streaming_panel(&bus);
        let mut l = live_lcd(&bus, "1c83", true);
        l.set_mode(&LcdMode::Live).unwrap();
        let frame = Frame::solid(720, 1280, [1, 2, 3]);
        l.show_frame(&frame).unwrap();
        bus.fail_bulk_writes(1, Fail::Timeout);
        assert!(l.show_frame(&frame).is_err());
        assert_eq!(l.mode(), Some(LcdMode::BuiltinWallpaper { index: 0 }));
        // Frames are refused without touching the panel until it is live again.
        bus.clear_events();
        let err = l.show_frame(&frame).unwrap_err();
        assert!(matches!(err, DeviceError::Unsupported(_)), "{err}");
        assert!(l.set_mode(&LcdMode::Live).is_err());
        bus.clock().sleep(LIVE_RETRY_MIN - Duration::from_secs(1));
        assert!(l.set_mode(&LcdMode::Live).is_err(), "one second early");
        assert!(bus.events().iter().all(|e| matches!(e, Event::Sleep(_))), "nothing sent before the pause");
        bus.clock().sleep(Duration::from_secs(1));
        l.set_mode(&LcdMode::Live).unwrap();
        // The same two commands as the first time, nothing else.
        assert_eq!(bus.hid_writes(), vec![golden(ENTER[0]), golden(ENTER[1])]);
        assert_eq!(l.mode(), Some(LcdMode::Live));
        bus.clear_events();
        l.show_frame(&frame).unwrap();
        assert_eq!(bus.hid_writes(), vec![golden(ANNOUNCE)]);
        assert_eq!(bus.bulk_writes().len(), 1);
        // A second failure: the same floor again.
        bus.fail_bulk_writes(1, Fail::Timeout);
        assert!(l.show_frame(&frame).is_err());
        assert!(l.set_mode(&LcdMode::Live).is_err());
        bus.clock().sleep(LIVE_RETRY_MIN);
        l.set_mode(&LcdMode::Live).unwrap();
        // Everything sent in this test passed the safety net of a live panel.
        let sent = bus.hid_writes();
        assert!(sent.iter().all(|p| [0xDC, 0x51, 0x7F].contains(&p[1])), "{sent:02x?}");
    }

    #[test]
    fn a_stalled_bulk_pipe_is_cleared_when_the_live_mode_or_an_upload_starts() {
        let bus = MockBus::new();
        streaming_panel(&bus);
        let mut l = live_lcd(&bus, "1c83", true);
        l.set_mode(&LcdMode::Live).unwrap();
        assert_eq!(bus.events()[0], Event::ClearHalt(BULK_OUT), "before any command");
        bus.fail_bulk_writes(1, Fail::Stall);
        bus.clear_events();
        let frame = Frame::solid(720, 1280, [0, 0, 0]);
        assert!(l.show_frame(&frame).is_err());
        assert!(!bus.events().contains(&Event::ClearHalt(BULK_OUT)), "not while the mode is left");
        bus.clock().sleep(LIVE_RETRY_MIN);
        bus.clear_events();
        l.set_mode(&LcdMode::Live).unwrap();
        assert_eq!(bus.events()[0], Event::ClearHalt(BULK_OUT));
        l.show_frame(&frame).unwrap();
    }

    #[test]
    fn a_panel_unplugged_during_a_frame_reports_the_disconnect() {
        let bus = MockBus::new();
        streaming_panel(&bus);
        let mut l = live_lcd(&bus, "1c83", true);
        l.set_mode(&LcdMode::Live).unwrap();
        bus.fail_bulk_writes(1, Fail::Disconnected);
        let err = l.show_frame(&Frame::solid(720, 1280, [0, 0, 0])).unwrap_err();
        assert!(matches!(err, DeviceError::Disconnected), "{err}");
        // A new driver for the panel (the service's reopen) enters the live mode at once
        // (the panel has had its 100 % for it in this run).
        let b = bus.clone();
        let bulk = move || Ok(Box::new(b.bulk()) as Box<dyn BulkIo>);
        let mut again = AsusRogLcd::new(l.info.clone(), Box::new(bus.hid()), Box::new(bulk), bus.clock())
            .with_patched_firmware(true);
        bus.clear_events();
        again.set_mode(&LcdMode::Live).unwrap();
        assert_eq!(bus.hid_writes(), vec![golden(ENTER[0]), golden(ENTER[1])]);
    }
}

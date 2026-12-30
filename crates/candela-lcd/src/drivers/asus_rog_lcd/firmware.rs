//! Firmware update of the ROG Crosshair X870E Extreme's LCD panel (normal mode
//! `0b05:1c83`, update mode `0b05:1c82`): ASUS's stock image 0109, or the community's
//! patched 0109, written to the panel's external SPI flash from the panel's own
//! update mode. Described in
//! [docs/protocols/asus-rog-lcd-firmware.md](../../../../../docs/protocols/asus-rog-lcd-firmware.md).
//!
//! **Experimental**: written from that description alone and verified on mocks only.
//!
//! Protocol (HID interface 1, 65-byte reports with id `EC`, replies `EC cmd status`;
//! data on bulk endpoint `0x02` of interface 0):
//! - `10 AA "ASUS" AA` (to `1c83`): enter update mode. The reply is often lost; the
//!   panel leaves the bus and comes back as `1c82`.
//! - `8C`: flash info, answered `EC 0C 00` and 16 bytes nobody knows the meaning of
//!   (they are logged).
//! - `20 02 01 01 <0x0010_0000 LE> 00 <0x007F_F000 LE>`: erase the image partition.
//! - `7F 01 <0x007F_F000 LE>`: announce the image, answered with the chunk size 4096.
//! - 2047 bulk transfers of 4096 bytes, each acknowledged with `EE 01`.
//! - `2F "DevRst"`: the panel checks the image and reboots as `1c83`.
//!
//! What may go out is decided at the lowest level ([`Gate`]): those five commands,
//! byte for byte, each only as the next step of one [`flash`], which takes a file
//! [`check`] accepted. Every chunk waits for the previous one's acknowledgement, and
//! the reset waits for all 2047; any failure stops it all, and nothing more is sent.
//! The normal driver ([`super::AsusRogLcd`]) still refuses every one of these
//! commands.
//!
//! Files: exactly 8 384 512 bytes, a valid Sum32 (the file's little-endian words
//! added up, the last word holds the sum), `ALDR4-S7R7-0109` and a zero at `0x300`, a
//! Thumb reset address in the panel's flash window. Of those files only two are
//! taken: ASUS's stock 0109 (by its SHA-256) and the community's "streaming" patch
//! of it (by its two changed places). Candela never changes a file, not even to fix
//! its checksum. The markers don't cover the patch's largest changed place, so a
//! file the service made with the community's patcher is taken only when it is
//! exactly that patcher's output ([`CheckedImage::is_patcher_output`], by SHA-256).
//!
//! Quirks:
//! - The Glacial's panel (`1d93`) is never touched: its update mode, image and
//!   flash layout are unknown.
//! - A panel that is already in update mode (an earlier flash failed, it is
//!   "stuck") is flashed from there, without the entry command.
//! - The update-mode code is said to live outside the erased range, so a failed
//!   flash can be repeated from update mode. One source says so; nobody has proven
//!   it (section 1.1 of the description).

use super::{ACK_ID, BULK_OUT, CHUNK, DRAIN_READ, DRIVER, HOLDERS, PACKET_GAP, REPORT_ID, REPORT_LEN, report};
use crate::clock::Clock;
use crate::device::LcdInfo;
use crate::transport::hid::HidapiIo;
use crate::transport::usb::{self, NusbBulk};
use crate::transport::{BulkIo, HidIo};
use candela_core::{DeviceError, DeviceResult};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::time::Duration;

/// ASUS's USB vendor id.
pub const VID: u16 = 0x0b05;
/// The Extreme's panel in normal mode.
pub const NORMAL_PID: u16 = 0x1c83;
/// The Extreme's panel in update mode.
pub const UPDATE_PID: u16 = 0x1c82;
/// The Glacial's panel: only looked for to say it isn't supported.
const GLACIAL_PID: u16 = 0x1d93;

/// The image's length: the erased and written range.
pub const IMAGE_LEN: usize = 0x007F_F000;
/// Bulk transfers of one image.
pub const CHUNKS: usize = IMAGE_LEN / CHUNK;
/// Where the image goes in the SPI flash. Below it lies the update-mode code (one
/// source's statement), so nothing else is ever erased.
const IMAGE_START: u32 = 0x0010_0000;
const HID_INTERFACE: i32 = 1;
const BULK_INTERFACE: u8 = 0;

const CMD_ENTER: u8 = 0x10;
const CMD_INFO: u8 = 0x8C;
const CMD_ERASE: u8 = 0x20;
const CMD_ANNOUNCE: u8 = 0x7F;
const CMD_RESET: u8 = 0x2F;
/// The flash-info reply carries the command with its top bit cleared.
const INFO_REPLY: u8 = 0x0C;
const ENTER_KEY: [u8; 6] = [0xAA, b'A', b'S', b'U', b'S', 0xAA];
/// Bytes 2..4 of the erase command, from a capture; their meaning is unknown.
const ERASE_KIND: [u8; 3] = [0x02, 0x01, 0x01];
const ANNOUNCE_FIRMWARE: u8 = 0x01;
const RESET_KEY: [u8; 6] = *b"DevRst";
const STATUS_OK: u8 = 0x00;
const ACK_DATA: u8 = 0x01;
const INFO_LEN: usize = 16;

const ENTER_REPLY_WAIT: Duration = Duration::from_secs(3);
const UPDATE_MODE_WAIT: Duration = Duration::from_secs(10);
const UPDATE_MODE_POLL: Duration = Duration::from_millis(100);
/// Pauses for the system to bind its drivers once update mode is there.
const SETTLE: [Duration; 2] = [Duration::from_millis(300), Duration::from_millis(200)];
/// Opening update mode may take longer the first time (Windows installs its
/// drivers); tries again this long.
const OPEN_WAIT: Duration = Duration::from_secs(10);
const OPEN_RETRY: Duration = Duration::from_millis(500);
const REPLY_READ: Duration = Duration::from_millis(100);
const INFO_WAIT: Duration = Duration::from_secs(5);
const ERASE_WAIT: Duration = Duration::from_secs(10);
const ANNOUNCE_WAIT: Duration = Duration::from_secs(10);
const BULK_TIMEOUT: Duration = Duration::from_secs(10);
const CHUNK_ACK_WAIT: Duration = Duration::from_secs(30);
const CHUNK_ACK_READ: Duration = Duration::from_secs(1);
const RESET_WAIT: Duration = Duration::from_secs(5);
/// How long the panel may take to come back in normal mode (a guess).
const COMEBACK_WAIT: Duration = Duration::from_secs(30);
const COMEBACK_POLL: Duration = Duration::from_millis(500);

const PROJECT_AT: usize = 0x300;
/// The Extreme's panel project; the version and a zero follow.
const PROJECT: &[u8] = b"ALDR4-S7R7-";
const VERSION: &str = "0109";
/// SHA-256 of ASUS's `ALDR4-S7R7-0109.bin` (not of the zip it comes in).
const STOCK_SHA256: &str = "c65c8a73ed1234289975c0fb0c1128c2d4daa397306754365319c75df72897f9";
/// SHA-256 of what the community's patcher (X870E-LCD-Tool's `x870e-lcd-patcher`)
/// makes of ASUS's 0109: section 12.1 of the description (Sum32 `0x6686_62EA`).
/// A file with this hash is that patch and nothing else; the two markers alone
/// don't cover the largest changed place (section 12.2).
pub const PATCHER_OUTPUT_SHA256: &str = "6b7311dd6bd1a93ef5a6dc6aeb6a1e3eded260316699782b797dc4f461e4483b";
/// Where the panel's application may start: the external-flash window, Thumb code.
const RESET_WINDOW: std::ops::RangeInclusive<u32> = 0x7000_0000..=0x707F_FFFF;

/// One place the community's patch changes, with the stock and the patched bytes.
struct Marker {
    at: usize,
    stock: &'static [u8],
    patched: &'static [u8],
}

const MARKERS: [Marker; 2] = [
    Marker {
        at: 0x801A,
        stock: &[0x01, 0x22],
        patched: &[0x02, 0x22],
    },
    Marker {
        at: 0xCFD8,
        stock: &[0xF8, 0xF7, 0xA4, 0xFA],
        patched: &[0x00, 0xBF, 0x00, 0xBF],
    },
];

/// The two kinds of file Candela installs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum ImageKind {
    /// ASUS's own firmware 0109.
    #[serde(rename = "stock_0109")]
    Stock0109,
    /// The community's "streaming" patch of 0109: third-party code.
    #[serde(rename = "patched_0109")]
    Patched0109,
}

impl ImageKind {
    pub fn describe(self) -> &'static str {
        match self {
            Self::Stock0109 => "ASUS's firmware 0109",
            Self::Patched0109 => "the community's patched firmware 0109 (streaming)",
        }
    }
}

/// A firmware file [`check`] accepted: the only thing [`flash`] writes. Its bytes are
/// the user's file, unchanged.
pub struct CheckedImage {
    kind: ImageKind,
    bytes: Vec<u8>,
    sha256: String,
    sum32: u32,
}

impl std::fmt::Debug for CheckedImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CheckedImage")
            .field("kind", &self.kind)
            .field("sha256", &self.sha256)
            .field("sum32", &format_args!("{:#010x}", self.sum32))
            .finish()
    }
}

impl CheckedImage {
    pub fn kind(&self) -> ImageKind {
        self.kind
    }

    /// The version in the file (always 0109: no other is taken).
    pub fn version(&self) -> &'static str {
        VERSION
    }

    /// The file's SHA-256, in hex.
    pub fn sha256(&self) -> &str {
        &self.sha256
    }

    /// Whether it is exactly what the community's patcher makes of ASUS's 0109
    /// ([`PATCHER_OUTPUT_SHA256`]), not just a file with the patch's two markers.
    pub fn is_patcher_output(&self) -> bool {
        self.kind == ImageKind::Patched0109 && self.sha256 == PATCHER_OUTPUT_SHA256
    }

    pub fn sum32(&self) -> u32 {
        self.sum32
    }

    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    fn chunk(&self, n: usize) -> &[u8] {
        &self.bytes[n * CHUNK..(n + 1) * CHUNK]
    }
}

/// The image checksum: the sum of all little-endian 32-bit words but the last,
/// and the last word, which should hold it. `(computed, stored)`.
pub fn sum32(bytes: &[u8]) -> Result<(u32, u32), String> {
    if bytes.len() < 4 || !bytes.len().is_multiple_of(4) {
        return Err(format!(
            "{} bytes are not a whole number of 32-bit words",
            bytes.len()
        ));
    }
    let mut words = bytes
        .chunks_exact(4)
        .map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]]));
    let computed = words
        .by_ref()
        .take(bytes.len() / 4 - 1)
        .fold(0u32, u32::wrapping_add);
    let stored = words.next().unwrap_or(0);
    Ok((computed, stored))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Checks a firmware file and tells which of the two accepted kinds it is, or why
/// it is refused (a sentence for the user). The file is never changed.
pub fn check(bytes: Vec<u8>) -> Result<CheckedImage, String> {
    check_with(bytes, STOCK_SHA256)
}

fn check_with(bytes: Vec<u8>, stock_sha256: &str) -> Result<CheckedImage, String> {
    if bytes.len() != IMAGE_LEN {
        return Err(format!(
            "The file has {} bytes; the panel's firmware has exactly {IMAGE_LEN}. It isn't \
             firmware for the X870E Extreme's LCD panel.",
            bytes.len()
        ));
    }
    let (computed, stored) = sum32(&bytes)?;
    if computed != stored {
        return Err(format!(
            "Its checksum is wrong (the file says {stored:#010x}, its contents add up to \
             {computed:#010x}): the file is damaged or was changed. Candela doesn't repair \
             files; get or make the file again."
        ));
    }
    if &bytes[PROJECT_AT..PROJECT_AT + PROJECT.len()] != PROJECT {
        return Err("It isn't firmware for the X870E Extreme's LCD panel: the panel's project \
                    name (ALDR4-S7R7-) isn't in it."
            .into());
    }
    let version = &bytes[PROJECT_AT + PROJECT.len()..PROJECT_AT + PROJECT.len() + 5];
    if &version[..4] != VERSION.as_bytes() || version[4] != 0 {
        let shown: String = version[..4]
            .iter()
            .map(|&b| if b.is_ascii_graphic() { b as char } else { '?' })
            .collect();
        return Err(format!(
            "It is version {shown}; Candela installs only 0109, ASUS's own or the \
             community's patched one."
        ));
    }
    let reset = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    if !RESET_WINDOW.contains(&reset) || reset & 1 == 0 {
        return Err(format!(
            "Its start address ({reset:#010x}) isn't where the panel's firmware starts: it \
             isn't a firmware image for this panel."
        ));
    }
    let sha256 = hex(&Sha256::digest(&bytes));
    let at = |m: &Marker, want: &[u8]| &bytes[m.at..m.at + want.len()] == want;
    let kind = if sha256 == stock_sha256 {
        ImageKind::Stock0109
    } else if MARKERS.iter().all(|m| at(m, m.patched)) {
        ImageKind::Patched0109
    } else if !MARKERS.iter().all(|m| at(m, m.stock)) {
        return Err("It is 0109 patched only in part, or in other places: not the \
                    community's patch. Candela installs only ASUS's 0109 and the \
                    community's patched 0109."
            .into());
    } else {
        return Err("It is version 0109, but not ASUS's file (its contents differ) and not \
                    the community's patched 0109. Candela installs only those two."
            .into());
    };
    Ok(CheckedImage {
        kind,
        bytes,
        sha256,
        sum32: stored,
    })
}

/// Whether a screen is the X870E Extreme's panel in normal mode, the only panel whose
/// firmware Candela updates (never the Glacial's).
pub fn is_extreme(info: &LcdInfo) -> bool {
    info.driver == DRIVER
        && info
            .id
            .starts_with(&format!("{DRIVER}:{VID:04x}:{NORMAL_PID:04x}:"))
}

/// The user's go-ahead: only made where the user confirmed the update, after the
/// warning. A patched image also needs the user's word that third-party code may run
/// on the panel.
#[derive(Clone, Copy, Debug)]
pub struct FirmwareConsent {
    custom_firmware: bool,
}

impl FirmwareConsent {
    /// The user just asked for this firmware update.
    pub fn from_user_action() -> Self {
        Self {
            custom_firmware: false,
        }
    }

    /// The user also acknowledged that a patched image is third-party code.
    pub fn acknowledging_custom_firmware(self) -> Self {
        Self {
            custom_firmware: true,
        }
    }
}

/// The panel's mode, by its product id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PanelMode {
    Normal,
    Update,
}

/// The panels connected now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Present {
    /// Extreme panels in normal mode (`1c83`).
    pub normal: usize,
    /// Extreme panels in update mode (`1c82`).
    pub update: usize,
    /// Glacial panels (`1d93`), which are never flashed.
    pub glacial: usize,
}

impl Present {
    /// Where a flash would start, or why none can. Only exactly one panel is
    /// flashed: two would leave it unclear which one comes back in update mode.
    pub fn start(&self) -> Result<PanelMode, String> {
        match (self.normal, self.update) {
            (0, 1) => Ok(PanelMode::Update),
            (1, 0) => Ok(PanelMode::Normal),
            (0, 0) if self.glacial > 0 => Err("Only the X870E Extreme's LCD panel can be \
                                               updated; the Glacial's panel isn't supported."
                .into()),
            (0, 0) => Err("No X870E Extreme LCD panel is connected.".into()),
            _ => Err("More than one X870E Extreme LCD panel is connected; Candela updates \
                      one only when it is the only one."
                .into()),
        }
    }
}

/// The panel's interfaces in update mode: HID for commands, bulk for the image.
pub type UpdateHandles = (Box<dyn HidIo>, Box<dyn BulkIo>);

/// How the update reaches the panel, which leaves the bus and comes back under
/// another id on the way: [`UsbLink`] on real hardware, [`mock::MockLink`] in tests.
pub trait UpdateLink: Send {
    /// The panels connected now (USB enumeration only; nothing is opened).
    fn present(&mut self) -> DeviceResult<Present>;
    /// HID interface 1 of the panel in normal mode.
    fn open_normal(&mut self) -> DeviceResult<Box<dyn HidIo>>;
    /// HID interface 1 and bulk interface 0 of the panel in update mode.
    fn open_update(&mut self) -> DeviceResult<UpdateHandles>;
}

/// The real panel: hidapi for the commands, nusb for the data.
#[derive(Clone, Copy, Debug, Default)]
pub struct UsbLink;

fn open_hid(pid: u16) -> DeviceResult<HidapiIo> {
    let api = candela_drivers::hid_util::search::list_all().map_err(|e| DeviceError::Io(format!("USB HID unavailable: {e}")))?;
    let info = api
        .device_list()
        .find(|d| {
            d.vendor_id() == VID
                && d.product_id() == pid
                && (d.interface_number() == HID_INTERFACE || d.interface_number() == -1)
        })
        .ok_or_else(|| {
            DeviceError::Io(format!(
                "the panel's HID interface ({VID:04x}:{pid:04x}, interface {HID_INTERFACE}) isn't there"
            ))
        })?;
    HidapiIo::open(&api, info, HOLDERS)
}

impl UpdateLink for UsbLink {
    fn present(&mut self) -> DeviceResult<Present> {
        let found = usb::list(&[(VID, NORMAL_PID), (VID, UPDATE_PID), (VID, GLACIAL_PID)])?;
        let count = |pid| found.iter().filter(|d| d.product_id() == pid).count();
        Ok(Present {
            normal: count(NORMAL_PID),
            update: count(UPDATE_PID),
            glacial: count(GLACIAL_PID),
        })
    }

    fn open_normal(&mut self) -> DeviceResult<Box<dyn HidIo>> {
        Ok(Box::new(open_hid(NORMAL_PID)?))
    }

    fn open_update(&mut self) -> DeviceResult<UpdateHandles> {
        let hid = open_hid(UPDATE_PID)?;
        let [dev] = <[_; 1]>::try_from(usb::list(&[(VID, UPDATE_PID)])?).map_err(|_| {
            DeviceError::Io("not exactly one panel in update mode on USB".into())
        })?;
        let bulk = NusbBulk::open(dev, BULK_INTERFACE, false, &[BULK_OUT], HOLDERS)?;
        Ok((Box::new(hid), Box::new(bulk)))
    }
}

/// Packet builders, for the gate's allow-list and the tests.
pub mod packets {
    use super::*;

    pub fn enter_update_mode() -> [u8; REPORT_LEN] {
        report(CMD_ENTER, &ENTER_KEY)
    }

    pub fn flash_info() -> [u8; REPORT_LEN] {
        report(CMD_INFO, &[])
    }

    pub fn erase_image() -> [u8; REPORT_LEN] {
        let mut args = [0u8; 12];
        args[..3].copy_from_slice(&ERASE_KIND);
        args[3..7].copy_from_slice(&IMAGE_START.to_le_bytes());
        args[8..12].copy_from_slice(&(IMAGE_LEN as u32).to_le_bytes());
        report(CMD_ERASE, &args)
    }

    pub fn announce_image() -> [u8; REPORT_LEN] {
        let mut args = [0u8; 5];
        args[0] = ANNOUNCE_FIRMWARE;
        args[1..].copy_from_slice(&(IMAGE_LEN as u32).to_le_bytes());
        report(CMD_ANNOUNCE, &args)
    }

    pub fn reset() -> [u8; REPORT_LEN] {
        report(CMD_RESET, &RESET_KEY)
    }
}

/// The five commands of a firmware update.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Command {
    Enter,
    Info,
    Erase,
    Announce,
    Reset,
}

impl Command {
    const ALL: [Command; 5] = [
        Self::Enter,
        Self::Info,
        Self::Erase,
        Self::Announce,
        Self::Reset,
    ];

    /// The one report this command may be.
    fn packet(self) -> [u8; REPORT_LEN] {
        match self {
            Self::Enter => packets::enter_update_mode(),
            Self::Info => packets::flash_info(),
            Self::Erase => packets::erase_image(),
            Self::Announce => packets::announce_image(),
            Self::Reset => packets::reset(),
        }
    }

    /// Byte 1 of its reply.
    fn reply(self) -> u8 {
        match self {
            Self::Enter => CMD_ENTER,
            Self::Info => INFO_REPLY,
            Self::Erase => CMD_ERASE,
            Self::Announce => CMD_ANNOUNCE,
            Self::Reset => CMD_RESET,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Enter => "the update-mode request",
            Self::Info => "the flash-info request",
            Self::Erase => "the erase",
            Self::Announce => "the image announcement",
            Self::Reset => "the restart",
        }
    }
}

/// What may go out next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Next {
    Command(Command),
    Chunk(usize),
    Nothing,
}

/// The lowest-level safety net of a firmware update: everything sent to the panel
/// goes through it. It lets out only the five commands of the description, with
/// exactly their parameters (so no other erase address, length or kind, and no
/// other announcement), and image chunks of 4096 bytes from the checked file, each
/// only as the next step, and only after the previous step was acknowledged. After
/// a failure nothing goes out.
struct Gate<'a> {
    image: &'a CheckedImage,
    next: Next,
    /// Something went out whose acknowledgement hasn't come yet.
    waiting: bool,
    erase_sent: bool,
    chunks_acked: usize,
}

impl<'a> Gate<'a> {
    fn new(image: &'a CheckedImage, start: PanelMode) -> Self {
        Self {
            image,
            next: Next::Command(match start {
                PanelMode::Normal => Command::Enter,
                PanelMode::Update => Command::Info,
            }),
            waiting: false,
            erase_sent: false,
            chunks_acked: 0,
        }
    }

    fn refuse<T>(p: &[u8], why: &str) -> DeviceResult<T> {
        Err(DeviceError::Protocol(format!(
            "refusing to send {:02x?}: {why}",
            &p[..p.len().min(4)]
        )))
    }

    /// Which command `p` is, if it may go out now.
    fn check_command(&self, p: &[u8]) -> DeviceResult<Command> {
        let Some(cmd) = Command::ALL
            .into_iter()
            .find(|c| c.packet().as_slice() == p)
        else {
            return Self::refuse(
                p,
                "not one of the firmware update's five commands with exactly their parameters",
            );
        };
        if self.waiting {
            return Self::refuse(p, "the previous step isn't acknowledged");
        }
        if self.next != Next::Command(cmd) {
            return Self::refuse(p, "not the next step of the update");
        }
        Ok(cmd)
    }

    fn send(&mut self, hid: &mut dyn HidIo, clock: &dyn Clock, p: &[u8]) -> DeviceResult<Command> {
        let cmd = self.check_command(p)?;
        if cmd == Command::Erase {
            self.erase_sent = true;
        }
        self.waiting = true;
        hid.write(p)?;
        clock.sleep(PACKET_GAP);
        Ok(cmd)
    }

    /// Sends chunk `n` of the image, if it is the next step.
    fn send_chunk(&mut self, bulk: &mut dyn BulkIo, n: usize) -> DeviceResult<()> {
        if self.waiting || self.next != Next::Chunk(n) || n >= CHUNKS {
            return Err(DeviceError::Protocol(format!(
                "refusing to send image chunk {n}: not the next step of the update"
            )));
        }
        self.waiting = true;
        let data = self.image.chunk(n);
        let sent = bulk.write(BULK_OUT, data, BULK_TIMEOUT)?;
        if sent != CHUNK {
            return Err(DeviceError::Io(format!(
                "only {sent} of {CHUNK} bytes accepted"
            )));
        }
        Ok(())
    }

    /// The panel acknowledged what went out last: the next step may go out.
    fn acknowledged(&mut self) {
        if !self.waiting {
            return;
        }
        self.waiting = false;
        self.next = match self.next {
            Next::Command(Command::Enter) => Next::Command(Command::Info),
            Next::Command(Command::Info) => Next::Command(Command::Erase),
            Next::Command(Command::Erase) => Next::Command(Command::Announce),
            Next::Command(Command::Announce) => Next::Chunk(0),
            Next::Chunk(n) => {
                self.chunks_acked += 1;
                if n + 1 < CHUNKS {
                    Next::Chunk(n + 1)
                } else {
                    Next::Command(Command::Reset)
                }
            }
            Next::Command(Command::Reset) | Next::Nothing => Next::Nothing,
        };
    }

    /// Something failed: nothing more goes out.
    fn stop(&mut self) {
        self.next = Next::Nothing;
    }
}

/// Where an update is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Starting,
    EnteringUpdateMode,
    WaitingForUpdateMode,
    Connecting,
    ReadingInfo,
    Erasing,
    Announcing,
    Writing,
    Restarting,
    WaitingForPanel,
    Done,
}

/// Progress for the user: the stage, and image chunks acknowledged out of 2047.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Progress {
    pub stage: Stage,
    pub chunks_done: usize,
    pub chunks_total: usize,
}

/// A finished update.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Flashed {
    /// It started from update mode (the panel was stuck there).
    pub from_update_mode: bool,
    /// The 16 bytes of the flash-info reply (meaning unknown).
    pub flash_info: Vec<u8>,
    /// The panel came back in normal mode within 30 s.
    pub came_back: bool,
}

/// An update that stopped. Nothing more was sent after the failure.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FlashFailure {
    pub stage: Stage,
    /// The erase went out: the panel's firmware is erased or incomplete, and it stays
    /// in update mode until an update succeeds.
    pub erased: bool,
    pub chunks_done: usize,
    pub reason: String,
}

impl FlashFailure {
    /// What the user can do now.
    pub fn advice(&self) -> &'static str {
        if self.erased {
            "The panel's firmware is erased or incomplete, so the panel stays in update mode \
             (a black screen), also after a restart. Your PC and its BIOS aren't affected. \
             Candela can restore the panel from there: Restore ASUS firmware, with ASUS's 0109 \
             file."
        } else {
            "Nothing was written: the panel keeps its firmware. If it stays in update mode, \
             a power cycle may bring it back, or update it again from Candela."
        }
    }
}

/// Discards input reports already waiting, so a stale one isn't taken for a reply.
fn drain(hid: &mut dyn HidIo) {
    let mut buf = [0u8; REPORT_LEN];
    for _ in 0..64 {
        if hid.read(&mut buf, DRAIN_READ).is_err() {
            break;
        }
    }
}

/// Waits for `EC <reply> 00 …`. Any other report, or another status, is a failure.
fn wait_reply(
    hid: &mut dyn HidIo,
    clock: &dyn Clock,
    cmd: Command,
    wait: Duration,
) -> Result<Vec<u8>, String> {
    let deadline = clock.now() + wait;
    let mut buf = [0u8; REPORT_LEN];
    loop {
        let left = deadline.saturating_duration_since(clock.now());
        if left.is_zero() {
            return Err(format!(
                "no answer to {} within {} s",
                cmd.name(),
                wait.as_secs()
            ));
        }
        match hid.read(&mut buf, left.min(REPLY_READ)) {
            Ok(n) => {
                let r = &buf[..n.min(REPORT_LEN)];
                return match r {
                    [REPORT_ID, c, status, ..] if *c == cmd.reply() => {
                        if *status == STATUS_OK {
                            Ok(r.to_vec())
                        } else {
                            Err(format!(
                                "the panel refused {} (status {status:#04x})",
                                cmd.name()
                            ))
                        }
                    }
                    _ => Err(format!(
                        "unexpected answer to {}: {:02x?}",
                        cmd.name(),
                        &r[..r.len().min(8)]
                    )),
                };
            }
            Err(DeviceError::Timeout) => {}
            Err(e) => return Err(format!("{}: {e}", cmd.name())),
        }
    }
}

/// Waits for `EE 01` after image chunk `n`; any other report is a failure.
fn wait_chunk_ack(hid: &mut dyn HidIo, clock: &dyn Clock, n: usize) -> Result<(), String> {
    let deadline = clock.now() + CHUNK_ACK_WAIT;
    let mut buf = [0u8; REPORT_LEN];
    loop {
        let left = deadline.saturating_duration_since(clock.now());
        if left.is_zero() {
            return Err(format!(
                "image chunk {} of {CHUNKS} wasn't acknowledged within {} s",
                n + 1,
                CHUNK_ACK_WAIT.as_secs()
            ));
        }
        match hid.read(&mut buf, left.min(CHUNK_ACK_READ)) {
            Ok(len) if len >= 2 && buf[0] == ACK_ID && buf[1] == ACK_DATA => return Ok(()),
            Ok(len) => {
                return Err(format!(
                    "unexpected answer to image chunk {} of {CHUNKS}: {:02x?}",
                    n + 1,
                    &buf[..len.min(8)]
                ));
            }
            Err(DeviceError::Timeout) => {}
            Err(e) => return Err(format!("image chunk {} of {CHUNKS}: {e}", n + 1)),
        }
    }
}

/// One update under way.
struct Run<'a> {
    link: &'a mut dyn UpdateLink,
    clock: &'a dyn Clock,
    gate: Gate<'a>,
    stage: Stage,
    progress: &'a mut dyn FnMut(Progress),
}

impl Run<'_> {
    fn at(&mut self, stage: Stage) {
        self.stage = stage;
        self.tell();
    }

    fn tell(&mut self) {
        (self.progress)(Progress {
            stage: self.stage,
            chunks_done: self.gate.chunks_acked,
            chunks_total: CHUNKS,
        });
    }

    fn command(&mut self, hid: &mut dyn HidIo, p: [u8; REPORT_LEN]) -> Result<Command, String> {
        drain(hid);
        self.gate
            .send(hid, self.clock, &p)
            .map_err(|e| format!("sending: {e}"))
    }

    /// Asks the panel in normal mode to enter update mode and waits until it is
    /// back on the bus as `1c82`.
    fn enter(&mut self) -> Result<(), String> {
        let mut hid = self
            .link
            .open_normal()
            .map_err(|e| format!("opening the panel: {e}"))?;
        let cmd = self.command(hid.as_mut(), packets::enter_update_mode())?;
        // The reply is often lost: the panel leaves the bus at once.
        let deadline = self.clock.now() + ENTER_REPLY_WAIT;
        let mut buf = [0u8; REPORT_LEN];
        loop {
            let left = deadline.saturating_duration_since(self.clock.now());
            if left.is_zero() {
                break;
            }
            match hid.read(&mut buf, left.min(REPLY_READ)) {
                Ok(n) if n >= 3 && buf[0] == REPORT_ID && buf[1] == cmd.reply() => {
                    if buf[2] != STATUS_OK {
                        return Err(format!(
                            "the panel refused {} (status {:#04x})",
                            cmd.name(),
                            buf[2]
                        ));
                    }
                    break;
                }
                Ok(_) | Err(DeviceError::Timeout) => {}
                // Gone from the bus: on its way to update mode.
                Err(_) => break,
            }
        }
        drop(hid);
        self.at(Stage::WaitingForUpdateMode);
        let deadline = self.clock.now() + UPDATE_MODE_WAIT;
        loop {
            match self.link.present() {
                Ok(p) if p.update == 1 => break,
                Ok(p) if p.update > 1 => {
                    return Err("more than one panel is in update mode".into());
                }
                _ => {}
            }
            if self.clock.now() >= deadline {
                return Err(format!(
                    "the panel didn't come back in update mode within {} s",
                    UPDATE_MODE_WAIT.as_secs()
                ));
            }
            self.clock.sleep(UPDATE_MODE_POLL);
        }
        for pause in SETTLE {
            self.clock.sleep(pause);
        }
        self.gate.acknowledged();
        Ok(())
    }

    fn open_update(&mut self) -> Result<UpdateHandles, String> {
        let deadline = self.clock.now() + OPEN_WAIT;
        loop {
            match self.link.open_update() {
                Ok(both) => return Ok(both),
                Err(e) if self.clock.now() >= deadline => {
                    return Err(format!("opening the panel in update mode: {e}"));
                }
                Err(_) => self.clock.sleep(OPEN_RETRY),
            }
        }
    }

    fn go(&mut self, start: PanelMode) -> Result<Flashed, String> {
        if start == PanelMode::Normal {
            self.at(Stage::EnteringUpdateMode);
            self.enter()?;
        }
        self.at(Stage::Connecting);
        let (mut hid, mut bulk) = self.open_update()?;
        let (hid, bulk) = (hid.as_mut(), bulk.as_mut());

        self.at(Stage::ReadingInfo);
        let cmd = self.command(hid, packets::flash_info())?;
        let reply = wait_reply(hid, self.clock, cmd, INFO_WAIT)?;
        self.gate.acknowledged();
        let flash_info = reply.get(3..3 + INFO_LEN).unwrap_or_default().to_vec();
        tracing::info!("LCD panel update mode: flash info {flash_info:02x?}");

        self.at(Stage::Erasing);
        let cmd = self.command(hid, packets::erase_image())?;
        wait_reply(hid, self.clock, cmd, ERASE_WAIT)?;
        self.gate.acknowledged();

        self.at(Stage::Announcing);
        let cmd = self.command(hid, packets::announce_image())?;
        let reply = wait_reply(hid, self.clock, cmd, ANNOUNCE_WAIT)?;
        let chunk = reply
            .get(3..7)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        if chunk != Some(CHUNK as u32) {
            return Err(format!(
                "the panel asks for chunks of {chunk:?} bytes, not {CHUNK}; nothing of the image was sent"
            ));
        }
        self.gate.acknowledged();

        self.at(Stage::Writing);
        for n in 0..CHUNKS {
            self.gate
                .send_chunk(bulk, n)
                .map_err(|e| format!("image chunk {} of {CHUNKS}: {e}", n + 1))?;
            wait_chunk_ack(hid, self.clock, n)?;
            self.gate.acknowledged();
            self.tell();
        }

        self.at(Stage::Restarting);
        let cmd = self.command(hid, packets::reset())?;
        // Like the entry command's, the answer may be lost as the panel leaves the bus:
        // no answer isn't a failure (a refusal is), its return in normal mode decides.
        let deadline = self.clock.now() + RESET_WAIT;
        let mut buf = [0u8; REPORT_LEN];
        let answered = loop {
            let left = deadline.saturating_duration_since(self.clock.now());
            if left.is_zero() {
                break false;
            }
            match hid.read(&mut buf, left.min(REPLY_READ)) {
                Ok(n) => {
                    let r = &buf[..n.min(REPORT_LEN)];
                    match r {
                        [REPORT_ID, c, status, ..] if *c == cmd.reply() && *status == STATUS_OK => break true,
                        [REPORT_ID, c, status, ..] if *c == cmd.reply() => {
                            return Err(format!("the panel refused {} (status {status:#04x})", cmd.name()));
                        }
                        _ => return Err(format!("unexpected answer to {}: {:02x?}", cmd.name(), &r[..r.len().min(8)])),
                    }
                }
                Err(DeviceError::Timeout) => {}
                // Gone from the bus: restarting.
                Err(_) => break false,
            }
        };
        if !answered {
            tracing::info!("LCD panel update: no answer to the restart; waiting for the panel to come back");
        }
        self.gate.acknowledged();

        self.at(Stage::WaitingForPanel);
        let deadline = self.clock.now() + COMEBACK_WAIT;
        let came_back = loop {
            if self.link.present().is_ok_and(|p| p.normal >= 1) {
                break true;
            }
            if self.clock.now() >= deadline {
                break false;
            }
            self.clock.sleep(COMEBACK_POLL);
        };
        if !answered && !came_back {
            return Err(format!(
                "no answer to the restart, and the panel didn't come back within {} s",
                COMEBACK_WAIT.as_secs()
            ));
        }
        self.at(Stage::Done);
        Ok(Flashed {
            from_update_mode: start == PanelMode::Update,
            flash_info,
            came_back,
        })
    }
}

/// **Rewrites the panel's firmware** with a checked image: from normal mode through
/// the entry command, or straight from update mode when the panel is already there.
/// Reports progress after every step and every acknowledged chunk. Stops at the
/// first failure and sends nothing more (never the restart).
pub fn flash(
    link: &mut dyn UpdateLink,
    clock: &dyn Clock,
    image: &CheckedImage,
    consent: FirmwareConsent,
    progress: &mut dyn FnMut(Progress),
) -> Result<Flashed, FlashFailure> {
    let refused = |reason: String| FlashFailure {
        stage: Stage::Starting,
        erased: false,
        chunks_done: 0,
        reason,
    };
    if image.kind == ImageKind::Patched0109 && !consent.custom_firmware {
        return Err(refused(
            "the patched firmware is third-party code; it is installed only once you \
             acknowledge that"
                .into(),
        ));
    }
    let start = link
        .present()
        .map_err(|e| refused(format!("looking for the panel: {e}")))?
        .start()
        .map_err(refused)?;
    tracing::info!(
        "LCD panel: installing {} from {start:?} mode",
        image.kind.describe()
    );
    let mut run = Run {
        link,
        clock,
        gate: Gate::new(image, start),
        stage: Stage::Starting,
        progress,
    };
    run.tell();
    match run.go(start) {
        Ok(done) => Ok(done),
        Err(reason) => {
            run.gate.stop();
            tracing::warn!("LCD panel update stopped at {:?}: {reason}", run.stage);
            Err(FlashFailure {
                stage: run.stage,
                erased: run.gate.erase_sent,
                chunks_done: run.gate.chunks_acked,
                reason,
            })
        }
    }
}

/// A scripted panel for tests (this crate's and the service's): it enters update
/// mode, answers the commands and acknowledges chunks as the description says,
/// unless its [`mock::Script`] says otherwise.
pub mod mock {
    use super::*;
    use crate::transport::mock::{Event, MockBus, Reply};
    use std::sync::{Arc, Mutex, MutexGuard};

    /// How the scripted panel behaves.
    #[derive(Clone, Debug)]
    pub struct Script {
        /// Its mode at the start; `None`: no Extreme panel.
        pub start: Option<PanelMode>,
        /// A Glacial panel is connected too.
        pub glacial: bool,
        /// It enters update mode when asked.
        pub enters_update_mode: bool,
        /// It answers the entry command before leaving the bus.
        pub answers_entry: bool,
        pub erase_status: u8,
        pub announce_chunk: u32,
        /// Chunks acknowledged before it falls silent (`None`: all).
        pub acks: Option<usize>,
        /// It comes back in normal mode after the restart.
        pub comes_back: bool,
        /// The status it answers the restart with; `None`: the answer is lost.
        pub restart_answer: Option<u8>,
    }

    impl Default for Script {
        fn default() -> Self {
            Self {
                start: Some(PanelMode::Normal),
                glacial: false,
                enters_update_mode: true,
                answers_entry: false,
                erase_status: STATUS_OK,
                announce_chunk: CHUNK as u32,
                acks: None,
                comes_back: true,
                restart_answer: Some(STATUS_OK),
            }
        }
    }

    #[derive(Debug, Default)]
    struct Panel {
        mode: Option<PanelMode>,
        glacial: bool,
        opened: Vec<PanelMode>,
    }

    /// The scripted panel; [`MockPanel::link`] reaches it.
    pub struct MockPanel {
        bus: MockBus,
        panel: Arc<Mutex<Panel>>,
    }

    fn lock(p: &Mutex<Panel>) -> MutexGuard<'_, Panel> {
        p.lock().unwrap_or_else(|e| e.into_inner())
    }

    impl MockPanel {
        pub fn new(script: Script) -> Self {
            let bus = MockBus::new();
            let panel = Arc::new(Mutex::new(Panel {
                mode: script.start,
                glacial: script.glacial,
                opened: Vec::new(),
            }));
            let p = Arc::clone(&panel);
            let mut chunks = 0usize;
            bus.respond(move |e| match e {
                Event::HidWrite(r) if r.len() >= 2 && r[0] == REPORT_ID => match r[1] {
                    CMD_ENTER => {
                        if script.enters_update_mode {
                            lock(&p).mode = Some(PanelMode::Update);
                        }
                        if script.answers_entry {
                            vec![Reply::Hid(vec![REPORT_ID, CMD_ENTER, STATUS_OK])]
                        } else {
                            vec![]
                        }
                    }
                    CMD_INFO => {
                        let mut v = vec![REPORT_ID, INFO_REPLY, STATUS_OK];
                        v.extend(1..=INFO_LEN as u8);
                        vec![Reply::Hid(v)]
                    }
                    CMD_ERASE => vec![Reply::Hid(vec![REPORT_ID, CMD_ERASE, script.erase_status])],
                    CMD_ANNOUNCE => {
                        let mut v = vec![REPORT_ID, CMD_ANNOUNCE, STATUS_OK];
                        v.extend(script.announce_chunk.to_le_bytes());
                        vec![Reply::Hid(v)]
                    }
                    CMD_RESET => {
                        if script.comes_back && script.restart_answer.is_none_or(|s| s == STATUS_OK) {
                            lock(&p).mode = Some(PanelMode::Normal);
                        }
                        script.restart_answer.map(|s| Reply::Hid(vec![REPORT_ID, CMD_RESET, s])).into_iter().collect()
                    }
                    _ => vec![],
                },
                Event::BulkWrite { .. } => {
                    chunks += 1;
                    if script.acks.is_none_or(|k| chunks <= k) {
                        vec![Reply::Hid(vec![ACK_ID, ACK_DATA])]
                    } else {
                        vec![]
                    }
                }
                _ => vec![],
            });
            Self { bus, panel }
        }

        pub fn bus(&self) -> &MockBus {
            &self.bus
        }

        pub fn clock(&self) -> Arc<dyn Clock> {
            self.bus.clock()
        }

        /// A link to the panel, for [`flash`].
        pub fn link(&self) -> MockLink {
            MockLink {
                bus: self.bus.clone(),
                panel: Arc::clone(&self.panel),
            }
        }

        /// The modes it was opened in, in order.
        pub fn opened(&self) -> Vec<PanelMode> {
            lock(&self.panel).opened.clone()
        }

        /// Its mode now.
        pub fn mode(&self) -> Option<PanelMode> {
            lock(&self.panel).mode
        }
    }

    /// [`UpdateLink`] to a [`MockPanel`].
    #[derive(Clone)]
    pub struct MockLink {
        bus: MockBus,
        panel: Arc<Mutex<Panel>>,
    }

    impl UpdateLink for MockLink {
        fn present(&mut self) -> DeviceResult<Present> {
            let p = lock(&self.panel);
            Ok(Present {
                normal: usize::from(p.mode == Some(PanelMode::Normal)),
                update: usize::from(p.mode == Some(PanelMode::Update)),
                glacial: usize::from(p.glacial),
            })
        }

        fn open_normal(&mut self) -> DeviceResult<Box<dyn HidIo>> {
            let mut p = lock(&self.panel);
            if p.mode != Some(PanelMode::Normal) {
                return Err(DeviceError::Disconnected);
            }
            p.opened.push(PanelMode::Normal);
            Ok(Box::new(self.bus.hid()))
        }

        fn open_update(&mut self) -> DeviceResult<UpdateHandles> {
            let mut p = lock(&self.panel);
            if p.mode != Some(PanelMode::Update) {
                return Err(DeviceError::Disconnected);
            }
            p.opened.push(PanelMode::Update);
            Ok((Box::new(self.bus.hid()), Box::new(self.bus.bulk())))
        }
    }
}

#[cfg(test)]
mod tests;

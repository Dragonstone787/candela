//! Elgato's driver library on Windows, as far as Candela uses it. Built from the
//! written description `docs/protocols/elgato-wave-windows.md` alone (cited here
//! as "Windows" with its section numbers; "W" points to `elgato-wave.md`):
//!
//! - the library's functions Candela may look up, and only those ([`Export`], the
//!   allow-list of Windows section 11): a function is looked up through an
//!   `Export`, never by a name from anywhere else;
//! - the audio-control call that carries each request of `wire.rs` ([`Call`],
//!   Windows section 3.4), and the calls of Windows section 6, the only ones ever
//!   made ([`allowed`]);
//! - what the library's statuses mean ([`kind`], Windows section 5);
//! - the device record ([`Record`], Windows section 4.2);
//! - the version check of Windows section 7.1 ([`bind`]).
//!
//! The calls themselves go through [`Library`]: the Windows loader
//! (`library_win.rs`) and the tests' mock implement it, and the link
//! (`library_link.rs`) makes every call from one thread.

use std::ffi::CStr;

use super::models::{self, Model};
use super::wire::{Fault, Setup};

/// The library's file (Windows section 3.2): the 64-bit one, the only one known.
pub const FILE: &str = "ElgatoUsbAudioapi_x64.dll";

/// Its folder, below the 64-bit Program Files folder (Windows section 3.2).
pub const FOLDER: [&str; 4] = ["Elgato", "WaveLinkDriver", "DriverSetup", "drivers"];

/// The library's functions Candela may look up: the allow-list of Windows section
/// 11. Everything else the library offers (the driver's audio configuration, its
/// volume and mute, firmware updates, class and vendor requests of any kind,
/// notifications, registration) is never looked up, so it can't be called.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Export {
    /// Refreshes the library's list of devices.
    Refresh,
    Count,
    Open,
    /// The device record (Windows section 4.2).
    Record,
    /// The audio-control get and set calls (Windows section 4.1).
    Get,
    Set,
    Close,
    /// The version word and the version check (Windows section 4.4).
    ApiVersion,
    CheckApiVersion,
    /// A status in words, for the log.
    StatusText,
    /// Windows' instance id of a device, for the log (Windows section 4.5).
    InstanceId,
    /// The driver's version, for the log (Windows section 4.3).
    DriverInfo,
}

impl Export {
    pub const ALL: [Export; 12] = [
        Export::Refresh,
        Export::Count,
        Export::Open,
        Export::Record,
        Export::Get,
        Export::Set,
        Export::Close,
        Export::ApiVersion,
        Export::CheckApiVersion,
        Export::StatusText,
        Export::InstanceId,
        Export::DriverInfo,
    ];

    /// The function's name in the library (Windows sections 3.3 and 11).
    pub const fn name(self) -> &'static CStr {
        match self {
            Export::Refresh => c"TUSBAUDIO_EnumerateDevices",
            Export::Count => c"TUSBAUDIO_GetDeviceCount",
            Export::Open => c"TUSBAUDIO_OpenDeviceByIndex",
            Export::Record => c"TUSBAUDIO_GetDeviceProperties",
            Export::Get => c"TUSBAUDIO_AudioControlRequestGet",
            Export::Set => c"TUSBAUDIO_AudioControlRequestSet",
            Export::Close => c"TUSBAUDIO_CloseDevice",
            Export::ApiVersion => c"TUSBAUDIO_GetApiVersion",
            Export::CheckApiVersion => c"TUSBAUDIO_CheckApiVersion",
            Export::StatusText => c"TUSBAUDIO_StatusCodeStringA",
            Export::InstanceId => c"TUSBAUDIO_GetDeviceInstanceIdString",
            Export::DriverInfo => c"TUSBAUDIO_GetDriverInfo",
        }
    }

    /// Without these the library isn't used (Windows section 7.1 step 3); the
    /// others are used when the library has them.
    pub const fn required(self) -> bool {
        matches!(
            self,
            Export::Refresh | Export::Count | Export::Open | Export::Record | Export::Get | Export::Set | Export::Close
        )
    }

    /// Its place in [`Export::ALL`].
    pub const fn slot(self) -> usize {
        self as usize
    }
}

/// The milliseconds each call may take (Windows section 8).
pub const TIMEOUT_MS: u32 = 1000;

/// The oldest API version known to have every allowed function (Windows section
/// 7.1 step 4).
pub const API: (u32, u32) = (5, 2);

/// The record's size (Windows section 4.2).
pub const RECORD_LEN: usize = 1040;

/// At most this many devices are looked at in one listing: a count beyond it is
/// not believed (Candela's own limit: Windows section 7.2 gives none; section
/// 14, question 24).
pub const MAX_DEVICES: u32 = 32;

/// Whether an audio-control call reads (get) or writes (set).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Direction {
    Get,
    Set,
}

/// One audio-control call's arguments after the handle (Windows section 4.1), but
/// for the data and the counter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Call {
    pub direction: Direction,
    /// The unit or terminal: 33 the memory unit, 06 and 05 the Wave:3's feature
    /// units.
    pub entity: u8,
    pub request: u8,
    /// The control selector, the high byte of the value on the wire.
    pub selector: u8,
    /// The channel, the low byte of the value.
    pub channel: u8,
    pub length: u32,
    pub timeout: u32,
}

impl Call {
    /// The call that carries `setup` (Windows section 3.4): requests of type A0
    /// and A1 become a get, 20 and 21 a set; the entity is the index's high byte,
    /// the selector and the channel the value's high and low byte; the request
    /// and the length stay. The index's low byte is dropped: the library puts the
    /// audio control interface (0 on every Wave) there by itself. Any other
    /// request type has no call here and is refused: vendor requests, standard
    /// requests and requests to an endpoint never reach the library.
    pub fn of(setup: &Setup) -> Result<Call, Fault> {
        let direction = match setup.request_type {
            0xA0 | 0xA1 => Direction::Get,
            0x20 | 0x21 => Direction::Set,
            other => {
                return Err(Fault::Refused(format!(
                    "{setup}: request type {other:02X} has no call in Elgato's driver library"
                )));
            }
        };
        let [channel, selector] = setup.value.to_le_bytes();
        let [_, entity] = setup.index.to_le_bytes();
        Ok(Call {
            direction,
            entity,
            request: setup.request,
            selector,
            channel,
            length: u32::from(setup.length),
            timeout: TIMEOUT_MS,
        })
    }

    /// The setup packet the driver puts on the wire for this call (Windows
    /// sections 3.4 and 13): A1 or 21 to the audio control interface 0, value
    /// selector × 256 + channel, index entity × 256. For the log and the tests.
    pub fn wire(&self) -> Setup {
        let request_type = match self.direction {
            Direction::Get => 0xA1,
            Direction::Set => 0x21,
        };
        Setup {
            request_type,
            request: self.request,
            value: u16::from_be_bytes([self.selector, self.channel]),
            index: u16::from(self.entity) << 8,
            length: u16::try_from(self.length).unwrap_or(u16::MAX),
        }
    }
}

impl std::fmt::Display for Call {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let what = match self.direction {
            Direction::Get => "get",
            Direction::Set => "set",
        };
        write!(
            f,
            "{what} {:02X}, {:02X}, {:02X}, {:02X}, {} (on the wire {})",
            self.entity,
            self.request,
            self.selector,
            self.channel,
            self.length,
            self.wire()
        )
    }
}

/// The calls of Windows section 6 for `model`: direction, entity, request,
/// selector, channel and length. Nothing else is ever sent through the library;
/// the MK.2 family and the Pro have none in this version (Windows section 3.6).
fn calls(model: Model) -> &'static [(Direction, u8, u8, u8, u8, u32)] {
    use Direction::{Get, Set};
    match model {
        Model::Wave3 => &[
            (Get, 0x33, 0x85, 0x00, 0x00, 16),
            (Set, 0x33, 0x05, 0x00, 0x00, 16),
            (Get, 0x33, 0x85, 0x00, 0x0A, 64),
            // Feature units 6 (the gain) and 5 (the headphone level).
            (Get, 0x06, 0x81, 0x02, 0x00, 2),
            (Get, 0x05, 0x81, 0x02, 0x00, 2),
        ],
        Model::Wave1 => &[
            (Get, 0x33, 0x85, 0x00, 0x00, 16),
            (Set, 0x33, 0x05, 0x00, 0x00, 16),
            (Get, 0x33, 0x85, 0x00, 0x0A, 64),
        ],
        Model::WaveXlr => &[
            (Get, 0x33, 0x85, 0x00, 0x00, 34),
            (Set, 0x33, 0x05, 0x00, 0x00, 34),
            (Get, 0x33, 0x85, 0x00, 0x0A, 51),
        ],
        // Asked for 64 bytes; written back with as many as it answered (W4.3).
        Model::XlrDock => &[
            (Get, 0x33, 0x85, 0x00, 0x00, 64),
            (Set, 0x33, 0x05, 0x00, 0x00, 64),
            (Set, 0x33, 0x05, 0x00, 0x00, 34),
            (Get, 0x33, 0x85, 0x00, 0x0A, 51),
        ],
        // The Neo's block, at interface 0 instead of form B (Windows section 3.4).
        Model::Neo => &[(Get, 0x33, 0x85, 0x00, 0x00, 19), (Set, 0x33, 0x05, 0x00, 0x00, 19)],
        Model::Wave3Mk2 | Model::XlrMk2 | Model::DockMk2 | Model::Pro => &[],
    }
}

/// Whether `call` is one of Windows section 6's calls for `model`, with the
/// timeout of section 8. Checked right before each call, after the gate passed
/// the request it carries (Windows section 11).
pub fn allowed(model: Model, call: &Call) -> bool {
    let shape = (call.direction, call.entity, call.request, call.selector, call.channel, call.length);
    call.timeout == TIMEOUT_MS && calls(model).contains(&shape)
}

/// The library's statuses (Windows section 5).
pub mod status {
    pub const OK: u32 = 0;
    pub const TIMEOUT: u32 = 0xEE00_0003;
    pub const INVALID_REQUEST: u32 = 0xEE00_0004;
    pub const IN_USE: u32 = 0xEE00_0006;
    pub const OCCUPIED: u32 = 0xEE00_0007;
    pub const INTERFACE_TAKEN: u32 = 0xEE00_0100;
    /// From the list's refresh: the driver has no devices.
    pub const NO_DEVICES: u32 = 0xEE00_0023;
    pub const NOT_SUPPORTED: u32 = 0xEE00_0030;
    pub const NOT_ALLOWED: u32 = 0xEE00_0032;
    pub const NOT_OPEN: u32 = 0xEE00_0033;
    pub const NOT_PRESENT: u32 = 0xEE00_0038;
    pub const HANDLE_INVALID: u32 = 0xEE00_0048;
    pub const UNPLUGGED: u32 = 0xEE00_0071;
    pub const BAD_ARGUMENT: u32 = 0xEE00_0041;
    pub const BAD_LENGTH: u32 = 0xEE00_0042;
    pub const BUFFER_TOO_SMALL: u32 = 0xEE00_0074;
    pub const VERSION_MISMATCH: u32 = 0xEE00_0060;
    pub const UNEXPECTED_ANSWER: u32 = 0xEE00_0064;
}

/// What a status means to Candela (Windows section 5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Done,
    Timeout,
    /// The request was refused. 0xEE000004 is taken to be what a stalled request
    /// returns; 0xEE000030 (the call isn't supported) and 0xEE000064 (an answer
    /// the driver didn't expect) are refusals as well, treated as a stall (golden
    /// call 12). Windows section 5 calls these two "Refused", which in `wire.rs`
    /// means Candela's own allow-list stopped a request before it went out
    /// (Windows section 14, question 17).
    Stall,
    Busy,
    Denied,
    /// The device is gone: its handle is closed once and the devices are listed
    /// again at the next scan (Windows section 7.5).
    Gone,
    /// A mistake in Candela's call (an argument, a length, a buffer): never sent
    /// again.
    Mistake,
    /// The library's version doesn't fit: the library is not used any more.
    Unfit,
    Other,
}

pub fn kind(code: u32) -> Kind {
    use status::*;
    match code {
        OK => Kind::Done,
        TIMEOUT => Kind::Timeout,
        INVALID_REQUEST | NOT_SUPPORTED | UNEXPECTED_ANSWER => Kind::Stall,
        IN_USE | OCCUPIED | INTERFACE_TAKEN => Kind::Busy,
        NOT_ALLOWED => Kind::Denied,
        NOT_OPEN | NOT_PRESENT | HANDLE_INVALID | UNPLUGGED => Kind::Gone,
        BAD_ARGUMENT | BAD_LENGTH | BUFFER_TOO_SMALL => Kind::Mistake,
        VERSION_MISMATCH => Kind::Unfit,
        _ => Kind::Other,
    }
}

/// A status in words, with the library's own text when it has one.
pub fn describe(code: u32, text: Option<&str>) -> String {
    match text.map(str::trim).filter(|t| !t.is_empty()) {
        Some(t) => format!("Elgato's driver answered {code:08X} ({t})"),
        None => format!("Elgato's driver answered {code:08X}"),
    }
}

/// The fault of the link a failed call is (Windows section 5).
pub fn fault(code: u32, text: Option<&str>) -> Fault {
    match kind(code) {
        Kind::Timeout => Fault::Timeout,
        Kind::Stall => Fault::Stall,
        Kind::Busy => Fault::Busy,
        Kind::Denied => Fault::Denied,
        Kind::Gone => Fault::Gone,
        Kind::Done | Kind::Mistake | Kind::Unfit | Kind::Other => Fault::Other(describe(code, text)),
    }
}

/// A version word as "major.minor": the major version in the upper 16 bits, the
/// minor in the lower 16 (Windows section 4.4).
pub fn api_text(word: u32) -> String {
    format!("{}.{}", word >> 16, word & 0xFFFF)
}

/// What Candela reads of a device record (Windows section 4.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub vid: u32,
    pub pid: u32,
    /// The device descriptor's release number (bcdDevice).
    pub release: u32,
    pub serial: String,
    pub product: String,
}

/// A text field of the record: UTF-16LE up to the first zero character.
fn utf16(raw: &[u8]) -> String {
    let units: Vec<u16> =
        raw.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&u| u != 0).collect();
    String::from_utf16_lossy(&units)
}

fn word(raw: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([raw[at], raw[at + 1], raw[at + 2], raw[at + 3]])
}

impl Record {
    pub fn parse(raw: &[u8; RECORD_LEN]) -> Record {
        Record {
            vid: word(raw, 0),
            pid: word(raw, 4),
            release: word(raw, 8),
            serial: utf16(&raw[12..268]),
            product: utf16(&raw[524..780]),
        }
    }

    /// The model, if the record is a first-generation Wave Candela reaches on
    /// Windows: vendor 0FD9 and a product id of W2's first generation, never an
    /// update-mode id (Windows section 7.2 step 3). Wave Link's virtual device
    /// (0FD9:0096), the MK.2 family, the Pro and anything else are not.
    pub fn model(&self) -> Option<Model> {
        let vid = u16::try_from(self.vid).ok()?;
        let pid = u16::try_from(self.pid).ok()?;
        models::opened(vid, pid).filter(|m| m.on_windows())
    }

    /// The bcdDevice.
    pub fn bcd(&self) -> u16 {
        u16::try_from(self.release & 0xFFFF).unwrap_or(0)
    }

    /// The serial number, if it has one.
    pub fn serial(&self) -> Option<String> {
        Some(self.serial.trim().to_string()).filter(|s| !s.is_empty())
    }
}

/// The library's functions as Candela calls them: the Windows loader's or a
/// test's mock. The link makes every call from its one thread, never two at once
/// (Windows sections 3.3 and 11).
pub trait Library: Send {
    /// Looks up one allow-listed function and keeps it; whether the library has
    /// it. This is the only lookup there is, and it takes an [`Export`], never a
    /// name: no function outside the allow-list can be looked up.
    fn find(&mut self, export: Export) -> bool;
    /// Refreshes the library's list of devices; a status. It makes the open
    /// handles invalid, so it is called only while none is open (Windows section
    /// 7.2 step 1).
    fn refresh(&mut self) -> u32;
    /// The number of devices in the list (a count, not a status).
    fn count(&mut self) -> u32;
    /// Opens the device at `index`; its handle goes into `slot`, zeroed by the
    /// caller, which keeps the low 32 bits (Windows section 3.3).
    fn open(&mut self, index: u32, slot: &mut u64) -> u32;
    /// Reads the device record into `record`, zeroed by the caller.
    fn record(&mut self, handle: u32, record: &mut [u8; RECORD_LEN]) -> u32;
    /// An audio-control get: `data` holds `call.length` bytes; `moved` the bytes
    /// the device answered.
    fn get(&mut self, handle: u32, call: &Call, data: &mut [u8], moved: &mut u32) -> u32;
    /// An audio-control set of `data` (`call.length` bytes).
    fn set(&mut self, handle: u32, call: &Call, data: &[u8], moved: &mut u32) -> u32;
    fn close(&mut self, handle: u32) -> u32;
    /// The version word, if the library has the function.
    fn api_version(&mut self) -> Option<u32>;
    /// The version check's answer (non-zero is yes), if the library has it.
    fn check_api_version(&mut self, major: u32, minor: u32) -> Option<u32>;
    /// A status in words, if the library has the function.
    fn status_text(&mut self, status: u32) -> Option<String>;
    /// Windows' instance id of a device, if the library has the function.
    fn instance_id(&mut self, handle: u32) -> Option<String>;
    /// API major, minor, driver major, minor, patch and flags, if the library has
    /// the function.
    fn driver_info(&mut self) -> Option<[u32; 6]>;
}

/// Windows section 7.1 steps 3 and 4: looks up the allow-listed functions (all of
/// them, and nothing else) and checks the library's version. Returns the versions
/// for the log, or why the library is not used.
pub fn bind(lib: &mut dyn Library) -> Result<String, String> {
    let mut missing = Vec::new();
    for export in Export::ALL {
        if !lib.find(export) && export.required() {
            missing.push(export.name().to_string_lossy().into_owned());
        }
    }
    if !missing.is_empty() {
        return Err(format!("it lacks {}", missing.join(", ")));
    }
    let (major, minor) = API;
    // Only the low byte counts: whether the answer is a 32-bit or an 8-bit truth
    // value isn't described (Windows section 14, question 19), and the upper bytes
    // of an 8-bit one may hold anything.
    if lib.check_api_version(major, minor).is_some_and(|yes| (yes & 0xFF) == 0) {
        return Err(format!("it doesn't serve programs written for its API {major}.{minor}"));
    }
    let mut about = Vec::new();
    if let Some(word) = lib.api_version() {
        about.push(format!("API {}", api_text(word)));
    }
    if let Some(info) = lib.driver_info() {
        about.push(format!("driver {}.{}.{}", info[2], info[3], info[4]));
    }
    Ok(if about.is_empty() { "versions not told".into() } else { about.join(", ") })
}

//! What goes over endpoint 0: setup packets, the requests of description section
//! 6, and the link the driver sends them through. Every transfer passes the gate
//! ([`super::gate`]) in [`Wire`], right before it is handed to the link.

use super::gate::Gate;

/// The five fields of a control transfer's setup stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Setup {
    pub request_type: u8,
    pub request: u8,
    pub value: u16,
    pub index: u16,
    pub length: u16,
}

impl Setup {
    /// The eight bytes on the wire, value, index and length little-endian (section
    /// 13).
    pub fn bytes(&self) -> [u8; 8] {
        let [v0, v1] = self.value.to_le_bytes();
        let [i0, i1] = self.index.to_le_bytes();
        let [l0, l1] = self.length.to_le_bytes();
        [self.request_type, self.request, v0, v1, i0, i1, l0, l1]
    }

    /// From the device to the host.
    pub fn reads(&self) -> bool {
        self.request_type & 0x80 != 0
    }
}

impl std::fmt::Display for Setup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let b = self.bytes();
        write!(
            f,
            "{:02X} {:02X} {:02X} {:02X} {:02X} {:02X} {:02X} {:02X}",
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]
        )
    }
}

/// Class "get memory" to interface 3, unit 33 (form A).
pub const CLASS_READ: (u8, u8) = (0xA1, 0x85);
/// Class "set memory" to interface 3 (form A).
pub const CLASS_WRITE: (u8, u8) = (0x21, 0x05);
/// The same two to the device (form B, the Neo).
pub const DEVICE_READ: (u8, u8) = (0xA0, 0x85);
pub const DEVICE_WRITE: (u8, u8) = (0x20, 0x05);
/// Vendor requests to interface 3 (form C).
pub const VENDOR_READ: (u8, u8) = (0xC1, 0x01);
pub const VENDOR_WRITE: (u8, u8) = (0x41, 0x01);
/// The audio class's "get current" to an interface, for the Wave:3's feature unit 6.
pub const FEATURE_READ: (u8, u8) = (0xA1, 0x81);

/// Index of form A: unit 33, interface 3.
pub const UNIT_33_IFACE_3: u16 = 0x3303;
/// Index of form B: unit 33, interface byte 0 (the request goes to the device).
pub const UNIT_33_DEVICE: u16 = 0x3300;

/// Block numbers (the value of forms A and C).
pub mod block {
    /// The settings of form A models; the identity of form C models.
    pub const ZERO: u16 = 0x0000;
    /// Device information of form A models.
    pub const INFO: u16 = 0x000A;
    /// MK.2: the mix in the headphones.
    pub const MIX: u16 = 0x0001;
    /// MK.2 meters (XLR MK.2).
    pub const METERS: u16 = 0x0002;
    /// MK.2 and Pro settings.
    pub const SETTINGS: u16 = 0x0004;
    /// MK.2 headphones; Pro output levels.
    pub const LEVELS: u16 = 0x0005;
    /// MK.2 status (XLR MK.2).
    pub const STATUS: u16 = 0x0006;
}

/// Lengths of the blocks Candela reads (section 6).
pub mod len {
    pub const WAVE_XLR: u16 = 34;
    /// The XLR Dock is asked for 64 and may answer 34 (section 4.3).
    pub const DOCK_ASK: u16 = 64;
    pub const DOCK_SHORT: u16 = 34;
    pub const WAVE3: u16 = 16;
    pub const INFO_XLR: u16 = 51;
    pub const INFO_WAVE3: u16 = 64;
    pub const NEO: u16 = 19;
    pub const IDENTITY: u16 = 117;
    pub const MK2_SETTINGS: u16 = 38;
    pub const MK2_HEADPHONES: u16 = 2;
    pub const MK2_MIX: u16 = 6;
    pub const MK2_METERS: u16 = 21;
    pub const MK2_STATUS: u16 = 17;
    pub const PRO_SETTINGS: u16 = 80;
    pub const PRO_LEVELS: u16 = 8;
    pub const FEATURE: u16 = 2;
}

/// Form A read of `block`.
pub fn class_read(block: u16, length: u16) -> Setup {
    let (request_type, request) = CLASS_READ;
    Setup { request_type, request, value: block, index: UNIT_33_IFACE_3, length }
}

/// Form A write: always value 0000, the temporary write (value 0002 is the save).
pub fn class_write(length: u16) -> Setup {
    let (request_type, request) = CLASS_WRITE;
    Setup { request_type, request, value: 0x0000, index: UNIT_33_IFACE_3, length }
}

/// Form B read of the Neo's block: value 0000 and 19 bytes, always.
pub fn neo_read() -> Setup {
    let (request_type, request) = DEVICE_READ;
    Setup { request_type, request, value: 0x0000, index: UNIT_33_DEVICE, length: len::NEO }
}

/// Form B write of the Neo's block.
pub fn neo_write() -> Setup {
    let (request_type, request) = DEVICE_WRITE;
    Setup { request_type, request, value: 0x0000, index: UNIT_33_DEVICE, length: len::NEO }
}

/// The Wave:3's microphone gain: volume (selector 02, channel 0) of feature unit 6,
/// interface byte 03.
pub fn wave3_gain_read() -> Setup {
    let (request_type, request) = FEATURE_READ;
    Setup { request_type, request, value: 0x0200, index: 0x0603, length: len::FEATURE }
}

/// Form C index of `bank`.
pub fn bank_index(bank: u8) -> u16 {
    (u16::from(bank) << 8) | 0x03
}

/// Form C read of `block` at `bank`.
pub fn vendor_read(bank: u8, block: u16, length: u16) -> Setup {
    let (request_type, request) = VENDOR_READ;
    Setup { request_type, request, value: block, index: bank_index(bank), length }
}

/// Form C write of `block` at `bank`.
pub fn vendor_write(bank: u8, block: u16, length: u16) -> Setup {
    let (request_type, request) = VENDOR_WRITE;
    Setup { request_type, request, value: block, index: bank_index(bank), length }
}

/// Why a transfer did not happen or did not work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The gate refused it: it never went out.
    Refused(String),
    /// The device refused the request (a stall).
    Stall,
    /// No answer within the timeout.
    Timeout,
    /// Another program holds interface 3.
    Busy,
    /// No permission to open the device.
    Denied,
    /// Unplugged.
    Gone,
    /// A transfer that didn't come back even after its guard (the timeout and 3 s
    /// more): its handle is abandoned, and the device left alone until it comes
    /// back as a new USB device (section 7.5).
    Hung,
    /// Anything else, in words.
    Other(String),
}

impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Fault::Refused(why) => write!(f, "not sent: {why}"),
            Fault::Stall => f.write_str("the device refused the request"),
            Fault::Timeout => f.write_str("the device did not answer in time"),
            Fault::Busy => f.write_str("another program is using the device's settings"),
            Fault::Denied => f.write_str("no permission to open the device"),
            Fault::Gone => f.write_str("the device is gone"),
            Fault::Hung => f.write_str("the device stopped answering"),
            Fault::Other(s) => f.write_str(s),
        }
    }
}

/// One way to reach a device's endpoint 0: the Linux USB link, or a test's mock.
pub trait Link: Send {
    /// Takes interface 3 for this program, without detaching anything. Models that
    /// claim nothing (the Neo) succeed at once.
    fn claim(&mut self) -> Result<(), Fault>;
    /// Lets interface 3 go again.
    fn release(&mut self);
    /// Sends a request that reads, and returns what the device answered (its
    /// length may be shorter than asked for).
    fn read(&mut self, setup: &Setup) -> Result<Vec<u8>, Fault>;
    /// Sends a request that writes `data`.
    fn write(&mut self, setup: &Setup, data: &[u8]) -> Result<(), Fault>;
}

/// The gate and the link together: nothing reaches the link without the gate's
/// approval.
pub struct Wire {
    pub gate: Gate,
    link: Box<dyn Link>,
}

impl Wire {
    pub fn new(gate: Gate, link: Box<dyn Link>) -> Self {
        Self { gate, link }
    }

    pub fn claim(&mut self) -> Result<(), Fault> {
        self.link.claim()
    }

    pub fn release(&mut self) {
        self.link.release();
    }

    /// Reads, if the gate allows the request.
    pub fn read(&mut self, setup: &Setup) -> Result<Vec<u8>, Fault> {
        self.gate.check_read(setup).map_err(Fault::Refused)?;
        let reply = self.link.read(setup)?;
        self.gate.note_read(setup, &reply);
        Ok(reply)
    }

    /// Writes `data`, if the gate allows the request and the data: `may_change`
    /// lists the bytes and bits of the settings being set, the only ones that may
    /// differ from the block as last read. This is the driver's only write.
    pub fn write(&mut self, setup: &Setup, data: &[u8], may_change: &[(usize, u8)]) -> Result<(), Fault> {
        self.gate.check_write(setup, data, may_change).map_err(Fault::Refused)?;
        let result = self.link.write(setup, data);
        // A block written (or perhaps written) must be read afresh before the next
        // write, whatever the outcome.
        self.gate.note_write(setup);
        result
    }
}

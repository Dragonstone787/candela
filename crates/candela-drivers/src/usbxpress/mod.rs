//! Silicon Labs' USBXpress devices: the one way in for the Corsair products that sit
//! behind a Silicon Labs part, the AXi power supplies now and Corsair's Asetek
//! coolers next. Built from the written descriptions `docs/protocols/corsair-axi.md`
//! ("AXi" below, section 3) and `docs/protocols/asetek.md` (3.2 and 3.3) and
//! Candela's own code alone.
//!
//! Two kinds of part ([`Chip`]), and two ways to them behind one small interface
//! ([`Pipe`]: bulk write, bulk read with a time limit, emptying the buffers):
//!
//! - **Raw USB** ([`raw`]): usbfs on Linux, WinUSB on Windows where the user bound
//!   it. The interface is claimed as it is (a driver that holds it is never
//!   detached), then the kind's requests go out before the first message
//!   ([`Chip::opening`]), each one asked of [`allowed`] in the one place where a
//!   control request leaves. No other control request exists here.
//! - **Silicon Labs' library** ([`library`], Windows): the copy Corsair's driver
//!   package put below iCUE's program folder, loaded only under the checks
//!   [`library`] lists. Candela never ships, copies, installs or binds anything.
//!
//! The third way, the serial port Linux's own driver makes for the AXi dongle family,
//! is the AXi driver's: it needs no part of this module.
//!
//! Which way a device takes is its driver's choice; the AXi driver's is in
//! `corsair_axi::way_in`.

pub(crate) mod library;
#[cfg(windows)]
mod library_win;
pub(crate) mod raw;
#[cfg(test)]
pub(crate) mod tests;

pub use library::SERVICE;

use candela_core::DeviceResult;
use std::time::Duration;

/// iCUE's program folders, below Windows' program-files folders (as the service's
/// list of makers' programs has them, `vendor_startup/known.rs`): where Corsair's
/// driver package and with it Silicon Labs' library are looked for ([`library`]),
/// and nowhere else.
pub const ICUE_FOLDERS: &[&str] = &[
    r"Corsair\CORSAIR iCUE 4 Software",
    r"Corsair\Corsair iCUE5 Software",
    r"Corsair\New\Corsair iCUE5 Software",
];

/// The two kinds of Silicon Labs part (AXi 3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Chip {
    /// A CP210x USB-to-UART bridge (AXi 3.5.1): the AXi dongle family.
    SerialBridge,
    /// A microcontroller with Silicon Labs' USBXpress firmware (AXi 3.5.2,
    /// `asetek.md` 3.2): the AX1600i, and Corsair's Asetek coolers.
    Firmware,
}

/// A device's part and its two bulk endpoints.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Kind {
    pub(crate) chip: Chip,
    pub(crate) out: u8,
    pub(crate) inn: u8,
}

/// One vendor control request without data back: the only kind this module sends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Request {
    pub(crate) request_type: u8,
    pub(crate) request: u8,
    pub(crate) value: u16,
    pub(crate) index: u16,
    pub(crate) data: &'static [u8],
}

impl Request {
    const fn to_interface(request: u8, value: u16, data: &'static [u8]) -> Self {
        Self { request_type: 0x41, request, value, index: 0, data }
    }

    const fn to_device(request: u8, value: u16) -> Self {
        Self { request_type: 0x40, request, value, index: 0, data: &[] }
    }

    /// Its eight set-up bytes as they go on the wire (AXi section 13): request type,
    /// request, value, index and length, the last three low byte first.
    pub(crate) fn setup(&self) -> [u8; 8] {
        let [v0, v1] = self.value.to_le_bytes();
        let [i0, i1] = self.index.to_le_bytes();
        let [l0, l1] = u16::try_from(self.data.len()).unwrap_or(u16::MAX).to_le_bytes();
        [self.request_type, self.request, v0, v1, i0, i1, l0, l1]
    }
}

/// AXi 3.5.1 (golden packets G11), vendor requests to interface 0.
mod serial_bridge {
    use super::Request;
    /// Enables the UART: first, before anything else.
    pub const ENABLE: Request = Request::to_interface(0x00, 0x0001, &[]);
    /// 8 data bits, no parity, one stop bit.
    pub const LINE_8N1: Request = Request::to_interface(0x03, 0x0800, &[]);
    /// 115200 baud, low byte first.
    pub const BAUD: Request = Request::to_interface(0x1E, 0x0000, &[0x00, 0xC2, 0x01, 0x00]);
    /// Empties both queues.
    pub const EMPTY: Request = Request::to_interface(0x12, 0x000F, &[]);
}

/// AXi 3.5.2 and `asetek.md` 3.2 (golden packets G12), vendor requests to the
/// device.
mod firmware {
    use super::Request;
    /// Clear to send: lets the device send to the host.
    pub const CLEAR_TO_SEND: Request = Request::to_device(0x02, 0x0002);
    /// Empties the buffers.
    pub const EMPTY: Request = Request::to_device(0x02, 0x0001);
}

const SERIAL_BRIDGE_OPENING: [Request; 4] =
    [serial_bridge::ENABLE, serial_bridge::LINE_8N1, serial_bridge::BAUD, serial_bridge::EMPTY];
const FIRMWARE_OPENING: [Request; 2] = [firmware::CLEAR_TO_SEND, firmware::EMPTY];

impl Chip {
    /// What goes out on raw USB before the first message, in this order (AXi 3.5,
    /// section 7). Nothing goes out when the device is let go (AXi section 7, "Stop").
    pub(crate) fn opening(self) -> &'static [Request] {
        match self {
            Chip::SerialBridge => &SERIAL_BRIDGE_OPENING,
            Chip::Firmware => &FIRMWARE_OPENING,
        }
    }

    /// The request that empties its buffers.
    pub(crate) fn empty(self) -> Request {
        match self {
            Chip::SerialBridge => serial_bridge::EMPTY,
            Chip::Firmware => firmware::EMPTY,
        }
    }

    /// Whether the library is asked for a baud rate (AXi 3.4.2: the firmware part
    /// refuses it, and the Asetek coolers get none).
    pub(crate) fn takes_a_baud_rate(self) -> bool {
        self == Chip::SerialBridge
    }
}

/// The gate for control requests (AXi section 11): `true` only for one of the
/// kind's own requests ([`Chip::opening`]), exactly as listed, data included.
/// Everything else is refused: the serial bridge's "disable", its flow-control,
/// modem-line and break requests, the firmware's "not clear to send", request 00h
/// with FFFFh, the baud rate to the firmware part, any request with data back
/// (the part-number read among them: Candela doesn't need it), and above all every
/// use of vendor request FFh, which can write the part's pins and ids for good.
pub(crate) fn allowed(chip: Chip, request_type: u8, request: u8, value: u16, index: u16, data: &[u8]) -> bool {
    chip.opening().iter().any(|r| {
        (r.request_type, r.request, r.value, r.index) == (request_type, request, value, index) && r.data == data
    })
}

/// What carries a device's messages: bulk write, bulk read with a time limit, and
/// emptying the buffers.
pub(crate) trait Pipe: Send {
    /// Sends `bytes` whole within `limit`.
    fn write(&mut self, bytes: &[u8], limit: Duration) -> DeviceResult<()>;
    /// What arrives within `limit`, into `buf`; 0 when nothing does.
    fn read(&mut self, buf: &mut [u8], limit: Duration) -> DeviceResult<usize>;
    /// Drops what arrived and wasn't read.
    fn discard(&mut self) -> DeviceResult<()>;
    /// Empties the device's buffers: the kind's request on raw USB, the library's
    /// flush of both. For a device that wants it before every write (the Asetek
    /// coolers through the library, `asetek.md` 3.2).
    fn empty(&mut self) -> DeviceResult<()>;
}

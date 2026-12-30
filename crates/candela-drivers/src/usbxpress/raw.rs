//! Raw USB to a USBXpress device: usbfs on Linux, WinUSB on Windows (only where the
//! user put it on the device), both through `nusb` (AXi 3.3.2, 3.3.3 and 3.5).
//!
//! - Interface 0 is claimed as it is: if a driver of the system holds it, the device
//!   is left alone. Nothing is detached, reset or configured.
//! - Before the first message the kind's requests go out ([`super::Chip::opening`]),
//!   through [`control`], the one place where a control request leaves, which asks
//!   [`super::allowed`] first. Not even a halt is cleared (that is a request of
//!   its own): a transfer that fails is an error, and the driver opens the device
//!   again.
//! - Nothing goes out when it is let go (AXi section 7, "Stop").

use super::{Chip, Kind, Pipe, Request, allowed};
use candela_core::{DeviceError, DeviceResult};
use nusb::descriptors::TransferType;
use nusb::transfer::{Buffer, Bulk, ControlOut, ControlType, In, Out, Recipient, TransferError};
use nusb::{DeviceInfo, Endpoint, ErrorKind, Interface, MaybeFuture};
use std::collections::VecDeque;
use std::time::Duration;

/// The one interface every one of these devices shows (AXi section 3).
const INTERFACE: u8 = 0;
/// How long one control request may take (Candela's own limit; the description
/// gives none).
const CONTROL: Duration = Duration::from_millis(500);
/// Reads kept waiting, so that an answer is there as soon as it comes.
const READS: usize = 4;

/// Where control requests go: the claimed interface, or a test's record.
pub(crate) trait Controls {
    fn out(&mut self, r: &Request) -> Result<(), TransferError>;
}

/// Sends `r` to a device of `chip`'s kind if the gate lets it through: the only
/// place where a control request leaves.
pub(crate) fn control(chip: Chip, to: &mut dyn Controls, r: &Request) -> DeviceResult<()> {
    if !allowed(chip, r.request_type, r.request, r.value, r.index, r.data) {
        return Err(DeviceError::Protocol(format!(
            "refused to send the control request {:02X?}: not on the allow-list of section 11",
            r.setup()
        )));
    }
    to.out(r).map_err(fault)
}

/// The kind's requests before the first message, in their order.
pub(crate) fn opening(chip: Chip, to: &mut dyn Controls) -> DeviceResult<()> {
    for r in chip.opening() {
        control(chip, to, r)?;
    }
    Ok(())
}

struct Claimed(Interface);

impl Controls for Claimed {
    fn out(&mut self, r: &Request) -> Result<(), TransferError> {
        let control_type = match (r.request_type >> 5) & 0x03 {
            1 => ControlType::Class,
            2 => ControlType::Vendor,
            _ => ControlType::Standard,
        };
        let recipient = match r.request_type & 0x1F {
            0 => Recipient::Device,
            1 => Recipient::Interface,
            2 => Recipient::Endpoint,
            _ => Recipient::Other,
        };
        let request = ControlOut { control_type, recipient, request: r.request, value: r.value, index: r.index, data: r.data };
        self.0.control_out(request, CONTROL).wait()
    }
}

/// A USBXpress device over raw USB, claimed and set up.
pub(crate) struct RawPipe {
    chip: Chip,
    controls: Claimed,
    out: Endpoint<Bulk, Out>,
    inn: Endpoint<Bulk, In>,
    /// Bytes each read asks for: one packet.
    read_len: usize,
    /// What arrived and wasn't read yet.
    left: VecDeque<u8>,
}

impl RawPipe {
    /// Opens the device, claims its interface and sends the kind's requests. The
    /// error is for the user.
    pub(crate) fn open(info: &DeviceInfo, kind: Kind) -> Result<Self, String> {
        let device = info.open().wait().map_err(|e| failed(&e))?;
        let interface = device.claim_interface(INTERFACE).wait().map_err(|e| failed(&e))?;
        let layout = "it isn't laid out as described, so it is left alone";
        let bulk = |address: u8| {
            interface
                .descriptor()
                .and_then(|d| d.endpoints().find(|e| e.address() == address).map(|e| e.transfer_type()))
                == Some(TransferType::Bulk)
        };
        if !bulk(kind.out) || !bulk(kind.inn) {
            return Err(layout.into());
        }
        let out = interface.endpoint::<Bulk, Out>(kind.out).map_err(|e| failed(&e))?;
        let mut inn = interface.endpoint::<Bulk, In>(kind.inn).map_err(|e| failed(&e))?;
        let mut controls = Claimed(interface);
        opening(kind.chip, &mut controls).map_err(|e| format!("its set-up requests failed: {e}"))?;
        let read_len = inn.max_packet_size().max(1);
        for _ in 0..READS {
            inn.submit(Buffer::new(read_len));
        }
        Ok(Self { chip: kind.chip, controls, out, inn, read_len, left: VecDeque::new() })
    }

    fn take(&mut self, buf: &mut [u8]) -> usize {
        let n = self.left.len().min(buf.len());
        for (slot, b) in buf.iter_mut().zip(self.left.drain(..n)) {
            *slot = b;
        }
        n
    }
}

impl Pipe for RawPipe {
    fn write(&mut self, bytes: &[u8], limit: Duration) -> DeviceResult<()> {
        let done = self.out.transfer_blocking(Buffer::from(bytes.to_vec()), limit);
        done.status.map_err(fault)?;
        if done.actual_len != bytes.len() {
            return Err(DeviceError::Io(format!("only {} of {} bytes went out", done.actual_len, bytes.len())));
        }
        Ok(())
    }

    fn read(&mut self, buf: &mut [u8], limit: Duration) -> DeviceResult<usize> {
        if self.left.is_empty() {
            let Some(done) = self.inn.wait_next_complete(limit) else {
                return Ok(0);
            };
            self.inn.submit(Buffer::new(self.read_len));
            done.status.map_err(fault)?;
            self.left.extend(&done.buffer[..done.actual_len]);
        }
        Ok(self.take(buf))
    }

    fn discard(&mut self) -> DeviceResult<()> {
        self.left.clear();
        while let Some(done) = self.inn.wait_next_complete(Duration::ZERO) {
            self.inn.submit(Buffer::new(self.read_len));
            done.status.map_err(fault)?;
        }
        Ok(())
    }

    fn empty(&mut self) -> DeviceResult<()> {
        control(self.chip, &mut self.controls, &self.chip.empty())
    }
}

fn fault(e: TransferError) -> DeviceError {
    match e {
        TransferError::Cancelled => DeviceError::Timeout,
        TransferError::Disconnected => DeviceError::Disconnected,
        e => DeviceError::Io(e.to_string()),
    }
}

/// Why it couldn't be opened, for the user.
fn failed(e: &nusb::Error) -> String {
    describe(e.kind(), e.os_error(), &e.to_string())
}

/// What another program holding it, no permission, no WinUSB and the rest come to
/// in words.
pub(crate) fn describe(kind: ErrorKind, os_error: Option<u32>, text: &str) -> String {
    // Windows says "access denied" or "sharing violation" when another program has it.
    let taken = cfg!(windows) && (kind == ErrorKind::PermissionDenied || matches!(os_error, Some(5 | 32)));
    if taken || kind == ErrorKind::Busy {
        return IN_USE.into();
    }
    match kind {
        ErrorKind::PermissionDenied => "no permission: add the udev rule from docs/linux-permissions.md".into(),
        ErrorKind::Unsupported => "Windows doesn't give it the WinUSB driver".into(),
        ErrorKind::Disconnected => "it was unplugged".into(),
        _ => format!("it can't be opened: {text}"),
    }
}

/// A device another program or a driver of the system holds.
pub(crate) const IN_USE: &str = "it is in use by another program or a driver of the system, so Candela leaves it alone";

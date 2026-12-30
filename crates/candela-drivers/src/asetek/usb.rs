//! The cooler over raw USB through `nusb`: usbfs on Linux, and on Windows WinUSB where
//! the user put it on the cooler (section 3.3; instruction 3).
//!
//! Opening reads the USB descriptors only, which sends the cooler nothing: interface 0
//! must be there, not HID, with the bulk OUT and IN endpoints of the model's variant.
//! Interface 0 is claimed for each exchange and let go of after it, as liquidctl does,
//! so other programs can use the cooler in between (section 12). On Windows the claim
//! is what opens WinUSB's handle and letting go closes it, so between exchanges the
//! service holds nothing of the cooler.
//! A claim that fails means another program has it: Candela never takes it from that
//! program (no kernel driver is detached; none binds these ids), and never resets the
//! device.

use super::link::{Fault, Link, LinkResult};
use super::models::Model;
use nusb::descriptors::TransferType;
use nusb::transfer::{Buffer, Bulk, ControlOut, ControlType, Direction, In, Out, Recipient, TransferError};
use nusb::{DeviceInfo, Endpoint, ErrorKind, Interface, MaybeFuture};
use std::time::Duration;

/// The interface these coolers use (section 2).
const INTERFACE: u8 = 0;
/// The HID class, which interface 0 must not be.
const HID_CLASS: u8 = 0x03;
/// How long a control request or a write may take (section 8: 1 s per transfer).
const TRANSFER: Duration = Duration::from_secs(1);

struct Claimed {
    interface: Interface,
    out: Endpoint<Bulk, Out>,
    replies: Endpoint<Bulk, In>,
}

/// One cooler's USB device, opened.
pub(crate) struct UsbLink {
    device: nusb::Device,
    out: u8,
    replies: u8,
    claimed: Option<Claimed>,
}

impl UsbLink {
    /// Opens the device and checks its descriptors, sending nothing. The error is for
    /// the user.
    pub fn open(info: &DeviceInfo, model: &Model) -> Result<Self, String> {
        let device = info.open().wait().map_err(|e| failed(&e))?;
        let (out, replies) = model.endpoints();
        laid_out(&device, out, replies)?;
        Ok(Self {
            device,
            out,
            replies,
            claimed: None,
        })
    }
}

/// Interface 0's first setting, as the check before the first write needs it.
#[derive(Debug)]
pub(super) struct Layout {
    pub class: u8,
    /// Each endpoint's address and direction, and whether it is bulk.
    pub endpoints: Vec<(u8, Direction, bool)>,
}

/// Interface 0 of the active configuration, its first setting: not HID, with a bulk OUT
/// endpoint `out` and a bulk IN endpoint `replies` (section 7.1, step 1).
fn laid_out(device: &nusb::Device, out: u8, replies: u8) -> Result<(), String> {
    let config = device
        .active_configuration()
        .map_err(|e| format!("it has no active configuration ({e}), so it is left alone"))?;
    let layout = config
        .interface_alt_settings()
        .find(|s| s.interface_number() == INTERFACE && s.alternate_setting() == 0)
        .map(|s| Layout {
            class: s.class(),
            endpoints: s
                .endpoints()
                .map(|e| (e.address(), e.direction(), e.transfer_type() == TransferType::Bulk))
                .collect(),
        });
    fits(layout.as_ref(), out, replies)
}

/// Whether interface 0's first setting `layout` is the cooler's bulk link with the
/// endpoints `out` and `replies`; the error is for the user.
pub(super) fn fits(layout: Option<&Layout>, out: u8, replies: u8) -> Result<(), String> {
    let layout = layout.ok_or("it has no interface 0, so it is left alone")?;
    if layout.class == HID_CLASS {
        return Err("its interface 0 is HID, not the cooler's bulk link, so it is left alone".into());
    }
    let has = |address: u8, direction: Direction| layout.endpoints.contains(&(address, direction, true));
    if !has(out, Direction::Out) || !has(replies, Direction::In) {
        return Err(format!(
            "its interface 0 lacks the bulk endpoints {out:02X} and {replies:02X}, so it is left alone"
        ));
    }
    Ok(())
}

impl UsbLink {
    fn claimed(&mut self) -> LinkResult<&mut Claimed> {
        self.claimed
            .as_mut()
            .ok_or_else(|| Fault::Other("interface 0 isn't claimed".into()))
    }
}

impl Link for UsbLink {
    fn take(&mut self) -> LinkResult<()> {
        if self.claimed.is_some() {
            return Ok(());
        }
        // Not `detach_and_claim_interface`: nothing is taken from anybody.
        let interface = self
            .device
            .claim_interface(INTERFACE)
            .wait()
            .map_err(|e| claim_fault(&e))?;
        let out = interface.endpoint::<Bulk, Out>(self.out).map_err(|e| claim_fault(&e))?;
        let replies = interface
            .endpoint::<Bulk, In>(self.replies)
            .map_err(|e| claim_fault(&e))?;
        self.claimed = Some(Claimed {
            interface,
            out,
            replies,
        });
        Ok(())
    }

    fn give_back(&mut self) {
        // Dropping the endpoints and the interface releases it.
        self.claimed = None;
    }

    fn vendor_out(&mut self, request: u8, value: u16, index: u16) -> LinkResult<()> {
        let c = self.claimed()?;
        let out = ControlOut {
            control_type: ControlType::Vendor,
            recipient: Recipient::Device,
            request,
            value,
            index,
            data: &[],
        };
        c.interface.control_out(out, TRANSFER).wait().map_err(fault)
    }

    fn write(&mut self, data: &[u8]) -> LinkResult<()> {
        let c = self.claimed()?;
        let done = c.out.transfer_blocking(Buffer::from(data.to_vec()), TRANSFER);
        done.status.map_err(fault)?;
        if done.actual_len != data.len() {
            return Err(Fault::Other(format!("{} of {} bytes were sent", done.actual_len, data.len())));
        }
        Ok(())
    }

    fn read(&mut self, buf: &mut [u8], limit: Duration) -> LinkResult<usize> {
        let c = self.claimed()?;
        // Whole packets, at least one.
        let packet = c.replies.max_packet_size().max(1);
        let len = buf.len().max(1).div_ceil(packet) * packet;
        let done = c.replies.transfer_blocking(Buffer::new(len), limit);
        done.status.map_err(fault)?;
        let n = done.actual_len.min(buf.len());
        buf[..n].copy_from_slice(&done.buffer[..n]);
        Ok(n)
    }
}

fn fault(e: TransferError) -> Fault {
    match e {
        TransferError::Cancelled => Fault::Timeout,
        TransferError::Disconnected => Fault::Gone,
        e => Fault::Other(e.to_string()),
    }
}

/// A claim that failed: another program has it, or the cooler is gone.
fn claim_fault(e: &nusb::Error) -> Fault {
    if taken(e.kind(), e.os_error(), cfg!(windows)) {
        return Fault::InUse;
    }
    match e.kind() {
        ErrorKind::Disconnected => Fault::Gone,
        _ => Fault::Other(e.to_string()),
    }
}

/// Whether the error says another program has the cooler: busy, or on Windows "access
/// denied" or "sharing violation" (as [`crate::usbxpress::raw`] reads them).
pub(super) fn taken(kind: ErrorKind, os_error: Option<u32>, windows: bool) -> bool {
    kind == ErrorKind::Busy || windows && (kind == ErrorKind::PermissionDenied || matches!(os_error, Some(5 | 32)))
}

/// Why it couldn't be opened, for the user.
fn failed(e: &nusb::Error) -> String {
    if taken(e.kind(), e.os_error(), cfg!(windows)) {
        return super::link::IN_USE.into();
    }
    match e.kind() {
        ErrorKind::PermissionDenied => "no permission: install the udev rule in docs/linux-permissions.md".into(),
        ErrorKind::Disconnected => "it was unplugged".into(),
        _ => format!("it can't be opened: {e}"),
    }
}

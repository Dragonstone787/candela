//! The Linux link: control transfers through usbfs (nusb), with the kernel's
//! audio driver left attached (description section 3.2).
//!
//! It claims interface 3 with a plain claim, which fails rather than detach
//! anything, and never claims another interface. The Neo's requests go to the
//! device and claim nothing. This file never asks for a reset, an alternate
//! setting, a configuration or a detach; a test reads it to make sure.

use std::sync::mpsc;
use std::time::Duration;

use nusb::MaybeFuture;
use nusb::transfer::{ControlIn, ControlOut, ControlType, Recipient, TransferError};

use super::models::{self, Model};
use super::wire::{Fault, Link, Setup};
use super::{DRIVER, Detected, Found, Timing, UNPLUG, WaveDevice, device_info, given_up, usb_path};

/// The timeout of every transfer (section 8).
const TIMEOUT: Duration = Duration::from_millis(1000);
/// How much longer a transfer may take before it is abandoned (section 7.5).
const GUARD: Duration = Duration::from_secs(3);
/// The vendor interface that carries the settings.
const INTERFACE: u8 = 3;

pub struct UsbLink {
    device: Option<nusb::Device>,
    interface: Option<nusb::Interface>,
    /// Interface 3 is claimed (every model but the Neo).
    claims: bool,
}

impl UsbLink {
    fn new(device: nusb::Device, claims: bool) -> Self {
        Self { device: Some(device), interface: None, claims }
    }

    /// After a transfer that never came back: the handles are let go here, but
    /// the transfer's thread keeps its own until it ends, so nothing is closed
    /// under a transfer that may still be pending.
    fn abandon(&mut self) {
        self.interface = None;
        self.device = None;
    }

    fn guarded<T: Send + 'static>(
        &mut self,
        transfer: impl FnOnce() -> Result<T, TransferError> + Send + 'static,
    ) -> Result<T, Fault> {
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("wave-transfer".into())
            .spawn(move || {
                let _ = tx.send(transfer());
            })
            .map_err(|e| Fault::Other(format!("cannot start a transfer: {e}")))?;
        match rx.recv_timeout(TIMEOUT + GUARD) {
            Ok(result) => result.map_err(transfer_fault),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                self.abandon();
                Err(Fault::Hung)
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                Err(Fault::Other("a transfer ended without an answer".into()))
            }
        }
    }
}

/// The type and recipient bits of a request type.
fn kind(request_type: u8) -> Result<(ControlType, Recipient), Fault> {
    let control_type = match (request_type >> 5) & 0x03 {
        1 => ControlType::Class,
        2 => ControlType::Vendor,
        _ => return Err(Fault::Other(format!("request type {request_type:02X} is not one Candela sends"))),
    };
    let recipient = match request_type & 0x1F {
        0 => Recipient::Device,
        1 => Recipient::Interface,
        _ => return Err(Fault::Other(format!("request type {request_type:02X} is not one Candela sends"))),
    };
    Ok((control_type, recipient))
}

fn transfer_fault(e: TransferError) -> Fault {
    match e {
        TransferError::Cancelled => Fault::Timeout,
        TransferError::Stall => Fault::Stall,
        TransferError::Disconnected => Fault::Gone,
        other => Fault::Other(other.to_string()),
    }
}

fn open_fault(e: &nusb::Error) -> Fault {
    match e.kind() {
        nusb::ErrorKind::Busy => Fault::Busy,
        nusb::ErrorKind::PermissionDenied => Fault::Denied,
        nusb::ErrorKind::Disconnected | nusb::ErrorKind::NotFound => Fault::Gone,
        _ => Fault::Other(e.to_string()),
    }
}

impl Link for UsbLink {
    fn claim(&mut self) -> Result<(), Fault> {
        if !self.claims || self.interface.is_some() {
            return Ok(());
        }
        let device = self.device.as_ref().ok_or(Fault::Hung)?;
        // A plain claim: it fails as busy if a driver or program holds the
        // interface, and never detaches anything.
        let interface = device.claim_interface(INTERFACE).wait().map_err(|e| open_fault(&e))?;
        self.interface = Some(interface);
        Ok(())
    }

    fn release(&mut self) {
        // Dropping the interface releases the claim.
        self.interface = None;
    }

    fn read(&mut self, setup: &Setup) -> Result<Vec<u8>, Fault> {
        if !setup.reads() {
            return Err(Fault::Other(format!("{setup} does not read")));
        }
        let (control_type, recipient) = kind(setup.request_type)?;
        let data = ControlIn {
            control_type,
            recipient,
            request: setup.request,
            value: setup.value,
            index: setup.index,
            length: setup.length,
        };
        if self.claims {
            let interface = self.interface.clone().ok_or_else(|| Fault::Other("interface 3 is not claimed".into()))?;
            self.guarded(move || interface.control_in(data, TIMEOUT).wait())
        } else {
            let device = self.device.clone().ok_or(Fault::Hung)?;
            self.guarded(move || device.control_in(data, TIMEOUT).wait())
        }
    }

    fn write(&mut self, setup: &Setup, data: &[u8]) -> Result<(), Fault> {
        if setup.reads() || data.len() != usize::from(setup.length) {
            return Err(Fault::Other(format!("{setup} does not write {} bytes", data.len())));
        }
        let (control_type, recipient) = kind(setup.request_type)?;
        let (request, value, index) = (setup.request, setup.value, setup.index);
        let data = data.to_vec();
        if self.claims {
            let interface = self.interface.clone().ok_or_else(|| Fault::Other("interface 3 is not claimed".into()))?;
            self.guarded(move || {
                let out = ControlOut { control_type, recipient, request, value, index, data: &data };
                interface.control_out(out, TIMEOUT).wait()
            })
        } else {
            let device = self.device.clone().ok_or(Fault::Hung)?;
            self.guarded(move || {
                let out = ControlOut { control_type, recipient, request, value, index, data: &data };
                device.control_out(out, TIMEOUT).wait()
            })
        }
    }
}

/// Bus and port chain, as Candela shows a USB place: `3-4.2`.
fn place(info: &nusb::DeviceInfo) -> String {
    let ports: Vec<String> = info.port_chain().iter().map(u8::to_string).collect();
    format!("{}-{}", info.bus_id(), ports.join("."))
}

fn wave_devices() -> Vec<(Model, nusb::DeviceInfo)> {
    match nusb::list_devices().wait() {
        Ok(list) => list
            .filter_map(|info| models::opened(info.vendor_id(), info.product_id()).map(|m| (m, info)))
            .collect(),
        Err(e) => {
            tracing::debug!("{DRIVER}: listing USB devices: {e}");
            Vec::new()
        }
    }
}

pub fn present() -> Vec<String> {
    wave_devices().into_iter().map(|(m, _)| format!("Elgato {}", m.name())).collect()
}

/// Why a device could not be opened, in words.
fn describe_open_error(name: &str, fault: &Fault) -> String {
    match fault {
        Fault::Denied => format!(
            "Elgato {name}: no permission to open it; install the udev rule in docs/linux-permissions.md \
             and plug it in again"
        ),
        other => format!("Elgato {name}: cannot open it: {other}"),
    }
}

pub fn detect(wanted: &dyn Fn(&str, (u16, u16)) -> bool) -> Detected {
    let mut out = Detected::default();
    for (model, info) in wave_devices() {
        let Some(path) = usb_path(&info) else { continue };
        out.present.push(path.clone());
        let address = (info.bus_id().to_string(), info.device_address());
        if given_up(&address) {
            out.notes.push(format!("Elgato {}: {UNPLUG}.", model.name()));
            continue;
        }
        let ids = (info.vendor_id(), info.product_id());
        if !wanted(&path, ids) {
            continue;
        }
        let device = match info.open().wait() {
            Ok(d) => d,
            Err(e) => {
                out.notes.push(describe_open_error(model.name(), &open_fault(&e)));
                continue;
            }
        };
        let link = UsbLink::new(device, model.claims_interface());
        let at = place(&info);
        let dev_info = device_info(model, info.serial_number(), &at);
        let version = info.device_version();
        let dev = WaveDevice::open(model, dev_info, Box::new(link), version, Some(address), Timing::REAL);
        out.devices.push(Found { path, ids, device: Box::new(dev) });
    }
    out
}

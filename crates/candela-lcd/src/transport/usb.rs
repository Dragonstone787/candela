//! [`BulkIo`] over `nusb`: usbfs on Linux, WinUSB on Windows (the interface must be
//! bound to the WinUSB driver, which vendor tools such as L-Connect usually install).

use super::BulkIo;
use candela_core::{DeviceError, DeviceResult};
use nusb::descriptors::{InterfaceDescriptor, TransferType};
use nusb::transfer::{Buffer, Bulk, In, Interrupt, Out, TransferError};
use nusb::{Device, DeviceInfo, Endpoint, Interface, MaybeFuture};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Pause between closing and reopening the handle, as the vendor tools do.
const REOPEN_DELAY: Duration = Duration::from_millis(100);

enum Ep {
    BulkOut(Endpoint<Bulk, Out>),
    BulkIn(Endpoint<Bulk, In>),
    IntOut(Endpoint<Interrupt, Out>),
    IntIn(Endpoint<Interrupt, In>),
}

/// One claimed interface of an open USB device.
pub struct NusbBulk {
    info: DeviceInfo,
    interface_number: u8,
    claim_all: bool,
    /// Select configuration 1 even if it is the active one.
    configure: bool,
    /// Take the interface from a driver of the system (Linux).
    detach: bool,
    halt_endpoints: Vec<u8>,
    holder_hint: String,
    device: Option<Device>,
    interfaces: Vec<Interface>,
    endpoints: HashMap<u8, Ep>,
}

/// Lists connected USB devices with one of the given `(vid, pid)` pairs.
pub fn list(ids: &[(u16, u16)]) -> DeviceResult<Vec<DeviceInfo>> {
    let all = nusb::list_devices()
        .wait()
        .map_err(|e| DeviceError::Io(format!("listing USB devices: {e}")))?;
    Ok(all
        .filter(|d| ids.contains(&(d.vendor_id(), d.product_id())))
        .collect())
}

/// `"usb <bus>-<port>.<port>"`, stable across replugs into the same port.
pub fn location(info: &DeviceInfo) -> String {
    let ports: Vec<String> = info.port_chain().iter().map(u8::to_string).collect();
    if ports.is_empty() {
        format!("usb {}:{}", info.bus_id(), info.device_address())
    } else {
        format!("usb {}-{}", info.bus_id(), ports.join("."))
    }
}

/// The device with these ids at `place` (a [`location`]), looked for afresh.
pub fn find_at(vid: u16, pid: u16, place: &str) -> DeviceResult<DeviceInfo> {
    list(&[(vid, pid)])?
        .into_iter()
        .find(|d| location(d) == place)
        .ok_or(DeviceError::Disconnected)
}

/// The number of the first interface that isn't HID and looks as `wanted` says, read
/// from the descriptors: nothing is claimed or sent.
pub fn find_interface(
    info: &DeviceInfo,
    holder_hint: &str,
    wanted: impl Fn(&InterfaceShape) -> bool,
) -> DeviceResult<Option<u8>> {
    const HID_CLASS: u8 = 3;
    let device = info
        .open()
        .wait()
        .map_err(|e| usb_err("opening USB device", e, holder_hint))?;
    let config = device
        .active_configuration()
        .map_err(|e| DeviceError::Io(format!("reading the USB configuration: {e}")))?;
    Ok(config
        .interface_alt_settings()
        .find(|i| {
            let shape = InterfaceShape::of(i);
            i.alternate_setting() == 0 && shape.class != HID_CLASS && wanted(&shape)
        })
        .map(|i| i.interface_number()))
}

/// What an open error says when another program has the device. Drivers may look
/// for these words.
pub const IN_USE: &str = "in use by another program";

/// The Windows errors opening a device another program holds comes back with:
/// access denied (5) and sharing violation (32). WinUSB lets one program at a time
/// have a device; Candela can't tell missing rights from it, and neither can
/// Windows, so "in use" is the likely reading (as the Lian Li dongles read it).
const HELD_ELSEWHERE: [u32; 2] = [5, 32];

fn usb_err(context: &str, e: nusb::Error, holder_hint: &str) -> DeviceError {
    open_error(context, e.kind(), e.os_error(), &e.to_string(), holder_hint, cfg!(windows))
}

/// [`usb_err`] from what nusb reports, `windows` for the platform. A missing WinUSB
/// keeps its own message, whatever code comes with it.
fn open_error(
    context: &str,
    kind: nusb::ErrorKind,
    os_error: Option<u32>,
    text: &str,
    holder_hint: &str,
    windows: bool,
) -> DeviceError {
    let held = windows
        && (kind == nusb::ErrorKind::PermissionDenied
            || os_error.is_some_and(|code| HELD_ELSEWHERE.contains(&code)));
    match kind {
        nusb::ErrorKind::Disconnected => DeviceError::Disconnected,
        nusb::ErrorKind::Busy => {
            DeviceError::Io(format!("{context}: interface busy ({holder_hint})"))
        }
        nusb::ErrorKind::Unsupported if windows => DeviceError::Io(format!(
            "{context}: Windows hasn't given this device the WinUSB driver, which Candela needs \
             and never installs or swaps by itself ({text})"
        )),
        _ if held => DeviceError::Io(format!("{context}: {IN_USE} ({holder_hint})")),
        nusb::ErrorKind::PermissionDenied => DeviceError::Io(format!(
            "{context}: permission denied (Linux: udev rules, see docs/linux-permissions.md; \
             Windows: the interface needs the WinUSB driver)"
        )),
        _ => DeviceError::Io(format!("{context}: {text}")),
    }
}

/// What the claimed interface says about itself, read from its descriptor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InterfaceShape {
    pub number: u8,
    pub class: u8,
    /// Its bulk endpoints, each with the size of its packets.
    pub bulk: Vec<(u8, usize)>,
}

impl InterfaceShape {
    fn of(interface: &InterfaceDescriptor<'_>) -> Self {
        Self {
            number: interface.interface_number(),
            class: interface.class(),
            bulk: interface
                .endpoints()
                .filter(|e| e.transfer_type() == TransferType::Bulk)
                .map(|e| (e.address(), e.max_packet_size()))
                .collect(),
        }
    }

    /// Its bulk OUT endpoints.
    pub fn outs(&self) -> Vec<u8> {
        let all = self.bulk.iter().map(|(address, _)| *address);
        all.filter(|a| a & 0x80 == 0).collect()
    }

    /// Its bulk IN endpoints.
    pub fn ins(&self) -> Vec<u8> {
        let all = self.bulk.iter().map(|(address, _)| *address);
        all.filter(|a| a & 0x80 != 0).collect()
    }

    pub fn has(&self, endpoint: u8) -> bool {
        self.bulk.iter().any(|(address, _)| *address == endpoint)
    }
}

/// Waits until everything on `e` is through, or for `until`.
fn settle(e: &mut Endpoint<Bulk, Out>, until: Instant) -> DeviceResult<()> {
    while e.pending() > 0 {
        let left = until.saturating_duration_since(Instant::now());
        let done = e.wait_next_complete(left).ok_or(DeviceError::Timeout)?;
        done.status.map_err(transfer_err)?;
    }
    Ok(())
}

fn transfer_err(e: TransferError) -> DeviceError {
    match e {
        TransferError::Cancelled => DeviceError::Timeout,
        TransferError::Disconnected => DeviceError::Disconnected,
        TransferError::Stall => DeviceError::Protocol("endpoint stalled".into()),
        other => DeviceError::Io(other.to_string()),
    }
}

impl NusbBulk {
    /// Opens `info`, selects configuration 1 if needed, detaches kernel drivers and
    /// claims `interface` (and, with `claim_all`, every other interface so no kernel
    /// driver can rebind mid-session). `halt_endpoints` are cleared after a reopen.
    /// `holder_hint` names programs that may hold the device, for error messages.
    pub fn open(
        info: DeviceInfo,
        interface: u8,
        claim_all: bool,
        halt_endpoints: &[u8],
        holder_hint: &str,
    ) -> DeviceResult<Self> {
        Self::connected(info, interface, claim_all, false, halt_endpoints, holder_hint)
    }

    /// As [`Self::open`], but only an interface that nothing uses: one that a driver of the
    /// system has stays with it. The configuration stays as it is.
    pub fn open_unused(info: DeviceInfo, interface: u8, holder_hint: &str) -> DeviceResult<Self> {
        let mut s = Self::new(info, interface, holder_hint);
        s.detach = false;
        s.connect()?;
        Ok(s)
    }

    /// As [`Self::open`], for a device that may only answer once configuration 1 was
    /// selected anew, even where it is the active one. (Windows can't do that.)
    pub fn open_configured(info: DeviceInfo, interface: u8, holder_hint: &str) -> DeviceResult<Self> {
        Self::connected(info, interface, false, true, &[], holder_hint)
    }

    fn connected(
        info: DeviceInfo,
        interface: u8,
        claim_all: bool,
        configure: bool,
        halt_endpoints: &[u8],
        holder_hint: &str,
    ) -> DeviceResult<Self> {
        let mut s = Self::new(info, interface, holder_hint);
        (s.claim_all, s.configure, s.halt_endpoints) = (claim_all, configure, halt_endpoints.to_vec());
        s.connect()?;
        Ok(s)
    }

    fn new(info: DeviceInfo, interface: u8, holder_hint: &str) -> Self {
        Self {
            info,
            interface_number: interface,
            claim_all: false,
            configure: false,
            detach: true,
            halt_endpoints: Vec::new(),
            holder_hint: holder_hint.to_string(),
            device: None,
            interfaces: Vec::new(),
            endpoints: HashMap::new(),
        }
    }

    pub fn info(&self) -> &DeviceInfo {
        &self.info
    }

    /// What the claimed interface says about itself. Nothing is sent.
    pub fn shape(&self) -> DeviceResult<InterfaceShape> {
        let interface = self
            .interfaces
            .first()
            .and_then(Interface::descriptor)
            .ok_or_else(|| DeviceError::Protocol("the USB interface has no descriptor".into()))?;
        Ok(InterfaceShape::of(&interface))
    }

    fn connect(&mut self) -> DeviceResult<()> {
        let hint = self.holder_hint.clone();
        let device = self
            .info
            .open()
            .wait()
            .map_err(|e| usb_err("opening USB device", e, &hint))?;
        let configured = device
            .active_configuration()
            .map(|c| c.configuration_value() == 1)
            .unwrap_or(false);
        if self.detach && (!configured || self.configure) {
            // Not supported on Windows; the device is usually configured already.
            if let Err(e) = device.set_configuration(1).wait() {
                tracing::debug!("set_configuration(1): {e}");
            }
        }
        let claimed = if self.detach {
            device.detach_and_claim_interface(self.interface_number).wait()
        } else {
            device.claim_interface(self.interface_number).wait()
        };
        let primary = claimed.map_err(|e| usb_err("claiming the USB interface", e, &hint))?;
        let mut interfaces = vec![primary];
        if self.claim_all {
            let others: Vec<u8> = device
                .active_configuration()
                .map(|c| c.interfaces().map(|i| i.interface_number()).collect())
                .unwrap_or_default();
            for n in others.into_iter().filter(|n| *n != self.interface_number) {
                match device.detach_and_claim_interface(n).wait() {
                    Ok(i) => interfaces.push(i),
                    Err(e) => tracing::debug!("claiming extra interface {n}: {e}"),
                }
            }
        }
        self.device = Some(device);
        self.interfaces = interfaces;
        self.endpoints.clear();
        Ok(())
    }

    /// Sends `data` on a bulk endpoint. After `timeout` this is [`DeviceError::Timeout`], but
    /// the transfer goes on, and what comes later goes out after it ([`BulkIo::write`] cuts it
    /// off instead, and the device may have got a part).
    pub fn send_whole(&mut self, endpoint: u8, data: &[u8], timeout: Duration) -> DeviceResult<()> {
        let until = Instant::now() + timeout;
        let Ep::BulkOut(e) = self.endpoint(endpoint)? else {
            return Err(DeviceError::Protocol(format!("{endpoint:#04x} is not bulk OUT")));
        };
        match settle(e, until) {
            // (They go out in their order.)
            Err(DeviceError::Timeout) if e.pending() < 4 => {}
            before => before?,
        }
        e.submit(Buffer::from(data.to_vec()));
        settle(e, until)
    }

    /// Waits for what [`Self::send_whole`] began, at most `timeout`.
    pub fn finish(&mut self, endpoint: u8, timeout: Duration) -> DeviceResult<()> {
        match self.endpoints.get_mut(&endpoint) {
            Some(Ep::BulkOut(e)) => settle(e, Instant::now() + timeout),
            _ => Ok(()),
        }
    }

    fn endpoint(&mut self, address: u8) -> DeviceResult<&mut Ep> {
        if !self.endpoints.contains_key(&address) {
            let iface = self
                .interfaces
                .first()
                .ok_or_else(|| DeviceError::Io("USB interface is not claimed".into()))?;
            let kind = iface
                .descriptor()
                .and_then(|d| d.endpoints().find(|e| e.address() == address))
                .map(|e| e.transfer_type())
                .ok_or_else(|| DeviceError::Protocol(format!("no endpoint {address:#04x}")))?;
            let hint = self.holder_hint.clone();
            let open_err = |e| usb_err("opening endpoint", e, &hint);
            let is_in = address & 0x80 != 0;
            let ep = match (kind, is_in) {
                (TransferType::Bulk, false) => Ep::BulkOut(iface.endpoint(address).map_err(open_err)?),
                (TransferType::Bulk, true) => Ep::BulkIn(iface.endpoint(address).map_err(open_err)?),
                (TransferType::Interrupt, false) => {
                    Ep::IntOut(iface.endpoint(address).map_err(open_err)?)
                }
                (TransferType::Interrupt, true) => {
                    Ep::IntIn(iface.endpoint(address).map_err(open_err)?)
                }
                _ => {
                    return Err(DeviceError::Protocol(format!(
                        "endpoint {address:#04x} is neither bulk nor interrupt"
                    )));
                }
            };
            self.endpoints.insert(address, ep);
        }
        Ok(self.endpoints.get_mut(&address).expect("inserted above"))
    }
}

impl BulkIo for NusbBulk {
    fn write(&mut self, endpoint: u8, data: &[u8], timeout: Duration) -> DeviceResult<usize> {
        let buf = Buffer::from(data.to_vec());
        let done = match self.endpoint(endpoint)? {
            Ep::BulkOut(e) => e.transfer_blocking(buf, timeout),
            Ep::IntOut(e) => e.transfer_blocking(buf, timeout),
            _ => return Err(DeviceError::Protocol(format!("{endpoint:#04x} is not OUT"))),
        };
        match done.status {
            Ok(()) => Ok(done.actual_len),
            Err(e) => {
                if done.actual_len > 0 {
                    tracing::debug!(
                        "USB write on {endpoint:#04x} cut off after {} of {} bytes",
                        done.actual_len,
                        data.len()
                    );
                }
                Err(transfer_err(e))
            }
        }
    }

    fn read(&mut self, endpoint: u8, buf: &mut [u8], timeout: Duration) -> DeviceResult<usize> {
        let done = match self.endpoint(endpoint)? {
            Ep::BulkIn(e) => {
                let mps = e.max_packet_size().max(1);
                let len = buf.len().max(1).div_ceil(mps) * mps;
                e.transfer_blocking(Buffer::new(len), timeout)
            }
            Ep::IntIn(e) => {
                let mps = e.max_packet_size().max(1);
                let len = buf.len().max(1).div_ceil(mps) * mps;
                e.transfer_blocking(Buffer::new(len), timeout)
            }
            _ => return Err(DeviceError::Protocol(format!("{endpoint:#04x} is not IN"))),
        };
        match done.status {
            Ok(()) => {
                let n = done.actual_len.min(buf.len());
                buf[..n].copy_from_slice(&done.buffer[..n]);
                Ok(n)
            }
            Err(e) => Err(transfer_err(e)),
        }
    }

    fn exchange(
        &mut self,
        out: u8,
        data: &[u8],
        inp: u8,
        buf: &mut [u8],
        timeout: Duration,
    ) -> DeviceResult<usize> {
        self.endpoint(inp)?;
        // Taken out of the map while the write borrows it.
        let mut reader = match self.endpoints.remove(&inp) {
            Some(Ep::BulkIn(e)) => e,
            other => {
                self.endpoints.extend(other.map(|e| (inp, e)));
                return Err(DeviceError::Protocol(format!("{inp:#04x} is not bulk IN")));
            }
        };
        let mps = reader.max_packet_size().max(1);
        reader.submit(Buffer::new(buf.len().max(1).div_ceil(mps) * mps));
        let written = self.write(out, data, timeout);
        let mut done = match written {
            Ok(n) if n == data.len() => reader.wait_next_complete(timeout),
            _ => None,
        };
        if done.is_none() {
            reader.cancel_all();
        }
        while done.is_none() {
            done = reader.wait_next_complete(Duration::from_secs(1));
        }
        self.endpoints.insert(inp, Ep::BulkIn(reader));
        if written? != data.len() {
            return Err(DeviceError::Io("the write was cut off".into()));
        }
        let done = done.expect("waited for above");
        done.status.map_err(transfer_err)?;
        let n = done.actual_len.min(buf.len());
        buf[..n].copy_from_slice(&done.buffer[..n]);
        Ok(n)
    }

    fn clear_halt(&mut self, endpoint: u8) -> DeviceResult<()> {
        let hint = self.holder_hint.clone();
        let r = match self.endpoint(endpoint)? {
            Ep::BulkOut(e) => e.clear_halt().wait(),
            Ep::BulkIn(e) => e.clear_halt().wait(),
            Ep::IntOut(e) => e.clear_halt().wait(),
            Ep::IntIn(e) => e.clear_halt().wait(),
        };
        r.map_err(|e| usb_err("clearing endpoint halt", e, &hint))
    }

    fn reopen(&mut self) -> DeviceResult<()> {
        // Release the claims before opening a replacement, or the claim fails busy.
        self.endpoints.clear();
        self.interfaces.clear();
        self.device = None;
        std::thread::sleep(REOPEN_DELAY);
        self.connect()?;
        for ep in self.halt_endpoints.clone() {
            if let Err(e) = self.clear_halt(ep) {
                tracing::debug!("clearing halt on {ep:#04x} after reopen: {e}");
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nusb::ErrorKind;

    const HINT: &str = "NZXT CAM may hold the cooler; quit it and retry";

    fn said(kind: ErrorKind, os_error: Option<u32>, windows: bool) -> String {
        let text = "the system's words";
        open_error("opening USB device", kind, os_error, text, HINT, windows).to_string()
    }

    #[test]
    fn a_screen_another_program_holds_is_in_use_on_windows() {
        for code in [5, 32] {
            let text = said(ErrorKind::Other, Some(code), true);
            assert!(text.contains(IN_USE) && text.contains("NZXT CAM"), "{text}");
            // Elsewhere these codes mean nothing of the kind.
            assert!(!said(ErrorKind::Other, Some(code), false).contains(IN_USE));
        }
        assert!(said(ErrorKind::PermissionDenied, None, true).contains(IN_USE));
        assert!(said(ErrorKind::PermissionDenied, None, false).contains("udev"));
        // Another code is said as it is.
        let other = said(ErrorKind::Other, Some(31), true);
        assert!(!other.contains(IN_USE) && other.contains("the system's words"), "{other}");
    }

    #[test]
    fn a_missing_winusb_keeps_its_own_message() {
        for code in [None, Some(5), Some(32)] {
            let text = said(ErrorKind::Unsupported, code, true);
            assert!(text.contains("WinUSB") && !text.contains(IN_USE), "{text}");
        }
        assert!(matches!(
            open_error("x", ErrorKind::Disconnected, Some(5), "", HINT, true),
            DeviceError::Disconnected
        ));
        // Busy is Candela's own claim on Windows: left as it was.
        assert!(said(ErrorKind::Busy, None, true).contains("interface busy"));
    }
}

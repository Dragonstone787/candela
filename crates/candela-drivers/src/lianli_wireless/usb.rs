//! The two dongles over raw USB with `nusb`: usbfs on Linux, WinUSB on Windows,
//! where the dongles need the WinUSB driver L-Connect 3 installs.
//!
//! Interface 0 is claimed (kernel drivers detached on Linux) and its endpoints
//! `0x01` OUT and `0x81` IN carry 64-byte packets, one per transfer. Like
//! lian-li-linux (`lianli-transport/src/usb.rs`), no SET_INTERFACE is sent: the
//! dongles drop the next OUT packet after one.

use super::protocol::{EP_IN, EP_OUT, PACKET, RX_IDS, TX_IDS};
use super::radio::{Dongle, Dongles};
use candela_core::{DeviceError, DeviceResult};
use nusb::descriptors::TransferType;
use nusb::transfer::{Buffer, Bulk, In, Interrupt, Out, TransferError};
use nusb::{DeviceInfo, Endpoint, Interface, MaybeFuture};
use std::time::Duration;

/// How long one OUT packet may take.
const WRITE_TIMEOUT: Duration = Duration::from_millis(1000);

/// What a vendor program holding the dongles looks like to the user.
pub const IN_USE: &str = "in use by another program, most likely L-Connect 3: quit it (the \
    Devices page offers to stop it) and look for devices again";

/// One dongle of each kind on the bus.
pub struct Found {
    pub tx: Option<DeviceInfo>,
    pub rx: Option<DeviceInfo>,
    /// Further dongles, left alone.
    pub extra: usize,
}

/// `"usb <bus>-<port>.<port>"`, stable across replugs into the same port.
pub fn location(info: &DeviceInfo) -> String {
    format!("usb {}", place(info))
}

/// The same without its first word.
pub fn place(info: &DeviceInfo) -> String {
    place_of(info.bus_id(), info.port_chain(), info.device_address())
}

/// Without ports, by the device's address on its bus: two equal ones would share a
/// place otherwise.
fn place_of(bus: &str, ports: &[u8], address: u8) -> String {
    let ports: Vec<String> = ports.iter().map(u8::to_string).collect();
    if ports.is_empty() {
        format!("{bus}:{address}")
    } else {
        format!("{bus}-{}", ports.join("."))
    }
}

/// How many leading ports two devices share: the transmitter and receiver of one
/// controller sit behind the same hub.
fn shared_ports(a: &DeviceInfo, b: &DeviceInfo) -> usize {
    if a.bus_id() != b.bus_id() {
        return 0;
    }
    a.port_chain()
        .iter()
        .zip(b.port_chain())
        .take_while(|(x, y)| x == y)
        .count()
        + 1
}

/// Lists the dongles: the first transmitter (by location) and the receiver that
/// sits nearest to it.
pub fn find() -> DeviceResult<Found> {
    let all: Vec<DeviceInfo> = nusb::list_devices()
        .wait()
        .map_err(|e| DeviceError::Io(format!("listing USB devices: {e}")))?
        .collect();
    let of = |ids: &[(u16, u16)]| {
        let mut v: Vec<DeviceInfo> = all
            .iter()
            .filter(|d| ids.contains(&(d.vendor_id(), d.product_id())))
            .cloned()
            .collect();
        v.sort_by_key(location);
        v
    };
    let (txs, rxs) = (of(&TX_IDS), of(&RX_IDS));
    let tx = txs.first().cloned();
    let rx = match &tx {
        Some(t) => rxs.iter().max_by_key(|r| shared_ports(t, r)).cloned(),
        None => rxs.first().cloned(),
    };
    let extra = (txs.len() + rxs.len())
        .saturating_sub(usize::from(tx.is_some()) + usize::from(rx.is_some()));
    Ok(Found { tx, rx, extra })
}

/// Whether a dongle is on the bus at all (nothing is opened); `None` when the bus
/// can't be listed.
pub fn on_usb() -> Option<bool> {
    find().ok().map(|f| f.tx.is_some() || f.rx.is_some())
}

enum OutEp {
    Interrupt(Endpoint<Interrupt, Out>),
    Bulk(Endpoint<Bulk, Out>),
}

enum InEp {
    Interrupt(Endpoint<Interrupt, In>),
    Bulk(Endpoint<Bulk, In>),
}

/// One claimed dongle.
struct Link {
    name: &'static str,
    out: OutEp,
    inp: InEp,
    // Keeps the claim (and the device) open as long as the endpoints.
    _interface: Interface,
}

fn transfer_err(e: TransferError) -> DeviceError {
    match e {
        TransferError::Cancelled => DeviceError::Timeout,
        TransferError::Disconnected => DeviceError::Disconnected,
        TransferError::Stall => DeviceError::Protocol("endpoint stalled".into()),
        other => DeviceError::Io(other.to_string()),
    }
}

/// Why opening a dongle failed, in words for the user.
fn open_err(name: &str, e: &nusb::Error) -> String {
    describe_open_err(name, e.kind(), e.os_error(), &e.to_string())
}

fn describe_open_err(
    name: &str,
    kind: nusb::ErrorKind,
    os_error: Option<u32>,
    text: &str,
) -> String {
    // Windows: another process has the WinUSB handle (access denied, sharing
    // violation).
    let in_use_os = cfg!(windows) && matches!(os_error, Some(5 | 32));
    match kind {
        nusb::ErrorKind::Busy => format!("the {name} is {IN_USE}"),
        _ if in_use_os => format!("the {name} is {IN_USE}"),
        nusb::ErrorKind::Disconnected => format!("the {name} was unplugged"),
        nusb::ErrorKind::PermissionDenied if cfg!(windows) => format!("the {name} is {IN_USE}"),
        nusb::ErrorKind::PermissionDenied => format!(
            "no permission to open the {name}: install the udev rule in docs/linux-permissions.md"
        ),
        nusb::ErrorKind::Unsupported => no_winusb(name, None),
        _ => format!("opening the {name}: {text}"),
    }
}

/// The dongle has another driver than WinUSB (or none) on Windows.
fn no_winusb(name: &str, driver: Option<&str>) -> String {
    let has = match driver {
        Some(d) => format!("Windows gives it the {d} driver"),
        None => "Windows has no driver for it".to_string(),
    };
    format!(
        "the {name} has no WinUSB driver ({has}): install L-Connect 3 once, which installs \
         it, then quit L-Connect"
    )
}

impl Link {
    fn open(info: &DeviceInfo, name: &'static str) -> Result<Self, String> {
        #[cfg(windows)]
        {
            let driver = info.driver();
            let usable = driver.is_some_and(|d| {
                d.eq_ignore_ascii_case("winusb") || d.eq_ignore_ascii_case("usbccgp")
            });
            if !usable {
                return Err(no_winusb(name, driver));
            }
        }
        let device = info.open().wait().map_err(|e| open_err(name, &e))?;
        let configured = device
            .active_configuration()
            .map(|c| c.configuration_value() == 1)
            .unwrap_or(false);
        if !configured && let Err(e) = device.set_configuration(1).wait() {
            // Not possible on Windows; the dongles come configured.
            tracing::debug!("{name}: set_configuration(1): {e}");
        }
        let interface = device
            .detach_and_claim_interface(0)
            .wait()
            .map_err(|e| open_err(name, &e))?;
        let kind = |address: u8| {
            interface
                .descriptor()
                .and_then(|d| d.endpoints().find(|e| e.address() == address))
                .map(|e| e.transfer_type())
        };
        let ep_err = |e: nusb::Error| open_err(name, &e);
        let out = match kind(EP_OUT) {
            Some(TransferType::Interrupt) => {
                OutEp::Interrupt(interface.endpoint(EP_OUT).map_err(ep_err)?)
            }
            Some(TransferType::Bulk) => OutEp::Bulk(interface.endpoint(EP_OUT).map_err(ep_err)?),
            _ => return Err(format!("the {name} has no OUT endpoint {EP_OUT:#04x}")),
        };
        let inp = match kind(EP_IN) {
            Some(TransferType::Interrupt) => {
                InEp::Interrupt(interface.endpoint(EP_IN).map_err(ep_err)?)
            }
            Some(TransferType::Bulk) => InEp::Bulk(interface.endpoint(EP_IN).map_err(ep_err)?),
            _ => return Err(format!("the {name} has no IN endpoint {EP_IN:#04x}")),
        };
        Ok(Self {
            name,
            out,
            inp,
            _interface: interface,
        })
    }

    fn write(&mut self, packet: &[u8; PACKET]) -> DeviceResult<()> {
        let buf = Buffer::from(packet.to_vec());
        let done = match &mut self.out {
            OutEp::Interrupt(e) => e.transfer_blocking(buf, WRITE_TIMEOUT),
            OutEp::Bulk(e) => e.transfer_blocking(buf, WRITE_TIMEOUT),
        };
        done.status.map_err(transfer_err)?;
        if done.actual_len != PACKET {
            return Err(DeviceError::Io(format!(
                "{}: short write, {} of {PACKET} bytes",
                self.name, done.actual_len
            )));
        }
        Ok(())
    }

    fn read(&mut self, buf: &mut [u8; PACKET], timeout: Duration) -> DeviceResult<usize> {
        let done = match &mut self.inp {
            InEp::Interrupt(e) => {
                let len = e.max_packet_size().max(1);
                e.transfer_blocking(Buffer::new(len), timeout)
            }
            InEp::Bulk(e) => {
                let len = e.max_packet_size().max(1);
                e.transfer_blocking(Buffer::new(len), timeout)
            }
        };
        // A packet that came in just as the wait ran out still counts.
        let n = done.actual_len.min(PACKET);
        match done.status {
            Ok(()) => {}
            Err(TransferError::Cancelled) if n > 0 => {}
            Err(e) => return Err(transfer_err(e)),
        }
        buf[..n].copy_from_slice(&done.buffer[..n]);
        Ok(n)
    }
}

/// Both dongles, claimed.
pub struct UsbDongles {
    tx: Link,
    rx: Link,
}

impl UsbDongles {
    /// Opens and claims both dongles. The error is a sentence for the user.
    pub fn open(tx: &DeviceInfo, rx: &DeviceInfo) -> Result<Self, String> {
        Ok(Self {
            tx: Link::open(tx, "transmitter")?,
            rx: Link::open(rx, "receiver")?,
        })
    }
}

impl Dongles for UsbDongles {
    fn write(&mut self, to: Dongle, packet: &[u8; PACKET]) -> DeviceResult<()> {
        match to {
            Dongle::Tx => self.tx.write(packet),
            Dongle::Rx => self.rx.write(packet),
        }
    }

    fn read(
        &mut self,
        from: Dongle,
        buf: &mut [u8; PACKET],
        timeout: Duration,
    ) -> DeviceResult<usize> {
        match from {
            Dongle::Tx => self.tx.read(buf, timeout),
            Dongle::Rx => self.rx.read(buf, timeout),
        }
    }

    fn pause(&mut self, d: Duration) {
        std::thread::sleep(d);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_equal_dongles_never_share_a_place() {
        assert_eq!(place_of("1", &[4, 2], 7), "1-4.2");
        assert_eq!((place_of("1", &[], 7), place_of("1", &[], 8)), ("1:7".into(), "1:8".into()));
    }

    #[test]
    fn open_errors_say_what_to_do() {
        use nusb::ErrorKind;
        let busy = describe_open_err("transmitter", ErrorKind::Busy, None, "busy");
        // `detect` goes by these words.
        assert!(busy.contains("transmitter") && busy.contains(IN_USE), "{busy}");
        let driver = no_winusb("receiver", Some("HidUsb"));
        assert!(
            driver.contains("WinUSB")
                && driver.contains("HidUsb")
                && driver.contains("L-Connect 3")
        );
        assert!(no_winusb("receiver", None).contains("no driver"));
        assert!(
            describe_open_err("receiver", ErrorKind::Unsupported, None, "x").contains("WinUSB")
        );
        let denied = describe_open_err("receiver", ErrorKind::PermissionDenied, None, "x");
        let other = describe_open_err("receiver", ErrorKind::Other, Some(5), "access denied");
        if cfg!(windows) {
            assert!(denied.contains("L-Connect") && other.contains("L-Connect"));
        } else {
            assert!(denied.contains("udev"), "{denied}");
            assert!(other.contains("access denied"));
        }
        assert!(
            describe_open_err("receiver", ErrorKind::Disconnected, None, "x").contains("unplugged")
        );
    }
}

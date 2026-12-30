//! USB devices on a serial port of their own (USB CDC, or a USB-to-serial bridge
//! chip): found by their exact USB ids, never by a port's name or number, and opened
//! for one program only.
//!
//! The serial screens (candela-lcd) and the WireView (candela-sensors) have ports
//! of their own; this is the same way of doing it for this crate's drivers
//! ([`crate::Open::SerialPort`]): the HYTE hubs and the MOZA wheel bases (`ttyACM*`).
//! Corsair's AXi power supplies (`ttyUSB*`, the kernel's cp210x driver) find their
//! port themselves, by their USB device, and open it with [`open`].
//!
//! - Linux: `/sys/class/tty`, no libudev needed; the port is locked (TIOCEXCL and
//!   flock), put in raw mode at 115200 8N1 without flow control, and never blocks a
//!   write.
//! - Windows: the COM ports `serialport` lists. Windows opens a COM port once.
//!
//! A port that another program holds is a note that says so ([`detect`]), never a
//! silent failure. Every message goes out whole, in one write.

use std::collections::VecDeque;
use std::io;
use std::time::{Duration, Instant};

use candela_core::{Device, DeviceError, DeviceResult};

use crate::{DRIVERS, Open, hid_util};

/// A write in which nothing moves for this long has failed.
const WRITE_STALL: Duration = Duration::from_millis(500);
/// How long closing a manufacturer's port waits for a message that was begun: longer than
/// 4096 bytes take at 9600 baud.
const CLOSES: Duration = Duration::from_secs(5);
/// Bytes that may wait on such a port for a device that takes nothing.
const WAITING: usize = 8192;
/// The rate the ports are set to. USB CDC devices don't use it; the AXi power
/// supplies' bridge chip does (docs/protocols/corsair-axi.md, section 3).
const BAUD: u32 = 115_200;
/// The names of the USB serial ports under `/sys/class/tty`: USB CDC, and the
/// kernel's USB-to-serial drivers (cp210x among them).
#[cfg(target_os = "linux")]
const USB_TTYS: [&str; 2] = ["ttyACM", "ttyUSB"];

/// One USB serial port.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsbPort {
    /// `/dev/ttyACM0` or `COM5`.
    pub path: String,
    pub vid: u16,
    pub pid: u16,
    /// The USB serial number, when the system reports one.
    pub serial: Option<String>,
    /// The USB interface the port belongs to, when the system says (Linux).
    pub interface: Option<u8>,
}

impl UsbPort {
    /// The device's stable id: driver, USB ids, and the serial number, or the port
    /// for a device without one.
    pub fn device_id(&self, driver: &str) -> String {
        let tail = self
            .serial
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        hid_util::sanitize_id(&format!(
            "{driver}:{:04x}:{:04x}:{}",
            self.vid,
            self.pid,
            tail.unwrap_or(&self.path)
        ))
    }
}

/// The device on a port, or why it didn't open.
pub type OpenedPort = Result<Box<dyn Device>, String>;

/// Opens one port of a driver's devices; the port's ids are the driver's.
pub type OpenSerial = fn(&UsbPort) -> OpenedPort;

/// Bytes to and from a device, and the time they take; a recording in tests, with
/// a clock of its own.
pub(crate) trait SerialIo: Send {
    /// Sends one message whole.
    fn write_message(&mut self, data: &[u8]) -> DeviceResult<()>;
    /// Reads what arrives within `timeout`; 0 when nothing does.
    fn read(&mut self, buf: &mut [u8], timeout: Duration) -> DeviceResult<usize>;
    /// Drops what arrived and wasn't read.
    fn clear_input(&mut self) -> DeviceResult<()>;
    fn now(&self) -> Instant {
        Instant::now()
    }
    fn pause(&mut self, d: Duration) {
        std::thread::sleep(d);
    }
    /// The opened device's number (major, minor), read from the open port itself
    /// where the system has one (Linux); `None` elsewhere and in tests.
    fn device_number(&self) -> Option<(u32, u32)> {
        None
    }
}

fn io_error(e: io::Error) -> DeviceError {
    // Linux: EIO, ENXIO, ENODEV. Windows, for a port that went away: access denied,
    // invalid handle, bad command, general failure, no such device, not connected.
    let gone: &[i32] = if cfg!(windows) {
        &[5, 6, 22, 31, 433, 1167]
    } else {
        &[5, 6, 19]
    };
    match e.kind() {
        io::ErrorKind::TimedOut => DeviceError::Timeout,
        io::ErrorKind::BrokenPipe | io::ErrorKind::NotFound | io::ErrorKind::NotConnected => {
            DeviceError::Disconnected
        }
        _ if e.raw_os_error().is_some_and(|c| gone.contains(&c)) => DeviceError::Disconnected,
        _ => DeviceError::Io(e.to_string()),
    }
}

/// An open port, and its device number where the system gives one.
struct Port(Box<dyn serialport::SerialPort>, Option<(u32, u32)>);

impl Port {
    /// Writes `data` and waits until the system has sent it, as long as it moves on.
    /// Not with `flush`, which waits for a hung device without a limit.
    fn write_out(&mut self, mut data: &[u8]) -> DeviceResult<()> {
        let mut moved = Instant::now();
        let mut queued = u32::MAX;
        loop {
            if data.is_empty() {
                // A port that can't tell has sent it as far as anyone knows.
                let left = self.0.bytes_to_write().unwrap_or(0);
                if left == 0 {
                    return Ok(());
                }
                if left < queued {
                    queued = left;
                    moved = Instant::now();
                }
            } else {
                match io::Write::write(&mut self.0, data) {
                    Ok(n) if n > 0 => {
                        data = &data[n..];
                        moved = Instant::now();
                        continue;
                    }
                    Ok(_) => {}
                    Err(e)
                        if matches!(
                            e.kind(),
                            io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                        ) => {}
                    Err(e) => return Err(io_error(e)),
                }
            }
            if moved.elapsed() >= WRITE_STALL {
                return Err(DeviceError::Timeout);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

/// A port that no longer takes such a call is gone.
fn lost(_: serialport::Error) -> DeviceError {
    DeviceError::Disconnected
}

impl SerialIo for Port {
    fn write_message(&mut self, data: &[u8]) -> DeviceResult<()> {
        // `read` leaves its own, often much shorter, timeout on the port.
        self.0.set_timeout(WRITE_STALL).map_err(lost)?;
        let r = self.write_out(data);
        if r.is_err() {
            // What is left would hold up closing the port.
            let _ = self.0.clear(serialport::ClearBuffer::Output);
        }
        r
    }

    fn read(&mut self, buf: &mut [u8], timeout: Duration) -> DeviceResult<usize> {
        self.0
            .set_timeout(timeout.max(Duration::from_millis(1)))
            .map_err(lost)?;
        match io::Read::read(&mut self.0, buf) {
            // Ready, and yet nothing to read: the end of a port that hung up.
            Ok(0) if !buf.is_empty() => Err(DeviceError::Disconnected),
            Ok(n) => Ok(n),
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::TimedOut
                        | io::ErrorKind::WouldBlock
                        | io::ErrorKind::Interrupted
                ) =>
            {
                Ok(0)
            }
            Err(e) => Err(io_error(e)),
        }
    }

    fn clear_input(&mut self) -> DeviceResult<()> {
        self.0.clear(serialport::ClearBuffer::Input).map_err(lost)
    }

    fn device_number(&self) -> Option<(u32, u32)> {
        self.1
    }
}

/// Opens the port so that a write never waits in the system: `serialport` leaves it
/// blocking, where its timeout covers only the wait for the first free byte.
#[cfg(unix)]
fn open_port(builder: serialport::SerialPortBuilder) -> serialport::Result<Port> {
    let port = builder.open_native()?;
    unblock(&port)?;
    let number = number_of(&port);
    Ok(Port(Box::new(port), number))
}

#[cfg(not(unix))]
fn open_port(builder: serialport::SerialPortBuilder) -> serialport::Result<Port> {
    Ok(Port(builder.open()?, None))
}

/// The device number of the open port, from its descriptor (Linux).
#[cfg(target_os = "linux")]
fn number_of(port: &serialport::TTYPort) -> Option<(u32, u32)> {
    use std::os::fd::AsRawFd;
    let mut st = std::mem::MaybeUninit::<libc::stat>::uninit();
    // SAFETY: `fstat` fills `st` for a descriptor `port` keeps open.
    if unsafe { libc::fstat(port.as_raw_fd(), st.as_mut_ptr()) } != 0 {
        return None;
    }
    // SAFETY: filled by the call above.
    let rdev = unsafe { st.assume_init() }.st_rdev;
    Some((libc::major(rdev), libc::minor(rdev)))
}

#[cfg(all(unix, not(target_os = "linux")))]
fn number_of(_: &serialport::TTYPort) -> Option<(u32, u32)> {
    None
}

#[cfg(unix)]
fn unblock(port: &serialport::TTYPort) -> io::Result<()> {
    use std::os::fd::AsRawFd;
    let fd = port.as_raw_fd();
    // SAFETY: plain flag calls on a descriptor `port` keeps open.
    let r = unsafe {
        match libc::fcntl(fd, libc::F_GETFL) {
            -1 => -1,
            flags => libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK),
        }
    };
    if r == -1 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// The line settings of every port: its speed ([`BAUD`] for this crate's own), 8 data bits, no parity, one stop
/// bit, no flow control (raw mode is `serialport`'s own), for this program only.
fn settings(path: &str, baud: u32) -> serialport::SerialPortBuilder {
    serialport::new(path, baud)
        .data_bits(serialport::DataBits::Eight)
        .parity(serialport::Parity::None)
        .stop_bits(serialport::StopBits::One)
        .flow_control(serialport::FlowControl::None)
        .timeout(WRITE_STALL)
}

/// Opens a port with [`settings`]. `lines` raises DTR and RTS, for devices that may
/// wait for them. `holders` are the programs that usually hold such a port, for the
/// message when one does.
pub(crate) fn open(
    port: &UsbPort,
    lines: bool,
    holders: &str,
) -> Result<Box<dyn SerialIo>, String> {
    open_at(port, BAUD, lines, holders).map(|p| Box::new(p) as _)
}

fn open_at(port: &UsbPort, baud: u32, lines: bool, holders: &str) -> Result<Port, String> {
    let mut opened = open_port(settings(&port.path, baud)).map_err(|e| {
        let still_there = list().iter().any(|p| p.path == port.path);
        open_error(&port.path, &e, still_there, holders)
    })?;
    if lines {
        let _ = opened.0.write_data_terminal_ready(true);
        let _ = opened.0.write_request_to_send(true);
    }
    Ok(opened)
}

/// A port as bytes to send and to read: a device of a manufacturer's own package.
///
/// Such a device counts bytes to know where a message ends. So one that was begun always
/// goes out whole: what the time wasn't enough for waits in `rest` and goes first the next
/// time, or when the port is closed.
struct Bytes {
    port: Port,
    rest: VecDeque<u8>,
}

impl Bytes {
    /// Sends what waits. The time may be over between two pieces, never within one: some
    /// systems can't say how much of a piece went out.
    fn go_on(&mut self, limit: Duration) -> DeviceResult<()> {
        const PIECE: usize = 256;
        self.port.0.set_timeout(WRITE_STALL).map_err(lost)?;
        let begun = Instant::now();
        let (mut moved, mut queued) = (begun, u32::MAX);
        loop {
            let piece = self.rest.as_slices().0;
            let piece = &piece[..piece.len().min(PIECE)];
            let mut waits = true;
            if piece.is_empty() {
                let left = self.port.0.bytes_to_write().unwrap_or(0);
                if left == 0 {
                    return Ok(());
                }
                if left < queued {
                    (queued, moved) = (left, Instant::now());
                }
            } else {
                match io::Write::write(&mut self.port.0, piece) {
                    Ok(0) => {}
                    Ok(n) => {
                        self.rest.drain(..n);
                        (moved, waits) = (Instant::now(), false);
                    }
                    Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted | io::ErrorKind::TimedOut) => {}
                    Err(e) => return Err(io_error(e)),
                }
            }
            if moved.elapsed() >= WRITE_STALL || begun.elapsed() >= limit {
                return Err(DeviceError::Timeout);
            }
            if waits {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }
}

impl Drop for Bytes {
    fn drop(&mut self) {
        if self.go_on(CLOSES).is_err() {
            // What is left would hold up closing the port.
            let _ = self.port.0.clear(serialport::ClearBuffer::Output);
        }
    }
}

impl hid_util::HidIo for Bytes {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        self.write_within(data, CLOSES)
    }

    fn write_within(&mut self, data: &[u8], limit: Duration) -> DeviceResult<usize> {
        let begun = Instant::now();
        match self.go_on(limit) {
            // It waits behind the one before: it may be what makes a fan safe.
            Err(DeviceError::Timeout) if self.rest.len() + data.len() <= WAITING => {
                self.rest.extend(data);
                return Err(DeviceError::Timeout);
            }
            before => before?,
        }
        self.rest.extend(data);
        self.go_on(limit.saturating_sub(begun.elapsed())).map(|()| data.len())
    }

    fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
        match self.port.read(buf, Duration::from_millis(timeout_ms.max(1) as u64))? {
            0 => Err(DeviceError::Timeout),
            n => Ok(n),
        }
    }

    fn send_feature_report(&mut self, _: &[u8]) -> DeviceResult<()> {
        Err(DeviceError::Unsupported("reports on a serial port".into()))
    }

    fn get_feature_report(&mut self, _: &mut [u8]) -> DeviceResult<usize> {
        Err(DeviceError::Unsupported("reports on a serial port".into()))
    }
}

/// Opens a port for a manufacturer's own package, at `baud` (115200 without), with DTR and
/// RTS raised.
pub fn open_bytes(port: &UsbPort, baud: Option<u32>) -> Result<Box<dyn hid_util::HidIo>, String> {
    open_at(port, baud.unwrap_or(BAUD), true, "the manufacturer's own software")
        .map(|port| Box::new(Bytes { port, rest: VecDeque::new() }) as _)
}

/// Why a port didn't open, and what to do about it. Windows reports a port another
/// program holds with the same error as one that isn't there (`NoDevice`), so
/// whether it is still listed tells the two apart.
fn open_error(path: &str, e: &serialport::Error, still_there: bool, holders: &str) -> String {
    match e.kind() {
        serialport::ErrorKind::Io(io::ErrorKind::PermissionDenied) => format!(
            "no permission to open {path}: add the udev rule from docs/linux-permissions.md, or \
             your user to the 'dialout' group"
        ),
        serialport::ErrorKind::NoDevice | serialport::ErrorKind::Io(io::ErrorKind::WouldBlock)
            if still_there =>
        {
            format!(
                "{path} is in use by another program: close {holders}, then search for devices again"
            )
        }
        serialport::ErrorKind::NoDevice => format!("{path} is no longer there"),
        _ => format!("cannot open {path}: {}", e.description),
    }
}

/// The USB serial ports of this PC. Nothing is opened.
pub fn list() -> Vec<UsbPort> {
    #[cfg(target_os = "linux")]
    {
        scan_sysfs(
            std::path::Path::new("/sys/class/tty"),
            std::path::Path::new("/dev"),
        )
    }
    #[cfg(not(target_os = "linux"))]
    {
        let Ok(ports) = serialport::available_ports() else {
            return Vec::new();
        };
        ports
            .into_iter()
            .filter_map(|p| match p.port_type {
                serialport::SerialPortType::UsbPort(usb) => Some(UsbPort {
                    path: p.port_name,
                    vid: usb.vid,
                    pid: usb.pid,
                    serial: usb.serial_number,
                    interface: None,
                }),
                _ => None,
            })
            .collect()
    }
}

/// The USB serial ports ([`USB_TTYS`]) under `tty_class` (`/sys/class/tty`), as
/// paths under `dev_dir` (`/dev`), in name order.
#[cfg(target_os = "linux")]
fn scan_sysfs(tty_class: &std::path::Path, dev_dir: &std::path::Path) -> Vec<UsbPort> {
    let read = |p: std::path::PathBuf| {
        std::fs::read_to_string(p)
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    };
    let hex8 = |s: String| u8::from_str_radix(&s, 16).ok();
    let hex16 = |s: String| u16::from_str_radix(&s, 16).ok();
    let mut found = Vec::new();
    for entry in std::fs::read_dir(tty_class).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !USB_TTYS.iter().any(|t| name.starts_with(t)) {
            continue;
        }
        let Ok(real) = std::fs::canonicalize(entry.path()) else {
            continue;
        };
        // The USB device is the nearest ancestor with idVendor; the interface is
        // on the way there.
        let Some(usb) = real.ancestors().find(|p| p.join("idVendor").exists()) else {
            continue;
        };
        let (Some(vid), Some(pid)) = (
            read(usb.join("idVendor")).and_then(hex16),
            read(usb.join("idProduct")).and_then(hex16),
        ) else {
            continue;
        };
        found.push(UsbPort {
            path: dev_dir.join(&name).to_string_lossy().into_owned(),
            vid,
            pid,
            serial: read(usb.join("serial")),
            interface: real
                .ancestors()
                .find_map(|p| read(p.join("bInterfaceNumber")))
                .and_then(hex8),
        });
    }
    found.sort_by(|a, b| a.path.cmp(&b.path));
    found
}

/// The driver a port's device belongs to, and what it is called: exact USB ids,
/// and the interface where the system says which one it is.
fn known(
    port: &UsbPort,
) -> Option<(
    &'static crate::Descriptor,
    &'static crate::SupportedDevice,
    OpenSerial,
)> {
    DRIVERS.iter().find_map(|d| {
        let Open::SerialPort(open) = d.open else {
            return None;
        };
        let entry = d.devices.iter().find(|e| {
            e.vid == port.vid
                && e.pid == Some(port.pid)
                && port
                    .interface
                    .is_none_or(|i| e.interface.is_none_or(|w| w == i32::from(i)))
        })?;
        Some((d, entry, open))
    })
}

/// Whether a USB device is one of these drivers' (for the check of what is plugged
/// in: the serial ports are listed only while one is).
pub fn drives(vid: u16, pid: u16) -> bool {
    DRIVERS
        .iter()
        .filter(|d| matches!(d.open, Open::SerialPort(_)))
        .flat_map(|d| d.devices)
        .any(|e| (e.vid, e.pid) == (vid, Some(pid)))
}

/// The ports of these drivers' devices, with their USB ids. Nothing is opened.
pub fn places() -> Vec<(String, (u16, u16))> {
    list()
        .into_iter()
        .filter(|p| known(p).is_some())
        .map(|p| (p.path, (p.vid, p.pid)))
        .collect()
}

/// Names of these drivers' devices, for the "found but not opened" list.
pub fn present() -> Vec<String> {
    list()
        .iter()
        .filter_map(known)
        .map(|(_, e, _)| format!("{} {}", e.vendor, e.name))
        .collect()
}

/// What a look for these drivers' devices found.
#[derive(Default)]
pub struct Detected {
    pub devices: Vec<Found>,
    /// Every port of a known device, opened or not.
    pub present: Vec<String>,
    /// Devices that didn't open, and why.
    pub notes: Vec<String>,
}

pub struct Found {
    /// Its port (`/dev/ttyACM0`, `COM5`).
    pub path: String,
    pub ids: (u16, u16),
    pub device: Box<dyn Device>,
}

/// Finds these drivers' devices and opens those `wanted` takes (by driver and port).
pub fn detect(wanted: &dyn Fn(&str, &UsbPort) -> bool) -> Detected {
    detect_among(list(), wanted, &|open, port| open(port))
}

fn detect_among(
    ports: Vec<UsbPort>,
    wanted: &dyn Fn(&str, &UsbPort) -> bool,
    opened: &dyn Fn(OpenSerial, &UsbPort) -> OpenedPort,
) -> Detected {
    let mut out = Detected::default();
    for port in ports {
        let Some((d, entry, open)) = known(&port) else {
            continue;
        };
        out.present.push(port.path.clone());
        let ids = (port.vid, port.pid);
        if !wanted(d.id, &port) {
            continue;
        }
        match opened(open, &port) {
            Ok(device) => out.devices.push(Found {
                path: port.path,
                ids,
                device,
            }),
            Err(e) => out
                .notes
                .push(format!("{} {}: {e}", entry.vendor, entry.name)),
        }
    }
    out
}

#[cfg(test)]
pub(crate) mod mock {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};

    type Answer = Box<dyn FnMut(&[u8], Instant) -> Vec<Vec<u8>> + Send>;

    struct State {
        writes: Vec<Vec<u8>>,
        incoming: VecDeque<Vec<u8>>,
        answer: Answer,
        now: Instant,
        /// The next writes that fail with a timeout.
        fail: u32,
    }

    /// A device on a fake port with a fake clock: time passes only in timeouts and
    /// pauses. `answer` gives the pieces that come back for each message, sent at that
    /// moment.
    #[derive(Clone)]
    pub(crate) struct MockSerial(Arc<Mutex<State>>);

    impl MockSerial {
        pub(crate) fn new(
            answer: impl FnMut(&[u8], Instant) -> Vec<Vec<u8>> + Send + 'static,
        ) -> Self {
            Self(Arc::new(Mutex::new(State {
                writes: Vec::new(),
                incoming: VecDeque::new(),
                answer: Box::new(answer),
                now: Instant::now(),
                fail: 0,
            })))
        }

        /// The messages sent since the last call.
        pub(crate) fn take(&self) -> Vec<Vec<u8>> {
            std::mem::take(&mut self.0.lock().unwrap().writes)
        }

        /// Bytes that arrive unasked.
        pub(crate) fn push(&self, data: &[u8]) {
            self.0.lock().unwrap().incoming.push_back(data.to_vec());
        }

        pub(crate) fn advance(&self, d: Duration) {
            self.0.lock().unwrap().now += d;
        }

        pub(crate) fn fail_writes(&self, n: u32) {
            self.0.lock().unwrap().fail = n;
        }
    }

    impl SerialIo for MockSerial {
        fn write_message(&mut self, data: &[u8]) -> DeviceResult<()> {
            let mut s = self.0.lock().unwrap();
            if s.fail > 0 {
                s.fail -= 1;
                s.now += WRITE_STALL;
                return Err(DeviceError::Timeout);
            }
            s.writes.push(data.to_vec());
            let now = s.now;
            let replies = (s.answer)(data, now);
            s.incoming.extend(replies);
            Ok(())
        }

        fn read(&mut self, buf: &mut [u8], timeout: Duration) -> DeviceResult<usize> {
            let mut s = self.0.lock().unwrap();
            let Some(mut piece) = s.incoming.pop_front() else {
                s.now += timeout;
                return Ok(0);
            };
            let n = piece.len().min(buf.len());
            buf[..n].copy_from_slice(&piece[..n]);
            if n < piece.len() {
                s.incoming.push_front(piece.split_off(n));
            }
            Ok(n)
        }

        fn clear_input(&mut self) -> DeviceResult<()> {
            self.0.lock().unwrap().incoming.clear();
            Ok(())
        }

        fn now(&self) -> Instant {
            self.0.lock().unwrap().now
        }

        fn pause(&mut self, d: Duration) {
            self.advance(d);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn port(vid: u16, pid: u16, interface: Option<u8>) -> UsbPort {
        UsbPort {
            path: "COM5".into(),
            vid,
            pid,
            serial: None,
            interface,
        }
    }

    #[test]
    fn only_exact_ids_on_the_right_interface_are_opened() {
        let driver = |p: &UsbPort| known(p).map(|(d, ..)| d.id);
        let hyte = Some(crate::hyte_nexus::DRIVER);
        let moza = Some(crate::moza_wheel::DRIVER);
        assert_eq!(driver(&port(0x3402, 0x0901, Some(0))), hyte);
        assert_eq!(driver(&port(0x3402, 0x0400, None)), hyte);
        assert_eq!(driver(&port(0x346E, 0x0004, Some(0))), moza);
        assert_eq!(driver(&port(0x346E, 0x0004, Some(2))), None);
        // HYTE's Smart Hub, MiniHub, bootloader, CNVS and Y70; MOZA's pedals and
        // dash; the WireView.
        for (vid, pid) in [
            (0x3402, 0x0904),
            (0x3402, 0x0900),
            (0x3402, 0x0A00),
            (0x3402, 0x0B00),
            (0x3402, 0x0C00),
            (0x346E, 0x0001),
            (0x346E, 0x0025),
            (0x0483, 0x5740),
        ] {
            assert_eq!(driver(&port(vid, pid, Some(0))), None);
            assert!(!drives(vid, pid));
        }
        assert!(drives(0x346E, 0x0020));
    }

    /// The AXi power supplies find their own port (by their USB device, so that
    /// two with one serial number are told apart): no driver here takes them.
    #[test]
    fn the_axi_power_supplies_are_not_found_here() {
        let driver = |p: &UsbPort| known(p).map(|(d, ..)| d.id);
        for pid in [0x1C00, 0x1C02, 0x1C11, 0x1C0E, 0x1C01, 0x1C05, 0x0C10] {
            for interface in [None, Some(0)] {
                assert_eq!(driver(&port(0x1B1C, pid, interface)), None);
            }
            assert!(!drives(0x1B1C, pid));
        }
        // The bridge chip's own ids, as any other product has them.
        assert_eq!(driver(&port(0x10C4, 0xEA60, Some(0))), None);
    }

    #[test]
    fn ports_are_set_to_115200_8n1_without_flow_control_for_this_program_only() {
        use serialport::{DataBits, FlowControl, Parity, StopBits};
        let p = "/dev/ttyUSB0";
        // Section 3 of docs/protocols/corsair-axi.md.
        let described = serialport::new(p, 115_200)
            .data_bits(DataBits::Eight)
            .parity(Parity::None)
            .stop_bits(StopBits::One)
            .flow_control(FlowControl::None)
            .timeout(WRITE_STALL);
        assert_eq!(settings(p, BAUD), described);
        // What the HYTE hubs and the MOZA wheel bases were opened with before.
        let before = serialport::new(p, BAUD)
            .flow_control(FlowControl::None)
            .timeout(WRITE_STALL);
        assert_eq!(settings(p, BAUD), before);
        #[cfg(unix)]
        assert!(format!("{:?}", settings(p, BAUD)).contains("exclusive: true"));
    }

    #[test]
    fn a_port_that_does_not_open_is_a_note_and_unwanted_ones_are_left_alone() {
        let at = |path: &str, p: UsbPort| UsbPort {
            path: path.into(),
            ..p
        };
        let ports = vec![
            port(0x3402, 0x0901, Some(0)),
            at("COM6", port(0x346E, 0x0004, Some(0))),
            at("COM7", port(0x0483, 0x5740, Some(0))),
        ];
        let found = detect_among(
            ports,
            &|driver, _| driver == crate::moza_wheel::DRIVER,
            &|_, p| Err(format!("{} is in use by another program", p.path)),
        );
        assert_eq!(found.present, ["COM5", "COM6"]);
        assert!(found.devices.is_empty());
        assert_eq!(found.notes.len(), 1);
        assert!(
            found.notes[0].contains("COM6 is in use"),
            "{:?}",
            found.notes
        );
    }

    #[test]
    fn a_held_port_names_who_may_hold_it() {
        let e = |kind| serialport::Error::new(kind, "Access is denied.");
        let no_device = e(serialport::ErrorKind::NoDevice);
        let busy = open_error("COM5", &no_device, true, "MOZA Pit House");
        assert!(
            busy.contains("in use by another program") && busy.contains("MOZA Pit House"),
            "{busy}"
        );
        let gone = open_error("COM5", &no_device, false, "MOZA Pit House");
        assert!(gone.contains("no longer there"), "{gone}");
        let denied = e(serialport::ErrorKind::Io(io::ErrorKind::PermissionDenied));
        assert!(open_error("/dev/ttyACM0", &denied, true, "").contains("linux-permissions.md"));
    }

    #[test]
    fn a_device_without_a_serial_number_is_known_by_its_port() {
        let mut p = port(0x346E, 0x0004, None);
        assert_eq!(p.device_id("moza_wheel"), "moza_wheel:346e:0004:COM5");
        p.serial = Some("12 34".into());
        assert_eq!(p.device_id("moza_wheel"), "moza_wheel:346e:0004:12_34");
    }

    #[cfg(target_os = "linux")]
    mod linux {
        use super::*;

        /// A port on one end of a pseudo terminal, and its other end.
        fn pair() -> (Port, serialport::TTYPort) {
            let (far, near) = serialport::TTYPort::pair().unwrap();
            unblock(&near).unwrap();
            (Port(Box::new(near), None), far)
        }

        /// The device number comes from the open port, as the file system gives it
        /// for the port's path.
        #[test]
        fn an_open_port_tells_its_device_number() {
            use std::os::unix::fs::MetadataExt;
            let (_far, near) = serialport::TTYPort::pair().unwrap();
            let path = serialport::SerialPort::name(&near).unwrap();
            let rdev = std::fs::metadata(&path).unwrap().rdev();
            assert_eq!(number_of(&near), Some((libc::major(rdev), libc::minor(rdev))));
        }

        #[test]
        fn a_write_nobody_takes_ends_and_a_closed_port_is_a_disconnect() {
            let (mut p, far) = pair();
            let r = p.write_message(&vec![0x55; 1 << 20]);
            assert!(matches!(r, Err(DeviceError::Timeout)), "{r:?}");
            assert_eq!(p.read(&mut [0; 8], Duration::from_millis(1)).unwrap(), 0);
            drop(far);
            let r = p.read(&mut [0; 8], Duration::from_millis(50));
            assert!(matches!(r, Err(DeviceError::Disconnected)), "{r:?}");
        }

        #[test]
        fn every_byte_arrives_as_it_was_sent() {
            let (mut p, mut far) = pair();
            let data: Vec<u8> = (0..=255).collect();
            p.write_message(&data).unwrap();
            let mut got = vec![0; 256];
            io::Read::read_exact(&mut far, &mut got).unwrap();
            assert_eq!(got, data);
        }

        /// A device that takes little by little, however long that takes all in all.
        #[test]
        fn a_message_that_was_begun_goes_out_whole() {
            use hid_util::HidIo;
            let (port, mut far) = pair();
            serialport::SerialPort::set_timeout(&mut far, Duration::from_millis(200)).unwrap();
            // (Its other end can't read a pseudo terminal empty that nobody has open.)
            let _open = port.0.try_clone().unwrap();
            let mut b = Bytes { port, rest: VecDeque::new() };
            let long: Vec<u8> = (0..60_000u32).map(|i| (i % 251) as u8).collect();
            let short = Duration::from_millis(30);
            // Nobody reads yet: the time is over, and with so much waiting the next message
            // doesn't go out at all.
            assert!(matches!(b.write_within(&long, short), Err(DeviceError::Timeout)));
            assert!(matches!(b.write_within(&[1, 2, 3], short), Err(DeviceError::Timeout)));
            let reader = std::thread::spawn(move || {
                let (mut got, mut buf) = (Vec::new(), [0; 512]);
                while let Ok(n) = io::Read::read(&mut far, &mut buf) {
                    got.extend_from_slice(&buf[..n]);
                    std::thread::sleep(Duration::from_millis(3));
                }
                got
            });
            // It moves all the while, and still the call ends in time.
            let begun = Instant::now();
            assert!(matches!(b.write_within(&[4, 5, 6], short), Err(DeviceError::Timeout)));
            assert!(begun.elapsed() < Duration::from_millis(200), "{:?}", begun.elapsed());
            b.write_within(&[7, 8, 9], Duration::from_secs(5)).unwrap();
            // Closing the port waits for the last ones too; a short one waits behind another.
            let last = &long[..6000];
            assert!(matches!(b.write_within(last, Duration::ZERO), Err(DeviceError::Timeout)));
            assert!(matches!(b.write_within(&[1, 2, 3], Duration::ZERO), Err(DeviceError::Timeout)));
            drop(b);
            let got = reader.join().unwrap();
            assert!(got == [&long[..], &[7, 8, 9], last, &[1, 2, 3]].concat(), "{} bytes", got.len());
        }

        #[test]
        fn cdc_ports_are_found_in_sysfs_with_their_interface() {
            let root =
                std::env::temp_dir().join(format!("candela-serial-sysfs-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            let class = root.join("class/tty");
            std::fs::create_dir_all(&class).unwrap();
            for (tty, at, vid, serial) in [
                ("ttyACM1", "1-2", "346e", Some("AB12")),
                ("ttyACM0", "1-3", "3402", None),
                ("ttyS0", "1-4", "3402", None),
            ] {
                let dev = root.join("devices/usb1").join(at);
                let interface = dev.join(format!("{at}:1.0"));
                let leaf = interface.join("tty").join(tty);
                std::fs::create_dir_all(&leaf).unwrap();
                std::fs::write(dev.join("idVendor"), format!("{vid}\n")).unwrap();
                std::fs::write(dev.join("idProduct"), "0004\n").unwrap();
                std::fs::write(interface.join("bInterfaceNumber"), "00\n").unwrap();
                if let Some(s) = serial {
                    std::fs::write(dev.join("serial"), format!("{s}\n")).unwrap();
                }
                std::os::unix::fs::symlink(&leaf, class.join(tty)).unwrap();
            }
            let ports = scan_sysfs(&class, std::path::Path::new("/dev"));
            let _ = std::fs::remove_dir_all(&root);
            let want = |path: &str, vid, serial: Option<&str>| UsbPort {
                path: path.into(),
                vid,
                pid: 4,
                serial: serial.map(String::from),
                interface: Some(0),
            };
            assert_eq!(
                ports,
                [
                    want("/dev/ttyACM0", 0x3402, None),
                    want("/dev/ttyACM1", 0x346E, Some("AB12"))
                ]
            );
        }

        /// A USB-to-serial bridge (the AXi power supplies' cp210x): the port is a
        /// device of its own between the interface and the tty.
        #[test]
        fn usb_serial_bridges_are_found_in_sysfs_too() {
            let root = std::env::temp_dir()
                .join(format!("candela-serial-sysfs-usb-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            let class = root.join("class/tty");
            std::fs::create_dir_all(&class).unwrap();
            for (tty, at, vid, pid, serial) in [
                ("ttyUSB1", "1-6", "1b1c", "1c02", None),
                ("ttyACM0", "1-3", "3402", "0901", None),
                ("ttyUSB0", "1-5", "1b1c", "1c00", Some("0001")),
            ] {
                let dev = root.join("devices/usb1").join(at);
                let interface = dev.join(format!("{at}:1.0"));
                let leaf = match tty.strip_prefix("ttyUSB") {
                    Some(_) => interface.join(tty).join("tty").join(tty),
                    None => interface.join("tty").join(tty),
                };
                std::fs::create_dir_all(&leaf).unwrap();
                std::fs::write(dev.join("idVendor"), format!("{vid}\n")).unwrap();
                std::fs::write(dev.join("idProduct"), format!("{pid}\n")).unwrap();
                std::fs::write(interface.join("bInterfaceNumber"), "00\n").unwrap();
                if let Some(s) = serial {
                    std::fs::write(dev.join("serial"), format!("{s}\n")).unwrap();
                }
                std::os::unix::fs::symlink(&leaf, class.join(tty)).unwrap();
            }
            // Not USB: no device with ids above them.
            for tty in ["ttyUSB9", "ttyS0"] {
                let leaf = root.join("devices/platform/serial8250/tty").join(tty);
                std::fs::create_dir_all(&leaf).unwrap();
                std::os::unix::fs::symlink(&leaf, class.join(tty)).unwrap();
            }
            let ports = scan_sysfs(&class, std::path::Path::new("/dev"));
            let _ = std::fs::remove_dir_all(&root);
            let want = |path: &str, vid, pid, serial: Option<&str>| UsbPort {
                path: path.into(),
                vid,
                pid,
                serial: serial.map(String::from),
                interface: Some(0),
            };
            assert_eq!(
                ports,
                [
                    want("/dev/ttyACM0", 0x3402, 0x0901, None),
                    want("/dev/ttyUSB0", 0x1B1C, 0x1C00, Some("0001")),
                    want("/dev/ttyUSB1", 0x1B1C, 0x1C02, None),
                ]
            );
            let drivers: Vec<_> = ports.iter().filter_map(|p| known(p).map(|(d, ..)| d.id)).collect();
            assert_eq!(drivers, ["hyte_nexus"]);
        }
    }
}

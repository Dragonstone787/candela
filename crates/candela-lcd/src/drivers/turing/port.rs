//! The screens' serial ports: listed with their USB ids and serial numbers
//! (Linux: `/sys/class/tty`, no libudev needed; Windows: the COM ports
//! `serialport` lists), and opened only once the ids and serial number say which
//! screen it is. Nothing is ever written to a port that wasn't recognised.

use super::protocol::BAUD;
use candela_core::{DeviceError, DeviceResult};
use std::io;
use std::time::{Duration, Instant};

/// A write in which nothing moves for this long has failed.
const WRITE_STALL: Duration = Duration::from_millis(500);
/// Bytes handed to the system at once.
const PIECE: usize = 4096;

/// One USB serial port.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PortInfo {
    /// `/dev/ttyACM0` or `COM5`.
    pub path: String,
    pub vid: u16,
    pub pid: u16,
    /// The USB serial number, when the system reports one.
    pub serial: Option<String>,
}

/// Bytes to and from a screen; replaced by a recording in tests.
pub trait SerialIo: Send {
    fn write_all(&mut self, data: &[u8]) -> DeviceResult<()>;
    /// Reads what arrived within `timeout`; 0 when nothing did.
    fn read(&mut self, buf: &mut [u8], timeout: Duration) -> DeviceResult<usize>;
    /// Drops what arrived and wasn't read.
    fn clear_input(&mut self) -> DeviceResult<()> {
        Ok(())
    }
}

fn to_device(e: serialport::Error) -> DeviceError {
    match e.kind() {
        serialport::ErrorKind::NoDevice => DeviceError::Disconnected,
        _ => DeviceError::Io(e.description),
    }
}

fn io_error(e: io::Error) -> DeviceError {
    match e.kind() {
        io::ErrorKind::TimedOut => DeviceError::Timeout,
        io::ErrorKind::BrokenPipe | io::ErrorKind::NotFound | io::ErrorKind::NotConnected => DeviceError::Disconnected,
        _ => DeviceError::Io(e.to_string()),
    }
}

struct Port(Box<dyn serialport::SerialPort>);

impl Port {
    /// Writes `data` piece by piece and waits until the system has sent it, as long as
    /// it moves on. Not with `flush`, which waits for a hung screen without a limit.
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
                match io::Write::write(&mut self.0, &data[..data.len().min(PIECE)]) {
                    Ok(n) if n > 0 => {
                        data = &data[n..];
                        moved = Instant::now();
                        continue;
                    }
                    Ok(_) => {}
                    Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => {}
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

impl SerialIo for Port {
    fn write_all(&mut self, data: &[u8]) -> DeviceResult<()> {
        // `read` leaves its own, often much shorter, timeout on the port.
        self.0.set_timeout(WRITE_STALL).map_err(to_device)?;
        let r = self.write_out(data);
        if r.is_err() {
            // What is left would hold up closing the port.
            let _ = self.0.clear(serialport::ClearBuffer::Output);
        }
        r
    }

    fn read(&mut self, buf: &mut [u8], timeout: Duration) -> DeviceResult<usize> {
        self.0.set_timeout(timeout.max(Duration::from_millis(1))).map_err(to_device)?;
        match io::Read::read(&mut self.0, buf) {
            Ok(n) => Ok(n),
            Err(e) if matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock) => Ok(0),
            Err(e) => Err(io_error(e)),
        }
    }

    fn clear_input(&mut self) -> DeviceResult<()> {
        self.0.clear(serialport::ClearBuffer::Input).map_err(to_device)
    }
}

/// Opens the port so that a write never waits in the system: `serialport` leaves it
/// blocking, where its timeout covers only the wait for the first free byte.
#[cfg(unix)]
fn open_port(builder: serialport::SerialPortBuilder) -> serialport::Result<Box<dyn serialport::SerialPort>> {
    let port = builder.open_native()?;
    unblock(&port)?;
    Ok(Box::new(port))
}

#[cfg(not(unix))]
fn open_port(builder: serialport::SerialPortBuilder) -> serialport::Result<Box<dyn serialport::SerialPort>> {
    builder.open()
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
    if r == -1 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

/// Opens a recognised screen's port: 115200 8N1, no flow control, DTR and RTS
/// on, as the screens expect.
pub fn open(path: &str) -> DeviceResult<Box<dyn SerialIo>> {
    let builder = serialport::new(path, BAUD).flow_control(serialport::FlowControl::None).timeout(WRITE_STALL);
    let mut port = open_port(builder).map_err(|e| match e.kind() {
        serialport::ErrorKind::Io(io::ErrorKind::PermissionDenied) => DeviceError::Io(format!(
            "no permission to open {path}: add the udev rule from docs/linux-permissions.md, or your user to the 'dialout' group"
        )),
        serialport::ErrorKind::NoDevice => DeviceError::Io(format!("{path} is in use by another program ({})", e.description)),
        _ => DeviceError::Io(format!("cannot open {path}: {}", e.description)),
    })?;
    // Some screens only listen with both lines on; a port without them is fine.
    let _ = port.write_data_terminal_ready(true);
    let _ = port.write_request_to_send(true);
    Ok(Box::new(Port(port)))
}

/// Opens and closes a port without writing anything: what wakes a sleeping
/// revision C screen, which then comes back as another USB device.
pub fn wake(path: &str) -> DeviceResult<()> {
    let port = serialport::new(path, BAUD).timeout(Duration::from_millis(200)).open().map_err(to_device)?;
    drop(port);
    Ok(())
}

/// The USB serial ports of this PC.
pub fn list() -> Vec<PortInfo> {
    #[cfg(target_os = "linux")]
    {
        scan_sysfs(std::path::Path::new("/sys/class/tty"), std::path::Path::new("/dev"))
    }
    #[cfg(not(target_os = "linux"))]
    {
        let Ok(ports) = serialport::available_ports() else {
            return Vec::new();
        };
        ports
            .into_iter()
            .filter_map(|p| match p.port_type {
                serialport::SerialPortType::UsbPort(usb) => Some(PortInfo {
                    path: p.port_name,
                    vid: usb.vid,
                    pid: usb.pid,
                    serial: usb.serial_number,
                }),
                _ => None,
            })
            .collect()
    }
}

/// The USB serial ports (`ttyACM*`, `ttyUSB*`) under `tty_class`
/// (`/sys/class/tty`), as paths under `dev_dir` (`/dev`), in name order.
#[cfg(target_os = "linux")]
pub fn scan_sysfs(tty_class: &std::path::Path, dev_dir: &std::path::Path) -> Vec<PortInfo> {
    let read = |p: std::path::PathBuf| std::fs::read_to_string(p).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let Ok(entries) = std::fs::read_dir(tty_class) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !(name.starts_with("ttyACM") || name.starts_with("ttyUSB")) {
            continue;
        }
        let Ok(real) = std::fs::canonicalize(entry.path()) else {
            continue;
        };
        // The USB device is the nearest ancestor with idVendor and idProduct.
        let Some(usb) = real.ancestors().find(|p| p.join("idVendor").exists()) else {
            continue;
        };
        let id = |file: &str| read(usb.join(file)).and_then(|v| u16::from_str_radix(&v, 16).ok());
        let (Some(vid), Some(pid)) = (id("idVendor"), id("idProduct")) else {
            continue;
        };
        found.push(PortInfo {
            path: dev_dir.join(&name).to_string_lossy().into_owned(),
            vid,
            pid,
            serial: read(usb.join("serial")),
        });
    }
    found.sort_by(|a, b| a.path.cmp(&b.path));
    found
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    /// A port on one end of a pseudo terminal, and its other end.
    fn pair() -> (Port, serialport::TTYPort) {
        let (far, near) = serialport::TTYPort::pair().unwrap();
        unblock(&near).unwrap();
        (Port(Box::new(near)), far)
    }

    #[test]
    fn a_write_to_a_screen_that_takes_nothing_ends_after_half_a_second() {
        let (mut port, _far) = pair();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let t = Instant::now();
            let r = port.write_all(&vec![0x55; 1 << 20]);
            tx.send((r, t.elapsed())).unwrap();
        });
        let (r, took) = rx.recv_timeout(Duration::from_secs(30)).expect("the write came back");
        assert!(matches!(r, Err(DeviceError::Timeout)), "{r:?}");
        assert!(took >= WRITE_STALL, "{took:?}");
    }

    #[test]
    fn a_write_keeps_its_own_time_limit_after_a_short_read() {
        let (mut port, mut far) = pair();
        assert_eq!(port.read(&mut [0; 8], Duration::from_millis(1)).unwrap(), 0);
        // The screen pauses for longer than that read waited, then takes it all.
        let data: Vec<u8> = (0..200_000u32).map(|i| i as u8).collect();
        let want = data.clone();
        let screen = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            let mut got = vec![0; want.len()];
            io::Read::read_exact(&mut far, &mut got).unwrap();
            assert!(got == want, "every byte once, in order");
        });
        port.write_all(&data).unwrap();
        screen.join().unwrap();
    }

    #[test]
    fn usb_serial_ports_are_found_in_sysfs() {
        let root = std::env::temp_dir().join(format!("candela-turing-sysfs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let usb = root.join("sys/devices/pci0000:00/usb1");
        let class = root.join("sys/class/tty");
        std::fs::create_dir_all(&class).unwrap();
        for (tty, port, vid, pid, serial) in [
            ("ttyACM1", "1-2", "1a86", "5722", Some("USB35INCHIPSV2")),
            ("ttyUSB0", "1-3", "1a86", "ca50", None),
            ("ttyS0", "1-4", "1a86", "5722", Some("NOT-USB-SERIAL")),
        ] {
            let dev = usb.join(port);
            std::fs::create_dir_all(dev.join(format!("{port}:1.0/tty/{tty}"))).unwrap();
            std::fs::write(dev.join("idVendor"), format!("{vid}\n")).unwrap();
            std::fs::write(dev.join("idProduct"), format!("{pid}\n")).unwrap();
            if let Some(s) = serial {
                std::fs::write(dev.join("serial"), format!("{s}\n")).unwrap();
            }
            std::os::unix::fs::symlink(dev.join(format!("{port}:1.0/tty/{tty}")), class.join(tty)).unwrap();
        }
        let ports = scan_sysfs(&class, std::path::Path::new("/dev"));
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(
            ports,
            [
                PortInfo { path: "/dev/ttyACM1".into(), vid: 0x1a86, pid: 0x5722, serial: Some("USB35INCHIPSV2".into()) },
                PortInfo { path: "/dev/ttyUSB0".into(), vid: 0x1a86, pid: 0xca50, serial: None },
            ]
        );
    }
}

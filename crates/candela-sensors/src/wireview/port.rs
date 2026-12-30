//! Finding and opening the WireView's serial port.
//!
//! - Linux: `/sys/class/tty/ttyACM*` whose USB device has the WireView's ids
//!   (no libudev needed). The port is kept open between polls, exclusively.
//! - Windows: the COM ports that `serialport` enumerates with those ids. The
//!   port is opened for each poll while holding the `Global\Access_USB_Sensors`
//!   mutex, the lock HWiNFO and Thermal Grizzly's own software take around
//!   their USB sensor accesses, so the programs can take turns. Windows opens a
//!   COM port with DTR and RTS off, where Linux's tty layer raises them at every
//!   open; the port gets the lines a Linux port has between polls
//!   ([`like_linux`]): DTR on, RTS off until the welcome handshake raises it.

use super::link::Wire;
use super::protocol::BAUD;
#[cfg(any(windows, target_os = "linux"))]
use super::protocol::{USB_PID, USB_VID};
use std::io;
use std::time::Duration;

/// A serial port that may be a WireView.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Candidate {
    /// `/dev/ttyACM0` or `COM5`.
    pub path: String,
    /// USB serial number, if the system reports it.
    pub usb_serial: Option<String>,
}

/// Why a port could not be opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum OpenError {
    /// Another program has the port open.
    Busy(String),
    /// No permission to open it.
    Denied(String),
    /// The port does not exist (any more).
    Gone(String),
    Other(String),
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OpenError::Busy(m)
            | OpenError::Denied(m)
            | OpenError::Gone(m)
            | OpenError::Other(m) => f.write_str(m),
        }
    }
}

/// Finds and opens WireView ports; replaced by a simulation in tests.
pub(crate) trait Backend: Send {
    /// Ports with the WireView's USB ids.
    fn candidates(&mut self) -> Vec<Candidate>;
    /// Opens a port for one exchange (or, if [`Backend::keep_open`], for good).
    fn open(&mut self, path: &str) -> Result<Box<dyn Wire>, OpenError>;
    /// Whether the port stays open between polls.
    fn keep_open(&self) -> bool;
    /// Whether another program already turns the WireView into sensor readings
    /// that this crate reads elsewhere (wireviewd and its hwmon driver).
    fn served_elsewhere(&mut self) -> bool {
        false
    }
}

/// A real serial port.
struct SerialWire {
    port: Box<dyn serialport::SerialPort>,
    /// Held while the port is open on Windows; released after the port closes
    /// (fields drop in declaration order).
    #[cfg(windows)]
    _lock: Option<crate::win::OwnedGuard>,
}

fn to_io(e: serialport::Error) -> io::Error {
    match e.kind() {
        serialport::ErrorKind::Io(kind) => io::Error::new(kind, e.description),
        _ => io::Error::other(e.description),
    }
}

impl Wire for SerialWire {
    fn write(&mut self, data: &[u8]) -> io::Result<()> {
        io::Write::write_all(&mut self.port, data)?;
        io::Write::flush(&mut self.port)
    }

    fn read(&mut self, buf: &mut [u8], timeout: Duration) -> io::Result<usize> {
        self.port
            .set_timeout(timeout.max(Duration::from_millis(1)))
            .map_err(to_io)?;
        match io::Read::read(&mut self.port, buf) {
            Ok(n) => Ok(n),
            Err(e) if e.kind() == io::ErrorKind::TimedOut => Ok(0),
            Err(e) => Err(e),
        }
    }

    fn clear_input(&mut self) -> io::Result<()> {
        self.port
            .clear(serialport::ClearBuffer::Input)
            .map_err(to_io)
    }

    fn set_rts(&mut self, on: bool) -> io::Result<()> {
        self.port.write_request_to_send(on).map_err(to_io)
    }
}

/// A port's control lines (a fake in tests).
pub(crate) trait Lines {
    fn set_dtr(&mut self, on: bool) -> io::Result<()>;
    fn set_rts(&mut self, on: bool) -> io::Result<()>;
}

impl Lines for Box<dyn serialport::SerialPort> {
    fn set_dtr(&mut self, on: bool) -> io::Result<()> {
        self.write_data_terminal_ready(on).map_err(to_io)
    }
    fn set_rts(&mut self, on: bool) -> io::Result<()> {
        self.write_request_to_send(on).map_err(to_io)
    }
}

/// Gives a port just opened the control lines a Linux port has between polls:
/// DTR on (Linux raises it, and RTS, at every open; a CDC device takes DTR as
/// the sign that a program has the port open), RTS off (the welcome handshake
/// lowers it again after raising it, [`super::link::read_welcome`]). Windows
/// opens a COM port with both off, so a WireView there would not see the host
/// as there. RTS is never raised here: on Windows the port is opened for every
/// poll, and an RTS edge each time could bring a welcome string in the middle
/// of an answer.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn like_linux(port: &mut dyn Lines) -> io::Result<()> {
    port.set_dtr(true)?;
    port.set_rts(false)
}

/// Describes a failed open with a hint at what to do about it.
fn open_error(path: &str, e: &serialport::Error, still_listed: bool) -> OpenError {
    use serialport::ErrorKind as K;
    let detail = &e.description;
    if cfg!(windows) {
        return match e.kind() {
            // ERROR_ACCESS_DENIED on an existing COM port means it is open elsewhere.
            K::NoDevice if still_listed => OpenError::Busy(format!(
                "{path} is in use by another program, most likely Thermal Grizzly's WireView software: \
                 close it, or let it export to HWiNFO and use Candela's HWiNFO source instead ({detail})"
            )),
            K::NoDevice | K::Io(io::ErrorKind::NotFound) => {
                OpenError::Gone(format!("{path} disappeared ({detail})"))
            }
            _ => OpenError::Other(format!("cannot open {path}: {detail}")),
        };
    }
    match e.kind() {
        K::NoDevice => OpenError::Busy(format!(
            "{path} is in use by another program (wireviewd, the WireView app or a serial terminal) ({detail})"
        )),
        K::Io(io::ErrorKind::PermissionDenied) => OpenError::Denied(format!(
            "no permission to open {path}: add your user to the 'dialout' group ('uucp' on Arch) and log in again, \
             or install a udev rule for USB id 0483:5740"
        )),
        K::Io(io::ErrorKind::NotFound) => OpenError::Gone(format!("{path} disappeared")),
        _ => OpenError::Other(format!("cannot open {path}: {detail}")),
    }
}

/// The operating system's serial ports.
pub(crate) struct SystemBackend {
    #[cfg(windows)]
    lock: Option<std::sync::Arc<crate::win::NamedMutex>>,
}

impl SystemBackend {
    pub(crate) fn new() -> Self {
        Self {
            #[cfg(windows)]
            lock: None,
        }
    }
}

impl Backend for SystemBackend {
    fn candidates(&mut self) -> Vec<Candidate> {
        #[cfg(target_os = "linux")]
        {
            scan_sysfs(
                std::path::Path::new("/sys/class/tty"),
                std::path::Path::new("/dev"),
            )
        }
        #[cfg(windows)]
        {
            windows_candidates()
        }
        #[cfg(not(any(target_os = "linux", windows)))]
        {
            Vec::new()
        }
    }

    fn open(&mut self, path: &str) -> Result<Box<dyn Wire>, OpenError> {
        #[cfg(windows)]
        let lock = {
            const LOCK_NAME: &str = "Global\\Access_USB_Sensors";
            if self.lock.is_none() {
                match crate::win::NamedMutex::create(LOCK_NAME) {
                    Ok(m) => self.lock = Some(std::sync::Arc::new(m)),
                    Err(e) => tracing::debug!("cannot use the {LOCK_NAME} lock: {e}"),
                }
            }
            match &self.lock {
                Some(m) => match crate::win::NamedMutex::lock_owned(m, Duration::from_secs(1)) {
                    Ok(Some(guard)) => Some(guard),
                    Ok(None) => {
                        return Err(OpenError::Busy(format!(
                            "{path}: another sensor program kept the USB sensor lock for over a second"
                        )));
                    }
                    Err(e) => {
                        tracing::debug!("waiting for the {LOCK_NAME} lock failed: {e}");
                        None
                    }
                },
                None => None,
            }
        };
        #[cfg_attr(not(windows), allow(unused_mut))]
        let mut port = serialport::new(path, BAUD)
            .timeout(Duration::from_millis(100))
            .open()
            .map_err(|e| {
                let still_listed = cfg!(windows)
                    && serialport::available_ports()
                        .map(|ports| ports.iter().any(|p| p.port_name.eq_ignore_ascii_case(path)))
                        .unwrap_or(true);
                open_error(path, &e, still_listed)
            })?;
        // Linux raised DTR and RTS as it opened the port; Windows raised neither.
        #[cfg(windows)]
        like_linux(&mut port).map_err(|e| OpenError::Other(format!("cannot set the control lines of {path}: {e}")))?;
        Ok(Box::new(SerialWire {
            port,
            #[cfg(windows)]
            _lock: lock,
        }))
    }

    fn keep_open(&self) -> bool {
        // Windows ports are exclusive: close them between polls so the vendor
        // software and HWiNFO can read the device too.
        !cfg!(windows)
    }

    fn served_elsewhere(&mut self) -> bool {
        #[cfg(target_os = "linux")]
        {
            wireviewd_running(std::path::Path::new("/sys/class/hwmon"))
        }
        #[cfg(not(target_os = "linux"))]
        {
            false
        }
    }
}

#[cfg(windows)]
fn windows_candidates() -> Vec<Candidate> {
    let Ok(ports) = serialport::available_ports() else {
        return Vec::new();
    };
    ports
        .into_iter()
        .filter_map(|p| match p.port_type {
            serialport::SerialPortType::UsbPort(usb)
                if usb.vid == USB_VID && usb.pid == USB_PID =>
            {
                Some(Candidate {
                    path: p.port_name,
                    usb_serial: usb.serial_number,
                })
            }
            _ => None,
        })
        .collect()
}

/// The CDC ACM ports under `tty_class` (`/sys/class/tty`) whose USB device has
/// the WireView's ids, as paths under `dev_dir` (`/dev`), in port order.
#[cfg(target_os = "linux")]
pub(crate) fn scan_sysfs(tty_class: &std::path::Path, dev_dir: &std::path::Path) -> Vec<Candidate> {
    use crate::util::read_trimmed;
    let Ok(entries) = std::fs::read_dir(tty_class) else {
        return Vec::new();
    };
    let mut found: Vec<(u32, Candidate)> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(number) = name
            .strip_prefix("ttyACM")
            .and_then(|n| n.parse::<u32>().ok())
        else {
            continue;
        };
        let Ok(real) = std::fs::canonicalize(entry.path()) else {
            continue;
        };
        // The USB device is the nearest ancestor with idVendor/idProduct.
        let Some(usb) = real.ancestors().find(|p| p.join("idVendor").exists()) else {
            continue;
        };
        let id = |file: &str| {
            read_trimmed(&usb.join(file)).and_then(|v| u16::from_str_radix(&v, 16).ok())
        };
        if id("idVendor") == Some(USB_VID) && id("idProduct") == Some(USB_PID) {
            found.push((
                number,
                Candidate {
                    path: dev_dir.join(&name).to_string_lossy().into_owned(),
                    usb_serial: read_trimmed(&usb.join("serial")),
                },
            ));
        }
    }
    found.sort_by_key(|(n, _)| *n);
    found.into_iter().map(|(_, c)| c).collect()
}

/// wireviewd feeds every WireView into a `wireview` hwmon chip, which the
/// hwmon source reads; the daemon also holds the port exclusively.
#[cfg(target_os = "linux")]
pub(crate) fn wireviewd_running(hwmon_class: &std::path::Path) -> bool {
    let Ok(entries) = std::fs::read_dir(hwmon_class) else {
        return false;
    };
    entries.flatten().any(|e| {
        crate::util::read_trimmed(&e.path().join("name")).is_some_and(|n| {
            n.strip_prefix("wireview")
                .is_some_and(|rest| rest.chars().all(|c| c.is_ascii_digit()))
        })
    })
}

#[cfg(test)]
mod line_tests {
    use super::*;

    /// The lines as set, in order.
    #[derive(Default)]
    struct FakeLines(Vec<(&'static str, bool)>);

    impl Lines for FakeLines {
        fn set_dtr(&mut self, on: bool) -> io::Result<()> {
            self.0.push(("DTR", on));
            Ok(())
        }
        fn set_rts(&mut self, on: bool) -> io::Result<()> {
            self.0.push(("RTS", on));
            Ok(())
        }
    }

    /// A port opened on Windows gets the lines of a Linux port between polls:
    /// DTR on, RTS off (never raised outside the welcome handshake).
    #[test]
    fn a_port_gets_the_lines_linux_gives_it() {
        let mut lines = FakeLines::default();
        like_linux(&mut lines).unwrap();
        assert_eq!(lines.0, [("DTR", true), ("RTS", false)]);
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::testutil::TempTree;

    #[test]
    fn finds_wireview_ports_in_sysfs() {
        let t = TempTree::new("tty");
        let usb = "sys/devices/pci0000:00/0000:00:14.0/usb1";
        // ttyACM0: some other CDC device; ttyACM3 and ttyACM1: WireViews.
        for (tty, port, vid, pid, serial) in [
            ("ttyACM0", "1-2", "2341", "0043", "ARDUINO1"),
            ("ttyACM3", "1-4", "0483", "5740", "1A2B3C4D5E6F"),
            ("ttyACM1", "1-5", "0483", "5740", "20A1B2C3D4E5"),
        ] {
            t.file(&format!("{usb}/{port}/idVendor"), &format!("{vid}\n"));
            t.file(&format!("{usb}/{port}/idProduct"), &format!("{pid}\n"));
            t.file(&format!("{usb}/{port}/serial"), &format!("{serial}\n"));
            let dir = format!("{usb}/{port}/{port}:1.0/tty/{tty}");
            t.dir(&dir);
            t.link(&format!("sys/class/tty/{tty}"), &dir);
        }
        t.dir("sys/devices/virtual/tty/ttyS0");
        t.link("sys/class/tty/ttyS0", "sys/devices/virtual/tty/ttyS0");
        let found = scan_sysfs(&t.path("sys/class/tty"), std::path::Path::new("/dev"));
        assert_eq!(
            found,
            [
                Candidate {
                    path: "/dev/ttyACM1".into(),
                    usb_serial: Some("20A1B2C3D4E5".into())
                },
                Candidate {
                    path: "/dev/ttyACM3".into(),
                    usb_serial: Some("1A2B3C4D5E6F".into())
                },
            ]
        );
        assert!(scan_sysfs(&t.path("nope"), std::path::Path::new("/dev")).is_empty());
    }

    #[test]
    fn detects_wireviewd() {
        let t = TempTree::new("wvd");
        t.file("hwmon/hwmon0/name", "k10temp\n");
        assert!(!wireviewd_running(&t.path("hwmon")));
        t.file("hwmon/hwmon3/name", "wireview1\n");
        assert!(wireviewd_running(&t.path("hwmon")));
    }

    #[test]
    fn explains_open_errors() {
        let busy =
            serialport::Error::new(serialport::ErrorKind::NoDevice, "Device or resource busy");
        assert!(
            matches!(open_error("/dev/ttyACM0", &busy, true), OpenError::Busy(m) if m.contains("in use"))
        );
        let denied = serialport::Error::new(
            serialport::ErrorKind::Io(io::ErrorKind::PermissionDenied),
            "Permission denied",
        );
        assert!(
            matches!(open_error("/dev/ttyACM0", &denied, true), OpenError::Denied(m) if m.contains("dialout"))
        );
    }
}

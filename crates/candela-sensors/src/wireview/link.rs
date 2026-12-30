//! Talking to a WireView over a byte stream: the welcome handshake, commands
//! with fixed-size answers and sensor frames. Everything works on a [`Wire`],
//! so the tests run against a simulated device.

use super::protocol::{
    CMD_READ_SENSOR_VALUES, CMD_READ_UID, CMD_READ_VENDOR_DATA, FRAME_LEN, Frame, FrameError,
    Model, UID_LEN, VENDOR_DATA_LEN, WELCOME_MAX, decode_frame, identify, is_thermal_grizzly,
    is_welcome, usb_serial_from_uid,
};
use std::io;
use std::time::{Duration, Instant};

/// Longest wait for the answer to a command.
const COMMAND_TIMEOUT: Duration = Duration::from_millis(1000);
/// Longest wait for the welcome string after raising RTS.
/// (Thermal Grizzly's own library allows 1 s; a busy USB bus can take a while.)
const WELCOME_TIMEOUT: Duration = Duration::from_millis(1500);

/// The serial port operations the protocol needs.
pub(crate) trait Wire: Send {
    /// Writes all of `data`.
    fn write(&mut self, data: &[u8]) -> io::Result<()>;
    /// Reads what has arrived, waiting at most `timeout`; `Ok(0)` on timeout.
    fn read(&mut self, buf: &mut [u8], timeout: Duration) -> io::Result<usize>;
    /// Drops received bytes that were not read yet.
    fn clear_input(&mut self) -> io::Result<()>;
    /// Sets the RTS line.
    fn set_rts(&mut self, on: bool) -> io::Result<()>;
}

/// Reads exactly `buf.len()` bytes within `timeout`.
fn read_exact(w: &mut dyn Wire, buf: &mut [u8], timeout: Duration) -> io::Result<()> {
    let deadline = Instant::now() + timeout;
    let mut got = 0;
    while got < buf.len() {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!("no answer (got {got} of {} bytes)", buf.len()),
            ));
        }
        match w.read(&mut buf[got..], left)? {
            0 => std::thread::sleep(Duration::from_millis(2)),
            n => got += n,
        }
    }
    Ok(())
}

/// Sends a one-byte command and reads its fixed-size answer.
pub(crate) fn command(w: &mut dyn Wire, cmd: u8, answer: &mut [u8]) -> io::Result<()> {
    w.clear_input()?;
    w.write(&[cmd])?;
    read_exact(w, answer, COMMAND_TIMEOUT)
}

/// Raises RTS and collects the welcome string up to its terminating NUL (or
/// whatever arrived before the timeout). RTS is lowered again afterwards.
pub(crate) fn read_welcome(w: &mut dyn Wire) -> io::Result<Vec<u8>> {
    // A clean rising edge: opening the port may already have raised RTS.
    w.set_rts(false)?;
    std::thread::sleep(Duration::from_millis(10));
    w.clear_input()?;
    w.set_rts(true)?;
    let deadline = Instant::now() + WELCOME_TIMEOUT;
    let mut text = Vec::with_capacity(WELCOME_MAX);
    let mut chunk = [0u8; WELCOME_MAX];
    let result = loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() || text.len() >= WELCOME_MAX {
            break Ok(());
        }
        match w.read(&mut chunk, left) {
            Ok(0) => std::thread::sleep(Duration::from_millis(2)),
            Ok(n) => {
                if let Some(nul) = chunk[..n].iter().position(|&b| b == 0) {
                    text.extend_from_slice(&chunk[..nul]);
                    break Ok(());
                }
                text.extend_from_slice(&chunk[..n]);
            }
            Err(e) => break Err(e),
        }
    };
    let lowered = w.set_rts(false);
    result?;
    lowered?;
    Ok(text)
}

/// What the handshake found out about a device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DeviceInfo {
    pub model: Model,
    pub firmware: u8,
    /// USB serial number, derived from the chip id.
    pub serial: String,
}

/// Why a port is not (or not yet) a working WireView.
#[derive(Debug)]
pub(crate) enum ProbeError {
    /// Something other than a WireView's welcome string (or, without one, its
    /// vendor data): another device uses the same USB ids.
    NotWireView,
    /// No welcome string and no answer to the vendor-data command either (the
    /// device busy, or another program using the port just then): worth trying
    /// again later.
    Silent,
    /// A WireView model this code cannot read.
    Unsupported(String),
    Io(io::Error),
}

/// Identifies the device on `w`.
///
/// A welcome string confirms a WireView before any command is sent. A WireView
/// that greeted once since it powered up may not greet again when its port is
/// opened later (wireviewd documents this; Candela opens the port for every read
/// on Windows, and other programs may have greeted it first), so a port that
/// stays silent gets the vendor-data command (one byte) and counts as a WireView
/// only when the answer is a Thermal Grizzly one. A welcome string of another
/// device rules the port out without any command.
pub(crate) fn probe(w: &mut dyn Wire) -> Result<DeviceInfo, ProbeError> {
    let welcome = read_welcome(w).map_err(ProbeError::Io)?;
    let greeted = !welcome.is_empty();
    if greeted && !is_welcome(&welcome) {
        return Err(ProbeError::NotWireView);
    }
    let mut vendor = [0u8; VENDOR_DATA_LEN];
    match command(w, CMD_READ_VENDOR_DATA, &mut vendor) {
        Ok(()) => {}
        // Neither a greeting nor an answer: busy, or not ready yet.
        Err(e) if !greeted && e.kind() == io::ErrorKind::TimedOut => return Err(ProbeError::Silent),
        Err(e) => return Err(ProbeError::Io(e)),
    }
    if !greeted && !is_thermal_grizzly(&vendor) {
        return Err(ProbeError::NotWireView);
    }
    let model = identify(&vendor).map_err(ProbeError::Unsupported)?;
    let mut uid = [0u8; UID_LEN];
    command(w, CMD_READ_UID, &mut uid).map_err(ProbeError::Io)?;
    Ok(DeviceInfo {
        model,
        firmware: vendor[2],
        serial: usb_serial_from_uid(&uid),
    })
}

/// Why reading a frame failed.
#[derive(Debug)]
pub(crate) enum ReadError {
    /// The port failed or the device stopped answering.
    Io(io::Error),
    /// The device answered with garbage twice in a row.
    Corrupt(FrameError),
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ReadError::Io(e) => write!(f, "{e}"),
            ReadError::Corrupt(e) => write!(f, "{e}"),
        }
    }
}

/// Reads one sensor frame. The protocol has no framing, so after a corrupt
/// answer the input is flushed and the command sent once more.
pub(crate) fn read_frame(w: &mut dyn Wire) -> Result<Frame, ReadError> {
    let mut buf = [0u8; FRAME_LEN];
    command(w, CMD_READ_SENSOR_VALUES, &mut buf).map_err(ReadError::Io)?;
    match decode_frame(&buf) {
        Ok(frame) => Ok(frame),
        Err(_) => {
            // Let any rest of a stray answer arrive, then retry.
            std::thread::sleep(Duration::from_millis(20));
            command(w, CMD_READ_SENSOR_VALUES, &mut buf).map_err(ReadError::Io)?;
            decode_frame(&buf).map_err(ReadError::Corrupt)
        }
    }
}

/// A simulated WireView (or another device) for tests.
#[cfg(test)]
pub(crate) mod fake {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};

    /// Shared controls of a simulated device.
    #[derive(Clone, Default)]
    pub(crate) struct Controls {
        /// While set, every operation fails like an unplugged device.
        pub unplugged: Arc<AtomicBool>,
        /// Answers to the next sensor commands; when empty `frame` is sent.
        pub queued: Arc<Mutex<VecDeque<Vec<u8>>>>,
        /// Every command byte received.
        pub received: Arc<Mutex<Vec<u8>>>,
        /// While set, raising RTS brings no welcome string (a device that greeted
        /// once already); commands are still answered.
        pub silent: Arc<AtomicBool>,
        /// While set, the device answers nothing at all (busy).
        pub mute: Arc<AtomicBool>,
    }

    pub(crate) struct FakeDevice {
        pub welcome: Vec<u8>,
        pub vendor: [u8; VENDOR_DATA_LEN],
        pub uid: [u8; UID_LEN],
        pub frame: Vec<u8>,
        pub controls: Controls,
        rx: VecDeque<u8>,
        rts: bool,
    }

    impl FakeDevice {
        pub(crate) fn wireview(frame: Vec<u8>, controls: Controls) -> Self {
            Self {
                welcome: b"Thermal Grizzly WireView Pro II".to_vec(),
                vendor: [0xEF, 5, 4],
                uid: [
                    0x02, 0x00, 0x01, 0x00, 0x04, 0x03, 0x6F, 0x5E, 0x4B, 0x3C, 0x2A, 0x1A,
                ],
                frame,
                controls,
                rx: VecDeque::new(),
                rts: false,
            }
        }

        fn check(&self) -> io::Result<()> {
            if self.controls.unplugged.load(Ordering::SeqCst) {
                Err(io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "device unplugged",
                ))
            } else {
                Ok(())
            }
        }
    }

    impl Wire for FakeDevice {
        fn write(&mut self, data: &[u8]) -> io::Result<()> {
            self.check()?;
            for &cmd in data {
                self.controls.received.lock().unwrap().push(cmd);
                if self.controls.mute.load(Ordering::SeqCst) {
                    continue;
                }
                match cmd {
                    CMD_READ_VENDOR_DATA if !self.welcome.is_empty() => {
                        self.rx.extend(self.vendor);
                    }
                    CMD_READ_UID if !self.welcome.is_empty() => self.rx.extend(self.uid),
                    CMD_READ_SENSOR_VALUES if !self.welcome.is_empty() => {
                        let next = self.controls.queued.lock().unwrap().pop_front();
                        self.rx.extend(next.unwrap_or_else(|| self.frame.clone()));
                    }
                    _ => {}
                }
            }
            Ok(())
        }

        fn read(&mut self, buf: &mut [u8], _timeout: Duration) -> io::Result<usize> {
            self.check()?;
            let n = buf.len().min(self.rx.len());
            for (slot, byte) in buf.iter_mut().zip(self.rx.drain(..n)) {
                *slot = byte;
            }
            Ok(n)
        }

        fn clear_input(&mut self) -> io::Result<()> {
            self.check()?;
            self.rx.clear();
            Ok(())
        }

        fn set_rts(&mut self, on: bool) -> io::Result<()> {
            self.check()?;
            let quiet = self.controls.silent.load(Ordering::SeqCst) || self.controls.mute.load(Ordering::SeqCst);
            if on && !self.rts && !self.welcome.is_empty() && !quiet {
                self.rx
                    .extend(self.welcome.iter().copied().chain(std::iter::once(0)));
            }
            self.rts = on;
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::{Controls, FakeDevice};
    use super::*;
    use crate::wireview::protocol::{encode_frame, tests::loaded_frame};

    fn device() -> (FakeDevice, Controls) {
        let controls = Controls::default();
        let dev = FakeDevice::wireview(encode_frame(&loaded_frame()).to_vec(), controls.clone());
        (dev, controls)
    }

    #[test]
    fn probes_a_wireview() {
        let (mut dev, controls) = device();
        let info = probe(&mut dev).unwrap();
        assert_eq!(info.model, Model::ProII);
        assert_eq!(info.firmware, 4);
        assert_eq!(info.serial, "1A2B3C4D5E6F");
        assert_eq!(
            *controls.received.lock().unwrap(),
            [CMD_READ_VENDOR_DATA, CMD_READ_UID]
        );
        assert_eq!(read_frame(&mut dev).unwrap(), loaded_frame());
    }

    #[test]
    fn sends_nothing_to_devices_that_greet_differently() {
        let (mut dev, controls) = device();
        dev.welcome = b"STM32 Virtual ComPort".to_vec(); // a different STM32 gadget
        assert!(matches!(probe(&mut dev), Err(ProbeError::NotWireView)));
        assert!(controls.received.lock().unwrap().is_empty());
    }

    #[test]
    fn a_wireview_that_greeted_before_is_known_by_its_vendor_data() {
        let (mut dev, controls) = device();
        controls.silent.store(true, std::sync::atomic::Ordering::SeqCst);
        let info = probe(&mut dev).unwrap();
        assert_eq!((info.model, info.serial.as_str()), (Model::ProII, "1A2B3C4D5E6F"));
        assert_eq!(*controls.received.lock().unwrap(), [CMD_READ_VENDOR_DATA, CMD_READ_UID]);
    }

    #[test]
    fn a_silent_port_needs_a_thermal_grizzly_answer() {
        // Nothing at all: maybe busy, so tried again later. Only the one command went out.
        let (mut quiet, controls) = device();
        controls.mute.store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(matches!(probe(&mut quiet), Err(ProbeError::Silent)));
        assert_eq!(*controls.received.lock().unwrap(), [CMD_READ_VENDOR_DATA]);
        // Another gadget that doesn't greet but answers three bytes.
        let (mut other, controls) = device();
        controls.silent.store(true, std::sync::atomic::Ordering::SeqCst);
        other.vendor = [0x12, 0x05, 0x01];
        assert!(matches!(probe(&mut other), Err(ProbeError::NotWireView)));
        assert_eq!(*controls.received.lock().unwrap(), [CMD_READ_VENDOR_DATA]);
        // A WireView II that didn't greet is still named.
        let (mut ii, controls) = device();
        controls.silent.store(true, std::sync::atomic::Ordering::SeqCst);
        ii.vendor = [0xEF, 7, 1];
        assert!(matches!(probe(&mut ii), Err(ProbeError::Unsupported(m)) if m.contains("WireView II")));
    }

    #[test]
    fn rejects_the_wireview_ii() {
        let (mut dev, _) = device();
        dev.welcome = b"Thermal Grizzly WireView II".to_vec();
        dev.vendor = [0xEF, 7, 1];
        match probe(&mut dev) {
            Err(ProbeError::Unsupported(msg)) => assert!(msg.contains("WireView II")),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn retries_a_corrupt_frame_once() {
        let (mut dev, controls) = device();
        let mut bad = encode_frame(&loaded_frame()).to_vec();
        bad[11] = 0x7A;
        controls.queued.lock().unwrap().push_back(bad.clone());
        assert_eq!(read_frame(&mut dev).unwrap(), loaded_frame());
        controls.queued.lock().unwrap().extend([bad.clone(), bad]);
        assert!(matches!(
            read_frame(&mut dev),
            Err(ReadError::Corrupt(FrameError::Padding))
        ));
    }

    #[test]
    fn short_answers_time_out() {
        let (mut dev, controls) = device();
        controls.queued.lock().unwrap().push_back(vec![0u8; 40]);
        let started = Instant::now();
        match read_frame(&mut dev) {
            Err(ReadError::Io(e)) => assert_eq!(e.kind(), io::ErrorKind::TimedOut),
            other => panic!("{other:?}"),
        }
        assert!(started.elapsed() >= COMMAND_TIMEOUT);
    }
}

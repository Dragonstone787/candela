//! Candela's own traffic recorder: what Candela's drivers send to and read from a
//! device, at the `HidIo` level, in the capture format.
//!
//! - [`RecordingIo`] wraps any [`HidIo`] and records every write, read and feature
//!   report, passing everything through.
//! - [`DryIo`] is observe-only: writes and feature reports are recorded (as `dry`)
//!   and not sent. Reads still go to the device when one is open, since they
//!   change nothing on it and drivers that wait for replies need them to go on
//!   (handshakes, firmware versions); with [`NoDevice`] reads time out.
//! - A [`Recorder`] collects the packets of any number of devices (each wrapper
//!   holds a clone), takes steps, and makes the capture document.
//!
//! Packets are `"type": "hid"`, with hidapi's buffers: the report id first for
//! writes and feature reports (0 for devices without numbered reports), reads as
//! hidapi returns them. Feature reports and input reports asked for carry the
//! SET_REPORT or GET_REPORT setup packet hidapi's request becomes on the bus (with
//! interface 0, as the wrapper doesn't know the interface). Reads that time out
//! aren't recorded, failed writes are (with their error).
//!
//! ```ignore
//! let rec = Recorder::new(time::session_id(time::now_us()), "Candela 0.1.16");
//! let dev = rec.add_device(recorder::hid_device(0x0cf2, 0xa102, "UNI HUB SL-INF", "Lian Li", 1, 0xFF00, 1));
//! let io = RecordingIo::new(hid_device, rec.clone(), dev); // or DryIo::new(...)
//! // ... the driver uses `io`; meanwhile rec.step("fan 1 → 50 %") ...
//! let capture = rec.finish(); // the same document a USB capture makes
//! ```

use crate::format::{
    self, Capture, CaptureDevice, Collection, Dir, Interface, Kind, Packet, Report, Step,
};
use crate::session::{Limits, Live, assign_steps};
use crate::{time, usb};
use candela_core::{DeviceError, DeviceResult};
use candela_drivers::hid_util::HidIo;
use std::sync::{Arc, Mutex, MutexGuard};

/// Longest a [`NoDevice`] read waits before timing out: drivers that poll in a loop
/// shouldn't spin, tests shouldn't crawl.
pub const NO_DEVICE_WAIT_MS: u64 = 50;

#[derive(Debug)]
struct Rec {
    id: String,
    started_us: i64,
    tool: String,
    note: String,
    devices: Vec<CaptureDevice>,
    steps: Vec<Step>,
    step_open: bool,
    packets: Vec<Packet>,
    bytes: usize,
    limits: Limits,
    over_limit: u64,
    /// After [`Recorder::finish`] nothing more is recorded.
    finished: bool,
}

/// Collects Candela's own traffic. Cheap to clone; every clone records into the
/// same capture.
#[derive(Clone, Debug)]
pub struct Recorder {
    inner: Arc<Mutex<Rec>>,
}

/// A captured device as a HID interface Candela opened (the recorder's devices).
pub fn hid_device(
    vid: u16,
    pid: u16,
    name: &str,
    vendor: &str,
    interface: i32,
    usage_page: u16,
    usage: u16,
) -> CaptureDevice {
    CaptureDevice {
        vid,
        pid,
        name: name.into(),
        vendor: vendor.into(),
        interfaces: vec![Interface {
            number: u8::try_from(interface).unwrap_or(0),
            class: usb::CLASS_HID,
            collections: (usage_page != 0)
                .then_some(Collection {
                    page: usage_page,
                    usage,
                    input_ids: Vec::new(),
                })
                .into_iter()
                .collect(),
            ..Default::default()
        }],
        ..Default::default()
    }
}

impl Recorder {
    /// A recording that starts now.
    pub fn new(id: impl Into<String>, tool: &str) -> Self {
        Self::starting_at(id, tool, time::now_us())
    }

    /// A recording that started at `started_us` (microseconds since the Unix epoch).
    pub fn starting_at(id: impl Into<String>, tool: &str, started_us: i64) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Rec {
                id: id.into(),
                started_us,
                tool: tool.into(),
                note: String::new(),
                devices: Vec::new(),
                steps: Vec::new(),
                step_open: false,
                packets: Vec::new(),
                bytes: 0,
                limits: Limits::default(),
                over_limit: 0,
                finished: false,
            })),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Rec> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Sets the size limits.
    pub fn set_limits(&self, limits: Limits) {
        self.lock().limits = limits;
    }

    pub fn set_note(&self, note: &str) {
        self.lock().note = format::clip(note, format::MAX_NOTE);
    }

    /// Adds a device; returns its index for [`RecordingIo::new`] and [`DryIo::new`].
    /// A device with the same ids and name is the same device: its index again.
    pub fn add_device(&self, device: CaptureDevice) -> u16 {
        let mut r = self.lock();
        if let Some(i) = r
            .devices
            .iter()
            .position(|d| d.vid == device.vid && d.pid == device.pid && d.name == device.name)
        {
            return i as u16;
        }
        r.devices.push(device);
        (r.devices.len() - 1) as u16
    }

    /// Starts a step now (ending the open one).
    pub fn step(&self, label: &str) -> Result<usize, String> {
        self.step_at(label, time::now_us())
    }

    pub fn step_at(&self, label: &str, now_us: i64) -> Result<usize, String> {
        let label = format::clip(label, format::MAX_LABEL);
        if label.is_empty() {
            return Err("a step needs a label".into());
        }
        let mut r = self.lock();
        if r.steps.len() >= format::MAX_STEPS {
            return Err(format!(
                "a recording holds at most {} steps",
                format::MAX_STEPS
            ));
        }
        let at = (now_us - r.started_us).max(0);
        end_step(&mut r, at);
        let start = r.steps.last().map_or(at, |s| at.max(s.end_us));
        r.steps.push(Step {
            label,
            start_us: start,
            end_us: i64::MAX,
        });
        r.step_open = true;
        Ok(r.steps.len() - 1)
    }

    /// Ends the open step now.
    pub fn end_step(&self) {
        let mut r = self.lock();
        let at = (time::now_us() - r.started_us).max(0);
        end_step(&mut r, at);
    }

    /// How the recording is going.
    pub fn live(&self) -> Live {
        let r = self.lock();
        let open = r.steps.last().filter(|_| r.step_open);
        Live {
            id: r.id.clone(),
            elapsed_us: (time::now_us() - r.started_us).max(0),
            packets: r.packets.len(),
            bytes: r.bytes,
            dropped: format::Dropped {
                over_limit: r.over_limit,
                ..Default::default()
            },
            step_packets: open.map_or(0, |s| {
                r.packets
                    .iter()
                    .rev()
                    .take_while(|p| p.t_us >= s.start_us)
                    .count()
            }),
            steps: r.steps.len(),
            step: open.map(|s| s.label.clone()),
            full: r.over_limit > 0,
        }
    }

    /// The capture so far; recording goes on.
    pub fn capture(&self) -> Capture {
        let r = self.lock();
        build(&r, time::now_us())
    }

    /// Ends the recording (later traffic isn't recorded) and returns the capture.
    pub fn finish(&self) -> Capture {
        self.finish_at(time::now_us())
    }

    pub fn finish_at(&self, now_us: i64) -> Capture {
        let mut r = self.lock();
        let at = (now_us - r.started_us).max(0);
        end_step(&mut r, at);
        r.finished = true;
        build(&r, now_us)
    }

    /// Records one report.
    fn record(&self, dev: u16, what: What, data: &[u8], status: Option<String>) {
        let What {
            report,
            dir,
            setup,
            dry,
        } = what;
        let now = time::now_us();
        let mut r = self.lock();
        if r.finished || usize::from(dev) >= r.devices.len() {
            return;
        }
        if r.packets.len() >= r.limits.max_packets || r.bytes + data.len() > r.limits.max_bytes {
            r.over_limit += 1;
            return;
        }
        let t_us = (now - r.started_us).max(0);
        r.bytes += data.len();
        r.packets.push(Packet {
            t_us,
            dev,
            kind: Kind::Hid,
            ep: None,
            dir,
            setup,
            report: Some(report),
            report_id: data.first().copied(),
            data: data.to_vec(),
            step: None,
            status,
            dry,
        });
    }
}

/// What a recorded report is.
#[derive(Clone, Copy)]
struct What {
    report: Report,
    dir: Dir,
    /// The request a feature report or an input report asked for is on the bus.
    setup: Option<[u8; 8]>,
    /// Not sent (observe only).
    dry: bool,
}

impl What {
    fn write(dry: bool) -> Self {
        Self {
            report: Report::Output,
            dir: Dir::Out,
            setup: None,
            dry,
        }
    }

    fn read() -> Self {
        Self {
            report: Report::Input,
            dir: Dir::In,
            setup: None,
            dry: false,
        }
    }

    fn send_feature(data: &[u8], dry: bool) -> Self {
        let setup = report_setup(false, 3, data.first().copied().unwrap_or(0), data.len());
        Self {
            report: Report::Feature,
            dir: Dir::Out,
            setup: Some(setup),
            dry,
        }
    }

    /// A GET_REPORT of `kind` (1 input, 3 feature) into a buffer of `len` bytes.
    fn get(kind: u8, id: u8, len: usize) -> Self {
        let report = if kind == 1 {
            Report::Input
        } else {
            Report::Feature
        };
        Self {
            report,
            dir: Dir::In,
            setup: Some(report_setup(true, kind, id, len)),
            dry: false,
        }
    }
}

/// Ends the open step at `at` (inclusive: a step spans `start_us <= t < end_us`).
fn end_step(r: &mut Rec, at: i64) {
    if r.step_open
        && let Some(s) = r.steps.last_mut()
    {
        s.end_us = at.max(s.start_us) + 1;
        r.step_open = false;
    }
}

fn build(r: &Rec, now_us: i64) -> Capture {
    let mut c = Capture::new(r.id.clone(), r.started_us, format::source::CANDELA);
    c.tool = r.tool.clone();
    c.note = r.note.clone();
    c.duration_us = (now_us - r.started_us).max(0);
    c.devices = r.devices.clone();
    c.steps = r.steps.clone();
    // An open step ends now in a snapshot.
    if r.step_open
        && let Some(s) = c.steps.last_mut()
    {
        s.end_us = c.duration_us.max(s.start_us) + 1;
    }
    c.packets = r.packets.clone();
    c.packets.sort_by_key(|p| p.t_us);
    assign_steps(&mut c.packets, &c.steps);
    c.dropped.over_limit = r.over_limit;
    if r.over_limit > 0 {
        c.notes.push(format!(
            "the recording reached its size limit; {} later reports were only counted",
            r.over_limit
        ));
    }
    c
}

/// The SET_REPORT or GET_REPORT setup packet a feature or input report request is
/// on the bus (`kind` 1 input, 3 feature), for a hidapi buffer of `len` bytes.
fn report_setup(get: bool, kind: u8, id: u8, len: usize) -> [u8; 8] {
    // Without numbered reports (id 0) the id byte isn't sent.
    let wire = if id == 0 { len.saturating_sub(1) } else { len };
    let setup = usb::Setup {
        request_type: if get { 0xA1 } else { 0x21 },
        request: if get {
            usb::HID_GET_REPORT
        } else {
            usb::HID_SET_REPORT
        },
        value: (u16::from(kind) << 8) | u16::from(id),
        index: 0,
        length: u16::try_from(wire).unwrap_or(u16::MAX),
    };
    setup.bytes()
}

fn status_of<T>(r: &DeviceResult<T>) -> Option<String> {
    r.as_ref().err().map(|e| format!("error: {e}"))
}

/// Records every report a [`HidIo`] sends and receives, passing them through.
pub struct RecordingIo<T: ?Sized> {
    recorder: Recorder,
    dev: u16,
    inner: T,
}

impl<T: HidIo> RecordingIo<T> {
    /// Wraps `inner`, recording as device `dev` of `recorder` (see
    /// [`Recorder::add_device`]).
    pub fn new(inner: T, recorder: Recorder, dev: u16) -> Self {
        Self {
            recorder,
            dev,
            inner,
        }
    }

    pub fn into_inner(self) -> T {
        self.inner
    }
}

impl<T: ?Sized> RecordingIo<T> {
    pub fn get_ref(&self) -> &T {
        &self.inner
    }

    pub fn get_mut(&mut self) -> &mut T {
        &mut self.inner
    }

    pub fn recorder(&self) -> &Recorder {
        &self.recorder
    }
}

impl<T: HidIo + ?Sized> HidIo for RecordingIo<T> {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        let r = self.inner.write(data);
        self.recorder
            .record(self.dev, What::write(false), data, status_of(&r));
        r
    }

    fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
        let r = self.inner.read_timeout(buf, timeout_ms);
        if let Ok(n) = r {
            self.recorder
                .record(self.dev, What::read(), &buf[..n.min(buf.len())], None);
        }
        r
    }

    fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        let r = self.inner.send_feature_report(data);
        self.recorder.record(
            self.dev,
            What::send_feature(data, false),
            data,
            status_of(&r),
        );
        r
    }

    fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        let what = What::get(3, buf.first().copied().unwrap_or(0), buf.len());
        let r = self.inner.get_feature_report(buf);
        if let Ok(n) = r {
            self.recorder
                .record(self.dev, what, &buf[..n.min(buf.len())], None);
        }
        r
    }

    fn get_input_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        let what = What::get(1, buf.first().copied().unwrap_or(0), buf.len());
        let r = self.inner.get_input_report(buf);
        if let Ok(n) = r {
            self.recorder
                .record(self.dev, what, &buf[..n.min(buf.len())], None);
        }
        r
    }
}

/// No device: what [`DryIo`] reads from when nothing is open. Reads time out
/// (after at most [`NO_DEVICE_WAIT_MS`]); writes go nowhere.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoDevice;

impl HidIo for NoDevice {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        Ok(data.len())
    }

    fn read_timeout(&mut self, _buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
        let wait = u64::try_from(timeout_ms)
            .unwrap_or(NO_DEVICE_WAIT_MS)
            .min(NO_DEVICE_WAIT_MS);
        std::thread::sleep(std::time::Duration::from_millis(wait));
        Err(DeviceError::Timeout)
    }

    fn send_feature_report(&mut self, _data: &[u8]) -> DeviceResult<()> {
        Ok(())
    }

    fn get_feature_report(&mut self, _buf: &mut [u8]) -> DeviceResult<usize> {
        Err(DeviceError::Timeout)
    }

    fn get_input_report(&mut self, _buf: &mut [u8]) -> DeviceResult<usize> {
        Err(DeviceError::Timeout)
    }
}

/// Observe only: records what a driver would send without sending it. Reads go to
/// `inner` (the open device, or [`NoDevice`]).
pub struct DryIo<T: ?Sized = NoDevice> {
    recorder: Recorder,
    dev: u16,
    inner: T,
}

impl DryIo<NoDevice> {
    /// Observe only, with no device open: reads time out.
    pub fn detached(recorder: Recorder, dev: u16) -> Self {
        Self {
            recorder,
            dev,
            inner: NoDevice,
        }
    }
}

impl<T: HidIo> DryIo<T> {
    /// Observe only on an open device: nothing is written to it; reads pass through.
    pub fn new(inner: T, recorder: Recorder, dev: u16) -> Self {
        Self {
            recorder,
            dev,
            inner,
        }
    }

    pub fn into_inner(self) -> T {
        self.inner
    }
}

impl<T: HidIo + ?Sized> HidIo for DryIo<T> {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        self.recorder
            .record(self.dev, What::write(true), data, None);
        Ok(data.len())
    }

    fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
        let r = self.inner.read_timeout(buf, timeout_ms);
        if let Ok(n) = r {
            self.recorder
                .record(self.dev, What::read(), &buf[..n.min(buf.len())], None);
        }
        r
    }

    fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        self.recorder
            .record(self.dev, What::send_feature(data, true), data, None);
        Ok(())
    }

    fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        let what = What::get(3, buf.first().copied().unwrap_or(0), buf.len());
        let r = self.inner.get_feature_report(buf);
        if let Ok(n) = r {
            self.recorder
                .record(self.dev, what, &buf[..n.min(buf.len())], None);
        }
        r
    }

    fn get_input_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        let what = What::get(1, buf.first().copied().unwrap_or(0), buf.len());
        let r = self.inner.get_input_report(buf);
        if let Ok(n) = r {
            self.recorder
                .record(self.dev, what, &buf[..n.min(buf.len())], None);
        }
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use candela_drivers::hid_util::MockIo;

    fn recorder() -> (Recorder, u16) {
        let rec = Recorder::new("20261210-153012-0002", "Candela test");
        let dev = rec.add_device(hid_device(
            0x0cf2,
            0xa102,
            "UNI HUB SL-INF",
            "Lian Li",
            1,
            0xFF00,
            1,
        ));
        (rec, dev)
    }

    /// A short exchange a driver might have.
    fn session(io: &mut impl HidIo) {
        io.write(&[0x00, 0x01]).unwrap();
        let mut buf = [0u8; 8];
        let n = io.read_timeout(&mut buf, 10).unwrap();
        assert_eq!(&buf[..n], &[0x03, 0x00]);
        assert!(matches!(
            io.read_timeout(&mut buf, 10),
            Err(DeviceError::Timeout)
        ));
        io.send_feature_report(&[0xE0, 0x20, 0x00, 0x32]).unwrap();
        let mut f = [0xE0, 0, 0, 0];
        io.get_feature_report(&mut f).unwrap();
        let mut i = [0x05, 0, 0];
        io.get_input_report(&mut i).unwrap();
    }

    fn mock() -> MockIo {
        let m = MockIo::new();
        m.push_reply([0x03, 0x00]);
        m.push_feature_reply([0xE0, 0x20, 0x00, 0x32]);
        m.push_input_reply([0x05, 0x42]);
        m
    }

    #[test]
    fn everything_is_recorded_and_passed_through() {
        let (rec, dev) = recorder();
        let m = mock();
        let mut io = RecordingIo::new(m.clone(), rec.clone(), dev);
        session(&mut io);
        // The device got everything.
        assert_eq!(m.writes(), [vec![0x00, 0x01]]);
        assert_eq!(m.features(), [vec![0xE0, 0x20, 0x00, 0x32]]);
        assert_eq!(m.input_requests(), 1);
        let c = rec.finish();
        assert_eq!(c.source, format::source::CANDELA);
        let got: Vec<(Report, Dir, Vec<u8>, bool)> = c
            .packets
            .iter()
            .map(|p| (p.report.unwrap(), p.dir, p.data.clone(), p.setup.is_some()))
            .collect();
        assert_eq!(
            got,
            [
                (Report::Output, Dir::Out, vec![0x00, 0x01], false),
                (Report::Input, Dir::In, vec![0x03, 0x00], false),
                (
                    Report::Feature,
                    Dir::Out,
                    vec![0xE0, 0x20, 0x00, 0x32],
                    true
                ),
                (Report::Feature, Dir::In, vec![0xE0, 0x20, 0x00, 0x32], true),
                (Report::Input, Dir::In, vec![0x05, 0x42], true),
            ]
        );
        assert!(
            c.packets
                .iter()
                .all(|p| p.kind == Kind::Hid && !p.dry && p.status.is_none())
        );
        // The setup packets are what hidapi's requests are on the bus.
        let set = usb::Setup::parse(&c.packets[2].setup.unwrap());
        assert_eq!(
            (set.request_type, set.request, set.value, set.length),
            (0x21, 0x09, 0x03E0, 4)
        );
        let get_input = usb::Setup::parse(&c.packets[4].setup.unwrap());
        assert_eq!(
            (get_input.request_type, get_input.value, get_input.length),
            (0xA1, 0x0105, 3)
        );
        // Nothing after the end.
        io.write(&[0x00, 0x02]).unwrap();
        assert_eq!(rec.capture().packets.len(), 5);
    }

    #[test]
    fn observe_only_sends_nothing() {
        let (rec, dev) = recorder();
        let m = mock();
        let mut io = DryIo::new(m.clone(), rec.clone(), dev);
        session(&mut io);
        assert!(
            m.writes().is_empty() && m.features().is_empty(),
            "nothing reached the device"
        );
        assert_eq!(m.input_requests(), 1, "reads did");
        let c = rec.finish();
        let dry: Vec<bool> = c.packets.iter().map(|p| p.dry).collect();
        assert_eq!(dry, [true, false, true, false, false]);

        // Detached: writes are recorded, reads time out.
        let (rec, dev) = recorder();
        let mut io = DryIo::detached(rec.clone(), dev);
        io.write(&[0x00, 0x07]).unwrap();
        let mut buf = [0u8; 4];
        let started = std::time::Instant::now();
        assert!(matches!(
            io.read_timeout(&mut buf, 10_000),
            Err(DeviceError::Timeout)
        ));
        assert!(started.elapsed() < std::time::Duration::from_secs(2));
        assert!(matches!(
            io.get_feature_report(&mut buf),
            Err(DeviceError::Timeout)
        ));
        assert_eq!(rec.finish().packets.len(), 1);
    }

    #[test]
    fn failed_writes_are_recorded_with_their_error() {
        struct Broken;
        impl HidIo for Broken {
            fn write(&mut self, _: &[u8]) -> DeviceResult<usize> {
                Err(DeviceError::Disconnected)
            }
            fn read_timeout(&mut self, _: &mut [u8], _: i32) -> DeviceResult<usize> {
                Err(DeviceError::Io("broken".into()))
            }
            fn send_feature_report(&mut self, _: &[u8]) -> DeviceResult<()> {
                Ok(())
            }
            fn get_feature_report(&mut self, _: &mut [u8]) -> DeviceResult<usize> {
                Err(DeviceError::Timeout)
            }
        }
        let (rec, dev) = recorder();
        let mut io = RecordingIo::new(Broken, rec.clone(), dev);
        assert!(io.write(&[0, 1]).is_err());
        assert!(io.read_timeout(&mut [0; 4], 1).is_err());
        let c = rec.finish();
        assert_eq!(c.packets.len(), 1);
        assert!(
            c.packets[0].status.as_deref().unwrap().starts_with("error"),
            "{:?}",
            c.packets[0].status
        );
    }

    #[test]
    fn steps_and_trait_objects() {
        let rec = Recorder::new("20261210-153012-0003", "t");
        let dev = rec.add_device(hid_device(1, 2, "A", "V", 0, 0xFF00, 1));
        assert_eq!(
            rec.add_device(hid_device(1, 2, "A", "V", 0, 0xFF00, 1)),
            dev,
            "the same device"
        );
        // Any HidIo, boxed as a trait object too.
        let mut io: Box<RecordingIo<dyn HidIo>> =
            Box::new(RecordingIo::new(MockIo::new(), rec.clone(), dev));
        rec.step("fan 1 → 50 %").unwrap();
        io.write(&[0, 0x32]).unwrap();
        assert_eq!(rec.live().step.as_deref(), Some("fan 1 → 50 %"));
        assert_eq!(rec.live().step_packets, 1);
        rec.end_step();
        // Clocks count microseconds: what comes in the same one still belongs to it.
        std::thread::sleep(std::time::Duration::from_millis(2));
        io.write(&[0, 0x64]).unwrap();
        assert!(rec.step(" ").is_err());
        let c = rec.finish();
        assert_eq!(
            c.packets.iter().map(|p| p.step).collect::<Vec<_>>(),
            [Some(0), None]
        );
        assert!(c.steps[0].end_us < i64::MAX);
        assert!(Capture::from_json(&c.to_json()).is_ok());
    }

    #[test]
    fn the_size_limit_holds() {
        let (rec, dev) = recorder();
        rec.set_limits(Limits {
            max_packets: 2,
            max_bytes: 1 << 20,
        });
        let mut io = RecordingIo::new(MockIo::new(), rec.clone(), dev);
        for i in 0..5u8 {
            io.write(&[0, i]).unwrap();
        }
        assert!(rec.live().full);
        let c = rec.finish();
        assert_eq!((c.packets.len(), c.dropped.over_limit), (2, 3));
    }
}

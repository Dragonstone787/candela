//! Thermal Grizzly WireView Pro II (and its Noctua Edition): per-pin 12V
//! currents and voltages of the GPU's 12V-2x6 cable, total power, temperatures,
//! fan duty, PSU capability and fault flags, read over USB serial once a second.
//!
//! The port is found by its USB ids (or set with `wireview_port`) and confirmed
//! by the welcome string before any command is sent, because other STM32
//! gadgets use the same ids; a port that stays silent (a WireView greets only
//! once after powering up) is confirmed by its answer to the vendor-data command.
//! The source keeps looking for a device (after 2, 5, 10, 20 and then every
//! 30 s), so a WireView plugged in or flashed later is picked up; until then it
//! reports no readings.
//!
//! A port that turned out to be another device is left alone until it
//! disappears (unplugged, or re-enumerated) and comes back: one that answered
//! like something else at once, one that answered nothing to [`SILENT_LIMIT`]
//! probes in a row (a WireView not busy with another program always answers).
//! So another STM32 gadget doesn't get its RTS line toggled and a byte written
//! every 30 s.
//!
//! On Linux, when wireviewd (wireview-hwmon) runs, it owns the port and its
//! hwmon chip already provides the values, so this source stays idle.
//!
//! The original WireView Pro (without "II") has no USB data connection at all
//! (only its display), so it cannot be read by software. The WireView II
//! family (non-Pro) answers but sends a different frame and is reported as
//! unsupported.

mod link;
mod port;
mod protocol;

use crate::poller::BlockingSource;
use candela_core::SensorReading;
use link::{ProbeError, ReadError, Wire, probe, read_frame};
use port::{Backend, Candidate, OpenError, SystemBackend};
use std::time::{Duration, Instant};

/// Wait before the n-th search for a device (the last one repeats).
const SEARCH_BACKOFF: [Duration; 5] = [
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(10),
    Duration::from_secs(20),
    Duration::from_secs(30),
];
/// Corrupt frames in a row after which the port is reopened.
const MAX_CORRUPT: u32 = 5;
/// Probes in a row without any answer after which an automatically found port
/// counts as another device.
const SILENT_LIMIT: u32 = 3;

/// The state of a port left alone after it answered nothing `SILENT_LIMIT` times.
fn given_up_text(path: &str) -> String {
    format!(
        "{path}: Didn't answer three times; left alone. Set its port under Sensor sources, or plug it in again."
    )
}

/// What a `fault_status` reading says is wrong: "over-current", "current
/// imbalance", ... (nothing for 0).
pub fn wireview_faults(status: f64) -> Vec<&'static str> {
    protocol::fault_names(status as u16)
}

/// A connected device.
struct Session {
    path: String,
    /// The open port, kept between polls when the backend allows it.
    wire: Option<Box<dyn Wire>>,
    prefix: String,
    hardware: &'static str,
    corrupt: u32,
    faults: u16,
}

/// The WireView source.
pub(crate) struct WireViewSource {
    backend: Box<dyn Backend>,
    configured: Option<String>,
    session: Option<Session>,
    next_search: Instant,
    searches: usize,
    last_error: Option<String>,
    /// Ports that turned out to be other devices (skipped while they stay).
    not_wireview: Vec<Candidate>,
    /// Ports that answered nothing, with how many probes in a row.
    silent: Vec<(Candidate, u32)>,
    /// Ports left alone after answering nothing `SILENT_LIMIT` times, until they are
    /// plugged in again or the sensors start afresh ("Look again").
    given_up: Vec<Candidate>,
    /// WireView models that cannot be read, with the reason.
    unsupported: Vec<(Candidate, String)>,
    told_served_elsewhere: bool,
}

impl WireViewSource {
    /// A source for the real serial ports; `port` overrides auto-detection.
    pub(crate) fn new(port: Option<String>) -> Self {
        Self::with_backend(Box::new(SystemBackend::new()), port)
    }

    fn with_backend(backend: Box<dyn Backend>, port: Option<String>) -> Self {
        Self {
            backend,
            configured: port.map(|p| p.trim().to_string()).filter(|p| !p.is_empty()),
            session: None,
            next_search: Instant::now(),
            searches: 0,
            last_error: None,
            not_wireview: Vec::new(),
            silent: Vec::new(),
            given_up: Vec::new(),
            unsupported: Vec::new(),
            told_served_elsewhere: false,
        }
    }

    fn schedule_search(&mut self) {
        let wait = SEARCH_BACKOFF[self.searches.min(SEARCH_BACKOFF.len() - 1)];
        self.searches += 1;
        self.next_search = Instant::now() + wait;
    }

    /// Looks for a device and connects to the first WireView found.
    fn search(&mut self) -> anyhow::Result<Vec<SensorReading>> {
        if self.configured.is_none() && self.backend.served_elsewhere() {
            if !self.told_served_elsewhere {
                tracing::info!(
                    "WireView: wireviewd provides the device through hwmon; not opening its serial port"
                );
                self.told_served_elsewhere = true;
            }
            self.searches = SEARCH_BACKOFF.len();
            self.schedule_search();
            self.last_error = None;
            return Ok(Vec::new());
        }
        self.told_served_elsewhere = false;

        let candidates = match &self.configured {
            Some(path) => vec![Candidate {
                path: path.clone(),
                usb_serial: None,
            }],
            None => self.backend.candidates(),
        };
        self.not_wireview.retain(|c| candidates.contains(c));
        self.silent.retain(|(c, _)| candidates.contains(c));
        self.given_up.retain(|c| candidates.contains(c));
        self.unsupported.retain(|(c, _)| candidates.contains(c));

        let mut errors: Vec<String> = self.unsupported.iter().map(|(_, e)| e.clone()).collect();
        // A port left alone stays the source's state, so that it can be looked at again.
        errors.extend(self.given_up.iter().map(|c| given_up_text(&c.path)));
        for candidate in candidates {
            if self.not_wireview.contains(&candidate)
                || self.given_up.contains(&candidate)
                || self.unsupported.iter().any(|(c, _)| *c == candidate)
            {
                continue;
            }
            let mut wire = match self.backend.open(&candidate.path) {
                Ok(w) => w,
                Err(e) => {
                    errors.push(e.to_string());
                    continue;
                }
            };
            let result = probe(&mut *wire);
            if !matches!(result, Err(ProbeError::Silent)) {
                self.silent.retain(|(c, _)| *c != candidate);
            }
            match result {
                Ok(info) => {
                    tracing::info!(
                        "WireView: {} (firmware {}, serial {}) on {}",
                        info.model.name(),
                        info.firmware,
                        info.serial,
                        candidate.path
                    );
                    self.searches = 0;
                    self.last_error = None;
                    self.session = Some(Session {
                        path: candidate.path,
                        wire: Some(wire),
                        prefix: format!("wireview/{}", info.serial),
                        hardware: info.model.name(),
                        corrupt: 0,
                        faults: 0,
                    });
                    return self.poll_session();
                }
                Err(ProbeError::NotWireView) => {
                    tracing::info!(
                        "WireView: {} has the WireView's USB ids but is another device; leaving it alone",
                        candidate.path
                    );
                    self.not_wireview.push(candidate);
                }
                Err(ProbeError::Unsupported(why)) => {
                    let msg = format!("{}: {why}", candidate.path);
                    tracing::warn!("WireView: {msg}");
                    errors.push(msg.clone());
                    self.unsupported.push((candidate, msg));
                }
                Err(ProbeError::Silent) => {
                    let tries = match self.silent.iter_mut().find(|(c, _)| *c == candidate) {
                        Some((_, n)) => {
                            *n += 1;
                            *n
                        }
                        None => {
                            self.silent.push((candidate.clone(), 1));
                            1
                        }
                    };
                    // A port set by hand is the user's WireView: keep trying it.
                    if tries >= SILENT_LIMIT && self.configured.is_none() {
                        tracing::info!(
                            "WireView: {} has the WireView's USB ids but answered nothing {tries} times; \
                             leaving it alone until it is plugged in again",
                            candidate.path
                        );
                        self.silent.retain(|(c, _)| *c != candidate);
                        errors.push(given_up_text(&candidate.path));
                        self.given_up.push(candidate);
                        continue;
                    }
                    errors.push(format!(
                        "{}: has the WireView's USB ids but didn't answer (no greeting, no reply \
                         to the first command); trying again shortly. Another program may have \
                         been using the port just then (Thermal Grizzly's WireView app, HWiNFO's \
                         WireView support); if this stays, unplug the WireView's USB cable and \
                         plug it in again.",
                        candidate.path
                    ));
                }
                Err(ProbeError::Io(e)) => {
                    errors.push(format!(
                        "{}: no answer to the WireView handshake ({e})",
                        candidate.path
                    ));
                }
            }
        }
        self.schedule_search();
        if errors.is_empty() {
            self.last_error = None;
            Ok(Vec::new())
        } else {
            let msg = errors.join("; ");
            self.last_error = Some(msg.clone());
            Err(anyhow::anyhow!(msg))
        }
    }

    /// Reads one frame from the connected device.
    fn poll_session(&mut self) -> anyhow::Result<Vec<SensorReading>> {
        let keep_open = self.backend.keep_open();
        let Some(session) = self.session.as_mut() else {
            return Ok(Vec::new());
        };
        let mut wire = match session.wire.take() {
            Some(w) => w,
            None => match self.backend.open(&session.path) {
                Ok(w) => w,
                Err(OpenError::Gone(msg)) => {
                    self.session = None;
                    self.searches = 0;
                    self.next_search = Instant::now() + Duration::from_secs(1);
                    anyhow::bail!("{msg}");
                }
                // Busy for a moment (another program's turn): try again next second.
                Err(e) => anyhow::bail!("{e}"),
            },
        };
        match read_frame(&mut *wire) {
            Ok(frame) => {
                session.corrupt = 0;
                if frame.fault_status != session.faults {
                    if frame.fault_status != 0 {
                        tracing::warn!(
                            "{} reports: {}",
                            session.hardware,
                            protocol::fault_names(frame.fault_status).join(", ")
                        );
                    }
                    session.faults = frame.fault_status;
                }
                if keep_open {
                    session.wire = Some(wire);
                }
                Ok(protocol::frame_readings(
                    &frame,
                    &session.prefix,
                    session.hardware,
                ))
            }
            Err(ReadError::Corrupt(e)) => {
                session.corrupt += 1;
                if session.corrupt < MAX_CORRUPT && keep_open {
                    session.wire = Some(wire);
                }
                anyhow::bail!("{}: {e}", session.path)
            }
            Err(ReadError::Io(e)) => {
                let path = session.path.clone();
                drop(wire);
                self.session = None;
                self.searches = 0;
                self.next_search = Instant::now() + Duration::from_secs(1);
                anyhow::bail!("lost the WireView on {path}: {e}")
            }
        }
    }
}

impl BlockingSource for WireViewSource {
    fn name(&self) -> &str {
        "WireView Pro II"
    }

    fn poll(&mut self) -> anyhow::Result<Vec<SensorReading>> {
        if self.session.is_some() {
            return self.poll_session();
        }
        if Instant::now() < self.next_search {
            return match &self.last_error {
                Some(e) => Err(anyhow::anyhow!("{e}")),
                None => Ok(Vec::new()),
            };
        }
        self.search()
    }
}

#[cfg(test)]
mod tests {
    use super::link::fake::{Controls, FakeDevice};
    use super::protocol::{encode_frame, tests::loaded_frame};
    use super::*;
    use std::sync::atomic::Ordering;
    use std::sync::{Arc, Mutex};

    /// Simulated ports: a WireView (with its controls) or, without controls, another device.
    type Ports = Arc<Mutex<Vec<(Candidate, Option<Controls>)>>>;

    struct FakeBackend {
        ports: Ports,
        opens: Arc<Mutex<u32>>,
        keep_open: bool,
        served_elsewhere: bool,
    }

    impl Backend for FakeBackend {
        fn candidates(&mut self) -> Vec<Candidate> {
            self.ports
                .lock()
                .unwrap()
                .iter()
                .map(|(c, _)| c.clone())
                .collect()
        }
        fn open(&mut self, path: &str) -> Result<Box<dyn Wire>, OpenError> {
            *self.opens.lock().unwrap() += 1;
            let ports = self.ports.lock().unwrap();
            let Some((_, controls)) = ports.iter().find(|(c, _)| c.path == path) else {
                return Err(OpenError::Gone(format!("{path} disappeared")));
            };
            let frame = encode_frame(&loaded_frame()).to_vec();
            Ok(match controls {
                Some(c) => Box::new(FakeDevice::wireview(frame, c.clone())),
                None => {
                    let mut other = FakeDevice::wireview(frame, Controls::default());
                    // Another STM32 gadget: it answers, but not like a WireView.
                    other.welcome = b"STM32 Virtual ComPort".to_vec();
                    Box::new(other)
                }
            })
        }
        fn keep_open(&self) -> bool {
            self.keep_open
        }
        fn served_elsewhere(&mut self) -> bool {
            self.served_elsewhere
        }
    }

    fn candidate(path: &str) -> Candidate {
        Candidate {
            path: path.into(),
            usb_serial: None,
        }
    }

    fn setup(keep_open: bool) -> (WireViewSource, Ports, Controls, Arc<Mutex<u32>>) {
        let controls = Controls::default();
        let ports = Arc::new(Mutex::new(vec![
            (candidate("/dev/ttyACM0"), None),
            (candidate("/dev/ttyACM1"), Some(controls.clone())),
        ]));
        let opens = Arc::new(Mutex::new(0));
        let backend = FakeBackend {
            ports: Arc::clone(&ports),
            opens: Arc::clone(&opens),
            keep_open,
            served_elsewhere: false,
        };
        (
            WireViewSource::with_backend(Box::new(backend), None),
            ports,
            controls,
            opens,
        )
    }

    #[test]
    fn finds_the_device_and_reads_it() {
        let (mut src, _, controls, opens) = setup(true);
        let r = src.poll().unwrap();
        assert!(
            r.iter()
                .any(|x| x.id == "wireview/1A2B3C4D5E6F/pin3_current" && x.value == 9.31)
        );
        assert!(r.iter().all(|x| x.hardware == "WireView Pro II"));
        // The other device on ttyACM0 got no command at all.
        assert_eq!(src.not_wireview, [candidate("/dev/ttyACM0")]);
        let before = *opens.lock().unwrap();
        let r = src.poll().unwrap();
        assert!(!r.is_empty());
        assert_eq!(*opens.lock().unwrap(), before, "the port stays open");
        assert!(controls.received.lock().unwrap().ends_with(&[0x04, 0x04]));
    }

    #[test]
    fn a_silent_wireview_is_tried_again() {
        let (mut src, ports, controls, _) = setup(true);
        ports.lock().unwrap().retain(|(c, _)| c.path == "/dev/ttyACM1");
        // Busy (another program had the port just then): no answer at all.
        controls.mute.store(true, Ordering::SeqCst);
        let err = src.poll().unwrap_err().to_string();
        assert!(err.contains("didn't answer"), "{err}");
        assert!(src.not_wireview.is_empty(), "not written off as another device");
        controls.mute.store(false, Ordering::SeqCst);
        src.next_search = Instant::now();
        assert!(!src.poll().unwrap().is_empty(), "found on the next search");
    }

    #[test]
    fn a_port_that_never_answers_is_left_alone_until_it_comes_back() {
        let (mut src, ports, _, opens) = setup(true);
        // Another STM32 gadget that neither greets nor answers.
        let other = Controls::default();
        other.mute.store(true, Ordering::SeqCst);
        *ports.lock().unwrap() = vec![(candidate("/dev/ttyACM0"), Some(other.clone()))];
        for i in 1..=SILENT_LIMIT {
            let r = src.poll();
            let e = r.unwrap_err().to_string();
            if i < SILENT_LIMIT {
                assert!(e.contains("didn't answer"), "{e}");
            } else {
                assert_eq!(e, given_up_text("/dev/ttyACM0"), "then it is left alone, and says so");
            }
            src.next_search = Instant::now();
        }
        let probed = other.received.lock().unwrap().len();
        assert_eq!(probed, SILENT_LIMIT as usize, "one command per probe");
        assert_eq!(src.given_up, [candidate("/dev/ttyACM0")]);
        // Later searches leave it alone: no open, no command; the reason stays the source's state.
        let before = *opens.lock().unwrap();
        for _ in 0..5 {
            assert_eq!(src.poll().unwrap_err().to_string(), given_up_text("/dev/ttyACM0"));
            src.next_search = Instant::now();
        }
        assert_eq!(*opens.lock().unwrap(), before);
        assert_eq!(other.received.lock().unwrap().len(), probed);
        // Unplugged and plugged in again: it gets probed again.
        ports.lock().unwrap().clear();
        src.poll().unwrap();
        src.next_search = Instant::now();
        ports.lock().unwrap().push((candidate("/dev/ttyACM0"), Some(other.clone())));
        assert!(src.poll().is_err());
        assert_eq!(other.received.lock().unwrap().len(), probed + 1);
    }

    #[test]
    fn a_wireview_that_greeted_before_is_found() {
        // It greeted another program (or an earlier Candela) and stays quiet on RTS.
        let (mut src, _, controls, _) = setup(false);
        controls.silent.store(true, Ordering::SeqCst);
        let r = src.poll().unwrap();
        assert!(r.iter().any(|x| x.id == "wireview/1A2B3C4D5E6F/pin3_current"));
    }

    #[test]
    fn reopens_per_poll_when_ports_must_be_shared() {
        let (mut src, _, _, opens) = setup(false);
        assert!(!src.poll().unwrap().is_empty());
        let before = *opens.lock().unwrap();
        assert!(!src.poll().unwrap().is_empty());
        assert_eq!(*opens.lock().unwrap(), before + 1);
    }

    #[test]
    fn reconnects_after_an_unplug() {
        let (mut src, ports, controls, _) = setup(true);
        assert!(!src.poll().unwrap().is_empty());
        controls.unplugged.store(true, Ordering::SeqCst);
        ports
            .lock()
            .unwrap()
            .retain(|(c, _)| c.path != "/dev/ttyACM1");
        let err = src.poll().unwrap_err().to_string();
        assert!(err.contains("lost the WireView"), "{err}");
        // Searching again finds nothing yet: no readings, no error.
        src.next_search = Instant::now();
        assert!(src.poll().unwrap().is_empty());
        // Plugged in again (as ttyACM2).
        controls.unplugged.store(false, Ordering::SeqCst);
        ports
            .lock()
            .unwrap()
            .push((candidate("/dev/ttyACM2"), Some(controls.clone())));
        src.next_search = Instant::now();
        assert!(!src.poll().unwrap().is_empty());
    }

    #[test]
    fn idles_while_wireviewd_serves_the_device() {
        let (mut src, _, controls, opens) = setup(true);
        let backend = FakeBackend {
            ports: Arc::new(Mutex::new(vec![(
                candidate("/dev/ttyACM1"),
                Some(controls),
            )])),
            opens: Arc::clone(&opens),
            keep_open: true,
            served_elsewhere: true,
        };
        src.backend = Box::new(backend);
        assert!(src.poll().unwrap().is_empty());
        assert_eq!(*opens.lock().unwrap(), 0);
    }

    #[test]
    fn reports_unsupported_models_and_backs_off() {
        let controls = Controls::default();
        struct WireViewII(Controls);
        impl Backend for WireViewII {
            fn candidates(&mut self) -> Vec<Candidate> {
                vec![candidate("COM7")]
            }
            fn open(&mut self, _: &str) -> Result<Box<dyn Wire>, OpenError> {
                let mut dev = FakeDevice::wireview(Vec::new(), self.0.clone());
                dev.welcome = b"Thermal Grizzly WireView II".to_vec();
                dev.vendor = [0xEF, 7, 1];
                Ok(Box::new(dev))
            }
            fn keep_open(&self) -> bool {
                false
            }
        }
        let mut src = WireViewSource::with_backend(Box::new(WireViewII(controls)), None);
        let err = src.poll().unwrap_err().to_string();
        assert!(err.contains("COM7") && err.contains("WireView II"), "{err}");
        // Until the next search the error stays.
        assert!(src.poll().is_err());
        assert!(src.next_search > Instant::now());
    }

    #[test]
    fn busy_ports_are_reported() {
        struct Busy;
        impl Backend for Busy {
            fn candidates(&mut self) -> Vec<Candidate> {
                vec![candidate("COM5")]
            }
            fn open(&mut self, path: &str) -> Result<Box<dyn Wire>, OpenError> {
                Err(OpenError::Busy(format!(
                    "{path} is in use by another program, most likely Thermal Grizzly's WireView software"
                )))
            }
            fn keep_open(&self) -> bool {
                false
            }
        }
        let mut src = WireViewSource::with_backend(Box::new(Busy), None);
        let err = src.poll().unwrap_err().to_string();
        assert!(err.contains("Thermal Grizzly"), "{err}");
    }
}

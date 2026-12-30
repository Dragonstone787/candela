//! One open screen, shared by its picture driver and, on the XC7, its LEDs
//! ([`super::xc7`]): they go through one HID handle, opened by whichever comes
//! first and closed when the last lets go, as the Lian Li AIOs do it.
//!
//! - **The port** ([`Port`]): the handle, behind the gate. [`Port::send`] is the
//!   only place the driver writes to a screen and [`Port::read`] the only place it
//!   asks one for a report; each asks the gate first ([`super::gate`]).
//! - **Turns:** the port is locked for a whole picture, so the XC7's LED colours and
//!   the reads never go between two of its pieces (open question 17). A plain
//!   mutex is enough: the screen sends at most ten pictures a second and waits
//!   between them, so the LEDs get their turn.
//! - **Gone:** a transfer that finds the screen unplugged marks the connection
//!   gone; every later use fails at once, and the next `connect` opens it afresh.
//! - **Readings:** the firmware (once per connection) and, on the XC7, the liquid
//!   temperature, asked for at most once a second by whichever side is running
//!   (section 7.3) and kept for both.
//!
//! No shared Corsair lock is taken: section 7 asks for it for the power supplies
//! and the Hydro coolers only, and every screen transfer is one HID transfer with
//! no answer to match (open question 20).

use super::gate::{Gate, Report};
use super::models::Model;
use super::reports::{self, FIRMWARE, HAND_BACK, LIQUID, Lengths};
use crate::clock::Clock;
use candela_core::{DeviceError, DeviceResult, Rgb};
use candela_drivers::hid_util::HidIo;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

/// The XC7's liquid temperature is asked for this often (section 7.3).
pub const LIQUID_EVERY: Duration = Duration::from_secs(1);
/// A liquid temperature older than this isn't shown.
pub const LIQUID_MAX_AGE: Duration = Duration::from_secs(5);
/// Liquid temperatures outside these bounds (°C) are left out: Candela's own
/// bounds for a reading that is no reading (open question 16).
const LIQUID_RANGE: (f32, f32) = (0.0, 100.0);

/// The open handle and its gate.
pub struct Port {
    hid: Box<dyn HidIo>,
    gate: Gate,
}

impl Port {
    pub fn new(hid: Box<dyn HidIo>, model: &Model, lengths: Lengths) -> Port {
        Port {
            hid,
            gate: Gate::new(model, lengths),
        }
    }

    /// Sends one report, padded with zeros to the length the screen declares for
    /// it. The only place this driver writes to a screen: the gate comes first.
    pub fn send(&mut self, report: Report) -> DeviceResult<()> {
        let report = report.padded(self.gate.lengths());
        self.gate.check(&report).map_err(DeviceError::Protocol)?;
        let sent = match &report {
            Report::Output(bytes) => self.hid.write(bytes).and_then(|n| whole(n, bytes.len())),
            Report::Feature(bytes) => self.hid.send_feature_report(bytes),
        };
        self.gate.record(&report, sent.is_ok());
        sent
    }

    /// Asks for get-feature report `id`; the answer starts with the report id. The
    /// only read: the gate comes first.
    pub fn read(&mut self, id: u8) -> DeviceResult<Vec<u8>> {
        let len = self.gate.check_read(id).map_err(DeviceError::Protocol)?;
        let mut answer = vec![0u8; len];
        answer[0] = id;
        let n = self.hid.get_feature_report(&mut answer)?;
        answer.truncate(n);
        Ok(answer)
    }

    pub fn lengths(&self) -> Lengths {
        self.gate.lengths()
    }

    #[cfg(test)]
    pub fn gate(&self) -> &Gate {
        &self.gate
    }
}

/// A write that took fewer bytes than the report is an error.
fn whole(written: usize, len: usize) -> DeviceResult<()> {
    if written >= len {
        Ok(())
    } else {
        Err(DeviceError::Io(format!(
            "only {written} of {len} bytes were written"
        )))
    }
}

/// A screen just opened: its handle, the lengths its report descriptor declares,
/// and where it is.
pub struct Opened {
    pub hid: Box<dyn HidIo>,
    pub lengths: Lengths,
    pub location: String,
}

#[derive(Default)]
struct Readings {
    firmware: Option<String>,
    /// When report 18h was last asked for.
    liquid_asked: Option<Instant>,
    /// The last liquid temperature in bounds, and when it was read.
    liquid: Option<(Instant, f32)>,
}

struct Shared {
    model: &'static Model,
    location: String,
    lengths: Lengths,
    clock: Arc<dyn Clock>,
    port: Mutex<Port>,
    /// The screen went away: a transfer ended in `Disconnected`. Never cleared.
    gone: AtomicBool,
    readings: Mutex<Readings>,
}

fn lock<T: ?Sized>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Open screens by physical unit. Entries are weak: a connection closes when its
/// last user drops it, and its entry is pruned at the next lookup.
static OPEN: Mutex<Vec<(String, Weak<Shared>)>> = Mutex::new(Vec::new());

/// The connection to the screen with physical-unit key `key`: the open one if the
/// screen driver or the LEDs hold it, otherwise a new one from `open`. A
/// connection the screen went away from is never handed out.
pub fn connect(
    key: &str,
    model: &'static Model,
    clock: Arc<dyn Clock>,
    open: impl FnOnce() -> DeviceResult<Opened>,
) -> DeviceResult<Link> {
    let mut open_screens = lock(&OPEN);
    open_screens.retain(|(_, w)| w.upgrade().is_some_and(|s| !s.is_gone()));
    if let Some(shared) = open_screens
        .iter()
        .find(|(k, _)| k == key)
        .and_then(|(_, w)| w.upgrade())
    {
        return Ok(Link(shared));
    }
    let opened = open()?;
    let shared = Arc::new(Shared {
        model,
        location: opened.location,
        lengths: opened.lengths,
        clock,
        port: Mutex::new(Port::new(opened.hid, model, opened.lengths)),
        gone: AtomicBool::new(false),
        readings: Mutex::new(Readings::default()),
    });
    open_screens.push((key.to_string(), Arc::downgrade(&shared)));
    Ok(Link(shared))
}

/// The connection to the screen with key `key` if someone holds it open (and the
/// screen hasn't gone away from it); never opens it. Hold it only briefly.
pub fn existing(key: &str) -> Option<Link> {
    lock(&OPEN)
        .iter()
        .filter(|(k, _)| k == key)
        .filter_map(|(_, w)| w.upgrade())
        .find(|s| !s.is_gone())
        .map(Link)
}

impl Shared {
    fn is_gone(&self) -> bool {
        self.gone.load(Ordering::SeqCst)
    }

    /// Marks the connection gone when `r` says the screen went away.
    fn note<T>(&self, r: &DeviceResult<T>) {
        if matches!(r, Err(DeviceError::Disconnected)) && !self.gone.swap(true, Ordering::SeqCst) {
            tracing::info!(
                "{}: the screen went away; it is opened afresh once it is back",
                self.model.name
            );
        }
    }
}

/// A handle on one screen's connection. Clones share it; the device closes when
/// the last clone is dropped.
#[derive(Clone)]
pub struct Link(Arc<Shared>);

impl Link {
    pub fn model(&self) -> &'static Model {
        self.0.model
    }

    /// The HID path of the opened interface.
    pub fn location(&self) -> &str {
        &self.0.location
    }

    fn port(&self) -> DeviceResult<MutexGuard<'_, Port>> {
        if self.0.is_gone() {
            return Err(DeviceError::Disconnected);
        }
        Ok(lock(&self.0.port))
    }

    /// Sends `reports` in order while holding the port, stopping at the first that
    /// fails.
    fn send_all(&self, reports: impl IntoIterator<Item = Report>) -> DeviceResult<()> {
        let mut port = self.port()?;
        for report in reports {
            let r = port.send(report);
            self.0.note(&r);
            r?;
        }
        Ok(())
    }

    /// Sends one picture (a whole JPEG file): its pieces back to back, in order, the
    /// last one flagged (section 7.3). Nothing else goes out in between.
    pub fn send_picture(&self, picture: &[u8]) -> DeviceResult<()> {
        let pieces = reports::pieces(self.0.model.variant.family(), picture).ok_or_else(|| {
            DeviceError::Protocol(format!(
                "a picture of {} bytes doesn't fit in 256 pieces",
                picture.len()
            ))
        })?;
        self.send_all(pieces.into_iter().map(Report::Output))
    }

    /// The XC7's LED colours, 31 LEDs in report order.
    pub fn send_leds(&self, colors: &[Rgb]) -> DeviceResult<()> {
        self.send_all([Report::Output(reports::leds(colors))])
    }

    /// Hands the screen back to its own display (section 6.3, golden packet L3).
    pub fn hand_back(&self) -> DeviceResult<()> {
        self.send_all(HAND_BACK.map(|half| Report::Feature(half.to_vec())))
    }

    /// The firmware, read once per connection from the screens that answer report
    /// 05 (section 10; open question 14). `None` from the others, or when the
    /// answer holds no text.
    pub fn firmware(&self) -> DeviceResult<Option<String>> {
        if !self.0.model.variant.reads_firmware() || self.0.lengths.firmware.is_none() {
            return Ok(None);
        }
        if let Some(known) = lock(&self.0.readings).firmware.clone() {
            return Ok(Some(known));
        }
        let answer = self.port()?.read(FIRMWARE);
        self.0.note(&answer);
        let firmware = reports::firmware(&answer?);
        if firmware.is_some() {
            lock(&self.0.readings).firmware.clone_from(&firmware);
        }
        Ok(firmware)
    }

    /// On the XC7: asks for the liquid temperature (report 18h) unless someone did
    /// less than a second ago. A failed read is only logged; only an unplugged
    /// screen is an error.
    pub fn poll_liquid(&self) -> DeviceResult<()> {
        if !self.0.model.variant.is_xc7() || self.0.lengths.liquid.is_none() {
            return Ok(());
        }
        let now = self.0.clock.now();
        {
            let mut r = lock(&self.0.readings);
            if r.liquid_asked
                .is_some_and(|t| now.saturating_duration_since(t) < LIQUID_EVERY)
            {
                return Ok(());
            }
            r.liquid_asked = Some(now);
        }
        let answer = self.port()?.read(LIQUID);
        self.0.note(&answer);
        let name = self.0.model.name;
        match answer.as_deref().map(reports::liquid) {
            Ok(Some(t)) if t > LIQUID_RANGE.0 && t < LIQUID_RANGE.1 => {
                lock(&self.0.readings).liquid = Some((now, t));
            }
            Ok(Some(t)) => tracing::debug!("{name}: liquid temperature {t} °C left out"),
            Ok(None) => tracing::debug!("{name}: the answer to report 18h isn't one"),
            Err(DeviceError::Disconnected) => return Err(DeviceError::Disconnected),
            Err(e) => tracing::debug!("{name}: reading the liquid temperature: {e}"),
        }
        Ok(())
    }

    /// The liquid temperature in °C if one was read in the last five seconds.
    pub fn liquid(&self) -> Option<f32> {
        let now = self.0.clock.now();
        lock(&self.0.readings)
            .liquid
            .filter(|(at, _)| now.saturating_duration_since(*at) <= LIQUID_MAX_AGE)
            .map(|(_, t)| t)
    }

    #[cfg(test)]
    pub fn with_port<T>(&self, f: impl FnOnce(&Port) -> T) -> T {
        f(&lock(&self.0.port))
    }
}

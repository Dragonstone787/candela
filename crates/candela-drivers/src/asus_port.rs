//! The connection that the drivers of ASUS's mice and keyboards share
//! ([`crate::asus_rog_mouse`], [`crate::asus_rog_keyboard`]): how a message is framed,
//! what counts as its answer, and the one write, which a [`Gate`] checks.
//!
//! By cable and through a device's own dongle a report is `00` and 64 bytes; behind
//! the ROG Omni receiver it is the half's report id and 63 bytes. An answer repeats
//! the first two bytes; `FF AA` or zeros mean refused, or over the air that the device
//! sleeps or is off.

use crate::asus_omni;
use crate::hid_util::{HidIo, classify};
use crate::read_only::{answer, drain};
use candela_core::{DeviceError, DeviceResult};
use std::time::{Duration, Instant};

/// How long a question waits for its answer, and how often it is asked.
const WAIT: Duration = Duration::from_millis(300);
const TRIES: usize = 3;
/// For an answer to an earlier try, once a later one got its own.
const LATE: Duration = Duration::from_millis(50);

/// How a device is reached.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Way {
    Cable,
    /// Its own 2.4 GHz dongle: the same messages as by cable.
    Dongle,
    /// The ROG Omni receiver, with this half's report id.
    Omni(u8),
}

impl Way {
    pub(crate) fn by_air(self) -> bool {
        self != Way::Cable
    }

    /// The most a message can hold.
    pub(crate) fn room(self) -> usize {
        match self {
            Way::Omni(_) => 63,
            _ => 64,
        }
    }
}

/// An answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Said {
    Data([u8; 64]),
    /// `FF AA` or zeros: refused, or no device there.
    No,
}

/// What may go out.
pub(crate) trait Gate: Send {
    fn allows(&self, payload: &[u8; 64]) -> bool;
}

pub(crate) struct Port<I, G> {
    pub(crate) io: I,
    pub(crate) way: Way,
    pub(crate) gate: G,
    /// The shortest time between two messages.
    pub(crate) gap: Duration,
    last: Option<Instant>,
}

impl<I: HidIo, G: Gate> Port<I, G> {
    pub(crate) fn new(io: I, way: Way, gate: G, gap: Duration) -> Self {
        Self {
            io,
            way,
            gate,
            gap,
            last: None,
        }
    }

    /// The only write: a message the gate lets through.
    fn send(&mut self, payload: &[u8]) -> DeviceResult<()> {
        let mut full = [0u8; 64];
        let fits = payload.len() <= self.way.room();
        if fits {
            full[..payload.len()].copy_from_slice(payload);
        }
        if !fits || !self.gate.allows(&full) {
            let why = crate::laptop_usb::refused(payload, "not a message for this device");
            tracing::error!("ASUS mouse or keyboard: {why}");
            return Err(DeviceError::Protocol(why));
        }
        if let Some(last) = self.last {
            std::thread::sleep(self.gap.saturating_sub(last.elapsed()));
        }
        let mut report = [0u8; 65];
        report[1..].copy_from_slice(&full);
        let len = match self.way {
            Way::Omni(id) => {
                report[0] = id;
                asus_omni::REPORT_LEN
            }
            _ => 65,
        };
        let r = self.io.write(&report[..len]).map(|_| ()).map_err(classify);
        self.last = Some(Instant::now());
        r
    }

    /// Sends `payload` and waits for its answer; `None`: there was none in time.
    pub(crate) fn ask(&mut self, payload: &[u8], wait: Duration) -> DeviceResult<Option<Said>> {
        drain(&mut self.io).map_err(classify)?;
        match self.send(payload) {
            // A receiver may hold a write up for a device that sleeps.
            Err(DeviceError::Timeout) if self.way.by_air() => return Ok(None),
            sent => sent?,
        }
        let way = self.way;
        match answer(&mut self.io, wait, |r| said(way, &payload[..2], r)) {
            Ok(s) => Ok(Some(s)),
            Err(DeviceError::Timeout) => Ok(None),
            Err(e) => Err(classify(e)),
        }
    }

    /// Asks up to three times.
    pub(crate) fn question(&mut self, payload: &[u8]) -> DeviceResult<Option<Said>> {
        for tries in 0..TRIES {
            let said = self.ask(payload, WAIT)?;
            if said.is_some() {
                if tries > 0 {
                    // The answer to an earlier try must not pass for the next
                    // question's.
                    match answer(&mut self.io, LATE, |_| None::<()>) {
                        Ok(()) | Err(DeviceError::Timeout) => {}
                        Err(e) => return Err(classify(e)),
                    }
                }
                return Ok(said);
            }
        }
        Ok(None)
    }
}

/// What a report says to the request that starts with `head`; `None`: it isn't its
/// answer.
fn said(way: Way, head: &[u8], report: &[u8]) -> Option<Said> {
    let p = match way {
        // The receiver's other collections share its Linux node.
        Way::Omni(id) => report.strip_prefix(&[id])?,
        _ => report,
    };
    if p.len() < 3 {
        return None;
    }
    if p.starts_with(&[0xFF, 0xAA]) || p.iter().all(|&b| b == 0) {
        return Some(Said::No);
    }
    p.starts_with(head).then(|| {
        let mut out = [0u8; 64];
        let n = p.len().min(64);
        out[..n].copy_from_slice(&p[..n]);
        Said::Data(out)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hid_util::MockIo;

    struct Only12;
    impl Gate for Only12 {
        fn allows(&self, p: &[u8; 64]) -> bool {
            p[0] == 0x12
        }
    }

    #[test]
    fn nothing_passes_the_gate_and_long_messages_dont_fit() {
        for (way, len) in [(Way::Cable, 65), (Way::Dongle, 65), (Way::Omni(2), 64)] {
            let io = MockIo::new();
            let mut port = Port::new(io.clone(), way, Only12, Duration::ZERO);
            assert!(port.ask(&[0x50, 0x03], WAIT).is_err());
            assert!(port.ask(&[0x12; 65], WAIT).is_err());
            assert_eq!(port.ask(&[0x12; 64], WAIT).is_err(), way.room() < 64);
            io.clear();
            assert_eq!(port.question(&[0x12, 0x00]).unwrap(), None);
            let w = io.writes();
            assert_eq!((w.len(), w[0].len(), w[0][1]), (3, len, 0x12));
            assert_eq!(w[0][0], if len == 64 { 2 } else { 0 });
        }
    }

    #[test]
    fn answers_are_told_from_other_reports() {
        let omni = Way::Omni(3);
        assert_eq!(said(omni, &[0x12, 0], &[2, 0x12, 0, 0, 1]), None);
        assert!(matches!(
            said(omni, &[0x12, 0], &[3, 0x12, 0, 0, 1]),
            Some(Said::Data(_))
        ));
        assert_eq!(said(omni, &[0x12, 0], &[3, 0xFF, 0xAA, 0]), Some(Said::No));
        assert_eq!(said(Way::Cable, &[0x12, 0], &[0; 64]), Some(Said::No));
        assert_eq!(said(Way::Cable, &[0x12, 0], &[0x51, 0x28, 0]), None);
    }
}

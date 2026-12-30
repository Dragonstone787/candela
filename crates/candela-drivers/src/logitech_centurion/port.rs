//! The Centurion collection: requests and their answers (sections 3 and 5),
//! events read on the way, and the driver's only write ([`Port::send`]).

use super::frame::{self, Joiner, Variant};
use super::gate::{Gate, hex};
use super::protocol::{BRIDGED_WAIT, DIRECT_WAIT, fs};
use crate::hid_util::{HidIo, classify};
use candela_core::DeviceError;
use std::collections::VecDeque;
use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The time, real or (in tests) moved on by hand.
#[derive(Clone, Debug, Default)]
pub(super) struct Clock(Option<Arc<Mutex<Instant>>>);

impl Clock {
    #[cfg(test)]
    pub(super) fn manual() -> Self {
        Self(Some(Arc::new(Mutex::new(Instant::now()))))
    }

    pub(super) fn now(&self) -> Instant {
        match &self.0 {
            Some(t) => *t.lock().unwrap_or_else(|e| e.into_inner()),
            None => Instant::now(),
        }
    }

    pub(super) fn sleep(&self, d: Duration) {
        match &self.0 {
            Some(_) => self.passed(d),
            None => std::thread::sleep(d),
        }
    }

    /// Time went by while a read waited: the manual clock moves on by as much.
    pub(super) fn passed(&self, d: Duration) {
        if let Some(t) = &self.0 {
            *t.lock().unwrap_or_else(|e| e.into_inner()) += d;
        }
    }
}

/// Why a request got no answer.
#[derive(Debug)]
pub(super) enum Fail {
    /// The gate refused it; nothing was sent.
    Refused(String),
    /// The handle failed (the receiver was unplugged, say).
    Io(DeviceError),
    /// The receiver or the cable didn't answer, also when asked again.
    Timeout,
    /// The device's error code (section 5).
    Error(u8),
    /// An answer outside what the description shows: whatever needed it is left
    /// out rather than shown wrong.
    Odd(String),
    /// The headset is off, asleep, restarting or out of range: the bridge
    /// counts no headset, or a request timed out twice (section 5).
    Away,
}

impl fmt::Display for Fail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Fail::Refused(why) => write!(f, "{why}"),
            Fail::Io(e) => write!(f, "{e}"),
            Fail::Timeout => write!(f, "no answer"),
            Fail::Error(code) => write!(f, "error {code:#04x} ({})", error_text(*code)),
            Fail::Odd(what) => write!(f, "{what}"),
            Fail::Away => write!(f, "the headset is off or out of range"),
        }
    }
}

/// The error codes of section 5.
fn error_text(code: u8) -> &'static str {
    match code {
        0x05 => "not there",
        0x0A => "function not supported",
        0x0B => "bad argument, or nothing to change",
        _ => "unknown",
    }
}

impl From<Fail> for DeviceError {
    fn from(f: Fail) -> Self {
        match f {
            Fail::Io(e) => e,
            Fail::Timeout => DeviceError::Timeout,
            other => DeviceError::Protocol(other.to_string()),
        }
    }
}

/// Something the device said on its own (software id 0).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Event {
    /// The bridge's connection event: the headset came (`true`) or went.
    Connection(bool),
    /// An event of the headset's feature at `index`.
    Feature {
        index: u8,
        function: u8,
        data: Vec<u8>,
    },
}

/// What one message read is, next to the request in flight.
enum Incoming {
    /// The answer, its data.
    Answer(Vec<u8>),
    /// The device's error for the request.
    Error(u8),
    /// The receiver refused a message to its bridge at once (no headset, on the
    /// PRO X 2's receiver).
    BridgeError(u8),
    Event(Event),
    /// The receiver's acknowledgement, another program's traffic, or a stale
    /// answer.
    Other,
}

/// The open collection.
pub(super) struct Port<I> {
    io: I,
    variant: Variant,
    pub(super) gate: Gate,
    pub(super) clock: Clock,
    joiner: Joiner,
    events: VecDeque<Event>,
}

impl<I: HidIo> Port<I> {
    pub(super) fn new(io: I, variant: Variant, gate: Gate, clock: Clock) -> Self {
        Self {
            io,
            variant,
            gate,
            clock,
            joiner: Joiner::default(),
            events: VecDeque::new(),
        }
    }

    /// Writes `message` if the gate lets it out: every report of it, back to back.
    /// The only way anything reaches the device.
    fn send(&mut self, message: &[u8]) -> Result<(), Fail> {
        let reports = frame::split(self.variant, message);
        self.gate.check(&reports).map_err(Fail::Refused)?;
        for r in &reports {
            match self.io.write(r).map_err(classify) {
                Ok(_) => {}
                // Windows: the device didn't take the report in time.
                Err(DeviceError::Timeout) => return Err(Fail::Timeout),
                Err(e) => return Err(Fail::Io(e)),
            }
        }
        Ok(())
    }

    /// The next whole message read before `deadline`, or `None`.
    fn read(&mut self, deadline: Instant) -> Result<Option<Vec<u8>>, Fail> {
        let mut buf = [0u8; 64];
        loop {
            let left = deadline.saturating_duration_since(self.clock.now());
            let wait = i32::try_from(left.as_millis()).unwrap_or(i32::MAX);
            match self.io.read_timeout(&mut buf, wait).map_err(classify) {
                Ok(n) if n > 0 => {
                    if let Some(p) = frame::piece(self.variant, &buf[..n])
                        && let Some(m) = self.joiner.push(p)
                    {
                        return Ok(Some(m));
                    }
                }
                Ok(_) | Err(DeviceError::Timeout) => {
                    self.clock.passed(left);
                    return Ok(None);
                }
                Err(e) => return Err(Fail::Io(e)),
            }
        }
    }

    /// What `m` is while `request` waits for its answer (empty: none waits).
    fn classify(&self, request: &[u8], m: &[u8]) -> Incoming {
        if let Some(b) = self.gate.bridge() {
            let to_headset = request.len() >= 7 && request[0] == b && request[1] == fs(1);
            match m {
                // The bridge's function 1 with software id 0 carries the headset's
                // answers, errors and events: `bb 10 LH LL 00 ...`.
                [x, 0x10, _, _, 0x00, inner @ ..] if *x == b => {
                    if to_headset {
                        let (index, f) = (request[5], request[6]);
                        match inner {
                            [i, g, data @ ..] if *i == index && *g == f => {
                                return Incoming::Answer(data.to_vec());
                            }
                            [0xFF, i, g, code, ..] if *i == index && *g == f => {
                                return Incoming::Error(*code);
                            }
                            _ => {}
                        }
                    }
                    return match inner {
                        [i, g, data @ ..] if *i != 0xFF && g & 0x0F == 0 => {
                            Incoming::Event(Event::Feature {
                                index: *i,
                                function: g >> 4,
                                data: data.to_vec(),
                            })
                        }
                        _ => Incoming::Other,
                    };
                }
                // The connection event: `bb 00 00 01`, `bb 00 00 00`.
                [x, 0x00, high, low, ..] if *x == b => {
                    return Incoming::Event(Event::Connection(
                        u16::from_be_bytes([*high, *low]) > 0,
                    ));
                }
                [0xFF, x, g, code, ..] if to_headset && *x == b && *g == fs(1) => {
                    return Incoming::BridgeError(*code);
                }
                _ => {}
            }
            // A request to the headset is answered through the bridge only: the
            // receiver's acknowledgement (`bb 1C`) is not its answer.
            if to_headset {
                return Incoming::Other;
            }
        }
        // A direct request's answer or error.
        if let [index, f, ..] = *request {
            match m {
                [i, g, data @ ..] if *i == index && *g == f => {
                    return Incoming::Answer(data.to_vec());
                }
                [0xFF, i, g, code, ..] if *i == index && *g == f => return Incoming::Error(*code),
                _ => {}
            }
        }
        // The cable's features speak directly, so their events would come as
        // `ii 00 data` (not described: question 19); a receiver's own other events
        // (the pairing feature's link event) are of no use.
        match m {
            [i, g, data @ ..] if self.gate.bridge().is_none() && *i != 0xFF && g & 0x0F == 0 => {
                Incoming::Event(Event::Feature {
                    index: *i,
                    function: g >> 4,
                    data: data.to_vec(),
                })
            }
            _ => Incoming::Other,
        }
    }

    /// Sends `m` once and waits up to `wait` for its answer; events read
    /// meanwhile are kept.
    fn exchange(&mut self, m: &[u8], wait: Duration) -> Result<Vec<u8>, Fail> {
        self.send(m)?;
        let deadline = self.clock.now() + wait;
        while let Some(msg) = self.read(deadline)? {
            match self.classify(m, &msg) {
                Incoming::Answer(data) => {
                    self.gate.observe(m, &data);
                    return Ok(data);
                }
                Incoming::Error(code) => return Err(Fail::Error(code)),
                Incoming::BridgeError(code) => {
                    tracing::debug!("the bridge refused {}: error {code:#04x}", hex(m));
                    return Err(Fail::Away);
                }
                Incoming::Event(e) => self.keep(e),
                Incoming::Other => {}
            }
        }
        Err(Fail::Timeout)
    }

    fn keep(&mut self, e: Event) {
        if let Event::Feature {
            index,
            function,
            data,
        } = &e
        {
            self.gate.observe_event(*index, *function, data);
        }
        self.events.push_back(e);
    }

    /// A direct request to the device itself (the receiver, or the cable's own
    /// features): asked again once when nothing comes (section 5).
    pub(super) fn direct(
        &mut self,
        index: u8,
        function: u8,
        params: &[u8],
    ) -> Result<Vec<u8>, Fail> {
        let m = [&[index, fs(function)][..], params].concat();
        match self.exchange(&m, DIRECT_WAIT) {
            Err(Fail::Timeout) => self.exchange(&m, DIRECT_WAIT),
            r => r,
        }
    }

    /// How many headsets the bridge counts: 1 on, 0 off (section 4.3).
    pub(super) fn status(&mut self) -> Result<u16, Fail> {
        let bridge = self.gate.bridge().ok_or(Fail::Away)?;
        let data = self.direct(bridge, 0, &[])?;
        // A short answer counts as none: nothing more goes to the headset then.
        Ok(data
            .get(2..4)
            .map_or(0, |c| u16::from_be_bytes([c[0], c[1]])))
    }

    /// A request to the headset's feature at `index`: through the bridge, or
    /// directly on the cable. After a timeout the bridge says whether the headset
    /// is still there; if it is, the request goes once more, and a second timeout
    /// means it has gone (section 5). Every request Candela sends may go twice:
    /// the second of two equal writes changes nothing (battery protection answers
    /// it with error 0x0B).
    pub(super) fn headset(
        &mut self,
        index: u8,
        function: u8,
        params: &[u8],
    ) -> Result<Vec<u8>, Fail> {
        let Some(bridge) = self.gate.bridge() else {
            return self.direct(index, function, params);
        };
        let inner = [&[0x00, index, fs(function)][..], params].concat();
        let len = u16::try_from(inner.len()).unwrap_or(u16::MAX);
        let m = [&[bridge, fs(1)][..], &len.to_be_bytes(), &inner].concat();
        let mut retried = false;
        loop {
            match self.exchange(&m, BRIDGED_WAIT) {
                // The retry timed out too: gone, without asking the bridge again.
                Err(Fail::Timeout) if retried => return Err(Fail::Away),
                Err(Fail::Timeout) => match self.status()? {
                    0 => return Err(Fail::Away),
                    _ => retried = true,
                },
                // The receiver's own refusal (error 0x0B on the bridge index): no
                // headset, unless the bridge still counts one; then only this
                // request failed (not described: question 18).
                Err(Fail::Away) => {
                    return match self.status()? {
                        0 => Err(Fail::Away),
                        _ => Err(Fail::Error(0x0B)),
                    };
                }
                r => return r,
            }
        }
    }

    /// Reads what came in while nothing was asked, without waiting.
    pub(super) fn poll(&mut self) -> Result<(), Fail> {
        let now = self.clock.now();
        while let Some(msg) = self.read(now)? {
            if let Incoming::Event(e) = self.classify(&[], &msg) {
                self.keep(e);
            }
        }
        Ok(())
    }

    /// The oldest event not handled yet.
    pub(super) fn next_event(&mut self) -> Option<Event> {
        self.events.pop_front()
    }

    /// Drops the events of the feature at `index` with `function` not handled
    /// yet: an answer read after them says the same, and is newer.
    pub(super) fn drop_events(&mut self, index: u8, function: u8) {
        self.events.retain(|e| {
            !matches!(e, Event::Feature { index: i, function: f, .. } if *i == index && *f == function)
        });
    }

    /// Drops what came before the open: answers to nobody, stale events.
    pub(super) fn drain(&mut self) {
        let now = self.clock.now();
        while let Ok(Some(_)) = self.read(now) {}
    }
}

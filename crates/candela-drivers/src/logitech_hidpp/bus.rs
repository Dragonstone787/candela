//! One HID interface: the handles, the gate every report passes, requests with
//! their retries, the window of per-key writes and the frame end (sections 5, 7
//! and 8 of `docs/protocols/logitech-hidpp.md`).

use super::protocol::{self, Gate, Incoming, SHORT};
use crate::hid_util::{HidIo, classify};
use candela_core::DeviceError;
use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long Candela waits for a reply, on a cable and through a receiver
/// (Candela's choice, section 8). One retry follows a timeout.
pub(super) const REPLY: Duration = Duration::from_millis(500);
/// Back-off after a busy answer (error 8), Solaar's steps.
const BUSY: [u64; 3] = [30, 60, 90];
/// Stale reports dropped at open, and the most read in one poll.
pub(super) const DRAIN: usize = 64;
/// Polling a busy frame end: every 10 ms, every 3 ms near the frame's deadline.
const FRAME_END_POLL: Duration = Duration::from_millis(10);
const FRAME_END_POLL_LATE: Duration = Duration::from_millis(3);
/// Busy frame ends in a row after which the device counts as asleep (OpenRGB's rule).
pub(super) const BUSY_FRAME_ENDS: u32 = 5;
/// Requests in a row without an answer after which a device counts as offline.
pub(super) const OFFLINE_AFTER: u32 = 5;
/// Per-key writes that may wait for their replies at once (section 7).
pub(super) const WINDOW_MAX: usize = 8;
pub(super) const WINDOW_MIN: usize = 2;
/// Two collections (Windows): how long one is listened to before the other.
const SLICE: Duration = Duration::from_millis(5);

/// Time, and waiting; tests swap in a manual clock that only moves when the
/// driver waits.
#[derive(Clone, Default)]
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

    /// A read waited `d` for nothing: the manual clock moves on by as much.
    fn passed(&self, d: Duration) {
        if let Some(t) = &self.0 {
            *t.lock().unwrap_or_else(|e| e.into_inner()) += d;
        }
    }
}

/// Why a request got no reply.
#[derive(Debug)]
pub(super) enum Fail {
    /// The gate refused it; nothing was sent.
    Refused(String),
    /// The handle failed (the device was unplugged, say).
    Io(DeviceError),
    /// Nothing came, also after the retry.
    Timeout,
    /// A HID++ 2.0 error from the device.
    Error2(u8),
    /// A HID++ 1.0 error from the receiver: 9 asleep, 8 empty slot, 1 HID++ 1.0 device.
    Error1(u8),
    /// The frame end stayed busy: the device is going to sleep.
    Asleep,
}

impl fmt::Display for Fail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Fail::Refused(why) => write!(f, "{why}"),
            Fail::Io(e) => write!(f, "{e}"),
            Fail::Timeout => write!(f, "no reply"),
            Fail::Error2(c) => write!(f, "error {c} ({})", protocol::error_text(*c)),
            Fail::Error1(c) => write!(f, "receiver error {c}"),
            Fail::Asleep => write!(f, "the device kept answering busy"),
        }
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

/// What a window of per-key writes achieved: which got their reply, and how many
/// replies went missing.
#[derive(Debug, Default)]
pub(super) struct Burst {
    pub done: Vec<bool>,
    pub lost: usize,
}

/// One write of a window that waits for its reply.
struct Flight {
    at: usize,
    sent: Instant,
    resent: bool,
    busy: usize,
}

/// The HID interface: the long collection (everything, on Linux) and, on Windows,
/// a receiver's separate short collection.
pub(super) struct Bus<I> {
    long: I,
    short: Option<I>,
    pub(super) gate: Gate,
    pub(super) clock: Clock,
    /// The last ping byte sent; the next differs.
    ping: u8,
    /// Events and notifications read while waiting for replies, oldest first.
    events: VecDeque<Vec<u8>>,
    /// Requests in a row that got no answer, per device index.
    misses: HashMap<u8, u32>,
}

impl<I: HidIo> Bus<I> {
    pub(super) fn new(long: I, short: Option<I>, gate: Gate, clock: Clock) -> Self {
        Self {
            long,
            short,
            gate,
            clock,
            // The first ping byte is 0x5A, as in golden packets 1 and 2.
            ping: 0x59,
            events: VecDeque::new(),
            misses: HashMap::new(),
        }
    }

    /// Writes `m` if the gate lets it out: the only way anything reaches the
    /// device.
    pub(super) fn send(&mut self, m: &[u8]) -> Result<(), Fail> {
        self.gate.check(m).map_err(Fail::Refused)?;
        let io = match (m[0], self.short.as_mut()) {
            (SHORT, Some(short)) => short,
            _ => &mut self.long,
        };
        match io.write(m).map_err(classify) {
            Ok(_) => Ok(()),
            // Windows: the device didn't take the report in time.
            Err(DeviceError::Timeout) => Err(Fail::Timeout),
            Err(e) => Err(Fail::Io(e)),
        }
    }

    /// The next input report, or `None` when nothing came before `deadline`.
    fn read(&mut self, deadline: Instant) -> Result<Option<Vec<u8>>, Fail> {
        let mut buf = [0u8; 64];
        loop {
            let left = deadline.saturating_duration_since(self.clock.now());
            let Some(short) = self.short.as_mut() else {
                return match self
                    .long
                    .read_timeout(&mut buf, millis(left))
                    .map_err(classify)
                {
                    Ok(n) => Ok(Some(buf[..n].to_vec())),
                    Err(DeviceError::Timeout) => {
                        self.clock.passed(left);
                        Ok(None)
                    }
                    Err(e) => Err(Fail::Io(e)),
                };
            };
            // Two collections: replies arrive on the one that declares their id.
            let slice = left.min(SLICE);
            for (io, wait) in [(&mut self.long, slice), (short, Duration::ZERO)] {
                match io.read_timeout(&mut buf, millis(wait)).map_err(classify) {
                    Ok(n) => return Ok(Some(buf[..n].to_vec())),
                    Err(DeviceError::Timeout) => {}
                    Err(e) => return Err(Fail::Io(e)),
                }
            }
            self.clock.passed(slice);
            if left.is_zero() {
                return Ok(None);
            }
        }
    }

    /// Sends `m` once and waits for its answer; events read meanwhile are kept.
    fn exchange(&mut self, m: &[u8]) -> Result<Vec<u8>, Fail> {
        self.send(m)?;
        let deadline = self.clock.now() + REPLY;
        while let Some(msg) = self.read(deadline)? {
            match protocol::classify(m, &msg) {
                Incoming::Reply => return Ok(msg),
                Incoming::Error2(c) => return Err(Fail::Error2(c)),
                Incoming::Error1(c) => return Err(Fail::Error1(c)),
                Incoming::Event => self.events.push_back(msg),
                Incoming::Other => {}
            }
        }
        Err(Fail::Timeout)
    }

    /// A request and its reply, with the retries of sections 5 and 8: once more
    /// after a timeout or error 1, after 30, 60 and 90 ms while busy.
    pub(super) fn request(&mut self, m: &[u8]) -> Result<Vec<u8>, Fail> {
        self.request_with(|_| m.to_vec())
    }

    /// [`Bus::request`] with the message built afresh for each attempt (pings).
    fn request_with(
        &mut self,
        mut build: impl FnMut(&mut Self) -> Vec<u8>,
    ) -> Result<Vec<u8>, Fail> {
        let mut retried = false;
        let mut busy = 0;
        loop {
            let m = build(self);
            let dev = m[1];
            match self.exchange(&m) {
                Ok(reply) => {
                    self.misses.remove(&dev);
                    return Ok(reply);
                }
                Err(Fail::Error2(8) | Fail::Error1(7)) if busy < BUSY.len() => {
                    self.clock.sleep(Duration::from_millis(BUSY[busy]));
                    busy += 1;
                }
                Err(Fail::Timeout | Fail::Error2(1)) if !retried => retried = true,
                Err(Fail::Timeout) => {
                    *self.misses.entry(dev).or_default() += 1;
                    return Err(Fail::Timeout);
                }
                Err(e) => {
                    if matches!(e, Fail::Error2(_)) {
                        // The device answered: its link works.
                        self.misses.remove(&dev);
                    }
                    return Err(e);
                }
            }
        }
    }

    /// Requests in a row that device `dev` didn't answer.
    pub(super) fn misses(&self, dev: u8) -> u32 {
        self.misses.get(&dev).copied().unwrap_or(0)
    }

    /// Root function 1 with a fresh ping byte: the protocol number and the target
    /// software bits.
    pub(super) fn ping(&mut self, dev: u8) -> Result<(u8, u8), Fail> {
        let reply = self.request_with(|bus| {
            bus.ping = if bus.ping == 0xFF { 1 } else { bus.ping + 1 };
            protocol::ping(dev, bus.ping)
        })?;
        Ok((reply[4], reply[5]))
    }

    /// Where `feature` sits on `dev` (root function 0), learned by the gate;
    /// `None` when it is absent, hidden or engineering, or the lookup is refused.
    pub(super) fn find(&mut self, dev: u8, feature: u16) -> Result<Option<(u8, u8)>, Fail> {
        match self.request(&protocol::find_feature(dev, feature)) {
            Ok(reply) => Ok(protocol::lookup(&reply).map(|(index, version)| {
                self.gate.learn(dev, index, feature);
                self.gate.learn_version(dev, index, version);
                (index, version)
            })),
            Err(Fail::Error2(_)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Per-key colour writes with up to `window` waiting for their replies at once.
    /// A write whose reply doesn't come in time is sent once more; a busy one is
    /// sent again after the back-off. Stops at the first other error, with what was
    /// done so far.
    pub(super) fn burst(
        &mut self,
        msgs: &[Vec<u8>],
        window: usize,
    ) -> Result<Burst, (Fail, Burst)> {
        let mut out = Burst {
            done: vec![false; msgs.len()],
            lost: 0,
        };
        let mut next = 0;
        let mut flight: VecDeque<Flight> = VecDeque::new();
        let mut again: VecDeque<(usize, bool, usize)> = VecDeque::new();
        loop {
            while flight.len() < window.max(1) {
                let (at, resent, busy) = match again.pop_front() {
                    Some(r) => r,
                    None if next < msgs.len() => {
                        next += 1;
                        (next - 1, false, 0)
                    }
                    None => break,
                };
                if let Err(e) = self.send(&msgs[at]) {
                    return Err((e, out));
                }
                let sent = self.clock.now();
                flight.push_back(Flight {
                    at,
                    sent,
                    resent,
                    busy,
                });
            }
            let Some(oldest) = flight.front() else {
                return Ok(out);
            };
            let msg = match self.read(oldest.sent + REPLY) {
                Ok(Some(msg)) => msg,
                Ok(None) => {
                    // The oldest write's reply went missing.
                    if let Some(f) = flight.pop_front() {
                        out.lost += 1;
                        if !f.resent {
                            again.push_back((f.at, true, f.busy));
                        }
                    }
                    continue;
                }
                Err(e) => return Err((e, out)),
            };
            let hit = flight.iter().position(|f| {
                let req = &msgs[f.at];
                match protocol::classify(req, &msg) {
                    Incoming::Reply => protocol::echoes(req, &msg),
                    Incoming::Error2(_) | Incoming::Error1(_) => true,
                    Incoming::Event | Incoming::Other => false,
                }
            });
            let Some(i) = hit else {
                if protocol::is_event(&msg) {
                    self.events.push_back(msg);
                }
                continue;
            };
            let Some(f) = flight.remove(i) else {
                continue;
            };
            match protocol::classify(&msgs[f.at], &msg) {
                Incoming::Reply => out.done[f.at] = true,
                Incoming::Error2(8) | Incoming::Error1(7) if f.busy < BUSY.len() => {
                    self.clock.sleep(Duration::from_millis(BUSY[f.busy]));
                    again.push_front((f.at, f.resent, f.busy + 1));
                }
                Incoming::Error2(c) => return Err((Fail::Error2(c), out)),
                Incoming::Error1(c) => return Err((Fail::Error1(c), out)),
                Incoming::Event | Incoming::Other => {}
            }
        }
    }

    /// The frame end of a per-key frame. While the device answers busy it is still
    /// applying the writes: asked again every 10 ms (3 ms once `deadline` is near),
    /// until [`BUSY_FRAME_ENDS`] busy answers in a row, counted across frames in
    /// `busy_in_row`, say the device is going to sleep. Section 7 defines neither
    /// the deadline (the caller passes the frame's start plus one frame period) nor
    /// whether the count spans frames (open question 29).
    pub(super) fn frame_end(
        &mut self,
        m: &[u8],
        deadline: Instant,
        busy_in_row: &mut u32,
    ) -> Result<(), Fail> {
        let mut retried = false;
        loop {
            match self.exchange(m) {
                Ok(_) => {
                    *busy_in_row = 0;
                    self.misses.remove(&m[1]);
                    return Ok(());
                }
                Err(Fail::Error2(8)) => {
                    *busy_in_row += 1;
                    if *busy_in_row >= BUSY_FRAME_ENDS {
                        return Err(Fail::Asleep);
                    }
                    let late = self.clock.now() + FRAME_END_POLL >= deadline;
                    self.clock.sleep(if late {
                        FRAME_END_POLL_LATE
                    } else {
                        FRAME_END_POLL
                    });
                }
                Err(Fail::Timeout | Fail::Error2(1)) if !retried => retried = true,
                Err(Fail::Timeout) => {
                    *self.misses.entry(m[1]).or_default() += 1;
                    return Err(Fail::Timeout);
                }
                Err(e) => return Err(e),
            }
        }
    }

    /// Drops up to [`DRAIN`] reports already waiting (section 7, step 2).
    pub(super) fn drain(&mut self) {
        let now = self.clock.now();
        for _ in 0..DRAIN {
            if !matches!(self.read(now), Ok(Some(_))) {
                break;
            }
        }
    }

    /// Reads what is waiting without blocking, keeping events and notifications.
    pub(super) fn poll(&mut self) -> Result<(), Fail> {
        for _ in 0..DRAIN {
            let now = self.clock.now();
            match self.read(now)? {
                Some(msg) if protocol::is_event(&msg) => self.events.push_back(msg),
                Some(_) => {}
                None => break,
            }
        }
        Ok(())
    }

    /// The events and notifications collected so far, oldest first.
    pub(super) fn take_events(&mut self) -> Vec<Vec<u8>> {
        self.events.drain(..).collect()
    }
}

/// Whole milliseconds for hidapi's timeout.
fn millis(d: Duration) -> i32 {
    d.as_millis().min(i32::MAX as u128) as i32
}

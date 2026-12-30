//! A scripted LCD for tests: implements [`HidIo`], [`BulkIo`] and [`Clock`] over one
//! shared state, records every write, read and sleep in order, and answers writes
//! through a responder closure, so a test can play the device's side of a protocol
//! (acknowledgements, stalls, silence) and then check the exact bytes and pacing.
//!
//! Time is virtual: sleeps and read timeouts advance it instantly.

use super::{BulkIo, HidIo};
use crate::clock::Clock;
use candela_core::{DeviceError, DeviceResult};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// One thing that happened on the mock, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    HidWrite(Vec<u8>),
    /// `data` is `None` when the read timed out.
    HidRead {
        timeout: Duration,
        data: Option<Vec<u8>>,
    },
    BulkWrite {
        endpoint: u8,
        data: Vec<u8>,
        timeout: Duration,
    },
    BulkRead {
        endpoint: u8,
        timeout: Duration,
        data: Option<Vec<u8>>,
    },
    ClearHalt(u8),
    Reopen,
    Sleep(Duration),
}

/// Data the device sends back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    /// An HID input report (report id first).
    Hid(Vec<u8>),
    /// A transfer on the bulk IN endpoint.
    Bulk(Vec<u8>),
}

/// How an injected failure looks to the driver.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fail {
    Timeout,
    Stall,
    Disconnected,
    /// The write is cut off after this many bytes (returned as a short count).
    Short(usize),
}

impl Fail {
    fn error(self) -> DeviceError {
        match self {
            Fail::Timeout | Fail::Short(_) => DeviceError::Timeout,
            Fail::Stall => DeviceError::Protocol("endpoint stalled".into()),
            Fail::Disconnected => DeviceError::Disconnected,
        }
    }
}

type Responder = Box<dyn FnMut(&Event) -> Vec<Reply> + Send>;

#[derive(Default)]
struct State {
    events: Vec<Event>,
    hid_in: VecDeque<Vec<u8>>,
    bulk_in: VecDeque<Vec<u8>>,
    elapsed: Duration,
    responder: Option<Responder>,
    bulk_write_failures: VecDeque<Fail>,
    hid_write_failures: VecDeque<Fail>,
    reopen_failures: VecDeque<Fail>,
}

/// The shared scripted device. Clone it freely: all clones see the same state.
#[derive(Clone)]
pub struct MockBus {
    state: Arc<Mutex<State>>,
    base: Instant,
}

impl Default for MockBus {
    fn default() -> Self {
        Self::new()
    }
}

impl MockBus {
    pub fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(State::default())),
            base: Instant::now(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// An HID handle for a driver.
    pub fn hid(&self) -> MockHid {
        MockHid { bus: self.clone() }
    }

    /// A bulk handle for a driver.
    pub fn bulk(&self) -> MockBulk {
        MockBulk { bus: self.clone() }
    }

    /// The virtual clock.
    pub fn clock(&self) -> Arc<dyn Clock> {
        Arc::new(MockClock { bus: self.clone() })
    }

    /// Sets the device's behaviour: called for every write, returns the replies to queue.
    pub fn respond(&self, f: impl FnMut(&Event) -> Vec<Reply> + Send + 'static) {
        self.lock().responder = Some(Box::new(f));
    }

    /// Queues an HID input report.
    pub fn push_hid(&self, report: impl Into<Vec<u8>>) {
        self.lock().hid_in.push_back(report.into());
    }

    /// Queues a bulk IN transfer.
    pub fn push_bulk(&self, data: impl Into<Vec<u8>>) {
        self.lock().bulk_in.push_back(data.into());
    }

    /// The next `n` bulk writes fail like `fail`.
    pub fn fail_bulk_writes(&self, n: usize, fail: Fail) {
        self.lock().bulk_write_failures.extend(std::iter::repeat_n(fail, n));
    }

    /// The next `n` HID writes fail like `fail`.
    pub fn fail_hid_writes(&self, n: usize, fail: Fail) {
        self.lock().hid_write_failures.extend(std::iter::repeat_n(fail, n));
    }

    /// The next `n` reopen attempts fail like `fail`.
    pub fn fail_reopens(&self, n: usize, fail: Fail) {
        self.lock().reopen_failures.extend(std::iter::repeat_n(fail, n));
    }

    pub fn events(&self) -> Vec<Event> {
        self.lock().events.clone()
    }

    pub fn clear_events(&self) {
        self.lock().events.clear();
    }

    /// Every HID report written, in order.
    pub fn hid_writes(&self) -> Vec<Vec<u8>> {
        self.lock()
            .events
            .iter()
            .filter_map(|e| match e {
                Event::HidWrite(d) => Some(d.clone()),
                _ => None,
            })
            .collect()
    }

    /// Every bulk write as `(endpoint, data)`, in order (including failed attempts).
    pub fn bulk_writes(&self) -> Vec<(u8, Vec<u8>)> {
        self.lock()
            .events
            .iter()
            .filter_map(|e| match e {
                Event::BulkWrite { endpoint, data, .. } => Some((*endpoint, data.clone())),
                _ => None,
            })
            .collect()
    }

    /// Every sleep, in order.
    pub fn sleeps(&self) -> Vec<Duration> {
        self.lock()
            .events
            .iter()
            .filter_map(|e| match e {
                Event::Sleep(d) => Some(*d),
                _ => None,
            })
            .collect()
    }

    /// Virtual time passed since the bus was created.
    pub fn elapsed(&self) -> Duration {
        self.lock().elapsed
    }

    /// Unread HID input reports.
    pub fn pending_hid(&self) -> usize {
        self.lock().hid_in.len()
    }

    /// Logs a write and runs the responder outside the lock.
    fn record_write(&self, event: Event) {
        let responder = {
            let mut s = self.lock();
            s.events.push(event.clone());
            s.responder.take()
        };
        if let Some(mut f) = responder {
            let replies = f(&event);
            let mut s = self.lock();
            for r in replies {
                match r {
                    Reply::Hid(d) => s.hid_in.push_back(d),
                    Reply::Bulk(d) => s.bulk_in.push_back(d),
                }
            }
            if s.responder.is_none() {
                s.responder = Some(f);
            }
        }
    }
}

/// [`HidIo`] side of a [`MockBus`].
pub struct MockHid {
    bus: MockBus,
}

impl HidIo for MockHid {
    fn write(&mut self, report: &[u8]) -> DeviceResult<()> {
        let fail = self.bus.lock().hid_write_failures.pop_front();
        if let Some(f) = fail {
            self.bus.lock().events.push(Event::HidWrite(report.to_vec()));
            return Err(f.error());
        }
        self.bus.record_write(Event::HidWrite(report.to_vec()));
        Ok(())
    }

    fn read(&mut self, buf: &mut [u8], timeout: Duration) -> DeviceResult<usize> {
        let mut s = self.bus.lock();
        match s.hid_in.pop_front() {
            Some(d) => {
                let n = d.len().min(buf.len());
                buf[..n].copy_from_slice(&d[..n]);
                s.events.push(Event::HidRead {
                    timeout,
                    data: Some(d),
                });
                Ok(n)
            }
            None => {
                s.elapsed += timeout;
                s.events.push(Event::HidRead {
                    timeout,
                    data: None,
                });
                Err(DeviceError::Timeout)
            }
        }
    }
}

/// [`BulkIo`] side of a [`MockBus`].
pub struct MockBulk {
    bus: MockBus,
}

impl BulkIo for MockBulk {
    fn write(&mut self, endpoint: u8, data: &[u8], timeout: Duration) -> DeviceResult<usize> {
        let event = Event::BulkWrite {
            endpoint,
            data: data.to_vec(),
            timeout,
        };
        let fail = self.bus.lock().bulk_write_failures.pop_front();
        match fail {
            Some(Fail::Short(n)) => {
                self.bus.lock().events.push(event);
                Ok(n.min(data.len()))
            }
            Some(f) => {
                let mut s = self.bus.lock();
                s.events.push(event);
                if f == Fail::Timeout {
                    s.elapsed += timeout;
                }
                Err(f.error())
            }
            None => {
                self.bus.record_write(event);
                Ok(data.len())
            }
        }
    }

    fn read(&mut self, endpoint: u8, buf: &mut [u8], timeout: Duration) -> DeviceResult<usize> {
        let mut s = self.bus.lock();
        match s.bulk_in.pop_front() {
            Some(d) => {
                let n = d.len().min(buf.len());
                buf[..n].copy_from_slice(&d[..n]);
                s.events.push(Event::BulkRead {
                    endpoint,
                    timeout,
                    data: Some(d),
                });
                Ok(n)
            }
            None => {
                s.elapsed += timeout;
                s.events.push(Event::BulkRead {
                    endpoint,
                    timeout,
                    data: None,
                });
                Err(DeviceError::Timeout)
            }
        }
    }

    fn clear_halt(&mut self, endpoint: u8) -> DeviceResult<()> {
        self.bus.lock().events.push(Event::ClearHalt(endpoint));
        Ok(())
    }

    fn reopen(&mut self) -> DeviceResult<()> {
        let mut s = self.bus.lock();
        s.events.push(Event::Reopen);
        match s.reopen_failures.pop_front() {
            Some(f) => Err(f.error()),
            None => Ok(()),
        }
    }
}

/// [`Clock`] side of a [`MockBus`].
struct MockClock {
    bus: MockBus,
}

impl Clock for MockClock {
    fn now(&self) -> Instant {
        self.bus.base + self.bus.lock().elapsed
    }

    fn sleep(&self, d: Duration) {
        let mut s = self.bus.lock();
        s.elapsed += d;
        s.events.push(Event::Sleep(d));
    }

    /// One virtual sleep (a single [`Event::Sleep`]) unless `stop` is already true.
    fn sleep_unless(&self, d: Duration, stop: &dyn Fn() -> bool) -> bool {
        if stop() {
            return false;
        }
        self.sleep(d);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn responder_answers_writes_and_time_is_virtual() {
        let bus = MockBus::new();
        bus.respond(|e| match e {
            Event::HidWrite(d) if d[1] == 0x10 => vec![Reply::Hid(vec![0xee, 0x10])],
            _ => vec![],
        });
        let mut hid = bus.hid();
        let clock = bus.clock();
        let t0 = clock.now();
        hid.write(&[0xec, 0x10]).unwrap();
        let mut buf = [0u8; 8];
        assert_eq!(hid.read(&mut buf, Duration::from_millis(50)).unwrap(), 2);
        assert_eq!(&buf[..2], &[0xee, 0x10]);
        assert!(matches!(
            hid.read(&mut buf, Duration::from_millis(50)),
            Err(DeviceError::Timeout)
        ));
        clock.sleep(Duration::from_millis(5));
        assert_eq!(clock.now() - t0, Duration::from_millis(55));
        assert_eq!(bus.sleeps(), vec![Duration::from_millis(5)]);
        assert!(clock.sleep_unless(Duration::from_secs(10), &|| false));
        assert!(!clock.sleep_unless(Duration::from_secs(10), &|| true));
        assert_eq!(bus.sleeps(), vec![Duration::from_millis(5), Duration::from_secs(10)]);
        assert_eq!(bus.hid_writes(), vec![vec![0xec, 0x10]]);
    }

    #[test]
    fn injected_failures() {
        let bus = MockBus::new();
        bus.fail_bulk_writes(1, Fail::Stall);
        bus.fail_bulk_writes(1, Fail::Short(3));
        let mut b = bus.bulk();
        assert!(b.write(1, &[1, 2, 3, 4], Duration::from_secs(1)).is_err());
        assert_eq!(b.write(1, &[1, 2, 3, 4], Duration::from_secs(1)).unwrap(), 3);
        assert_eq!(b.write(1, &[1, 2, 3, 4], Duration::from_secs(1)).unwrap(), 4);
        assert_eq!(bus.bulk_writes().len(), 3);
        bus.fail_reopens(1, Fail::Disconnected);
        assert!(matches!(b.reopen(), Err(DeviceError::Disconnected)));
        assert!(b.reopen().is_ok());
    }
}

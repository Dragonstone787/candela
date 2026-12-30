//! Replays a recorded HID trace as the device's side of a [`MockBus`], so a test
//! can check that a screen driver still sends exactly the recorded reports. The
//! traces are the lighting drivers' JSON lines
//! (`candela_drivers::hid_util::TraceStep`): recordings of today's mocks, kept as
//! regression traces, or later of real hardware. [`record`] turns a run on a mock
//! bus into such a trace.
//!
//! The device behaves like the drivers' `ReplayIo`, which does the checking:
//! inputs recorded before the first write wait from the start, those recorded after
//! a write once the driver has written it, and reads time out (in the bus's virtual
//! time) when nothing is waiting. Only output and input reports apply: the LCD
//! drivers' HID trait has no feature reports, and bulk transfers are not part of
//! the format.

use super::mock::{Event, MockBus, Reply};
use candela_drivers::hid_util::{HidIo as DriverHidIo, ReplayIo};
pub use candela_drivers::hid_util::{TraceDir, TraceStep, parse_trace, trace_lines};

/// A trace playing on a [`MockBus`]; [`Replay::finish`] tells whether the driver
/// wrote exactly what was recorded.
pub struct Replay {
    device: ReplayIo,
}

impl Replay {
    /// Makes `steps` the device behind `bus` (its responder): every HID write is
    /// checked against the trace and answered with the inputs recorded after it.
    pub fn attach(bus: &MockBus, steps: Vec<TraceStep>) -> Self {
        let device = ReplayIo::new(steps);
        for report in device.take_inputs() {
            bus.push_hid(report);
        }
        let mut answering = device.clone();
        bus.respond(move |event| match event {
            Event::HidWrite(data) => {
                // A difference is kept for `finish`; the mock's write succeeds anyway.
                let _ = DriverHidIo::write(&mut answering, data);
                answering
                    .take_inputs()
                    .into_iter()
                    .map(Reply::Hid)
                    .collect()
            }
            _ => Vec::new(),
        });
        Self { device }
    }

    /// `Ok` when the driver wrote every recorded report and nothing else, in order;
    /// otherwise the first difference.
    pub fn finish(&self) -> Result<(), String> {
        self.device.finish()
    }
}

/// The trace of a run on a [`MockBus`]: HID writes as `out`, HID reads that returned
/// a report as `in`. Bulk transfers and sleeps are left out.
pub fn record(events: &[Event]) -> Vec<TraceStep> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::HidWrite(data) => Some(TraceStep::new(TraceDir::Out, data.clone())),
            Event::HidRead {
                data: Some(data), ..
            } => Some(TraceStep::new(TraceDir::In, data.clone())),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport::HidIo;
    use std::time::Duration;

    fn step(dir: TraceDir, data: &[u8]) -> TraceStep {
        TraceStep::new(dir, data.to_vec())
    }

    #[test]
    fn a_recorded_run_replays_and_differences_are_named() {
        // A device that greets, then answers 0x10 with 0x11.
        let trace = vec![
            step(TraceDir::In, &[0xEE, 0x01]),
            step(TraceDir::Out, &[0xEC, 0x10]),
            step(TraceDir::In, &[0xEE, 0x11]),
            step(TraceDir::Out, &[0xEC, 0x20]),
        ];
        let run = |bus: &MockBus, second: u8| {
            let mut hid = bus.hid();
            let mut buf = [0u8; 8];
            let greeting = hid
                .read(&mut buf, Duration::from_millis(10))
                .map(|n| buf[..n].to_vec());
            hid.write(&[0xEC, 0x10]).unwrap();
            let reply = hid
                .read(&mut buf, Duration::from_millis(10))
                .map(|n| buf[..n].to_vec());
            // Silence after the last reply, in virtual time.
            assert!(hid.read(&mut buf, Duration::from_millis(10)).is_err());
            hid.write(&[0xEC, second]).unwrap();
            (greeting.unwrap(), reply.unwrap())
        };
        let bus = MockBus::new();
        let replay = Replay::attach(&bus, trace.clone());
        assert_eq!(run(&bus, 0x20), (vec![0xEE, 0x01], vec![0xEE, 0x11]));
        replay.finish().unwrap();
        // What was replayed records as the same trace.
        assert_eq!(record(&bus.events()), trace);

        let bus = MockBus::new();
        let replay = Replay::attach(&bus, trace);
        run(&bus, 0x21);
        let e = replay.finish().unwrap_err();
        assert!(
            e.contains("step 4") && e.contains("ec20") && e.contains("ec21"),
            "{e}"
        );
    }
}

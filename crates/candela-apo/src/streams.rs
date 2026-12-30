//! Which of the plugin's instances are locked now in this audio engine, by
//! flow, slot and endpoint, plain Rust: what the status reports as `streams`.
//!
//! In the endpoint slot there is one instance per microphone, whatever the
//! number of recording apps (every shared-mode stream, raw ones included, runs
//! through it). In the stream slot there is one per app's stream that isn't raw
//! (docs/protocols/windows-capture-apo.md, section 2.3), all writing the same
//! status value: the count says how many recordings run through the effects,
//! and lets an instance that stops leave the status to the others still
//! running. Counted at lock and unlock (never in the processing call), under a
//! lock of its own.

use crate::ids::{Flow, Slot};
use std::sync::{Mutex, PoisonError};

static LOCKED: Mutex<Vec<(Flow, Slot, String)>> = Mutex::new(Vec::new());

/// One locked instance, counted while it lives.
pub struct Locked {
    flow: Flow,
    slot: Slot,
    endpoint: String,
}

impl Locked {
    pub fn new(flow: Flow, slot: Slot, endpoint: &str) -> Locked {
        LOCKED.lock().unwrap_or_else(PoisonError::into_inner).push((flow, slot, endpoint.to_string()));
        Locked { flow, slot, endpoint: endpoint.to_string() }
    }
}

impl Drop for Locked {
    fn drop(&mut self) {
        let mut all = LOCKED.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(i) = all.iter().position(|(f, s, e)| *f == self.flow && *s == self.slot && *e == self.endpoint) {
            all.swap_remove(i);
        }
    }
}

/// The instances of `flow`'s `slot` locked on `endpoint` now.
pub fn count(flow: Flow, slot: Slot, endpoint: &str) -> u64 {
    LOCKED.lock().unwrap_or_else(PoisonError::into_inner).iter().filter(|(f, s, e)| *f == flow && *s == slot && e == endpoint).count() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locked_instances_are_counted_by_endpoint_and_slot() {
        let mic = "{11111111-0000-4000-8000-000000000001}";
        let other = "{11111111-0000-4000-8000-000000000002}";
        assert_eq!(count(Flow::Capture, Slot::Stream, mic), 0);
        let a = Locked::new(Flow::Capture, Slot::Stream, mic);
        let b = Locked::new(Flow::Capture, Slot::Stream, mic);
        let c = Locked::new(Flow::Capture, Slot::Endpoint, mic);
        let d = Locked::new(Flow::Capture, Slot::Stream, other);
        assert_eq!(count(Flow::Capture, Slot::Stream, mic), 2);
        assert_eq!(count(Flow::Capture, Slot::Endpoint, mic), 1);
        assert_eq!(count(Flow::Render, Slot::Stream, mic), 0);
        drop(a);
        assert_eq!(count(Flow::Capture, Slot::Stream, mic), 1);
        drop((b, c, d));
        assert_eq!(count(Flow::Capture, Slot::Stream, mic), 0);
        assert_eq!(count(Flow::Capture, Slot::Stream, other), 0);
    }
}

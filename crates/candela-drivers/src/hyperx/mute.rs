//! The mute state of the QuadCast 2 and QuadCast 2 S (section 10.1), read from
//! the microphone's audio device: report `77 06 SS` on its vendor collection
//! (usage page FFC0), SS 01 muted, 00 not. Nothing is ever written to that
//! device: the handle is kept behind [`InputOnly`], which can only read.

use candela_core::{DeviceError, DeviceResult};

/// The audio device's collection that carries the report.
pub(super) const PAGE: u16 = 0xFFC0;
/// Reports read in one look at most.
const READS: usize = 16;

/// A HID handle that can only be read.
pub(super) trait InputOnly: Send {
    /// Reads one input report, waiting at most `timeout_ms` (0: not at all).
    fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize>;
}

impl InputOnly for crate::hid_util::HidHandle {
    fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
        crate::hid_util::HidIo::read_timeout(self, buf, timeout_ms)
    }
}

/// The mute state in `report`, if it is a mute report (the whole state, not a
/// toggle).
pub(super) fn parse(report: &[u8]) -> Option<bool> {
    match report {
        [0x77, 0x06, 0x00, ..] => Some(false),
        [0x77, 0x06, 0x01, ..] => Some(true),
        _ => None,
    }
}

/// The audio device's reports, as far as the mute state goes. No request for the
/// state is known: it is known from the first change the microphone reports.
pub(super) struct Mute {
    input: Option<Box<dyn InputOnly>>,
    muted: bool,
}

impl Mute {
    pub fn new(input: Box<dyn InputOnly>) -> Self {
        Self {
            input: Some(input),
            muted: false,
        }
    }

    pub fn muted(&self) -> bool {
        self.muted
    }

    /// Reads what the microphone reported since the last look, without waiting.
    /// Returns whether the state changed. A handle that fails is dropped: the
    /// lights then follow Candela's colours only.
    pub fn look(&mut self) -> bool {
        let Some(input) = self.input.as_mut() else {
            return false;
        };
        let before = self.muted;
        let mut buf = [0u8; 64];
        for _ in 0..READS {
            match input.read_timeout(&mut buf, 0) {
                Ok(n) => {
                    if let Some(m) = parse(&buf[..n.min(buf.len())]) {
                        self.muted = m;
                    }
                }
                Err(DeviceError::Timeout) => break,
                Err(e) => {
                    tracing::warn!("HyperX microphone: its mute state can't be read any more: {e}");
                    self.input = None;
                    break;
                }
            }
        }
        self.muted != before
    }
}

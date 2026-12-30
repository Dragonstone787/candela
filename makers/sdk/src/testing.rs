//! A pretended device for `cargo test`, on your own PC. Each test (each thread) has one of
//! its own.
//!
//! ```
//! use candela_sdk::{hid, testing};
//!
//! testing::answer(&[0x00, 0x80], &[0x80, 1, 3, 0]);
//! hid::output(&[0x00, 0x80, 0x00]).unwrap();
//! let mut answer = [0u8; 64];
//! assert_eq!(hid::input(&mut answer, 100), Ok(4));
//! assert_eq!(testing::sent(), [[0x00, 0x80, 0x00]]);
//! ```

use core::cell::RefCell;
use std::collections::VecDeque;

#[derive(Default)]
struct Pretended {
    answers: Vec<(Vec<u8>, Vec<u8>)>,
    features: Vec<Vec<u8>>,
    waiting: VecDeque<Vec<u8>>,
    sent: Vec<Vec<u8>>,
    told: Vec<String>,
    time: u64,
    gone: bool,
    firmware: Vec<u8>,
}

thread_local! {
    static DEVICE: RefCell<Pretended> = RefCell::default();
}

/// Whenever a message starts with `when`, the device answers `answer`.
pub fn answer(when: &[u8], answer: &[u8]) {
    DEVICE.with_borrow_mut(|d| d.answers.push((when.into(), answer.into())));
}

/// The device has this feature report; its first byte is the id.
pub fn feature(report: &[u8]) {
    DEVICE.with_borrow_mut(|d| d.features.push(report.into()));
}

/// The firmware that [`Update::bytes`](crate::Update::bytes) gives, for the version `to`.
pub fn update(product: &str, to: &str, firmware: &[u8]) -> crate::Update {
    DEVICE.with_borrow_mut(|d| d.firmware = firmware.into());
    crate::Update { product: product.into(), vid: 0, pid: 0, waiting: false, to: to.into(), size: firmware.len() }
}

/// The device is unplugged.
pub fn unplug() {
    DEVICE.with_borrow_mut(|d| d.gone = true);
}

/// Everything that was sent since this was last asked.
pub fn sent() -> Vec<Vec<u8>> {
    DEVICE.with_borrow_mut(|d| core::mem::take(&mut d.sent))
}

/// The descriptions, readings, drawings and log lines that Candela was told since this was
/// last asked.
pub fn told() -> Vec<String> {
    DEVICE.with_borrow_mut(|d| core::mem::take(&mut d.told))
}

pub(crate) mod outside {
    use super::DEVICE;

    const GONE: i32 = -4;

    pub fn send(_how: i32, data: &[u8]) -> i32 {
        DEVICE.with_borrow_mut(|d| {
            if d.gone {
                return GONE;
            }
            if let Some((_, answer)) = d.answers.iter().find(|(when, _)| data.starts_with(when)) {
                d.waiting.push_back(answer.clone());
            }
            d.sent.push(data.into());
            data.len() as i32
        })
    }

    pub fn receive(how: i32, buffer: &mut [u8], ms: i32) -> i32 {
        DEVICE.with_borrow_mut(|d| {
            if d.gone {
                return GONE;
            }
            let found = match how {
                1 => d.features.iter().find(|f| f.first() == buffer.first()).cloned(),
                _ => d.waiting.pop_front(),
            };
            let Some(data) = found else {
                d.time += ms as u64;
                return -1;
            };
            let n = data.len().min(buffer.len());
            buffer[..n].copy_from_slice(&data[..n]);
            n as i32
        })
    }

    /// (Nobody waits in a test: only the pretended time goes on.)
    pub fn wait(ms: i32) {
        DEVICE.with_borrow_mut(|d| d.time += ms as u64);
    }

    pub fn now() -> i64 {
        DEVICE.with_borrow(|d| d.time as i64)
    }

    pub fn firmware(offset: u32, buffer: &mut [u8]) -> i32 {
        DEVICE.with_borrow(|d| {
            let rest = d.firmware.get(offset as usize..).unwrap_or_default();
            let n = rest.len().min(buffer.len());
            buffer[..n].copy_from_slice(&rest[..n]);
            n as i32
        })
    }

    pub fn progress(percent: i32) {
        tell(&format!("{percent} %"));
    }

    fn tell(what: &str) {
        DEVICE.with_borrow_mut(|d| d.told.push(what.into()));
    }

    pub fn describe(json: &str) {
        tell(json);
    }
    pub fn report(json: &str) {
        tell(json);
    }
    pub fn draw(json: &str) {
        tell(json);
    }
    pub fn log(text: &str) {
        tell(text);
    }
    pub fn fail(text: &str) {
        tell(text);
    }
}

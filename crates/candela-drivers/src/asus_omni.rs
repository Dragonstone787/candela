//! ASUS's ROG Omni receiver: one USB receiver for a mouse and a keyboard. This finds
//! out what is paired with it (section 2.6 of `docs/protocols/asus-rog-mice.md`).
//!
//! Its interface 2 has a collection for the list of pairs (report 1), one for the
//! keyboard (report 2) and one for the mouse (report 3). Windows lists each as a
//! device; on Linux they are one. The receiver's LampArray collection only works after
//! a switch that may be stored, so Candela never sends that.

use crate::SupportedDevice;
use crate::hid_util::{self, HidIo};
use crate::read_only::{answer, drain};
use candela_core::{DeviceError, DeviceResult};
use hidapi::HidApi;
use std::time::Duration;

pub(crate) const PID: u16 = 0x1ACE;
pub(crate) const MOUSE_REPORT: u8 = 0x03;
pub(crate) const KEYBOARD_REPORT: u8 = 0x02;
/// Their collections' usage pages.
pub(crate) const MOUSE_PAGE: u16 = 0xFF01;
pub(crate) const KEYBOARD_PAGE: u16 = 0xFF00;
/// Every report's length, its id included.
pub(crate) const REPORT_LEN: usize = 64;

const INTERFACE: i32 = 2;
const PAIRS_COLLECTION: u8 = 1;
/// The question for the pairs: report id and command. Nothing else ever goes to that
/// collection.
const ASK_PAIRS: [u8; 2] = [0x01, 0xA0];
const WAIT: Duration = Duration::from_millis(300);
const TRIES: usize = 3;

/// The entry of one half of the receiver.
pub(crate) const fn entry(
    driver: &'static str,
    name: &'static str,
    page: u16,
    collection: u8,
) -> SupportedDevice {
    SupportedDevice {
        driver,
        vendor: "ASUS",
        name,
        vid: 0x0B05,
        pid: Some(PID),
        interface: Some(INTERFACE),
        usage_page: Some(page),
        usage: None,
        collection: Some(collection),
        experimental: true,
    }
}

/// The product ids of what is paired.
fn paired(io: &mut dyn HidIo) -> DeviceResult<Vec<u16>> {
    let mut ask = [0u8; REPORT_LEN];
    ask[..2].copy_from_slice(&ASK_PAIRS);
    for _ in 0..TRIES {
        drain(io)?;
        io.write(&ask)?;
        match answer(io, WAIT, |r| r.starts_with(&ASK_PAIRS).then(|| list(r))) {
            Err(DeviceError::Timeout) => {}
            done => return done,
        }
    }
    Err(DeviceError::Timeout)
}

/// Four bytes for each pair from byte 5 on, its product id first; id 0 ends them.
fn list(reply: &[u8]) -> Vec<u16> {
    reply
        .get(5..)
        .unwrap_or_default()
        .chunks_exact(4)
        .map(|e| u16::from_le_bytes([e[0], e[1]]))
        .take_while(|&id| id != 0)
        .collect()
}

/// Asks the receiver that `half` belongs to for its pairs.
pub(crate) fn pairs_of(api: &HidApi, half: &hidapi::DeviceInfo) -> Result<Vec<u16>, String> {
    if half.product_id() != PID {
        return Err("only the ROG Omni receiver is asked for its pairs".into());
    }
    let device = hid_util::physical_key(half);
    let info = api
        .device_list()
        .find(|i| {
            (i.vendor_id(), i.product_id()) == (half.vendor_id(), PID)
                && i.interface_number() == INTERFACE
                && hid_util::path_collection(&i.path().to_string_lossy())
                    .is_none_or(|c| c == PAIRS_COLLECTION)
                && hid_util::physical_key(i) == device
        })
        .ok_or("the receiver's list of paired devices isn't there")?;
    let mut io = hid_util::open_device(api, info)?;
    paired(&mut io).map_err(|e| format!("the receiver doesn't say what is paired with it: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hid_util::MockIo;
    use crate::read_only::testing::{Answering, packet};

    #[test]
    fn the_pair_list_matches_the_golden_packets() {
        let mut io = Answering {
            mock: MockIo::new(),
            rule: |_: &[u8]| vec![packet("01 A0 00 00 00 68 1A 00 00 85 1A 00 00", 64)],
        };
        assert_eq!(paired(&mut io).unwrap(), [0x1A68, 0x1A85]);
        assert_eq!(io.mock.writes(), [packet("01 A0 00 00", 64)]);
    }

    #[test]
    fn a_silent_receiver_is_asked_three_times() {
        let mut io = MockIo::new();
        assert!(matches!(paired(&mut io), Err(DeviceError::Timeout)));
        assert_eq!(io.writes().len(), 3);
        assert!(list(&[0x01, 0xA0]).is_empty());
    }
}

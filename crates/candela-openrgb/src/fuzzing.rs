//! Entry points for the fuzz targets in `fuzz/` (feature `fuzzing`, never in a
//! release): the parsers of what an OpenRGB server sends, which are private to
//! this crate otherwise.

use crate::description::ControllerDescription;
use crate::wire::{HEADER_LEN, Header};

/// Reads a packet header. When it is accepted, its 16 bytes encode back to the
/// input's first 16 (checked here, so a fuzzer finds any difference).
pub fn packet_header(bytes: &[u8]) -> bool {
    match Header::decode(bytes) {
        Ok(h) => {
            assert_eq!(
                &h.encode()[..],
                &bytes[..HEADER_LEN],
                "a header must encode as it was read"
            );
            true
        }
        Err(_) => false,
    }
}

/// Reads the payload of a controller-data reply as protocol `protocol` sends it.
/// Returns whether it parsed.
pub fn controller_data(payload: &[u8], protocol: u32) -> bool {
    ControllerDescription::from_reply(payload, protocol).is_ok()
}

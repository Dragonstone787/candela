//! OpenRGB packet headers: never a panic, and an accepted header encodes back to
//! the bytes it was read from (checked inside `packet_header`).
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = candela_openrgb::fuzzing::packet_header(data);
});

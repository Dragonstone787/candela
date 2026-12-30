//! OpenRGB controller descriptions: the first byte picks the protocol version
//! (0 to 7, one beyond the newest), the rest is the reply's payload.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Some((&protocol, payload)) = data.split_first() {
        let _ = candela_openrgb::fuzzing::controller_data(payload, u32::from(protocol % 8));
    }
});

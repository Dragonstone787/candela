//! Adapter definitions: any JSON is judged without a panic, the same way twice.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(def) = serde_json::from_slice::<serde_json::Value>(data) {
        let first = candela_games::validate_adapter(&def);
        assert_eq!(
            candela_games::validate_adapter(&def),
            first,
            "the same verdict every time"
        );
    }
});

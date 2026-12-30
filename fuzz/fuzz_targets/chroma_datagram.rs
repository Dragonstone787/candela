//! Datagrams to the game libraries' port: never a panic, and a datagram the service
//! accepts encodes back to the same bytes. What it does with one that lights
//! something (timed effects included) never panics either.
#![no_main]

use candela_games::chroma::{ChromaHub, wire};
use libfuzzer_sys::fuzz_target;
use std::time::{Duration, Instant};

fuzz_target!(|data: &[u8]| {
    if let Ok((library, pid, msg)) = wire::decode(data) {
        let mut again = Vec::new();
        wire::encode(library, pid, &msg, &mut again);
        assert_eq!(again, data, "an accepted datagram encodes back unchanged");
        let (hub, now) = (ChromaHub::new(), Instant::now());
        hub.datagram(data, now).expect("decoded above");
        for ms in [0, 40, 100_000] {
            hub.current_at(now + Duration::from_millis(ms), None, &|_| false);
        }
    }
});

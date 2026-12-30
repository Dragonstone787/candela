//! The bytes a game sends on its Corsair pipe: never a panic, every request gets a
//! reply that fits a message, and what it lights is something the hub takes.
#![no_main]

use candela_core::LightingSdk;
use candela_games::chroma::{ChromaHub, GameApp};
use candela_games::corsair::{Session, wire};
use libfuzzer_sys::fuzz_target;
use std::time::Instant;

fuzz_target!(|data: &[u8]| {
    let (mut session, hub, now) = (Session::default(), ChromaHub::new(), Instant::now());
    let app = GameApp { source: LightingSdk::Corsair, pid: 1, title: "", exe: "game.exe" };
    let mut rest = data;
    while let Some((length, more)) = rest.split_first_chunk() {
        let Ok(len) = wire::body_len(*length) else {
            return;
        };
        // Cut off: what is there counts as the message.
        let (body, next) = more.split_at(len.min(more.len()));
        rest = next;
        let answer = session.handle(&wire::text(body));
        assert!(answer.reply.len() < wire::MAX_MESSAGE);
        if let Some(grids) = answer.show {
            hub.show(&app, grids, now);
            hub.current_at(now, None, &|_| false);
        }
    }
});

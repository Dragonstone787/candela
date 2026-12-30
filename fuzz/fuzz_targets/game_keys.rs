//! Games' key files, which any program of the user's may write: the first byte picks a
//! built-in game, the rest is read as its file; never a panic. A first byte of 255 reads
//! the rest as a game's description instead (`candela keys check` takes one from a file).
#![no_main]

use candela_games::keys::{self, Letters};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Some((&which, bytes)) = data.split_first() else {
        return;
    };
    if which == 255 {
        let _ = keys::check_description(&String::from_utf8_lossy(bytes));
        return;
    }
    let games = keys::builtin();
    let desc = &games[usize::from(which) % games.len()];
    let letters = if which & 1 == 0 { Letters::american() } else { Letters::named("de-DE").unwrap_or_else(Letters::american) };
    let _ = keys::read(desc, bytes, &letters);
});

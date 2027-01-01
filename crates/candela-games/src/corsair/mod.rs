//! Corsair's iCUE as games see it: games that support Corsair's lighting SDK (versions
//! 1 to 3) ship Corsair's own library, which talks to the running iCUE over named
//! pipes. While iCUE isn't running, the service answers there instead, so nothing of
//! Candela's runs inside the game. Built from the facts in
//! `docs/protocols/game-sdk-corsair-cue.md` alone.
//!
//! This module is the conversation without the pipes, which the service has
//! (`candela-daemon`, `chroma/corsair`):
//!
//! - [`wire`]: how messages, greetings and lists of colours are written;
//! - [`Device`]: the devices a game is told about, and which grid cells their LEDs
//!   light;
//! - [`Session`]: one game's requests, what each is answered, and the lighting that
//!   follows from it for [`ChromaHub::show`](crate::chroma::ChromaHub::show).
//!
//! Corsair's game state SDK uses the same pipes. Its games send no colours, only the
//! names of what happens ([`Says`]), for which iCUE has effects of its own. Candela draws
//! others ([`Look`]) by what the names say, and [`Stage`] keeps what still counts.
//!
//! Nothing of this has met Corsair's library yet. What the description leaves open is
//! marked "unverified" where it is decided.

mod board;
mod looks;
mod own;
mod session;
mod stage;
pub mod wire;

pub use board::{Device, KeyboardLayout, Place};
pub use looks::{Look, Motion, Rank};
pub(crate) use looks::{blend, four, rgb, scaled, split as split_words};
pub use session::{Answer, Session};
pub use stage::{Says, Stage};

/// The pipes games look for, without the endings [`IN`], [`OUT`] and [`CALLBACK`].
/// Seen with Corsair's libraries 3.0.234, 3.0.301 and 3.0.464. Unverified for older ones:
/// the identifier may differ.
pub const BOOTSTRAP: &str = r"\\.\pipe\CorsairUtilityEngine\{4A48E328-2134-4D19-B31F-764ADEFB844C}";
/// From the game: its greeting, then its requests.
pub const IN: &str = "_in";
/// To the game: the name of its own pipes, then the replies.
pub const OUT: &str = "_out";
/// To the game: events, it seems. Unverified; nothing is ever sent on it, but games
/// connect to it.
pub const CALLBACK: &str = "_callback";

/// The names Candela has looks of its own for ([`Look::of`]), most of them one game's.
pub fn own_names() -> impl Iterator<Item = &'static str> {
    own::OWN.iter().map(|own| own.0)
}

/// The name of the pipes of one game, without the endings. Any name will do.
pub fn session_name(pid: u32, n: u64) -> String {
    format!(r"\\.\pipe\CandelaCue\{pid}-{n}")
}

#[cfg(test)]
mod tests;

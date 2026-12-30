//! Other programs' saved GPU tuning, turned into Candela presets: MSI
//! Afterburner's per-card profile files and ASUS GPU Tweak III's mode files
//! (Windows). The description is `docs/protocols/gpu-profile-import.md`.
//!
//! This module only parses and translates the bytes it is given; it writes
//! nothing anywhere. Finding and reading the files is the daemon's (read only,
//! with full sharing, never written: description 11), and a translation
//! becomes a preset only when the user adds it ([`crate::presets`]). Applying
//! that preset is the usual change, with its checks and its trial.
//!
//! - [`afterburner`]: a file's name (the card's PCI identity, its bus number
//!   in decimal), its sections (`Startup`, the five slots, `Defaults`), each
//!   set's keys and its binary V/F curve.
//! - [`translate`]: one set into Candela's values for one card (description 6
//!   and 7): kHz to MHz, Afterburner's memory unit doubled to Candela's
//!   effective rate, the power limit from the card's default, a flattened curve
//!   as a core clock limit F plus the offset F − stock(V), a shaped curve as the
//!   one offset that stays under it everywhere. What isn't imported (a voltage
//!   raise, fans, single curve points, an AMD voltage above stock, a value
//!   outside the card's limits) is listed with the reason, never clamped.
//! - [`tweak`]: GPU Tweak III's XML profiles: the element that holds a
//!   profile's attributes, wherever it is; the V/F curve in mV and absolute
//!   MHz, put back the right way round when a file made for GPU Tweak III's
//!   import holds it exchanged (4.5). [`translate::gpu_tweak`] turns that
//!   curve into the core clock limit and offset as for Afterburner (6.3); the
//!   slider values are shown as read and never translated, until a real file
//!   confirms what they hold (description 14.1 b).
//!
//! Quirks: a set's curve wins over its core offset key (description 4.4); the
//! stock clock per point comes from the card when given, else from a stock
//! copy in the same file, else from the set's own bases when they look like
//! stock (7.4), else no curve-derived value at all. A GPU Tweak III file has
//! no stock clocks of its own, so its curve needs the card's. Below the curve's knee
//! Candela's offset runs the card faster than the file's curve did, which the
//! translation reports ([`translate::Shape`]).

pub mod afterburner;
pub mod translate;
pub mod tweak;

#[cfg(test)]
mod tests;

pub use translate::{Card, CurveReport, Gap, Line, Shape, Skip, StockPoint, Translation};

/// Profile files above this size are refused unread (description 3.1; real
/// ones are 6 to 47 KB).
pub const MAX_BYTES: u64 = 1 << 20;

/// `bytes` as text: UTF-8 with or without its byte order mark, or UTF-16 with
/// one (GPU Tweak III, description 3.2). `None` for anything else.
pub fn text(bytes: &[u8]) -> Option<String> {
    match bytes {
        [0xEF, 0xBB, 0xBF, rest @ ..] => std::str::from_utf8(rest).ok().map(str::to_string),
        [0xFF, 0xFE, rest @ ..] => utf16(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => utf16(rest, u16::from_be_bytes),
        _ => std::str::from_utf8(bytes).ok().map(str::to_string),
    }
}

fn utf16(bytes: &[u8], word: fn([u8; 2]) -> u16) -> Option<String> {
    if !bytes.len().is_multiple_of(2) {
        return None;
    }
    let words: Vec<u16> = bytes.chunks_exact(2).map(|c| word([c[0], c[1]])).collect();
    String::from_utf16(&words).ok()
}

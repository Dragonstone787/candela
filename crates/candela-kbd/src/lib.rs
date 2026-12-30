//! Windows keyboard layouts as files: reading one, moving its keys, and writing the
//! result as a layout of its own.
//!
//! A layout file is a DLL that holds tables and no program: which key each place on the
//! keyboard is (`Z` or `Y`), and what each key types. Windows gives the letter *and* the
//! shortcut by the key, so moving a key in the first table moves both together: with
//! `Y` and `Z` changed over in the US layout, the key left of `X` types `y` and
//! Ctrl with it is Ctrl+Y, as on a German keyboard, and every other key stays American.
//!
//! | module | does |
//! |---|---|
//! | [`places`] | the places on a keyboard, by scan code and by the browser's name for them |
//! | [`layout`] | what a layout file says |
//! | [`moves`] | changing keys over, one pair at a time or all letters as another layout has them |
//! | [`legend`] | what a key types, for the picture of the keyboard; accents that type at once |
//! | [`read`] and [`write`] | the file |
//! | [`sample`] | a few small layouts for the demo and the tests |
//!
//! Nothing here touches the system: it takes bytes and gives bytes, so every rule is
//! tested on any system. The service reads Windows' own files, and installs what this
//! crate wrote (candela-daemon's `keyboard`).
//!
//! **What the format is known from:** Microsoft's published `kbd.h` and the layout samples
//! of its driver kit describe the tables; how the files are put together was read off
//! the layouts Windows 11 ships. None of Microsoft's files or tables is in this
//! repository: a layout is always made on the user's PC, from the file Windows has there.

pub mod layout;
pub mod legend;
pub mod moves;
mod pe;
pub mod places;
pub mod read;
pub mod sample;
mod version_info;
pub mod write;

#[cfg(test)]
mod tests;

pub use layout::Layout;
pub use legend::{Legend, Typed};
pub use moves::{CantMove, Swap};
pub use pe::fingerprint;
pub use read::{Problem, read};
pub use write::{About, Target, write};

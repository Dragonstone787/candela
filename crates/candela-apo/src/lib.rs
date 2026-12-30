//! Candela's audio plugin on Windows, for microphones and for outputs: audio
//! processing objects (APOs) that Windows' audio engine (`audiodg.exe`) loads on
//! the device the user picks.
//!
//! - On a microphone, every app that records from it gets the sound through
//!   Candela's microphone effects (`candela-micfx`: noise removal, gate,
//!   equaliser, compressor, limiter). Built from docs/protocols/windows-capture-apo.md.
//! - On an output (speakers, headphones, HDMI), everything Windows plays there in
//!   shared mode goes through the output's equaliser, compressor, limiter and
//!   gain. Built from docs/protocols/windows-render-apo.md. Experimental.
//!
//! One DLL with four classes: each flow's endpoint and stream slot.
//!
//! - [`ids`]: the class ids, effect GUIDs, registry places and the status the
//!   plugin reports (the service includes the same file).
//! - [`pipe`]: the microphone's timing, plain Rust: the processing call hands
//!   every block to a worker thread of the plugin's own and takes it back
//!   processed, a fixed delay later, or passes the dry sound at the same delay
//!   when the worker is late.
//! - `effects`: the microphone's effects behind the pipe, and the settings the
//!   service writes for it.
//! - [`mixring`] and `mixin`: the stream mix (docs/protocols/windows-audio-mixes.md):
//!   the ring of shared memory the service mixes the user's inputs into, and its
//!   reader, which adds the mix to the microphone after the effects, plain Rust;
//!   `mixmap` (Windows) opens or makes the ring, and [`section`] says whether
//!   a section that was there already is one of Candela's.
//! - `streams`: which instances are locked now, by endpoint and slot (the
//!   status's `streams`), plain Rust.
//! - `fault`: when the effects are tried again after a panic in the processing
//!   call, plain Rust.
//! - `playback`: an output's sound, plain Rust: the chain run in the processing
//!   call itself, with no delay, its settings, the bypass.
//! - `unknown`: the objects' COM identity, written so the engine can aggregate
//!   them, plain Rust apart from a few pointer steps.
//! - Windows only: `com` (the interfaces' tables, the class factory and the
//!   DLL's two exports), `capture` and `render` (the two objects) and `host`
//!   (the capture worker, and the settings and status threads).
//!
//! What the service does with it (installing it on a device, taking it off
//! again) is in `candela-daemon/src/micfx_host`.

pub mod ids;
pub mod mixring;
pub mod pipe;
pub mod section;

#[cfg(any(windows, test))]
mod effects;
#[cfg(any(windows, test))]
#[cfg_attr(not(windows), allow(dead_code))]
mod fault;
// Its mix thread's report and the capture object's handle on it are Windows'.
#[cfg(any(windows, test))]
#[cfg_attr(not(windows), allow(dead_code))]
mod mixin;
#[cfg(any(windows, test))]
mod playback;
#[cfg(any(windows, test))]
#[cfg_attr(not(windows), allow(dead_code))]
mod streams;
#[cfg(any(windows, test))]
mod unknown;

#[cfg(windows)]
mod capture;
#[cfg(windows)]
mod com;
#[cfg(windows)]
mod host;
#[cfg(windows)]
mod mixmap;
#[cfg(windows)]
mod render;

#[cfg(test)]
mod counting;
#[cfg(test)]
mod level_check;

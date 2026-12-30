//! Elgato Wave Link 3, through its local API: Candela re-arms the effects Wave Link
//! sometimes leaves dead after sign-in or wake.
//!
//! **Experimental**, untested with a real Wave Link. Wave Link 3 (Windows 11)
//! answers JSON-RPC 2.0 over a WebSocket on 127.0.0.1, without a token, on a port it
//! writes to a file in its app package's folder at each launch. Candela reads the
//! input devices, the channels, the mixes and each channel's and input's effects
//! with their switches, keeps them current from Wave Link's notifications, and
//! switches an existing effect on or off: nothing else (`protocol.rs` holds the
//! allow-list).
//!
//! Ported from wavelink-ts (<https://github.com/Raphiiko/wavelink-ts>, commit
//! 5fef568416, the main source, which its author checked against Wave Link 3.1.1):
//! `PROTOCOL.md`, `src/client.ts` and `src/types.ts`. Details were checked against
//! three other MIT projects, and taken from them where a file says so:
//! WaveLinkAdapter (<https://github.com/Nekit678/WaveLinkAdapter>, commit
//! 13856f7556), WaveLink-Bridge (<https://github.com/kickfireice/WaveLink-Bridge>,
//! commit 2194043131) and WaveLink.Client (<https://github.com/Agash/WaveLink.Client>,
//! commit b58bc8d5ff); their licences are in `THIRD-PARTY-NOTICES.md`.
//! wavelink-ts's licence:
//!
//! ```text
//! MIT License
//!
//! Copyright (c) 2026 Raphiiko
//!
//! Permission is hereby granted, free of charge, to any person obtaining a copy
//! of this software and associated documentation files (the "Software"), to deal
//! in the Software without restriction, including without limitation the rights
//! to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
//! copies of the Software, and to permit persons to whom the Software is
//! furnished to do so, subject to the following conditions:
//!
//! The above copyright notice and this permission notice shall be included in all
//! copies or substantial portions of the Software.
//!
//! THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
//! IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
//! FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
//! AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
//! LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
//! OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
//! SOFTWARE.
//! ```
//!
//! # What Candela does
//!
//! - **Finds Wave Link** (`discovery.rs`, `client.rs`): reads the port file again
//!   before every connection, then tries the range the sources fall back to; a port
//!   counts only once it answers as Wave Link. While Wave Link isn't running it
//!   tries again with a growing pause (1 s up to 30 s), quietly: no log lines, no
//!   error, the card only says Wave Link isn't running. Wave Link 3.x is accepted,
//!   unknown fields are ignored; any other version, or answers that don't match the
//!   sources, turn the feature off with a message for the card.
//! - **Reads** (`model.rs`) the input devices and their inputs, the channels, the
//!   mixes and the effects with their switches, and follows Wave Link's
//!   notifications. Mic settings (`dspEffects`, gain, Clipguard, the mic/PC mix)
//!   aren't read.
//! - **Remembers** ([`Settings::effects`]) which effects the user wants on, by the
//!   ids of the channel (or device and input) and the effect, never by name or
//!   position: at first the ones on when Candela first sees them, then whatever the
//!   user switches on the card.
//! - **Re-arms** (`rearm.rs`, `service.rs`): switches each effect that should be on
//!   off and on again, reads the switches back, and switches on any that came up
//!   off, again after 5, 15 and 45 seconds while the read-back doesn't match. By
//!   itself only in a short window (two minutes) after sign-in (the service
//!   starting with it, or a user signing in to the session), after wake and after
//!   Wave Link (re)starts, and only once everything is ready: the remembered
//!   effects and their channels or inputs are listed and the lists have stopped
//!   changing for a few seconds. Never mid-session on its own; on request at any
//!   time. Channels and inputs the user leaves out ([`Settings::excluded`], by
//!   their ids) are never re-armed; their effects can still be switched.
//!
//! What it never does: levels, mutes, mixes and outputs, mic settings, level
//! meters, the focused app, adding or removing effects, plugins and their
//! parameters, the sample rate, backup and restore, and telling Wave Link it is a
//! Stream Deck (`setPluginInfo`). Wave Link 1.x and 2.x had another, older API,
//! which Candela doesn't speak.

mod client;
mod discovery;
mod model;
mod protocol;
mod rearm;
mod service;
#[cfg(test)]
mod tests;

pub use discovery::{Discovery, FALLBACK_PORTS, PACKAGE, read_port};
pub use model::{AppInfo, Channel, Effect, EffectKey, Input, InputDevice, Mix, Owner, Snapshot};
pub use protocol::{ALLOWED, Refused, guard};
pub use service::{
    Busy, Cause, ChannelView, EffectView, InputView, MAX_EXCLUDED, MAX_REMEMBERED, NOT_RUNNING, Outcome, Rearmed,
    Refusal, Settings, State, Status, Store, Timing, Trigger, Wanted, WaveLink, WindowView,
};

/// Whether Wave Link can run on this platform (Wave Link 3 is a Windows 11 app;
/// elsewhere the client stays off).
pub fn supported() -> bool {
    cfg!(windows)
}

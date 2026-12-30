//! Candela's on-screen display (OSD): a small block of numbers drawn over games,
//! like the ones MSI Afterburner and ASUS GPU Tweak show: the frame rate, GPU and
//! CPU temperatures, loads, clocks, memory, any signal.
//!
//! It is an overlay window, never something put into the game: Candela never
//! touches a game's process (anti-cheat has nothing to object to). The window is
//! top-most, layered (per-pixel alpha through `UpdateLayeredWindow`),
//! click-through, never activated, and stays out of the taskbar and Alt+Tab. It
//! shows over games in borderless and windowed mode, which is how most games run
//! today; a game in exclusive fullscreen covers it.
//!
//! The frame rate is measured without touching the game either:
//!
//! - [`rtss`]: while RivaTuner Statistics Server runs, its shared memory has the
//!   frame rate of every app it measures. Candela only reads it.
//! - [`etw`]: otherwise a real-time Event Tracing for Windows session counts each
//!   process's presents (Microsoft-Windows-DXGI, -D3D9 and -DxgKrnl events), as
//!   PresentMon does. Windows allows that with administrator rights or to members
//!   of the Performance Log Users group.
//!
//! [`frames::FrameRate`] picks between them for the app in front. Only the ETW
//! session sees each frame: [`frametimes`] keeps the app's frame times for the
//! 1 % and 0.1 % lows and the frame-time graph. [`tally`] counts the frames of a whole
//! game, however long.
//!
//! # Layout
//!
//! - Plain code, tested everywhere: [`layout`] (the text block), [`render`] (the
//!   picture, premultiplied RGBA), [`place`] (where on the monitor), [`hotkey`],
//!   what counts as fullscreen in [`foreground`],
//!   [`fps`] (frame rate from present timestamps), [`frametimes`] (frame times,
//!   lows and the graph's points), [`tally`], [`format`], the parsing in
//!   [`rtss`] and the event classification in [`etw`].
//! - Windows code: [`overlay`] (the window and its thread), [`frames`], the ETW
//!   session and [`notifications`] (Windows' own, over a game that hides them).
//!   Elsewhere they say the OSD is not supported on this system.

pub mod etw;
pub mod foreground;
pub mod format;
pub mod fps;
pub mod frames;
pub mod frametimes;
pub mod hotkey;
pub mod layout;
pub mod notifications;
pub mod overlay;
pub mod place;
pub mod processes;
pub mod render;
pub mod rtss;
pub mod scene;
pub mod tally;

pub use foreground::Foreground;
pub use fps::FrameStats;
pub use frames::{FrameRate, NoRate, Reading};
pub use frametimes::{FrameGraph, Lows};
pub use hotkey::Hotkey;
pub use layout::{Block, Cell, Content, Cover, CoverPicture, Ink, Row};
pub use overlay::{Context, Look, MonitorInfo, Overlay, Status, Tick, View, monitors};
pub use place::{Anchor, MonitorChoice};
pub use render::{Backdrop, Edge};
pub use scene::{Align, Direction, Member, Part, Scene, Stack};
pub use tally::{News, Tally};

/// Whether this system has the OSD (Windows).
pub const SUPPORTED: bool = cfg!(windows);

/// What the OSD says where it can't run.
pub const NOT_SUPPORTED: &str =
    "the on-screen display is not supported on this system (it is for Windows)";

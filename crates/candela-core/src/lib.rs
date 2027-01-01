//! Core types, colour math and the lighting engine for Candela.
//!
//! Everything hardware-specific lives in other crates. This crate defines:
//! - [`device::Device`]: the trait every lighting driver implements,
//! - [`engine::Engine`]: renders a layered scene onto a shared 2D canvas of LEDs,
//! - [`signals::SignalBus`] and [`signals::Event`]: live values and one-shot events
//!   from sensors and games that effects and reactions can bind to,
//! - [`animation::Animation`]: the one look of reactions, of a game's values and of
//!   the names games send, drawn on any light,
//! - [`game_effects`]: effects from a game's values, such as low health,
//! - [`sensor::SensorSource`] and [`game::GameSource`]: the traits sensor and game
//!   integrations implement.

pub mod accent;
pub mod album;
pub mod animation;
pub mod attached;
pub mod audio;
pub mod chroma;
pub mod color;
pub mod device;
pub mod effect_words;
pub mod effects;
pub mod engine;
pub mod fan;
pub mod files;
pub mod finite;
pub mod game;
pub mod game_effects;
pub mod heard;
pub mod keymap;
pub mod keys;
pub mod layout;
pub mod main_colour;
pub mod noise;
pub mod output;
pub mod own_effects;
pub mod page;
pub mod palette;
pub mod param;
pub mod products;
pub mod reactions;
pub mod scene;
pub mod screen;
pub mod sensor;
pub mod signals;
pub mod sleep;
pub mod virtual_device;
pub mod virtual_mouse;
pub mod with_parts;

pub use attached::{Attached, AttachedChannel, AttachedDevice, AttachedFan, AttachedProbe, Detection, FanFound};
pub use chroma::{ChromaDevice, ChromaFrame, ChromaGrid, ChromaSource, LightingSdk};
pub use color::{BlendMode, Color, Rgb};
pub use device::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceOption, DeviceResult, LightCycle,
    OPTION_GROUP_AUDIO, OPTION_GROUP_LAYOUT, OPTION_GROUP_LIGHTING, OPTION_GROUP_MOUSE, OPTION_GROUP_USE, OptionKind, OutputMode,
    Playback, Setup, StillWear, Weight,
    ZoneInfo,
    ZoneLayout,
};
pub use device::{CountPort, Facts, Link, Resend, count_white};
pub use engine::{Calibration, Engine, EngineDevice, Highlight, HighlightRange};
pub use fan::{FanChannel, FanKind, FanReading, FanSet, RescueBy};
pub use game::{EventDesc, GameSource, GameStatus, GameUpdate, SignalDesc, SourceDiagnostics};
pub use layout::{LedPoint, Part, Placement};
pub use output::{Gamma, OutputCurve};
pub use own_effects::{OwnEffect, OwnKind, OwnPlay};
pub use param::{Binding, Param};
pub use scene::{DeviceScene, LayerSpec, SceneSpec};
pub use screen::{CellRect, Edge, EdgeMapEntry, ScreenAmbienceSpec, ScreenFrame, Unmapped};
pub use sensor::{Kept, SensorKind, SensorReading, SensorSource};
pub use signals::{Event, SignalBus};
pub use sleep::{SleepEffect, SleepLighting, SleepShow};

//! Candela's audio effects: a chain that cleans up a microphone's sound on the PC
//! it is plugged into, and a chain for what an output plays (speakers,
//! headphones). A microphone's runs in this order, each stage with its own
//! switch:
//!
//! 1. **Input gain**: the level the chain works at, by hand or automatic (the
//!    voice brought to a target level, listened to after noise removal, only
//!    while someone speaks), so every stage after it sees the voice at a known
//!    level.
//! 2. **Low cut**: a high-pass at 80 or 120 Hz against rumble and handling noise.
//! 3. **Click removal**: mouse clicks, keys and lip smacks found by an
//!    autoregressive model and filled in from both sides, consonants left alone.
//! 4. **Noise removal**: light (RNNoise, little CPU) or strong (DeepFilterNet 3,
//!    better, more CPU), turning noise down by at most the reduction asked for
//!    while someone speaks, and further in the pauses.
//! 5. **Noise gate**: opened by a voice (or by any sound above the threshold),
//!    listening 30 ms ahead so words start open; threshold, attack, hold, release
//!    and range.
//! 6. **Equaliser**: up to ten bands, each a peak, a shelf or a cut ([`eq`]).
//! 7. **Compressor**: threshold, ratio, attack, release, knee and make-up gain.
//! 8. **Limiter**: a ceiling the sound never goes over, last, so nothing can
//!    take it past (off, it still holds full scale).
//!
//! An output's chain ([`output`]) is the equaliser, the compressor and the
//! limiter, linked across the output's channels, and a gain at the end.
//!
//! The crate is pure processing: no audio devices, threads or files. Without
//! features it is the settings ([`settings`], [`output`]), their presets and the
//! settings file a host reads ([`file`]) and the arithmetic of "Set up by
//! measuring" ([`measure`]), which is all the service uses. The
//! `engine` feature adds the chains ([`Engine`] with its [`Handle`], and
//! [`OutputEngine`] with its [`OutputHandle`]); `rnnoise` and `deepfilter` add the
//! two noise removers (`deepfilter` builds DeepFilterNet 3's model in, about 8.6
//! MB). A host that runs the effects on a device (on Windows an audio processing
//! object in the audio engine) embeds the engine with the features it wants.
//!
//! The noise removers run at 48 kHz only; at other rates noise removal is
//! skipped and the handle's [`Status`] says so. The other stages run at 16 to
//! 192 kHz. A microphone's engine works on one channel: a host mixes a
//! microphone's channels down ([`downmix`]) and copies the result to each
//! ([`spread`]), or lets [`Engine::process_interleaved`] do both. An output's
//! engine works on interleaved frames of 1 to [`MAX_CHANNELS`] channels, adds no
//! delay, and is fit to run in the audio engine's own callback.

pub mod eq;
pub mod file;
pub mod health;
pub mod measure;
pub mod output;
pub mod settings;

#[cfg(feature = "engine")]
mod dsp;
#[cfg(feature = "engine")]
mod engine;
#[cfg(feature = "engine")]
mod noise;

#[cfg(feature = "engine")]
pub use engine::{
    Action, CLIPPED, Engine, Error, Handle, InputMeter, MAX_CHANNELS, MAX_RATE, MIN_RATE, NoiseReport, NoiseStatus, NoiseWatch, OutputEngine, OutputHandle,
    Restart, Status, downmix, spread,
};
pub use health::{Health, Problem};
pub use output::{OutputPreset, OutputSettings};
pub use settings::{GateMode, NoiseMode, NoiseStrength, Preset, Settings};

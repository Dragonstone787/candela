//! Sound for Candela's lighting.
//!
//! - [`AudioCapture`] listens on its own thread to the sources chosen (Windows,
//!   WASAPI in shared mode, event driven: loopback capture of the default or
//!   chosen output devices, input devices such as microphones, and one app's own
//!   sound; several are mixed) and analyses it into
//!   [`AudioValues`]: loudness, peak, beat, bass, mid, treble and 16 spectrum
//!   bands, each 0..1, published as the `audio.*` signals (names in
//!   [`candela_core::audio`]).
//! - [`MediaWatcher`] follows the media session playing now (title, artist,
//!   cover, playing or paused) from Windows' media transport controls, told about every
//!   change by Windows.
//! - [`master_volume`] reads the system volume when asked (for the on-screen
//!   display's volume layer).
//!
//! - [`DeviceMonitor`] lists the devices and apps there are, with live levels, for
//!   the source picker, while it is open.
//! - [`wavelink`] talks to Elgato Wave Link 3 through its local API (experimental)
//!   and re-arms the effects it sometimes leaves dead after sign-in or wake.
//! - [`apps`] lists the programs playing with their volume and output, and sets
//!   them per program (Windows: audio sessions and the per-app output; Linux:
//!   PulseAudio or PipeWire through `pactl`), for per-app outputs and ChatMix.
//! - [`Hardware`] is the USB hardware behind a sound device, to tell which of
//!   Candela's devices it belongs to.
//! - [`mixes`] mixes chosen apps, outputs and inputs into the microphone (the
//!   stream mix, through Candela's audio plugin) with levels of their own, without
//!   a driver, or plays it into a virtual cable (VB-CABLE) for apps to record;
//!   on Linux it plans PipeWire virtual devices (experimental).
//! - [`controls`]: a USB headset's standard controls (sidetone, the headset's
//!   own automatic gain, on Linux its mic level and mute) as device options, from
//!   Windows' DeviceTopology or Linux's ALSA control interface; written only when
//!   the user sets them.
//! - [`cables`] finds the virtual audio cables on this PC (VB-Audio's VB-CABLE and
//!   others), which Candela never installs.
//!
//! They run only while the service needs them: it starts them when something uses
//! their values and drops them when nothing does. Where the platform has no
//! backend (Linux, for now) they report `unsupported` and start no thread. Loopback
//! capture is the operating system's own interface for recording what plays (OBS
//! and Discord use it for "desktop audio"); nothing is injected anywhere.

mod analysis;
pub mod apps;
mod backend;
pub mod cables;
mod capture;
pub mod controls;
mod devices;
mod fft;
mod hardware;
mod media;
mod microphone;
#[cfg_attr(not(windows), allow(dead_code))]
mod mix;
pub mod mixes;
mod volume;
pub mod wavelink;

pub use analysis::{
    Analyzer, AudioValues, BASS_MID_HZ, MID_TREBLE_HZ, SPECTRUM_HIGH_HZ, SPECTRUM_LOW_HZ,
    band_range,
};
pub use capture::{
    AudioCapture, CaptureConfig, CaptureState, CaptureStatus, Sink, SoundSource, Synthetic,
};
pub use devices::{
    AudioApp, AudioDevice, DeviceList, DeviceMonitor, DeviceSnapshot, DeviceSource, Inputs, KEEP_LISTING,
    METER_RANGE_DB, demo_list, meter,
};
pub use hardware::{Hardware, UsbId, hex_id, usb_device_path, usb_id_in};
pub use media::{
    CoverArt, KEEP_FRESH, MAX_ART, MediaCommand, MediaSink, MediaSource, MediaState, MediaStatus, MediaWatcher,
    NOT_TAKEN, NOTHING_PLAYS, NowPlaying, media_command,
};
pub use microphone::{Microphone, default_microphones, microphones_muted, microphones_supported, mute_microphone};
pub use volume::{
    InputLevel, NO_OUTPUT, Volume, VolumeKey, demo_volume, input_level, master_volume, press_volume, set_input_level,
    set_master_mute, set_master_volume, volume_supported,
};

/// Whether this platform can listen to what plays (Windows for now).
pub fn capture_supported() -> bool {
    backend::NATIVE_SUPPORTED
}

/// Whether this platform can read the media session (Windows for now).
pub fn media_supported() -> bool {
    cfg!(windows)
}

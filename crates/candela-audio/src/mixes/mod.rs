//! Audio mixes: channels and a stream mix in the spirit of Elgato Wave Link,
//! without a driver (docs/protocols/windows-audio-mixes.md).
//!
//! - **Channels** (inputs): one program's sound (Windows' process loopback of its
//!   process tree, only for programs the user turned on, never others), everything
//!   an output plays (endpoint loopback), or another input device (a second
//!   microphone, line in). Each has a stream level and mute, and a monitor level
//!   and mute.
//! - **The stream mix**: the channels at their stream levels ([`mixer`]),
//!   resampled to the microphone's rate and clock ([`resample`], [`drift`]),
//!   limited to −1 dBFS and written into the ring of shared memory ([`ring`], the
//!   format Candela's audio plugin shares) that the plugin on the real microphone
//!   adds to the processed voice, after its effects. Every program recording that
//!   microphone (OBS, Discord, a browser) gets voice and mix. Without the ring
//!   (Candela stopped, the plugin can't reach it) the microphone passes through
//!   untouched.
//! - **Or into a virtual cable** ([`Output::Cable`], Windows): with VB-Audio's
//!   VB-CABLE installed ([`crate::cables`]; Candela never installs it), the
//!   service plays the stream mix into the cable's playback end ("CABLE
//!   Input"), and programs record it from its other end ("CABLE Output") as a
//!   microphone of its own, while the real microphone stays as it is. The voice
//!   is then one more capture of the engine: the microphone as every program
//!   records it, so after the effects of Candela's plugin when it is on it. The
//!   cable's clock paces the mix, and every capture, the voice too, is held to
//!   it by drift control, as the microphone's clock paces it on the ring. No
//!   ring is written then, so the plugin adds nothing to the microphone.
//! - **The monitor mix**, default mode only (option A of 3.7): programs keep
//!   playing to the user's headphones; a program channel's monitor level is the
//!   program's Windows session level, and its capture gain compensates, so the
//!   stream level stays its own ([`levels`]). "Stream only" is the near-silent
//!   level 0.001 (−60 dB), not mute. Every session level Candela changes is
//!   journaled first and put back when the channel goes, when Candela stops, at
//!   the next start after a crash and when Candela is uninstalled ([`journal`]).
//! - **Not built (deferred):** the optional routing mode (option B of 3.7.4),
//!   which would move a program to a silent output through Windows' undocumented
//!   per-app device interface and play a monitor mix of Candela's own. The
//!   mixes never call that interface (a program's own output, [`crate::apps`],
//!   does when the user chooses one), and nothing in Candela deletes Windows'
//!   stored per-app device choices.
//! - **Echo rules** ([`guard`]): a program that records the microphone is never
//!   added to that microphone's stream mix; Candela never captures itself.
//! - **Linux** ([`pipewire`]): PipeWire virtual devices, a sink per channel and the
//!   stream mix as a virtual microphone, objects of Candela's own connection that
//!   vanish with it. The plan is built and tested; the connection that would
//!   create it is not (section 14 of the description).
//! - **Demo mode** ([`demo`]): pretend programs and meters.

#[cfg(windows)]
mod cable_out;
mod demo;
#[cfg_attr(not(windows), allow(dead_code))]
mod drift;
pub mod guard;
pub mod journal;
pub mod levels;
#[cfg_attr(not(windows), allow(dead_code))]
mod mixer;
pub mod pipewire;
#[cfg_attr(not(windows), allow(dead_code))]
mod resample;
#[cfg_attr(not(windows), allow(dead_code))]
mod rest;
#[cfg_attr(not(windows), allow(dead_code))]
mod stereo;
/// The ring's format, shared with Candela's audio plugin (the same file).
#[allow(dead_code)]
#[path = "../../../candela-apo/src/mixring.rs"]
pub mod ring;
/// Whether a ring's section that was there already is one of Candela's, shared
/// with the plugin (the same file).
#[allow(dead_code)]
#[path = "../../../candela-apo/src/section.rs"]
pub mod section;
#[cfg(windows)]
pub(crate) mod windows;

pub use journal::{Journal, Volume};
pub use levels::Fader;

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// The most channels.
pub const MAX_CHANNELS: usize = 16;
/// The longest name or id kept.
pub const MAX_TEXT: usize = 300;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Where a channel's sound comes from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Source {
    /// One program's sound with the processes it started, by program file
    /// (`spotify.exe`).
    App { exe: String },
    /// Everything an output plays, by its id.
    Output { id: String },
    /// Another input device (a second microphone, line in), by its id.
    Input { id: String },
}

impl Source {
    /// `app`, `output` or `input`.
    pub fn kind(&self) -> &'static str {
        match self {
            Source::App { .. } => "app",
            Source::Output { .. } => "output",
            Source::Input { .. } => "input",
        }
    }

    /// Whether the channel has a monitor level of its own in the default mode:
    /// only programs do (their Windows session level). An output's sound is what
    /// the user already hears there; an input device isn't heard at all, and
    /// playing it would need Candela's own monitor playback (option B, not built).
    pub fn has_monitor(&self) -> bool {
        matches!(self, Source::App { .. })
    }
}

/// One channel as the configuration keeps it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Channel {
    /// Its id (`spotify`, `game-2`): letters, digits and dashes.
    pub id: String,
    /// What to call it ("Spotify").
    pub name: String,
    pub source: Source,
    #[serde(default)]
    pub stream: Fader,
    #[serde(default)]
    pub monitor: Fader,
}

/// Where the stream mix goes out of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Output {
    /// Added to the microphone by Candela's audio plugin (the ring).
    #[default]
    Microphone,
    /// Played into a virtual cable, recorded from its other end.
    Cable,
}

impl Output {
    fn is_microphone(&self) -> bool {
        *self == Output::Microphone
    }
}

/// The virtual cable the stream mix is played into: both its ends, by the ids
/// the sound devices list them by, and their names when it was chosen.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CableChoice {
    /// What to call it ("VB-CABLE").
    pub name: String,
    /// Where the stream mix is played into ("CABLE Input").
    pub playback: String,
    pub playback_name: String,
    /// Where programs record it ("CABLE Output").
    pub recording: String,
    pub recording_name: String,
}

/// The mixes, as the configuration keeps them (`mixes`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MixesConfig {
    /// The microphone the stream mix goes out of, by the id the sound devices
    /// list it by; empty: none chosen. Into a cable: the voice in the mix.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub microphone: String,
    /// Its name when it was chosen, to show it by while it isn't connected.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub microphone_name: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub channels: Vec<Channel>,
    /// Out of the microphone (the default) or into the virtual cable.
    #[serde(skip_serializing_if = "Output::is_microphone")]
    pub output: Output,
    /// The virtual cable last chosen, kept while the stream mix goes out of the
    /// microphone again.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cable: Option<CableChoice>,
}

impl MixesConfig {
    pub fn is_empty(&self) -> bool {
        self.microphone.is_empty() && self.channels.is_empty() && self.cable.is_none() && self.output.is_microphone()
    }

    /// The cable the stream mix is played into, when it goes into one.
    pub fn to_cable(&self) -> Option<&CableChoice> {
        self.cable.as_ref().filter(|c| self.output == Output::Cable && !c.playback.is_empty())
    }

    /// Where programs record the stream mix (its id and name): the cable's
    /// recording end, or the microphone. A program recording it stays out of
    /// the mix (the echo rules).
    pub fn recorded(&self) -> (&str, &str) {
        match self.to_cable() {
            Some(c) => (&c.recording, &c.recording_name),
            None => (&self.microphone, &self.microphone_name),
        }
    }

    /// Whether the engine has work: channels, or a voice to play into the cable.
    pub fn runs(&self) -> bool {
        !self.channels.is_empty() || (self.to_cable().is_some() && !self.microphone.is_empty())
    }

    pub fn channel(&self, id: &str) -> Option<&Channel> {
        self.channels.iter().find(|c| c.id == id)
    }
}

/// A program that has sound open, for adding a channel.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Program {
    /// Its program file, lower case.
    pub exe: String,
    /// What to call it.
    pub name: String,
    /// It plays something now.
    pub playing: bool,
    /// It records the microphone the stream mix goes out of (so it can't go
    /// into the stream mix, [`guard`]).
    pub records_microphone: bool,
}

/// The ring and the plugin, as the service sees them.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct RingStatus {
    /// How the ring was reached (section 3.8.3): `local` (step 1: Candela made it
    /// in its own session and the plugin opens it), `global` (step 2: the plugin
    /// made it and Candela opened it), or `none`.
    pub route: &'static str,
    /// The section's name.
    pub name: Option<String>,
    /// The last error making or opening it, in words with its code.
    pub error: Option<String>,
    /// The plugin reads it now (its read position moves: an app records the
    /// microphone).
    pub reading: bool,
    /// The microphone's rate and channels as the plugin reported them.
    pub rate: Option<u32>,
    pub channels: Option<u32>,
    /// The limiter worked on the mix lately.
    pub limiting: bool,
    pub underruns: u32,
    pub jumps: u32,
}

/// One channel as the engine sees it.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ChannelStatus {
    pub id: String,
    /// - `running`: its sound reaches the mix;
    /// - `waiting`: its program isn't running, or plays nothing yet, or its
    ///   device isn't there;
    /// - `held_back`: its program records the microphone, or (an output) a
    ///   program that does plays on it (`why`);
    /// - `failed`: Windows refused to capture it (`why`);
    /// - `unsupported`: this Windows can't capture one program (`why`);
    /// - `not_recordable`: the program plays (Windows' meter moves) but its
    ///   capture stays silent: a call's audio or protected content (3.2.6).
    pub state: &'static str,
    pub why: Option<String>,
    /// How a program is captured: `float32` or `pcm16` (16-bit: no near-silent
    /// monitor levels).
    pub capture: Option<&'static str>,
    /// A program's Windows session level now.
    pub session_level: Option<f32>,
    /// A monitor level the user set in Windows' Volume Mixer since, which
    /// Candela takes as the channel's new monitor level.
    pub monitor_from_windows: Option<Fader>,
    /// Drift control's correction, in parts per million.
    pub ppm: f64,
    /// The FIFO's fill, in milliseconds.
    pub fill_ms: f64,
    pub underruns: u64,
    pub dropped: u64,
}

/// The stream mix played into a virtual cable, as the engine sees it.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct CableStatus {
    /// `running` (played into the cable), `waiting` (the cable isn't there)
    /// or `failed` (Windows refused to play into it, `why`).
    pub state: &'static str,
    pub why: Option<String>,
    /// The cable's rate, which the mix runs at.
    pub rate: Option<u32>,
    /// Your voice: `running`, `none` (no microphone chosen), `waiting` (it
    /// isn't connected) or `failed` (`voice_why`).
    pub voice: &'static str,
    pub voice_why: Option<String>,
    /// How far ahead of the cable the mix is written, in milliseconds.
    pub lead_ms: f64,
    /// Times the cable ran out of sound to play.
    pub underruns: u64,
}

/// The engine's state.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct EngineStatus {
    /// `windows`, `pipewire`, `demo` or `none`.
    pub backend: &'static str,
    /// One program's sound can be captured here (Windows 10 2004 and later).
    pub app_capture: bool,
    /// Why not, in words.
    pub app_capture_why: Option<String>,
    /// Windows' build number.
    pub build: Option<u32>,
    pub ring: RingStatus,
    pub channels: Vec<ChannelStatus>,
    /// A problem with the whole engine, in words.
    pub problem: Option<String>,
    /// Linux: the PipeWire objects the mixes need.
    pub pipewire: Option<Vec<pipewire::Planned>>,
    /// The stream mix played into a virtual cable, while it goes there.
    pub cable: Option<CableStatus>,
}

/// Meter levels 0..1 (on the devices' decibel scale, [`crate::meter`]) since
/// the last read.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Levels {
    pub channels: BTreeMap<String, f32>,
    pub mix: f32,
}

/// What runs the mixes: Windows' engine, Linux's plan, or the demo's pretence.
trait Engine: Send {
    /// Follows the configuration: captures, levels, the ring's microphone.
    fn apply(&mut self, cfg: &MixesConfig);
    fn status(&mut self) -> EngineStatus;
    /// The meters since the last call.
    fn levels(&mut self) -> Levels;
    /// Programs that have sound open, and which record the microphone.
    fn programs(&mut self) -> Vec<Program>;
    /// A program's Windows session level now, as a monitor fader (what a new
    /// channel for it starts at, so adding it changes nothing heard).
    fn monitor_now(&mut self, exe: &str) -> Option<Fader>;
    /// Stops everything and puts every session level back.
    fn stop(&mut self);
}

/// Which engine to run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    /// This system's (Windows; PipeWire's plan on Linux; nothing elsewhere).
    Native,
    /// Pretend programs, levels and a plugin, for demo mode.
    Demo,
}

/// The mixes' engine, shared by the service's requests.
pub struct MixEngine {
    engine: Mutex<Box<dyn Engine>>,
}

impl MixEngine {
    /// Starts the engine. `journal`: the file of changed session levels (in
    /// Candela's settings folder), read at once so that what a crash left
    /// changed is put back.
    pub fn new(backend: Backend, journal: Option<std::path::PathBuf>) -> MixEngine {
        let engine: Box<dyn Engine> = match backend {
            Backend::Demo => Box::new(demo::DemoEngine::new()),
            Backend::Native => native(journal),
        };
        MixEngine { engine: Mutex::new(engine) }
    }

    pub fn apply(&self, cfg: &MixesConfig) {
        lock(&self.engine).apply(cfg);
    }

    /// Hands the engine the configuration `now` gives, read while the engine is
    /// held: of two changes applied at once, the later one is the one kept.
    pub fn apply_with(&self, now: impl FnOnce() -> MixesConfig) {
        let mut engine = lock(&self.engine);
        let cfg = now();
        engine.apply(&cfg);
    }

    pub fn status(&self) -> EngineStatus {
        lock(&self.engine).status()
    }

    pub fn levels(&self) -> Levels {
        lock(&self.engine).levels()
    }

    pub fn programs(&self) -> Vec<Program> {
        lock(&self.engine).programs()
    }

    pub fn monitor_now(&self, exe: &str) -> Option<Fader> {
        lock(&self.engine).monitor_now(exe)
    }

    /// Stops the captures and puts every session level Candela changed back
    /// (when the service stops); [`MixEngine::apply`] starts it again.
    pub fn stop(&self) {
        lock(&self.engine).stop();
    }
}

impl Drop for MixEngine {
    fn drop(&mut self) {
        self.engine.get_mut().unwrap_or_else(PoisonError::into_inner).stop();
    }
}

#[cfg(windows)]
fn native(journal: Option<std::path::PathBuf>) -> Box<dyn Engine> {
    Box::new(windows::WindowsEngine::new(journal))
}

#[cfg(target_os = "linux")]
fn native(_journal: Option<std::path::PathBuf>) -> Box<dyn Engine> {
    Box::new(pipewire::PlanEngine::new())
}

#[cfg(not(any(windows, target_os = "linux")))]
fn native(_journal: Option<std::path::PathBuf>) -> Box<dyn Engine> {
    Box::new(Unsupported)
}

/// Where there is no way to mix (macOS).
#[cfg(not(any(windows, target_os = "linux")))]
struct Unsupported;

#[cfg(not(any(windows, target_os = "linux")))]
impl Engine for Unsupported {
    fn apply(&mut self, _cfg: &MixesConfig) {}
    fn status(&mut self) -> EngineStatus {
        EngineStatus {
            backend: "none",
            problem: Some(format!("audio mixes are not supported on {} yet", std::env::consts::OS)),
            ring: RingStatus { route: "none", ..RingStatus::default() },
            ..EngineStatus::default()
        }
    }
    fn levels(&mut self) -> Levels {
        Levels::default()
    }
    fn programs(&mut self) -> Vec<Program> {
        Vec::new()
    }
    fn monitor_now(&mut self, _exe: &str) -> Option<Fader> {
        None
    }
    fn stop(&mut self) {}
}

/// Puts back the session levels journaled in `journal` (the uninstaller's step,
/// and `candela --restore-mixes`): those still at Candela's level go back to
/// what they were; programs that don't run keep their entries. Returns what it
/// did, in words, one line each. Windows only; elsewhere nothing is journaled.
pub fn restore_journal(journal: std::path::PathBuf) -> Vec<String> {
    #[cfg(windows)]
    {
        windows::restore_journal(journal)
    }
    #[cfg(not(windows))]
    {
        let _ = journal;
        Vec::new()
    }
}

/// The security descriptor of the ring the service makes in its own session
/// (docs/protocols/windows-audio-mixes.md, 13.3, step 1): all access for SYSTEM
/// and the signed-in user (`user`, a SID's text), map read and write and the
/// right to read who made it (0x20006: the plugin checks that, `section.rs`)
/// for Local Service and the Windows Audio service's own SID (`audiosrv`, left
/// out when it can't be looked up), nobody else; medium integrity with no write-up
/// and no read-up, so low-integrity programs (browser sandboxes) can neither put
/// sound in nor listen.
pub fn service_sddl(user: &str, audiosrv: Option<&str>) -> String {
    let mut sddl = format!("D:P(A;;0xF001F;;;SY)(A;;0xF001F;;;{user})(A;;0x20006;;;LS)");
    if let Some(sid) = audiosrv {
        sddl.push_str(&format!("(A;;0x20006;;;{sid})"));
    }
    sddl.push_str("S:(ML;;NWNR;;;ME)");
    sddl
}

/// A channel id made from `name`, unlike every id in `taken`: lower-case
/// letters and digits joined by dashes (`Voice Chat` → `voice-chat`, then
/// `voice-chat-2`).
pub fn channel_id(name: &str, taken: &[&str]) -> String {
    let mut base = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            base.push(c);
        } else if !base.is_empty() && !base.ends_with('-') {
            base.push('-');
        }
        if base.len() >= 24 {
            break;
        }
    }
    let base = base.trim_end_matches('-');
    let base = if base.is_empty() { "channel" } else { base };
    if !taken.contains(&base) {
        return base.to_string();
    }
    (2..)
        .map(|n| format!("{base}-{n}"))
        .find(|id| !taken.contains(&id.as_str()))
        .unwrap_or_else(|| base.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rings_names_and_descriptor_follow_the_golden_values() {
        // 13.4: the microphone's endpoint id gives the names.
        let mic = "{0.0.1.00000000}.{6b0f3a52-9d1c-4e7a-8b25-3c4d5e6f7a81}";
        assert_eq!(ring::local_name(mic).as_deref(), Some("Local\\CandelaMix.6b0f3a52-9d1c-4e7a-8b25-3c4d5e6f7a81"));
        assert_eq!(ring::session_name(1, mic).as_deref(), Some("Session\\1\\CandelaMix.6b0f3a52-9d1c-4e7a-8b25-3c4d5e6f7a81"));
        assert_eq!(ring::global_name(mic).as_deref(), Some("Global\\CandelaMix.6b0f3a52-9d1c-4e7a-8b25-3c4d5e6f7a81"));
        // 13.3, step 1, with the user's and the audio service's SIDs filled in.
        assert_eq!(
            service_sddl("S-1-5-21-1-2-3-1001", Some("S-1-5-80-1-2-3-4-5")),
            "D:P(A;;0xF001F;;;SY)(A;;0xF001F;;;S-1-5-21-1-2-3-1001)(A;;0x20006;;;LS)(A;;0x20006;;;S-1-5-80-1-2-3-4-5)S:(ML;;NWNR;;;ME)"
        );
        // Never Everyone, Authenticated Users, All Application Packages or a low label.
        let sddl = service_sddl("S-1-5-21-1-2-3-1001", None);
        for wide in [";;;WD)", ";;;AU)", ";;;AC)", ";;;LW)", "D:NO_ACCESS_CONTROL"] {
            assert!(!sddl.contains(wide), "{wide} in {sddl}");
        }
        assert!(sddl.ends_with("S:(ML;;NWNR;;;ME)"));
    }

    #[test]
    fn channel_ids_are_tidy_and_unique() {
        assert_eq!(channel_id("Voice Chat", &[]), "voice-chat");
        assert_eq!(channel_id("Spotify", &["spotify"]), "spotify-2");
        assert_eq!(channel_id("Spotify", &["spotify", "spotify-2"]), "spotify-3");
        assert_eq!(channel_id("  !!  ", &[]), "channel");
        assert_eq!(channel_id("Line In (High Definition Audio)", &[]), "line-in-high-definition");
    }

    #[test]
    fn the_configuration_reads_back_with_defaults() {
        let cfg: MixesConfig = serde_json::from_str(
            r#"{"microphone":"mic","channels":[{"id":"game","name":"Game","source":{"kind":"app","exe":"game.exe"}}]}"#,
        )
        .unwrap();
        assert_eq!(cfg.channels[0].stream, Fader::default());
        assert_eq!(cfg.channels[0].source, Source::App { exe: "game.exe".into() });
        let text = serde_json::to_string(&cfg).unwrap();
        assert!(text.contains(r#""source":{"kind":"app","exe":"game.exe"}"#), "{text}");
        assert!(MixesConfig::default().is_empty());
        assert_eq!(serde_json::to_string(&MixesConfig::default()).unwrap(), "{}");
        assert!(Source::App { exe: String::new() }.has_monitor());
        assert!(!Source::Output { id: String::new() }.has_monitor());
    }

    /// Shared memory another program may have made is read only where Windows
    /// says it is committed: a section made with SEC_RESERVE has a size but no
    /// pages, and reading it would end the audio engine or the service. The four
    /// places that size a view with `VirtualQuery` look at its state.
    #[test]
    fn every_shared_view_is_read_only_where_it_is_committed() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        for file in [
            "candela-apo/src/mixmap.rs",
            "candela-audio/src/mixes/windows.rs",
            "candela-osd/src/rtss.rs",
            "candela-sensors/src/win.rs",
        ] {
            let code = std::fs::read_to_string(root.join(file)).unwrap();
            let calls: Vec<usize> = code.match_indices("VirtualQuery(").map(|(i, _)| i).collect();
            assert!(!calls.is_empty(), "{file}");
            for at in calls {
                let after = &code[at..];
                let size = after.find("RegionSize").unwrap_or_else(|| panic!("{file}: no size"));
                assert!(after[..size + 80.min(after.len() - size)].contains("MEM_COMMIT"), "{file}: the size is taken whatever the state");
            }
        }
    }
}

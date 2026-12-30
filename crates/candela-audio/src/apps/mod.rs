//! Programs' sound: which programs play (their audio sessions or streams), how
//! loud, on which output, and the system's default output; for per-app outputs,
//! per-app volume and ChatMix (the service's `audio_apps.rs`).
//!
//! - **Windows** ([`windows`]): the audio sessions on the active outputs (system
//!   sounds left out) with their `ISimpleAudioVolume`, and the per-app default
//!   output Windows keeps for each program (Settings › System › Sound › Volume
//!   mixer, "Output device"), set through Windows' `AudioPolicyConfig` factory as
//!   EarTrumpet does (ported from EarTrumpet, MIT; THIRD-PARTY-NOTICES.md). The
//!   default output is set through `IPolicyConfig`, as EarTrumpet does too.
//! - **Linux** ([`pulse`]): the playback streams (sink inputs) and outputs
//!   (sinks) of PulseAudio or PipeWire's PulseAudio server, through `pactl`: a
//!   stream is moved to another sink, its volume and mute set, the default sink
//!   set. Each call runs `pactl` once; nothing runs in between.
//! - **Demo** ([`DemoApps`]): made-up programs that remember what is set.
//!
//! Some programs' sound can be held open ([`AppAudio::hold`]; Windows and the
//! demo) to read how loud they play and fade their level many times a second,
//! without listing every program each time.
//!
//! Which programs record, and from which input ([`AppAudio::recordings`]):
//! Windows' active audio sessions on the capture endpoints, Candela's own left
//! out; in the demo, Discord on the default microphone and OBS on the virtual
//! cable's output. Not listed elsewhere yet.
//!
//! A program is known by its program file, lower case: `spotify.exe` on
//! Windows, the process binary on Linux (`firefox`). Nothing here keeps a
//! choice; the service reapplies its choices when a program starts playing.

#[cfg(not(windows))]
pub mod pulse;
#[cfg(windows)]
mod windows;

use crate::devices::{AudioDevice, DeviceSource};
use crate::mixes::Volume;
use serde::Serialize;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// One program with sound open.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AppSound {
    /// Its program file, lower case (`spotify.exe`; `firefox` on Linux).
    pub exe: String,
    /// What to call it ("Spotify").
    pub name: String,
    /// It plays something now.
    pub playing: bool,
    /// Its volume 0..1 (the loudest of its sessions or streams).
    pub volume: f32,
    /// Every session or stream of it is muted.
    pub muted: bool,
    /// The outputs it plays on now, by id.
    pub plays_on: Vec<String>,
    /// The output the system plays it on by choice (Windows' per-app output, the
    /// same for every process of it; Linux: the sink every stream of it is on,
    /// when that isn't the default), `None` when it follows the default.
    pub chosen: Option<String>,
    /// Its processes with sound open (Windows), or its streams (Linux).
    #[serde(skip)]
    pub handles: Vec<u32>,
}

/// One program recording from an input now (an active capture session).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Recording {
    /// Its program file, lower case.
    pub exe: String,
    /// What to call it.
    pub name: String,
    /// The input it records from, by id.
    pub input: String,
    /// Its processes recording from that input (Windows; for its icon).
    #[serde(skip)]
    pub handles: Vec<u32>,
}

/// The outputs, inputs and programs now.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct AppsSnapshot {
    pub outputs: Vec<AudioDevice>,
    pub inputs: Vec<AudioDevice>,
    pub apps: Vec<AppSound>,
}

impl AppsSnapshot {
    pub fn app(&self, exe: &str) -> Option<&AppSound> {
        self.apps.iter().find(|a| a.exe == exe)
    }

    pub fn default_output(&self) -> Option<&AudioDevice> {
        self.outputs.iter().find(|d| d.default)
    }

    pub fn default_input(&self) -> Option<&AudioDevice> {
        self.inputs.iter().find(|d| d.default)
    }
}

/// Reads and sets programs' sound. Calls may block a moment (COM, `pactl`); call
/// them off the async runtime.
pub trait AppAudio: Send {
    /// `windows`, `pulse` or `demo`.
    fn backend(&self) -> &'static str;
    /// The outputs, inputs and programs now.
    fn snapshot(&mut self) -> Result<AppsSnapshot, String>;
    /// Sets every session or stream of program `exe` to `volume`.
    fn set_volume(&mut self, exe: &str, volume: Volume) -> Result<(), String>;
    /// Plays program `exe` on output `output` (`None`: the default output again):
    /// each of its processes (Windows) or streams (Linux) running now.
    fn set_output(&mut self, exe: &str, output: Option<&str>) -> Result<(), String>;
    /// Makes `id` the system's default output.
    fn set_default_output(&mut self, id: &str) -> Result<(), String>;
    /// Whether programs' sound can be held open here ([`Self::hold`]).
    fn can_hold(&self) -> bool {
        false
    }
    /// Holds the sound the programs `exes` have open now. What they open later
    /// isn't in it: hold them again. For the calling thread only.
    fn hold(&mut self, _exes: &[String]) -> Result<Box<dyn HeldApps>, String> {
        Err(format!("how loud a program plays isn't known on {} yet", std::env::consts::OS))
    }
    /// The programs recording now, one entry per program and input, Candela's
    /// own left out.
    fn recordings(&mut self) -> Result<Vec<Recording>, String> {
        Err(format!("which programs record isn't known on {} yet", std::env::consts::OS))
    }
}

/// Some programs' sound held open: how loud they play now, and their level, for
/// calls many times a second.
pub trait HeldApps {
    /// How loud program `exe` plays now, 0..1 of full scale and before its own
    /// volume (0: silence, or not held).
    fn peak(&mut self, exe: &str) -> f32;
    /// Its volume now; `None` when it isn't held or its sound is gone.
    fn volume(&mut self, exe: &str) -> Option<Volume>;
    /// Sets its volume, on every session held.
    fn set_volume(&mut self, exe: &str, volume: Volume) -> Result<(), String>;
}

/// Where this platform's programs' sound can be read and set.
pub fn supported() -> bool {
    cfg!(any(windows, target_os = "linux"))
}

/// The backend for `source`: the system's, or the demo's.
pub fn open(source: DeviceSource) -> Box<dyn AppAudio> {
    match source {
        DeviceSource::Demo => Box::new(DemoApps::new()),
        DeviceSource::Native => native(),
    }
}

#[cfg(windows)]
fn native() -> Box<dyn AppAudio> {
    Box::new(windows::WindowsApps::new())
}

#[cfg(target_os = "linux")]
fn native() -> Box<dyn AppAudio> {
    Box::new(pulse::PulseApps::new())
}

#[cfg(not(any(windows, target_os = "linux")))]
fn native() -> Box<dyn AppAudio> {
    struct Unsupported;
    impl AppAudio for Unsupported {
        fn backend(&self) -> &'static str {
            "none"
        }
        fn snapshot(&mut self) -> Result<AppsSnapshot, String> {
            Err(format!("programs' sound can't be set on {} yet", std::env::consts::OS))
        }
        fn set_volume(&mut self, _: &str, _: Volume) -> Result<(), String> {
            self.snapshot().map(|_| ())
        }
        fn set_output(&mut self, _: &str, _: Option<&str>) -> Result<(), String> {
            self.snapshot().map(|_| ())
        }
        fn set_default_output(&mut self, _: &str) -> Result<(), String> {
            self.snapshot().map(|_| ())
        }
    }
    Box::new(Unsupported)
}

/// The start of the device interface path Windows' per-app output takes for an
/// endpoint id (EarTrumpet's `MMDEVAPI_TOKEN`).
#[cfg_attr(not(windows), allow(dead_code))]
const MMDEVAPI: &str = r"\\?\SWD#MMDEVAPI#";
/// Its end for an output (`DEVINTERFACE_AUDIO_RENDER`) and for an input
/// (`DEVINTERFACE_AUDIO_CAPTURE`).
#[cfg_attr(not(windows), allow(dead_code))]
const RENDER_INTERFACE: &str = "#{e6327cad-dcec-4949-ae8a-991e976a79d2}";
#[cfg_attr(not(windows), allow(dead_code))]
const CAPTURE_INTERFACE: &str = "#{2eef81be-33fa-4800-9670-1cd474972c3f}";

/// The device interface path of endpoint `id` (`{0.0.0.00000000}.{…}`), as
/// Windows' per-app output takes it.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn interface_path(id: &str, output: bool) -> String {
    format!("{MMDEVAPI}{id}{}", if output { RENDER_INTERFACE } else { CAPTURE_INTERFACE })
}

/// The endpoint id in a device interface path Windows' per-app output gives
/// (`None` for an empty one: the program follows the default).
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn endpoint_of_path(path: &str) -> Option<String> {
    let path = path.trim();
    if path.is_empty() {
        return None;
    }
    let lower = path.to_ascii_lowercase();
    let start = if lower.starts_with(&MMDEVAPI.to_ascii_lowercase()) { MMDEVAPI.len() } else { 0 };
    let end = [RENDER_INTERFACE, CAPTURE_INTERFACE]
        .iter()
        .find(|t| lower.ends_with(&t.to_ascii_lowercase()))
        .map_or(path.len(), |t| path.len() - t.len());
    (end > start).then(|| path[start..end].to_string())
}

/// "Spotify" for `spotify.exe`, "Firefox" for `firefox`.
pub(crate) fn app_name(exe: &str) -> String {
    let stem = exe.strip_suffix(".exe").unwrap_or(exe);
    let mut c = stem.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => exe.to_string(),
    }
}

/// The volume of several sessions or streams as one: the loudest, muted only
/// when all are.
pub(crate) fn combined(volumes: &[Volume]) -> Volume {
    Volume {
        level: volumes.iter().map(|v| v.level).fold(0.0, f32::max),
        muted: !volumes.is_empty() && volumes.iter().all(|v| v.muted),
    }
}

/// Made-up programs for demo mode on the demo's devices
/// ([`crate::demo_list`]): what is set stays set while the service runs.
pub struct DemoApps {
    default_output: String,
    /// Shared with what is held of them ([`DemoHeld`]).
    apps: Arc<Mutex<Vec<AppSound>>>,
    /// When the demo's voices began ([`demo_voice`]).
    since: Instant,
}

/// How loud a voice of the demo is `at` after its start: three seconds of talk
/// in every ten, silence between.
fn demo_voice(at: Duration) -> f32 {
    if at.as_millis() % 10_000 < 3_000 { 0.2 } else { 0.0 }
}

fn locked(apps: &Mutex<Vec<AppSound>>) -> MutexGuard<'_, Vec<AppSound>> {
    apps.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The demo's programs held: they all play the demo's voice.
struct DemoHeld {
    apps: Arc<Mutex<Vec<AppSound>>>,
    exes: Vec<String>,
    since: Instant,
}

impl HeldApps for DemoHeld {
    fn peak(&mut self, exe: &str) -> f32 {
        if self.exes.iter().any(|e| e == exe) { demo_voice(self.since.elapsed()) } else { 0.0 }
    }

    fn volume(&mut self, exe: &str) -> Option<Volume> {
        if !self.exes.iter().any(|e| e == exe) {
            return None;
        }
        locked(&self.apps).iter().find(|a| a.exe == exe).map(|a| Volume { level: a.volume, muted: a.muted })
    }

    fn set_volume(&mut self, exe: &str, volume: Volume) -> Result<(), String> {
        set_demo(&self.apps, exe, |a| {
            a.volume = volume.level.clamp(0.0, 1.0);
            a.muted = volume.muted;
        })
    }
}

/// Changes the demo's program `exe`.
fn set_demo(apps: &Mutex<Vec<AppSound>>, exe: &str, change: impl FnOnce(&mut AppSound)) -> Result<(), String> {
    match locked(apps).iter_mut().find(|a| a.exe == exe) {
        Some(a) => {
            change(a);
            Ok(())
        }
        None => Err(format!("{exe:?} has no sound open")),
    }
}

impl DemoApps {
    pub fn new() -> DemoApps {
        let list = crate::demo_list();
        let default_output = list.outputs.iter().find(|d| d.default).map(|d| d.id.clone()).unwrap_or_default();
        let apps = list
            .apps
            .iter()
            .zip([0.8f32, 1.0, 0.6])
            .enumerate()
            .map(|(i, (a, volume))| AppSound {
                exe: a.exe.clone(),
                name: a.name.clone(),
                playing: a.playing,
                volume,
                muted: false,
                plays_on: vec![default_output.clone()],
                chosen: None,
                handles: vec![1000 + i as u32],
            })
            .collect();
        DemoApps { default_output, apps: Arc::new(Mutex::new(apps)), since: Instant::now() }
    }
}

impl Default for DemoApps {
    fn default() -> Self {
        Self::new()
    }
}

impl AppAudio for DemoApps {
    fn backend(&self) -> &'static str {
        "demo"
    }

    fn snapshot(&mut self) -> Result<AppsSnapshot, String> {
        let mut list = crate::demo_list();
        for d in &mut list.outputs {
            d.default = d.id == self.default_output;
        }
        let mut apps = locked(&self.apps);
        for a in apps.iter_mut() {
            a.plays_on = vec![a.chosen.clone().unwrap_or_else(|| self.default_output.clone())];
        }
        Ok(AppsSnapshot { outputs: list.outputs, inputs: list.inputs, apps: apps.clone() })
    }

    fn set_volume(&mut self, exe: &str, volume: Volume) -> Result<(), String> {
        set_demo(&self.apps, exe, |a| {
            a.volume = volume.level.clamp(0.0, 1.0);
            a.muted = volume.muted;
        })
    }

    fn can_hold(&self) -> bool {
        true
    }

    fn hold(&mut self, exes: &[String]) -> Result<Box<dyn HeldApps>, String> {
        Ok(Box::new(DemoHeld { apps: Arc::clone(&self.apps), exes: exes.to_vec(), since: self.since }))
    }

    fn set_output(&mut self, exe: &str, output: Option<&str>) -> Result<(), String> {
        if let Some(id) = output
            && !crate::demo_list().outputs.iter().any(|d| d.id == id)
        {
            return Err(format!("there is no output {id:?}"));
        }
        set_demo(&self.apps, exe, |a| a.chosen = output.map(str::to_string))
    }

    fn set_default_output(&mut self, id: &str) -> Result<(), String> {
        if !crate::demo_list().outputs.iter().any(|d| d.id == id) {
            return Err(format!("there is no output {id:?}"));
        }
        self.default_output = id.to_string();
        Ok(())
    }

    fn recordings(&mut self) -> Result<Vec<Recording>, String> {
        let list = crate::demo_list();
        let default = list.inputs.iter().find(|d| d.default).map(|d| d.id.clone()).unwrap_or_default();
        let rec = |exe: &str, name: &str, input: &str, pid| Recording { exe: exe.into(), name: name.into(), input: input.into(), handles: vec![pid] };
        Ok(vec![rec("discord.exe", "Discord", &default, 2000), rec("obs64.exe", "OBS Studio", "demo-in-cable", 2001)])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoint_ids_and_interface_paths() {
        let id = "{0.0.0.00000000}.{1b2c3d4e-0000-4000-8000-0123456789ab}";
        let path = interface_path(id, true);
        assert_eq!(path, format!(r"\\?\SWD#MMDEVAPI#{id}#{{e6327cad-dcec-4949-ae8a-991e976a79d2}}"));
        assert_eq!(endpoint_of_path(&path).as_deref(), Some(id));
        assert_eq!(endpoint_of_path(&interface_path(id, false)).as_deref(), Some(id));
        assert_eq!(endpoint_of_path(&path.to_lowercase()).as_deref(), Some(id.to_lowercase().as_str()), "any case");
        assert_eq!(endpoint_of_path(""), None);
        assert_eq!(endpoint_of_path(id).as_deref(), Some(id), "a bare id stays");
    }

    #[test]
    fn several_sessions_count_as_one() {
        let v = |level, muted| Volume { level, muted };
        assert_eq!(combined(&[v(0.2, true), v(0.7, false)]), v(0.7, false));
        assert_eq!(combined(&[v(0.2, true), v(0.5, true)]), v(0.5, true));
        assert_eq!(combined(&[]), v(0.0, false));
    }

    #[test]
    fn the_demo_remembers_what_is_set() {
        let mut demo = open(DeviceSource::Demo);
        assert_eq!(demo.backend(), "demo");
        let snap = demo.snapshot().unwrap();
        assert_eq!(snap.apps.len(), 3);
        assert_eq!(snap.default_output().unwrap().id, "demo-out-speakers");
        let spotify = snap.app("spotify.exe").unwrap();
        assert_eq!((spotify.chosen.as_deref(), spotify.plays_on.as_slice()), (None, &["demo-out-speakers".to_string()][..]));

        demo.set_output("spotify.exe", Some("demo-out-headset")).unwrap();
        demo.set_volume("aces.exe", Volume { level: 0.25, muted: true }).unwrap();
        demo.set_default_output("demo-out-monitor").unwrap();
        let snap = demo.snapshot().unwrap();
        let spotify = snap.app("spotify.exe").unwrap();
        assert_eq!(spotify.chosen.as_deref(), Some("demo-out-headset"));
        assert_eq!(spotify.plays_on, ["demo-out-headset"]);
        let aces = snap.app("aces.exe").unwrap();
        assert_eq!((aces.volume, aces.muted), (0.25, true));
        assert_eq!(aces.plays_on, ["demo-out-monitor"], "follows the new default");
        assert_eq!(snap.default_output().unwrap().id, "demo-out-monitor");

        let rec = demo.recordings().unwrap();
        assert_eq!(rec.iter().map(|r| (r.exe.as_str(), r.input.as_str())).collect::<Vec<_>>(), [("discord.exe", "demo-in-mic"), ("obs64.exe", "demo-in-cable")]);

        // Held: the same programs, their level read and set.
        assert!(demo.can_hold());
        let mut held = demo.hold(&["spotify.exe".into()]).unwrap();
        assert!(held.peak("spotify.exe") > 0.0, "the demo starts with talk");
        assert_eq!((held.peak("aces.exe"), held.volume("aces.exe")), (0.0, None), "not held");
        held.set_volume("spotify.exe", Volume { level: 0.3, muted: false }).unwrap();
        assert_eq!(held.volume("spotify.exe"), Some(Volume { level: 0.3, muted: false }));
        assert_eq!(demo.snapshot().unwrap().app("spotify.exe").unwrap().volume, 0.3);
        assert_eq!(demo_voice(Duration::from_secs(5)), 0.0);

        demo.set_output("spotify.exe", None).unwrap();
        assert_eq!(demo.snapshot().unwrap().app("spotify.exe").unwrap().chosen, None);
        assert!(demo.set_output("nothing.exe", None).is_err());
        assert!(demo.set_output("spotify.exe", Some("gone")).is_err());
        assert!(demo.set_default_output("gone").is_err());
    }
}

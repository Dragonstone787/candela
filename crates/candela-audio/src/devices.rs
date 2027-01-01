//! The sound devices and apps there are to listen to, with live levels for the
//! Audio page.
//!
//! A [`DeviceMonitor`] runs a thread only while someone looks: each
//! [`DeviceMonitor::get`] keeps it going for [`KEEP_LISTING`], then it ends. The
//! thread lists the devices every [`RELIST`] (so devices plugged in or out show
//! up) and reads the levels about 20 times a second. On Windows the output
//! devices' and apps' levels are the system's own meters (nothing is recorded);
//! inputs are opened, and their levels measured, only when asked for (opening a
//! microphone shows Windows' "microphone in use" mark), and stay open for
//! [`KEEP_INPUTS`] after that: other parts of the page ask without them in between.
//! Which ones: one by its id, or all of them but those on Bluetooth ([`Inputs`]).
//! Opening a Bluetooth headset's microphone switches the headset to its call sound,
//! so only asking for it by its id opens it.

use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// The thread keeps running this long after the last [`DeviceMonitor::get`].
pub const KEEP_LISTING: Duration = Duration::from_secs(3);
/// Devices are listed again this often.
const RELIST: Duration = Duration::from_secs(2);
/// The inputs stay open this long after the last [`DeviceMonitor::get`] that asked for
/// them, so that a question without them in between doesn't close and open them again.
const KEEP_INPUTS: Duration = Duration::from_secs(1);
/// Levels are read this often.
const METER_EVERY: Duration = Duration::from_millis(50);
/// Levels are shown on a scale of this many decibels below full scale.
pub const METER_RANGE_DB: f32 = 60.0;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// An output or input device.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AudioDevice {
    /// The system's id for it (stays the same across restarts and ports).
    pub id: String,
    /// Its name as the system shows it ("Speakers (Realtek(R) Audio)").
    pub name: String,
    /// It is the default device now.
    pub default: bool,
    /// The hardware behind it (USB ids), to tell which of Candela's devices it is;
    /// not shown as such (the service shows the device it links to).
    #[serde(skip)]
    pub hardware: crate::Hardware,
}

/// An app that has sound open.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AudioApp {
    /// Its program file, lower case (`spotify.exe`).
    pub exe: String,
    /// What to call it ("Spotify").
    pub name: String,
    /// It plays something now.
    pub playing: bool,
}

/// What there is to listen to.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct DeviceList {
    pub outputs: Vec<AudioDevice>,
    pub inputs: Vec<AudioDevice>,
    pub apps: Vec<AudioApp>,
    /// One app's sound can be listened to (Windows 10 2004 and later).
    pub app_capture: bool,
}

/// The list and the levels now.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct DeviceSnapshot {
    pub list: DeviceList,
    /// Levels 0..1 (on a [`METER_RANGE_DB`] scale) by source key (`output:<id>`,
    /// `input:<id>`, `app:<exe>`); inputs only while asked for.
    pub levels: BTreeMap<String, f32>,
    /// Why the devices couldn't be listed.
    pub error: Option<String>,
}

/// A peak 0..1 (full scale 1) on the meters' decibel scale.
pub fn meter(peak: f32) -> f32 {
    if !peak.is_finite() || peak <= 0.0 {
        return 0.0;
    }
    ((20.0 * peak.log10() + METER_RANGE_DB) / METER_RANGE_DB).clamp(0.0, 1.0)
}

/// The inputs to measure: all but those on Bluetooth, and these by their id.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Inputs {
    pub all: bool,
    pub ids: BTreeSet<String>,
}

impl Inputs {
    /// None of them.
    pub fn none() -> Self {
        Self::default()
    }

    /// All but those on Bluetooth.
    pub fn all() -> Self {
        Self { all: true, ids: BTreeSet::new() }
    }

    /// This one only, Bluetooth or not.
    pub fn one(id: &str) -> Self {
        Self { all: false, ids: BTreeSet::from([id.to_string()]) }
    }

    /// Whether any is asked for.
    pub fn any(&self) -> bool {
        self.all || !self.ids.is_empty()
    }

    /// Whether the input `id` is opened and measured.
    pub fn wants(&self, id: &str, bluetooth: bool) -> bool {
        self.ids.contains(id) || (self.all && !bluetooth)
    }
}

/// Lists devices and reads levels, on the monitor's thread.
pub(crate) trait Lister {
    fn list(&mut self) -> Result<DeviceList, String>;
    /// Puts the levels into `out`; inputs' only those `inputs` asks for.
    fn levels(&mut self, inputs: &Inputs, out: &mut BTreeMap<String, f32>);
}

/// Which devices the monitor shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceSource {
    /// The system's (Windows; elsewhere an error says it isn't supported).
    Native,
    /// Made-up devices and apps with levels, for demo mode.
    Demo,
}

struct Shared {
    asked: Mutex<Instant>,
    /// When all inputs were last asked for, and when each one by its id.
    inputs: Mutex<(Option<Instant>, BTreeMap<String, Instant>)>,
    running: AtomicBool,
    snapshot: Mutex<Option<DeviceSnapshot>>,
    ready: Condvar,
}

/// Lists the devices and apps, with levels, while someone asks.
pub struct DeviceMonitor {
    source: DeviceSource,
    shared: Arc<Shared>,
}

impl DeviceMonitor {
    pub fn new(source: DeviceSource) -> Self {
        Self {
            source,
            shared: Arc::new(Shared {
                asked: Mutex::new(Instant::now()),
                inputs: Mutex::new((None, BTreeMap::new())),
                running: AtomicBool::new(false),
                snapshot: Mutex::new(None),
                ready: Condvar::new(),
            }),
        }
    }

    /// The devices and levels now: starts the thread if it isn't running and waits
    /// up to `wait` for its first look. `inputs`: the inputs to measure too.
    pub fn get(&self, inputs: &Inputs, wait: Duration) -> Option<DeviceSnapshot> {
        let now = Instant::now();
        *lock(&self.shared.asked) = now;
        {
            let mut asked = lock(&self.shared.inputs);
            if inputs.all {
                asked.0 = Some(now);
            }
            for id in &inputs.ids {
                asked.1.insert(id.clone(), now);
            }
        }
        if !self.shared.running.swap(true, Ordering::AcqRel) {
            *lock(&self.shared.snapshot) = None;
            let shared = Arc::clone(&self.shared);
            let source = self.source;
            let spawned = std::thread::Builder::new()
                .name("audio-devices".into())
                .spawn(move || run(source, &shared));
            if let Err(e) = spawned {
                self.shared.running.store(false, Ordering::Release);
                return Some(DeviceSnapshot {
                    error: Some(format!("starting the device list: {e}")),
                    ..DeviceSnapshot::default()
                });
            }
        }
        let deadline = Instant::now() + wait;
        let mut snap = lock(&self.shared.snapshot);
        while snap.is_none() {
            let now = Instant::now();
            if now >= deadline {
                return None;
            }
            snap = self
                .shared
                .ready
                .wait_timeout(snap, deadline - now)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        snap.clone()
    }

    /// Whether its thread runs.
    pub fn running(&self) -> bool {
        self.shared.running.load(Ordering::Acquire)
    }
}

fn run(source: DeviceSource, shared: &Shared) {
    let _init = crate::backend::thread_init();
    loop {
        look(source, shared);
        // A `get` that came just as it stopped found it running: go on for it.
        let asked = *lock(&shared.asked);
        if asked.elapsed() >= KEEP_LISTING || shared.running.swap(true, Ordering::AcqRel) {
            return;
        }
    }
}

/// Lists and measures until nobody has asked for [`KEEP_LISTING`].
fn look(source: DeviceSource, shared: &Shared) {
    let mut lister = crate::backend::lister(source);
    let mut listed: Option<Instant> = None;
    let mut list = Ok(DeviceList::default());
    loop {
        let asked = *lock(&shared.asked);
        if asked.elapsed() >= KEEP_LISTING {
            break;
        }
        if listed.is_none_or(|t| t.elapsed() >= RELIST) {
            list = lister.list();
            listed = Some(Instant::now());
        }
        let mut levels = BTreeMap::new();
        let inputs = asked_inputs(shared);
        if list.is_ok() {
            lister.levels(&inputs, &mut levels);
        }
        let snap = match &list {
            Ok(l) => DeviceSnapshot {
                list: l.clone(),
                levels,
                error: None,
            },
            Err(e) => DeviceSnapshot {
                error: Some(e.clone()),
                ..DeviceSnapshot::default()
            },
        };
        *lock(&shared.snapshot) = Some(snap);
        shared.ready.notify_all();
        std::thread::sleep(METER_EVERY);
    }
    // The lister (and any input it opened) goes before saying it stopped.
    drop(lister);
    *lock(&shared.snapshot) = None;
    shared.running.store(false, Ordering::Release);
}

/// The inputs asked for within [`KEEP_INPUTS`]; forgets the others.
fn asked_inputs(shared: &Shared) -> Inputs {
    let mut asked = lock(&shared.inputs);
    let recent = |at: &Instant| at.elapsed() < KEEP_INPUTS;
    asked.1.retain(|_, at| recent(at));
    Inputs { all: asked.0.as_ref().is_some_and(recent), ids: asked.1.keys().cloned().collect() }
}

/// Made-up devices for demo mode, with levels that move like music on the
/// outputs and like someone speaking now and then on the inputs.
pub(crate) struct DemoLister {
    start: Instant,
}

impl DemoLister {
    pub(crate) fn new() -> Self {
        Self {
            start: Instant::now(),
        }
    }
}

/// The demo's devices and apps: speakers (the default output), a USB headset and
/// a monitor's speakers over HDMI; a USB microphone (the default input), the
/// headset's microphone and a line in; and VB-Audio's VB-CABLE, which the demo
/// pretends is installed (`cables::demo`). Only demo mode lists them.
pub fn demo_list() -> DeviceList {
    let dev = |id: &str, name: &str, default| AudioDevice {
        id: id.into(),
        name: name.into(),
        default,
        hardware: crate::Hardware::default(),
    };
    let app = |exe: &str, name: &str, playing| AudioApp {
        exe: exe.into(),
        name: name.into(),
        playing,
    };
    DeviceList {
        outputs: vec![
            dev("demo-out-speakers", "Speakers (High Definition Audio)", true),
            dev("demo-out-headset", "Headset Earphone (USB Headset)", false),
            dev("demo-out-monitor", "Monitor (HDMI Display Audio)", false),
            dev("demo-out-cable", "CABLE Input (VB-Audio Virtual Cable)", false),
        ],
        inputs: vec![
            dev("demo-in-mic", "Microphone (USB Audio Device)", true),
            dev("demo-in-headset", "Headset Microphone (USB Headset)", false),
            dev("demo-in-line", "Line In (High Definition Audio)", false),
            dev("demo-in-cable", "CABLE Output (VB-Audio Virtual Cable)", false),
        ],
        apps: vec![
            app("spotify.exe", "Spotify", true),
            app("aces.exe", "War Thunder", true),
            app("firefox.exe", "Firefox", false),
        ],
        app_capture: true,
    }
}

impl Lister for DemoLister {
    fn list(&mut self) -> Result<DeviceList, String> {
        Ok(demo_list())
    }

    fn levels(&mut self, inputs: &Inputs, out: &mut BTreeMap<String, f32>) {
        let t = self.start.elapsed().as_secs_f32();
        // A beat at 120 BPM falling between beats, with some wobble per source.
        let beat = |bpm: f32, gain: f32, phase: f32| {
            let since = ((t + phase) * bpm / 60.0).fract();
            gain * (0.35 + 0.65 * (-since * 4.0).exp())
        };
        let list = demo_list();
        for d in &list.outputs {
            // What the demo song for this output plays, as listening to it does
            // (`Synthetic::demo_for`): the default output's at 120 BPM, the others
            // at their own tempo and softer, each quiet 4 s in every 40.
            let source = if d.default {
                candela_core::audio::AudioSourceRef::DefaultOutput
            } else {
                candela_core::audio::AudioSourceRef::Output {
                    id: d.id.clone(),
                    name: String::new(),
                }
            };
            let song = crate::backend::synthetic::Synthetic::demo_for(&source);
            // Nothing plays into the pretended cable.
            let level = if song.is_quiet(f64::from(t)) || d.id == "demo-out-cable" {
                0.0
            } else {
                beat(song.bpm, if d.default { 0.9 } else { 0.5 }, 0.0)
            };
            out.insert(format!("output:{}", d.id), level);
        }
        out.insert("app:spotify.exe".into(), beat(120.0, 0.8, 0.0));
        out.insert("app:aces.exe".into(), beat(84.0, 0.6, 0.3));
        out.insert("app:firefox.exe".into(), 0.0);
        if inputs.any() {
            // Someone speaks now and then: syllables for a few seconds, then a
            // pause with the room's hiss.
            let speech = |every: f32, talks: f32, offset: f32, gain: f32| {
                if (t + offset) % every < talks {
                    gain * (0.3 + 0.7 * (t * 6.3).sin().abs() * (t * 1.7 + 0.5).sin().abs())
                } else {
                    0.004
                }
            };
            let levels = [
                ("demo-in-mic", speech(7.0, 3.2, 0.0, 0.8)),
                ("demo-in-headset", speech(11.0, 2.4, 4.0, 0.5)),
                ("demo-in-line", 0.002),
                ("demo-in-cable", 0.0),
            ];
            for (id, level) in levels {
                if inputs.wants(id, false) {
                    out.insert(format!("input:{id}"), level);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meter_scale() {
        assert_eq!(meter(0.0), 0.0);
        assert_eq!(meter(f32::NAN), 0.0);
        assert!((meter(1.0) - 1.0).abs() < 1e-6);
        assert!((meter(0.001) - 0.0).abs() < 1e-6, "−60 dB is the bottom");
        assert!((meter(0.1) - 2.0 / 3.0).abs() < 1e-4, "−20 dB");
    }

    #[test]
    fn the_demo_monitor_lists_and_measures_then_stops() {
        let m = DeviceMonitor::new(DeviceSource::Demo);
        let snap = m.get(&Inputs::none(), Duration::from_secs(5)).expect("a first look");
        assert!(snap.error.is_none());
        assert_eq!(snap.list.outputs.len(), 4);
        assert_eq!(snap.list.inputs.len(), 4);
        for list in [&snap.list.outputs, &snap.list.inputs] {
            assert_eq!(list.iter().filter(|d| d.default).count(), 1, "one default each");
        }
        assert!(snap.levels.contains_key("app:spotify.exe"));
        assert!(
            !snap.levels.keys().any(|k| k.starts_with("input:")),
            "inputs only when asked"
        );
        assert!(m.running());
        // Ask for inputs: they come with the next look.
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let snap = m.get(&Inputs::all(), Duration::from_secs(1)).unwrap();
            if snap.levels.contains_key("input:demo-in-mic") {
                break;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn inputs_stay_open_for_a_moment_after_they_were_last_asked_for() {
        let m = DeviceMonitor::new(DeviceSource::Demo);
        let measured = |snap: DeviceSnapshot| snap.levels.contains_key("input:demo-in-mic");
        let deadline = Instant::now() + Duration::from_secs(30);
        while !measured(m.get(&Inputs::all(), Duration::from_secs(1)).unwrap()) {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(20));
        }
        // Another part of the page asks without them, just after.
        std::thread::sleep(METER_EVERY * 3);
        assert!(measured(m.get(&Inputs::none(), Duration::from_secs(1)).unwrap()), "still open");
        // Nobody asked for them for longer.
        std::thread::sleep(KEEP_INPUTS + METER_EVERY * 3);
        assert!(!measured(m.get(&Inputs::none(), Duration::from_secs(1)).unwrap()));
    }

    #[test]
    fn one_input_asked_for_by_its_id_is_the_only_one_measured() {
        let m = DeviceMonitor::new(DeviceSource::Demo);
        let deadline = Instant::now() + Duration::from_secs(30);
        let snap = loop {
            let snap = m.get(&Inputs::one("demo-in-headset"), Duration::from_secs(1)).unwrap();
            if snap.levels.contains_key("input:demo-in-headset") {
                break snap;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(20));
        };
        let inputs: Vec<&String> = snap.levels.keys().filter(|k| k.starts_with("input:")).collect();
        assert_eq!(inputs, ["input:demo-in-headset"]);
    }

    #[test]
    fn all_inputs_leave_out_those_on_bluetooth_unless_asked_for_by_id() {
        assert!(Inputs::all().wants("usb", false));
        assert!(!Inputs::all().wants("headset", true));
        assert!(Inputs::one("headset").wants("headset", true));
        assert!(!Inputs::one("headset").wants("usb", false));
        assert!(!Inputs::none().any());
    }

    #[cfg(not(windows))]
    #[test]
    fn native_listing_is_unsupported_here() {
        let m = DeviceMonitor::new(DeviceSource::Native);
        let snap = m.get(&Inputs::none(), Duration::from_secs(5)).unwrap();
        assert!(snap.error.is_some() && snap.list.outputs.is_empty());
    }
}

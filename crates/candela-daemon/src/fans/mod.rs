//! Fan control: a controller for every fan and pump channel of every device, run
//! about once a second on a thread of its own ([`spawn`]), and the views and
//! settings behind `/api/fans`. See "Fan control" in `docs/develop/api/fans.md`.
//!
//! Each tick reads the sensors from the signal bus, runs the channels' controllers
//! ([`control`]) and hands each device its commands through its worker
//! ([`crate::devices::DeviceManager::fan_tick`]), which answers with the speeds and
//! the device's own sensors (an AIO's coolant temperature, published here as
//! `sensor:<id>` signals and shown by the hardware monitor through
//! [`DeviceSensors`]). A device that only measures (its driver reads temperatures
//! or electrical values, and it has no fan or pump channels, such as the Lian Li
//! Edge Hub or a power supply) gets an empty request each tick, so its sensors are
//! read the same way ([`measures_only`]).
//!
//! Hands off by default: a channel without settings is unmanaged and its device is
//! never told anything about it. A managed channel's exit setting goes to its
//! device's worker with every tick; the worker applies it when it lets go of the
//! device (shutdown, rescan, disable, pause), and the controller when the channel
//! goes back to unmanaged. One that doesn't get through either way stays with the
//! controller, which sends it again with the next ticks ([`control`]): once the device
//! runs again, or while it is paused ([`FanRequest::owed`]). When the PC shuts down or
//! restarts, speed exits are replaced by the speed each channel runs at
//! ([`hold_speeds_for_power_off`]).
//!
//! The temperatures the curves follow are checked first ([`input`]): readings out of
//! range are left out, and a sudden jump is only believed once it holds.
//!
//! Safety nets: the CPU's or graphics card's temperature, or a coolant temperature the
//! curves follow or Candela's own cooler measures, that reaches its critical level runs every managed channel at full speed until it has cooled
//! ([`safety`]); a tick that panics is caught and the thread carries on, and while
//! ticks keep failing every managed channel runs at full speed ([`spawn`]); and a
//! device's worker that hears nothing from this thread for a while runs its managed
//! channels at full speed by itself (`crate::devices`).

mod config;
mod control;
pub mod cooling;
mod curve;
mod curves;
pub mod gpu;
pub mod import;
mod input;
pub mod leftover;
pub mod measure;
mod measured;
mod presets;
pub mod profiles;
mod safety;
mod shape;
pub mod unkept;

pub use config::FanConfig;
pub use curves::FanCurve;
pub use measured::All as MeasuredFans;
pub(crate) use curves::{MAX_CURVES, named as named_curves, new_id as new_curve_id};
pub use safety::FanSafety;
pub use safety::{Part, part_of};
#[cfg(test)]
pub use config::{FanMode, OnExit};
pub use control::FanState;
/// The curves' plausibility check, also used by calculated sensors and alerts.
pub(crate) use input::Inputs;

use crate::batteries::{self, Batteries, Level};
use crate::config::Config;
use crate::devices::{DeviceSnapshot, FanRequest, WorkerState};
use crate::state::{AppState, lock};
use candela_core::{FanChannel, FanKind, FanSet, SensorKind, SensorReading, SensorSource};
use control::{Controller, LineNow, Step, Under};
use curves::Running;
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How often the controllers run.
pub const TICK: Duration = Duration::from_secs(1);
/// How long a tick waits for the devices' answers.
const REPLY_WAIT: Duration = Duration::from_secs(3);
/// A sensor value older than this isn't used (the monitor refreshes them every
/// second; the controller then holds the last one for a few seconds more). A value a
/// script pushed counts for its own `ttl` instead.
const SENSOR_MAX_AGE: Duration = Duration::from_secs(3);

/// Drivers of devices whose own fan curves follow the CPU's and the graphics card's
/// temperature as the PC tells them, or that run the fans nobody chose at full speed
/// when it is critical or gone. They are told every tick, the same signals the
/// coolers' displays show.
const TOLD_TEMPERATURES: &[&str] = &[candela_drivers::phanteks_nexlinq::DRIVER, candela_drivers::msi_coreliquid::DRIVER];

/// `(device id, channel id)`.
type Key = (String, String);

// What fan control says of a channel is in English; the website shows each in the
// page's language through a `said.` pattern of `web/js/lib/devices.js`
// (`every_fan_text_has_its_words_in_the_website`).
/// The fault of a channel whose device failed without saying why.
pub(crate) const NOT_RUNNING: &str = "the device is not running";
/// A channel's device is handed back, or turned off in Candela.
pub(crate) const HANDED_BACK: &str = "the device is handed back";
pub(crate) const DISABLED: &str = "the device is disabled";
/// A graphics card's fans while its lighting is handed back.
pub(crate) const LIGHTING_HANDED_BACK: &str = "its lighting is handed back: the card's own control runs it";
/// Why the fans of a device with settings that isn't there aren't set.
pub(crate) const NOT_FOUND: &str = "the device isn't found";
/// A device with fan settings that isn't there counts as missing this long after the
/// service started: devices take a moment to be found and opened.
pub const MISSING_AFTER: Duration = Duration::from_secs(60);

/// A device with fan settings whose fans Candela doesn't have now: it isn't found, or
/// it failed to open. Not one turned off, paused or handed back, nor a graphics card.
#[derive(Clone, Debug, PartialEq)]
pub struct Missing {
    pub device: String,
    pub device_name: String,
    /// The device's error, `None` when it isn't found.
    pub error: Option<String>,
    /// Its channels with settings: id, the user's name for it, and whether Candela
    /// should set its speed.
    pub channels: Vec<(String, Option<String>, bool)>,
}

/// The devices of `fans` (the saved fan settings) whose fans aren't in `snaps`
/// ([`Missing`]), by `cfg`'s names.
pub fn missing(cfg: &Config, snaps: &[DeviceSnapshot]) -> Vec<Missing> {
    let mut out = Vec::new();
    for (device, channels) in &cfg.fans {
        if candela_gpu::fans::is_gpu_id(device) || !cfg.device(device).enabled {
            continue;
        }
        let snap = snaps.iter().find(|s| s.info.id == *device);
        if let Some(s) = snap
            && (!s.fan_channels.is_empty() || s.paused || s.handed_back || s.status.health == crate::devices::Health::Connected)
        {
            continue;
        }
        let channels: Vec<(String, Option<String>, bool)> = channels
            .iter()
            .filter(|(_, c)| c.mode.sets_speed() || c.label.is_some())
            .map(|(id, c)| (id.clone(), c.label.clone(), c.mode.sets_speed()))
            .collect();
        if channels.is_empty() {
            continue;
        }
        let named = cfg.devices.get(device).and_then(|d| d.name.clone());
        out.push(Missing {
            device: device.clone(),
            device_name: named.or_else(|| snap.map(|s| s.info.name.clone())).unwrap_or_else(|| device.clone()),
            error: snap.map(|s| s.status.error.clone().or_else(|| s.status.last_error.clone()).unwrap_or_else(|| NOT_RUNNING.into())),
            channels,
        });
    }
    out
}

/// Why a device's fan settings aren't forgotten: it is there.
pub(crate) const STILL_THERE: &str = "the device is there, so its fan settings stay";

/// `DELETE /api/fans/{device}`: deletes the saved fan settings of a device that is
/// missing now ([`missing`]), one taken out of the PC for good, so that its group on
/// the Cooling page and its alert end. Refused (`Invalid`) while it is there.
pub fn forget_missing(state: &AppState, device: &str) -> Result<Value, PutError> {
    let snaps = state.devices.snapshot();
    let channels = {
        let mut cfg = lock(&state.config);
        if !cfg.fans.contains_key(device) {
            return Err(PutError::NotFound(format!("no fan settings for {device}")));
        }
        if !missing(&cfg, &snaps).iter().any(|m| m.device == device) {
            return Err(PutError::Invalid(STILL_THERE.into()));
        }
        cfg.fans.remove(device).unwrap_or_default()
    };
    state.save_config();
    tracing::info!("fan settings of {device} forgotten ({} channels)", channels.len());
    Ok(json!({ "ok": true }))
}

/// [`missing`] now, once the service has run [`MISSING_AFTER`].
pub fn missing_now(state: &AppState) -> Vec<Missing> {
    if state.started.elapsed() < MISSING_AFTER {
        return Vec::new();
    }
    let snaps = state.devices.snapshot();
    missing(&lock(&state.config), &snaps)
}
/// What is said of a channel of a device that was closed before it took the exit setting.
pub(crate) const NOT_LEFT: &str = "it couldn't be left at its exit setting and may still run at the last speed Candela set";

/// A channel whose shared curves are gone.
pub(crate) fn lost_curves_text(ids: &[String]) -> String {
    let named: Vec<String> = ids.iter().map(|id| format!("{id:?}")).collect();
    match ids.len() {
        1 => format!("it follows the curve {}, which no longer exists", named[0]),
        _ => format!("it follows the curves {}, which no longer exist", named.join(", ")),
    }
}

/// A channel following fewer sensors than its curve names.
pub(crate) fn no_value_text(names: &[&str]) -> String {
    format!("no value from {}: it follows its other sensors meanwhile", names.join(", "))
}

/// A fan left to its maker's program (iCUE) while it runs.
pub(crate) fn left_to_text(app: &str) -> String {
    format!("{app} runs, so the fan is left to it")
}

/// How sending a channel its exit setting went.
enum Released {
    /// Its driver took it.
    Taken,
    /// Its worker left it there when it let go of the device.
    Done,
    /// Nothing against this one, but another channel's failed with it.
    WithAFailedOne,
    Failed(String),
}

/// The latest state of one channel.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChannelStatus {
    pub rpm: Option<u32>,
    /// The duty commanded (or, unmanaged, what the device reports).
    pub duty: Option<f64>,
    /// The temperature the curve used (of several curves, the leading one).
    pub temp: Option<f64>,
    /// Of a channel that follows several curves, what each asks for now.
    pub curves: Vec<CurveNow>,
    pub state: FanState,
    pub error: Option<String>,
    /// Why the speed Candela should set doesn't reach the channel: its device is
    /// gone, doesn't answer or refuses it. None for a device paused, handed back or
    /// turned off, and for fans left to their maker's program: those are let go on
    /// purpose.
    pub fault: Option<String>,
    /// Clearly slower or faster than a test run measured, for a minute.
    pub off: Option<measured::Off>,
    /// The duty it is left at should Candela let go of it now, where that is a speed: not
    /// always its exit setting's ([`Controller::leaves_at`]).
    pub left_at: Option<f64>,
}

/// What one of several curves a channel follows asks for now.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CurveNow {
    /// The shared curve; none for the channel's own.
    pub curve: Option<String>,
    /// Percent; the highest counts.
    pub duty: f64,
    pub temp: Option<f64>,
    /// It has no input now (or was deleted) and asks for the fallback speed.
    pub lost: bool,
}

impl CurveNow {
    /// Of the settings' own `lines`, each with what it asks for; empty unless there are
    /// several.
    fn of(lines: &[curves::Line], now: &[LineNow]) -> Vec<Self> {
        let all: Vec<Self> = lines
            .iter()
            .zip(now)
            .filter(|(line, _)| !line.guard)
            .map(|(line, n)| Self {
                curve: line.id.clone(),
                duty: round1(n.duty),
                temp: n.temp.map(round1),
                lost: n.lost,
            })
            .collect();
        if all.len() < 2 { Vec::new() } else { all }
    }
}

/// Fan control's state, part of [`AppState`].
#[derive(Default)]
pub struct FanManager {
    /// The channels' controllers. Held for a whole tick, which serialises ticks.
    controllers: Mutex<HashMap<Key, Controller>>,
    /// How often each device had been opened and started at the last tick.
    starts: Mutex<HashMap<String, (u32, u64)>>,
    /// Every channel's latest state; only locked briefly (the website and the live
    /// status read it while a tick waits for devices).
    status: Mutex<BTreeMap<Key, ChannelStatus>>,
    /// Sensors the devices measure, for the hardware monitor.
    device_sensors: Arc<Mutex<Vec<SensorReading>>>,
    /// The wireless devices' batteries, looked at with those sensors.
    batteries: Mutex<Batteries>,
    /// The critical-temperature override.
    critical: Mutex<safety::Override>,
    /// The coolant of Candela's own coolers, as the override judges it.
    own_coolant: Mutex<safety::OwnCoolant>,
    /// The alert "A part gets critically hot"'s own copy of it ([`too_hot`]).
    alert_heat: Mutex<safety::AlertHeat>,
    /// The signals the override judged in the last tick (with what calculated
    /// sensors are made of), for that copy.
    followed: Mutex<Vec<String>>,
    /// Plausibility checks on the curves' temperatures ([`input`]).
    inputs: Mutex<input::Inputs>,
    /// A game's auto-profile rule keeps Candela off PawnIO, so the CPU temperature
    /// it reads is gone on purpose (see [`FanManager::set_game_cpu`]).
    game_cpu: AtomicBool,
    /// When that pause last ended.
    game_cpu_ended: Mutex<Option<Instant>>,
    /// Whether this PC gives a processor temperature at all ([`CpuTemp`]).
    cpu_temp: Mutex<CpuTemp>,
    /// The graphics cards' fans ([`gpu`]).
    gpu: gpu::GpuFans,
    /// When the last tick finished: shows that fan control is alive.
    ticked: Mutex<Option<Instant>>,
    /// The test run going on, or the last one ([`measure`]).
    test: Mutex<Option<measure::Run>>,
    /// The temperatures the last tick judged the too-hot override by.
    temps: Mutex<BTreeMap<Part, f64>>,
    /// What the emergency service rescues should Candela crash: the channels on USB
    /// and the network it took over (`guard/records.rs`). None until opened.
    records: Mutex<crate::guard::records::Kept>,
}

impl FanManager {
    /// The sensors devices measure now, as the last fan tick read them (a
    /// headset's ChatMix dial among them).
    pub fn device_sensors(&self) -> Vec<SensorReading> {
        lock(&self.device_sensors).clone()
    }

    /// When fan control last finished a round: shows that it is alive (the emergency
    /// service's beat, `guard.rs`).
    pub fn last_round(&self) -> Option<Instant> {
        *lock(&self.ticked)
    }

    /// Opens the records next to the configuration at `config`, for the channels fan
    /// control takes over from now on (`demo`: the guard's test switch, which records
    /// the demo's virtual devices only).
    pub fn open_records(&self, config: &std::path::Path, demo: bool) {
        *lock(&self.records) = crate::guard::records::Kept::open(config, demo);
    }

    /// Why the channels taken over aren't all recorded for the emergency service now.
    pub fn records_trouble(&self) -> Option<String> {
        lock(&self.records).trouble().map(str::to_string)
    }

    /// The service stops and its devices' workers have handed the fans back: the
    /// records of the channels that got their exit settings go (those of the devices
    /// `left`, which said so, and those no longer managed whose exit setting got
    /// through). A device given back only as a whole, by its stop (Corsair's hubs), has
    /// to say so itself, once that went through. What is left the emergency service
    /// rescues once the service is gone. Nothing is recorded any more. Called again
    /// when more devices said so.
    pub fn records_after_hand_back(&self, left: &[String]) {
        let controllers = lock(&self.controllers);
        let mut kept = lock(&self.records);
        let done: Vec<Key> = kept
            .ours()
            .into_iter()
            .filter(|key| {
                left.contains(&key.0)
                    || (!kept.by_stop(key) && controllers.get(key).is_none_or(Controller::let_go_of))
            })
            .collect();
        kept.let_go(&done);
        kept.close();
    }

    /// The wireless devices' batteries in use below `limit` percent, the emptiest first.
    pub fn low_batteries(&self, limit: f64) -> Vec<Level> {
        lock(&self.batteries).below(limit)
    }

    /// Says whether a game's rule keeps Candela off PawnIO now. Meanwhile a CPU
    /// temperature the curves follow that has no value is taken to be
    /// `FanSafety::game_cpu_temp`, so they don't run at their fallback speed
    /// for the whole game.
    pub fn set_game_cpu(&self, paused: bool) {
        if self.game_cpu.swap(paused, Ordering::Relaxed) && !paused {
            *lock(&self.game_cpu_ended) = Some(Instant::now());
        }
    }

    /// Whether a game's rule keeps Candela off PawnIO now, or did so less than `grace`
    /// before `now`: the readings it stops aren't lost meanwhile (alerts).
    pub fn kernel_paused(&self, now: Instant, grace: Duration) -> bool {
        self.game_cpu.load(Ordering::Relaxed)
            || lock(&self.game_cpu_ended).is_some_and(|t| now.saturating_duration_since(t) < grace)
    }

    /// Whether `signal` is one that a game's rule stops with PawnIO: the processor's
    /// temperatures, the motherboard chip's readings, an NVIDIA card's hot spot and memory.
    pub fn read_through_kernel(&self, signal: &str) -> bool {
        let cpu = safety::part_of(signal, None).or_else(|| lock(&self.critical).part_known(signal)) == Some(safety::Part::Cpu);
        cpu || matches!(signal, "gpu.hotspot" | "gpu.vram_temp") || signal.starts_with("sensor:superio/")
    }

    /// Each of `channels`' speed now (device and channel ids), read at once.
    pub fn rpms<'a>(&self, channels: impl IntoIterator<Item = (&'a str, &'a str)>) -> Vec<Option<u32>> {
        let status = lock(&self.status);
        channels
            .into_iter()
            .map(|(d, c)| status.get(&(d.to_string(), c.to_string())).and_then(|s| s.rpm))
            .collect()
    }

    /// The channels whose speed Candela should set but can't now, and why
    /// ([`ChannelStatus::fault`]).
    pub fn faults(&self) -> Vec<(Key, String)> {
        lock(&self.status)
            .iter()
            .filter_map(|(key, s)| Some((key.clone(), s.fault.clone()?)))
            .collect()
    }

    /// The channels that run clearly slower than a test run measured.
    pub fn slower(&self) -> Vec<Key> {
        lock(&self.status)
            .iter()
            .filter(|(_, s)| s.off == Some(measured::Off::Slower))
            .map(|(key, _)| key.clone())
            .collect()
    }

    /// `[{device, channel, rpm, duty, state}]` for the live status message.
    pub fn live_summary(&self) -> Vec<Value> {
        lock(&self.status)
            .iter()
            .map(|((device, channel), s)| {
                json!({
                    "device": device,
                    "channel": channel,
                    "rpm": s.rpm,
                    "duty": s.duty.map(round1),
                    "state": s.state,
                })
            })
            .collect()
    }
}

/// Ticks that panic in a row before every managed channel goes to full speed (until
/// a tick runs again).
const PANICS_FOR_FULL_SPEED: u32 = 3;
/// After a tick panicked the next waits this long at first, doubling with every
/// panic in a row up to [`PANIC_PAUSE_MAX`].
const PANIC_PAUSE: Duration = Duration::from_secs(1);
const PANIC_PAUSE_MAX: Duration = Duration::from_secs(30);

/// Starts the fan-control thread: a tick every second until shutdown.
///
/// The thread never just dies: a tick that panics is caught (the panic hook logs
/// it) and the next one tried after a growing pause; once ticks keep failing,
/// every managed channel runs at full speed until one succeeds again. (Should the
/// thread hang instead, each device's worker notices the silence and does the
/// same; see `devices/worker.rs`.)
pub fn spawn(state: Arc<AppState>) {
    let result = std::thread::Builder::new()
        .name("fans".into())
        .spawn(move || {
            let mut pause = crate::supervise::Backoff::new(PANIC_PAUSE, PANIC_PAUSE_MAX);
            let mut panics = 0u32;
            // GPU fans a crash left at a fixed speed go back to their cards first.
            gpu::recover(&state);
            while !state.shutdown.load(Ordering::Relaxed) {
                let started = Instant::now();
                let mut wait = TICK;
                match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| tick(&state))) {
                    Ok(()) => {
                        if panics > 0 {
                            tracing::info!("fan control runs again");
                        }
                        panics = 0;
                        pause.reset();
                    }
                    Err(_) => {
                        panics += 1;
                        wait = pause.next();
                        // (A test run never outlives the control it goes with.)
                        measure::end(&state, measure::Ended::Crashed);
                        tracing::error!(
                            "fan control failed ({panics} in a row); trying again in {} s",
                            wait.as_secs()
                        );
                        if panics >= PANICS_FOR_FULL_SPEED {
                            state.devices.fans_full_speed();
                            gpu::hand_back(&state, "fan control keeps failing", false);
                        }
                    }
                }
                state.shutdown.wait_until(started + wait);
            }
        });
    if let Err(e) = result {
        tracing::error!("cannot start the fan-control thread: {e}");
    }
}

/// The PC shuts down or restarts (`session_events`): every running device's worker
/// is told what its managed channels are left at then ([`control::power_off_exit`]:
/// the speed they run at, not a speed exit setting; hand-backs as always), before
/// it is asked to let go of them. Only posted, not waited for: a worker takes its
/// commands in order, so the hand-back that follows uses these. Ticks after this
/// send the same (they read the same flag), and the controllers' lock keeps one
/// that runs now from coming in between.
pub fn hold_speeds_for_power_off(state: &AppState) {
    let controllers = lock(&state.fans.controllers);
    let requests: Vec<FanRequest> = state
        .devices
        .snapshot()
        .into_iter()
        .filter_map(|snap| {
            let exit: Vec<(String, Option<FanSet>)> = snap
                .fan_channels
                .iter()
                .filter_map(|ch| {
                    let ctl = controllers.get(&(snap.info.id.clone(), ch.id.clone()))?;
                    Some((ch.id.clone(), ctl.worker_exit(ch, true)?))
                })
                .collect();
            (!exit.is_empty()).then(|| FanRequest {
                device: snap.info.id.clone(),
                sets: Vec::new(),
                exit,
                owed: false,
            })
        })
        .collect();
    for r in &requests {
        for (channel, exit) in &r.exit {
            tracing::debug!("{} {channel}: left at {exit:?} as the PC powers off", r.device);
        }
    }
    drop(state.devices.fan_tick(requests, Duration::ZERO));
}

/// For tests: the curves that wait for a first value have waited long enough to count as
/// lost.
#[cfg(test)]
pub(crate) fn waited(state: &AppState) {
    lock(&state.fans.controllers).values_mut().for_each(Controller::waited);
}

/// Runs every channel's controller once: reads the sensors, hands the devices their
/// commands and reads their speeds back.
pub fn tick(state: &AppState) {
    // (Asked first: it looks at games and windows, without this tick's locks held.)
    let outside = measure::outside(state);
    let mut controllers = lock(&state.fans.controllers);
    let now = Instant::now();
    let power_off = crate::session_events::powering_off(state);
    let (configs, curves, enabled, fan_safety, measured): (_, Vec<FanCurve>, HashMap<String, bool>, FanSafety, MeasuredFans) = {
        let cfg = lock(&state.config);
        let enabled = cfg
            .devices
            .iter()
            .map(|(id, d)| (id.clone(), d.enabled))
            .collect();
        (cfg.fans.clone(), cfg.fan_curves.clone(), enabled, cfg.fan_safety.in_force(), cfg.fan_measured.clone())
    };
    // The running profile's fan settings, over the channels' own.
    let configs = profiles::overlaid(state, configs, &curves);
    let snaps = gpu::for_tick(state, state.devices.snapshot(), &configs);
    let signals = lock(&state.signals).clone();
    let (critical, temps) = critical_override(state, &snaps, &configs, &curves, &fan_safety, &signals);
    // The channel a test run measures now, and whether it got the run's duty; what it
    // found out.
    let testing = measure::before(state, now, &snaps, outside, critical, &temps, &fan_safety);
    let mut tested = false;
    let mut found: Option<(Key, measured::Measured)> = None;
    let mut inputs = lock(&state.fans.inputs);
    // Each signal checked once per tick, however many channels follow it.
    let mut checked: HashMap<String, Option<f64>> = HashMap::new();
    let temperature = TemperatureSignals::new(state);
    lock(&state.fans.cpu_temp).look(now, signals.get("cpu.temp").is_some(), state.fans.game_cpu.load(Ordering::Relaxed));
    let not_for_presets = NotForPresets::new(state);
    let unfit = |s: &str| not_for_presets.has(s);
    // A game's rule keeps Candela off PawnIO: a CPU temperature without a value is
    // assumed rather than lost (`FanSafety::game_cpu_temp`).
    let game_cpu = state.fans.game_cpu.load(Ordering::Relaxed).then(|| {
        let o = lock(&state.fans.critical).clone();
        move |name: &str| {
            safety::part_of(name, None).or_else(|| o.part_known(name)) == Some(safety::Part::Cpu)
        }
    });
    // Channels that follow an assumed CPU temperature this tick.
    let mut assumed: HashSet<Key> = HashSet::new();
    // Channels whose curve follows several sensors of which some have no value
    // now (those), so it runs on the rest.
    let mut degraded: HashMap<Key, Vec<String>> = HashMap::new();

    let mut status = BTreeMap::new();
    let mut steps: HashMap<Key, (Step, Vec<curves::Line>)> = HashMap::new();
    // Channels that get their exit settings now: going back to unmanaged, or still
    // owed them by a paused device.
    let mut going: HashSet<Key> = HashSet::new();
    // Managed channels left to their maker's program, and which one.
    let mut left: HashMap<Key, String> = HashMap::new();
    // Channels following shared curves that don't exist (any more), those.
    let mut lost_curves: HashMap<Key, Vec<String>> = HashMap::new();
    let mut requests = Vec::new();
    let mut seen = HashSet::new();
    // Channels this tick writes, with their rescue.
    let mut taken: Vec<(candela_core::DeviceInfo, FanChannel, crate::guard::records::Rescue)> = Vec::new();
    for snap in snaps
        .iter()
        .filter(|s| !s.fan_channels.is_empty() || measures_only(s))
    {
        let id = &snap.info.id;
        // A worker still paused (being resumed) counts as paused.
        let paused = snap.paused || snap.status.state == WorkerState::Paused;
        let running = matches!(
            snap.status.state,
            WorkerState::Running | WorkerState::Starting
        );
        // It dropped out since the last tick, and is back already.
        let starts = (snap.status.reconnects, snap.status.starts);
        let again = lock(&state.fans.starts).insert(id.clone(), starts).is_some_and(|before| before != starts);
        let mut request = FanRequest {
            device: id.clone(),
            sets: Vec::new(),
            exit: Vec::new(),
            owed: false,
        };
        // Its maker's program sets these fans while it runs. They are let go of then,
        // as when Candela stops: at the last speeds they would no longer follow any
        // temperature, should the program not set them. Too hot, they get full speed.
        let left_to = left_to_maker(state, snap).filter(|_| !critical);
        for ch in &snap.fan_channels {
            let key = (id.clone(), ch.id.clone());
            seen.insert(key.clone());
            let saved = configs
                .get(id)
                .and_then(|m| m.get(&ch.id))
                .cloned()
                .unwrap_or_default();
            // A fan channel the user named a pump counts as one.
            let named_pump = measured::named_pump(ch, saved.says_pump());
            let counted = measured::counted(ch, saved.says_pump());
            let ch = &counted;
            // With the curves it follows, shared ones among them.
            let Running { mut cfg, mut lines } = curves::in_force(&saved, id, ch, &curves, &unfit);
            let gone: Vec<String> = lines.iter().filter(|l| l.missing).filter_map(|l| l.id.clone()).collect();
            if !gone.is_empty() {
                lost_curves.insert(key.clone(), gone);
            }
            let managed = cfg.managed();
            // Its opening took every channel (Corsair's hubs): each is recorded while the
            // device is taken, also one fan control doesn't set, so that the emergency
            // service gives it back after a crash. One Candela doesn't set goes back to the
            // device's own control then, as at its stop.
            let takes_all = snap.status.taken && candela_drivers::opening_takes(&snap.info.driver);
            if takes_all {
                let hands_back = !cfg.mode.sets_speed() || cfg.on_exit == config::OnExit::Hardware;
                taken.push((snap.info.clone(), ch.clone(), crate::guard::records::Rescue::of(hands_back, ch)));
            }
            let ctl = controllers.entry(key.clone()).or_default();
            if again {
                ctl.unanswered();
            }
            if paused || !running {
                // Its worker left the managed channels at their exit settings when it
                // let go of them. One it couldn't is still owed that: now if the
                // device is only paused, else once it runs again.
                ctl.ended(snap.status.fans_left);
                if snap.status.state == WorkerState::Paused && ctl.owes() {
                    cfg.mode = config::FanMode::Unmanaged;
                    let step = ctl.step(now, &cfg, &[], ch, &[], false);
                    request.exit.push((ch.id.clone(), step.exit));
                    request.owed = true;
                    going.insert(key.clone());
                }
                let fan_state = match (managed, paused) {
                    (false, _) => FanState::Unmanaged,
                    (true, true) => FanState::Paused,
                    (true, false) => FanState::Error,
                };
                // Handed back or turned off, or left to its maker's program: let go on
                // purpose.
                let closed = snap.handed_back || enabled.get(id) == Some(&false);
                let fault = (!paused && !closed && left_to.is_none() && cfg.mode.sets_speed())
                    .then(|| snap.status.error.clone().unwrap_or_else(|| NOT_RUNNING.into()));
                let error = (fan_state == FanState::Error).then(|| {
                    if snap.handed_back && candela_gpu::fans::is_gpu_id(id) {
                        LIGHTING_HANDED_BACK.to_string()
                    } else if snap.handed_back {
                        HANDED_BACK.to_string()
                    } else if enabled.get(id) == Some(&false) {
                        DISABLED.to_string()
                    } else {
                        match &snap.status.error {
                            Some(e) => format!("the device is not running: {e}"),
                            None => NOT_RUNNING.to_string(),
                        }
                    }
                });
                // It couldn't be left at its exit setting: for good, or until the device
                // runs again if it was closed then.
                let not_left = closed && ctl.not_left() && !candela_gpu::fans::is_gpu_id(id);
                let error = match error {
                    Some(e) if not_left => Some(format!("{e}; {NOT_LEFT}")),
                    None if not_left => Some(NOT_LEFT.to_string()),
                    e => e.or_else(|| ctl.exit_failed().map(str::to_string)),
                };
                let fan_state = if error.is_some() { FanState::Error } else { fan_state };
                status.insert(
                    key,
                    ChannelStatus {
                        state: fan_state,
                        error,
                        fault,
                        ..Default::default()
                    },
                );
                continue;
            }
            if let Some(app) = left_to.as_ref().filter(|_| managed) {
                left.insert(key.clone(), app.clone());
                cfg.mode = config::FanMode::Unmanaged;
                lines.clear();
            }
            // Each curve's input: its sensors' fresh values, combined (the hottest by
            // default). Sensors that are gone are left out; with none left the curve
            // asks for the channel's fallback speed.
            let mut gone: Vec<String> = Vec::new();
            let mut inputs_now = Vec::new();
            for line in &lines {
                let values: Vec<f64> = line
                    .sensors
                    .iter()
                    .filter_map(|s| {
                        let v = *checked.entry(s.clone()).or_insert_with(|| {
                            let raw = signals.get_current(s, SENSOR_MAX_AGE).map(f64::from);
                            inputs.take(s, raw, temperature.is(s), now)
                        });
                        if v.is_none() && game_cpu.as_ref().is_some_and(|is_cpu| is_cpu(s)) {
                            assumed.insert(key.clone());
                            return Some(fan_safety.game_cpu_temp);
                        }
                        if v.is_none() && !gone.contains(s) {
                            gone.push(s.clone());
                        }
                        v
                    })
                    .collect();
                inputs_now.push(line.combine.apply(&values));
            }
            if !gone.is_empty() && inputs_now.iter().any(Option::is_some) {
                degraded.insert(key.clone(), gone);
            }
            let test = if testing.as_ref() != Some(&key) {
                None
            } else if degraded.contains_key(&key) || assumed.contains(&key) {
                measure::end(state, measure::Ended::Sensor);
                None
            } else {
                measure::duty(state, now, &key, &cfg, &lines, ch)
            };
            let under = Under { critical, test, measured: measured::of(&measured, &snap.info, ch), named_pump };
            let step = ctl.step(now, &cfg, &lines, ch, &inputs_now, under);
            // Recorded for the emergency service before the first write (the boards'
            // headers and the graphics cards' fans have records of their own).
            if !takes_all && !step.sets.is_empty() && !candela_gpu::fans::is_gpu_id(id) && snap.info.driver != candela_sensors::superio::DRIVER {
                let rescue = crate::guard::records::Rescue::of(cfg.on_exit == config::OnExit::Hardware, ch);
                taken.push((snap.info.clone(), ch.clone(), rescue));
            }
            tested |= test.is_some();
            request
                .sets
                .extend(step.sets.iter().map(|s| (ch.id.clone(), *s)));
            // A channel still to get its exit setting counts too: should the worker let
            // go of the device first, it leaves the channel there. (`power_off`: the PC
            // shuts down or restarts, should this tick come after that.)
            if let Some(exit) = ctl.worker_exit(ch, power_off) {
                request.exit.push((ch.id.clone(), exit));
            }
            if step.releasing {
                going.insert(key.clone());
            }
            steps.insert(key, (step, lines));
        }
        if request.owed {
            requests.push(request);
        } else if running && !paused {
            // Channels that went away while managed (a hub port set to 0 fans, an AIO
            // set to its SL-INF version) are left at their exit settings and released,
            // like channels going back to unmanaged. (A stopped or paused worker has
            // released them itself.)
            for (key, ctl) in controllers.iter_mut().filter(|(key, _)| away(snap, key)) {
                let sets = ctl.went_away();
                if !sets.is_empty() {
                    going.insert(key.clone());
                    seen.insert(key.clone());
                }
                request.sets.extend(sets.into_iter().map(|s| (key.1.clone(), s)));
            }
            requests.push(request);
        }
    }
    if testing.is_some() && !tested {
        // Its device or channel is gone, paused or left to its maker's program. (Or the
        // run ended just now: then this changes nothing.)
        measure::end(state, measure::Ended::Device(None));
    }
    // (One whose device or channel is gone stays while its exit setting is owed.)
    controllers.retain(|k, ctl| {
        seen.contains(k) || {
            ctl.ended(false);
            ctl.owes()
        }
    });
    // Checked like a curve's inputs. Too hot: none, which counts as the hottest.
    if snaps.iter().any(told_temperatures) {
        let [cpu, gpu] = ["cpu.temp", "gpu.temp"].map(|name| {
            let v = *checked.entry(name.to_string()).or_insert_with(|| {
                let raw = signals.get_current(name, SENSOR_MAX_AGE).map(f64::from);
                inputs.take(name, raw, true, now)
            });
            // A game's rule keeps Candela off PawnIO: assumed, as for the curves.
            let v = v.or_else(|| {
                (name == "cpu.temp" && game_cpu.is_some()).then_some(fan_safety.game_cpu_temp)
            });
            v.filter(|_| !critical).map(|v| v as f32)
        });
        for snap in snaps.iter().filter(|s| told_temperatures(s)) {
            state.devices.tell_temperatures(&snap.info.id, cpu, gpu);
        }
    }
    inputs.retain(&|name| checked.contains_key(name));
    drop(inputs);

    take_records(state, taken);
    let mut sensors = Vec::new();
    let mut answered = false;
    for (device, reply) in gpu::fan_tick(state, requests, REPLY_WAIT) {
        let Some(snap) = snaps.iter().find(|s| s.info.id == device) else {
            continue;
        };
        // Whether the exit settings that went out got through.
        let released = |ch: &str| match &reply {
            Err(e) => Released::Failed(e.clone()),
            // Paused meanwhile: its worker left it at its exit setting, or it is owed
            // that still.
            Ok(r) if r.paused && r.left => Released::Done,
            // (One the device can't do doesn't count: it wouldn't be any other time.)
            Ok(r) => match r.failed.iter().find(|(c, _)| c == ch) {
                Some((_, e)) => Released::Failed(e.clone()),
                None if r.paused => Released::WithAFailedOne,
                None if r.failed.iter().any(|(c, _)| going.contains(&(device.clone(), c.clone()))) => {
                    Released::WithAFailedOne
                }
                None => Released::Taken,
            },
        };
        let refused = |ch: &str| reply.as_ref().is_ok_and(|r| r.errors.iter().any(|(c, _)| c == ch));
        let tell = |ctl: &mut Controller, ch: &str, there: bool| match released(ch) {
            Released::Taken if there => ctl.released(Ok(())),
            Released::Taken if refused(ch) => ctl.unknown(),
            Released::Taken | Released::Done => ctl.ended(true),
            Released::WithAFailedOne => ctl.released_with_a_failed_one(),
            Released::Failed(e) => {
                if ctl.first_or_last_try() {
                    tracing::warn!("{device} {ch}: its exit setting didn't get through: {e}");
                } else {
                    tracing::debug!("{device} {ch}: its exit setting didn't get through: {e}");
                }
                ctl.released(Err(&e));
            }
        };
        // (Channels that went away: they have no state to show.)
        for (key, ctl) in controllers.iter_mut().filter(|(key, _)| going.contains(key) && away(snap, key)) {
            tell(ctl, &key.1, false);
        }
        for ch in &snap.fan_channels {
            let key = (device.clone(), ch.id.clone());
            let pump = configs.get(&device).and_then(|m| m.get(&ch.id)).is_some_and(FanConfig::says_pump);
            let counted = measured::counted(ch, pump);
            let ch = &counted;
            if going.contains(&key) && let Some(ctl) = controllers.get_mut(&key) {
                tell(ctl, &ch.id, true);
            }
            let Some((step, lines)) = steps.remove(&key) else {
                continue;
            };
            // Managed as far as the user is concerned.
            let left_to = left.get(&key).cloned();
            let managed = step.managed || left_to.is_some();
            let managed_state = |s: FanState| if managed { s } else { FanState::Unmanaged };
            // Leaving it at its exit setting failed for good: said while unmanaged.
            let exit_failed = controllers
                .get(&key)
                .and_then(|ctl| ctl.exit_failed().map(str::to_string));
            let st = match &reply {
                Err(e) => {
                    if let Some(ctl) = controllers.get_mut(&key) {
                        ctl.unanswered();
                    }
                    ChannelStatus {
                        rpm: None,
                        duty: step.duty,
                        temp: step.temp,
                        curves: Vec::new(),
                        state: if managed || exit_failed.is_some() {
                            FanState::Error
                        } else {
                            FanState::Unmanaged
                        },
                        error: if managed { Some(e.clone()) } else { exit_failed },
                        // (Only a channel Candela sets has a duty.)
                        fault: step.duty.map(|_| e.clone()),
                        off: None,
                        left_at: None,
                    }
                }
                Ok(r) if r.paused => {
                    if let Some(ctl) = controllers.get_mut(&key) {
                        ctl.ended(r.left);
                    }
                    ChannelStatus {
                        state: managed_state(FanState::Paused),
                        ..Default::default()
                    }
                }
                Ok(r) => {
                    let reading = r.readings.iter().find(|x| x.channel == ch.id);
                    let rpm = reading.and_then(|x| x.rpm);
                    let error = r
                        .errors
                        .iter()
                        .find(|(c, _)| *c == ch.id)
                        .map(|(_, e)| e.clone());
                    let fault = error.clone().filter(|_| step.duty.is_some());
                    let known = measured::of(&measured, &snap.info, ch);
                    let (stalled, off, exit) = controllers.get_mut(&key).map_or((false, None, None), |ctl| {
                        let stalled = ctl.observe(now, ch, rpm, step.duty);
                        (stalled, ctl.compare(now, known, rpm, step.duty), ctl.leaves_at())
                    });
                    let fan_state = if !step.managed {
                        FanState::Unmanaged
                    } else if error.is_some() {
                        FanState::Error
                    } else if stalled {
                        FanState::Stalled
                    } else if step.state == FanState::Ok && assumed.contains(&key) {
                        FanState::Assumed
                    } else if step.state == FanState::Ok && degraded.contains_key(&key) {
                        FanState::Degraded
                    } else {
                        step.state
                    };
                    // One of its curves is gone, and asks for its fallback speed.
                    let error = error.or_else(|| {
                        let ids = lost_curves.get(&key).filter(|_| step.managed)?;
                        Some(lost_curves_text(ids))
                    });
                    // Following fewer sensors than its curve names.
                    let error = error.or_else(|| {
                        let gone = degraded.get(&key).filter(|_| fan_state == FanState::Degraded)?;
                        let names: Vec<&str> = gone
                            .iter()
                            .map(|s| short_name(s).unwrap_or(s.as_str()))
                            .collect();
                        // (A curve left without a sensor asks for the fallback speed;
                        // the state says so if that is the highest.)
                        Some(no_value_text(&names))
                    });
                    let left_to = || left_to.map(|app| left_to_text(&app));
                    let error = if step.managed {
                        error
                    } else {
                        exit_failed.clone().or_else(left_to)
                    };
                    // Left to its maker's program, or its exit setting never got
                    // through: an error, shown as one.
                    let fan_state = if !step.managed && error.is_some() {
                        FanState::Error
                    } else {
                        fan_state
                    };
                    ChannelStatus {
                        rpm,
                        duty: step
                            .duty
                            .or_else(|| reading.and_then(|x| x.duty).map(f64::from)),
                        temp: step.temp,
                        curves: CurveNow::of(&lines, &step.lines),
                        state: fan_state,
                        error,
                        fault,
                        off,
                        left_at: match exit {
                            Some(FanSet::Duty(d)) if step.managed => Some(f64::from(d)),
                            _ => None,
                        },
                    }
                }
            };
            if st.state == FanState::Stalled && status_of(state, &key).state != FanState::Stalled {
                tracing::warn!("{device} {}: 0 rpm while it should turn", ch.id);
            }
            if tested && testing.as_ref() == Some(&key) {
                answered = true;
                found = measure::after(state, now, snap, ch, &st).map(|m| (key.clone(), m));
            }
            status.insert(key, st);
        }
        if let Ok(r) = reply {
            sensors.extend(r.sensors);
        }
    }
    if tested && !answered {
        measure::end(state, measure::Ended::Device(None));
    }
    let lowest = {
        let mut batteries = lock(&state.fans.batteries);
        batteries.look(&snaps, &mut sensors);
        batteries.lowest()
    };
    {
        let mut bus = lock(&state.signals);
        for s in sensors.iter().filter(|s| s.value.is_finite()) {
            bus.set(format!("sensor:{}", s.id), s.value as f32);
        }
        if let Some(percent) = lowest {
            bus.set(batteries::LOWEST, percent as f32);
        }
    }
    *lock(&state.fans.device_sensors) = sensors;
    *lock(&state.fans.status) = status;
    // Channels let go of (handed back, at their exit settings) leave the records. A
    // device given back only as a whole, by its stop (Corsair's hubs), keeps them until
    // that went through: while it is still taken, or no longer listed (its last word
    // unknown).
    {
        let free: HashSet<&str> = snaps.iter().filter(|s| !s.status.taken).map(|s| s.info.id.as_str()).collect();
        let mut kept = lock(&state.fans.records);
        let done: Vec<Key> = kept
            .ours()
            .into_iter()
            .filter(|k| {
                controllers.get(k).is_none_or(Controller::clean) && (!kept.by_stop(k) || free.contains(k.0.as_str()))
            })
            .collect();
        if !done.is_empty() {
            kept.let_go(&done);
        }
    }
    *lock(&state.fans.ticked) = Some(Instant::now());
    if let Some(((device, channel), m)) = found {
        lock(&state.config).fan_measured.entry(device).or_default().insert(channel, m);
        state.save_config();
    }
}

/// Records the channels this tick writes, before it sends anything
/// (`guard/records.rs`); a channel recorded already with the same rescue costs nothing.
fn take_records(state: &AppState, taken: Vec<(candela_core::DeviceInfo, FanChannel, crate::guard::records::Rescue)>) {
    let mut kept = lock(&state.fans.records);
    for (info, ch, rescue) in taken {
        if kept.holds(&(info.id.clone(), ch.id.clone()), rescue, ch.rescued_by) {
            continue;
        }
        let Some(place) = state.devices.rescue_place(&info.id) else {
            continue;
        };
        kept.take(crate::guard::records::Entry {
            device: info.id,
            driver: info.driver,
            vendor: info.vendor,
            name: info.name,
            place,
            channel: ch.id,
            kind: ch.kind,
            rescue,
            rescued_by: ch.rescued_by,
        });
    }
}

/// Whether `key` is a channel its device, `snap`, doesn't have any more.
fn away(snap: &DeviceSnapshot, key: &Key) -> bool {
    key.0 == snap.info.id && !snap.fan_channels.iter().any(|c| c.id == key.1)
}

/// Whether it is one of [`TOLD_TEMPERATURES`].
fn told_temperatures(snap: &DeviceSnapshot) -> bool {
    TOLD_TEMPERATURES.contains(&snap.info.driver.as_str())
}

/// The program that runs now and sets this device's fans, for the controllers fan
/// control then leaves to it: the maker's ([`crate::vendors::FANS_LEFT_TO_MAKER`]), or
/// the one the device's driver steps aside for ([`candela_core::Device::fans_left_to`]:
/// Corsair's older Asetek coolers through Corsair's driver while iCUE runs). Each
/// managed channel gets its exit setting, then nothing while the program runs. On
/// Windows the same for the other programs that set them
/// ([`crate::vendors::FANS_SET_BY_OTHERS`]).
fn left_to_maker(state: &AppState, snap: &DeviceSnapshot) -> Option<String> {
    let maker = || {
        crate::vendors::FANS_LEFT_TO_MAKER
            .iter()
            .find(|(driver, _)| *driver == snap.info.driver)
            // (Another program for the maker's devices leaves these fans alone.)
            .and_then(|(_, app)| state.devices.managed_by(&snap.info.vendor).filter(|runs| runs == app))
    };
    let others = || {
        let ours = crate::vendors::FANS_SET_BY_OTHERS.iter().any(|(driver, ..)| *driver == snap.info.driver);
        (cfg!(windows) && ours)
            .then(|| crate::vendors::fans_set_by(&state.game_ctx.processes.running(), &snap.info.driver))
            .flatten()
    };
    snap.status.fans_left_to.clone().or_else(|| maker().or_else(others).map(str::to_string))
}

/// Whether a device without fan channels still gets a (then empty) request each
/// tick, so its sensors are read: its driver reads temperatures, electrical
/// values (a power supply's), fans it can't set or a device's own state (a headset's connection and
/// microphone, with [`candela_drivers::Control::Settings`]). A driver for fans or
/// pumps with none now is asked for them the same way: the answer has the device's
/// channels in it.
fn measures_only(snap: &DeviceSnapshot) -> bool {
    use candela_drivers::Control::{Fans, Power, Pump, Readings, Settings, Temperatures};
    let measures = |d: &candela_drivers::Descriptor| {
        [Fans, Pump, Temperatures, Power, Readings, Settings].into_iter().any(|c| d.has(c))
    };
    snap.fan_channels.is_empty()
        // (A manufacturer's module may measure anything: it is asked.)
        && (candela_maker::maker_of(&snap.info.driver).is_some()
            || candela_drivers::descriptor(&snap.info.driver).is_some_and(measures))
}

/// What a fan or pump channel is left at when its device is handed back
/// (`crate::handback`).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ChannelExit {
    pub device: String,
    /// The device's name, as the website shows it.
    pub device_name: String,
    pub channel: String,
    /// The channel's name, as the Cooling page shows it.
    pub name: String,
    pub kind: FanKind,
    /// Something takes it over when Candela lets go (`FanChannel::can_hand_back`).
    pub can_hand_back: bool,
    /// What it is left at: `hardware` (its own control, the motherboard's or the
    /// device's), `duty` (`duty` %), `last_speed` (the last speed Candela set,
    /// `duty` % when known), `as_is` (Candela doesn't set its speed now).
    pub after: &'static str,
    pub duty: Option<f64>,
    /// The same in a sentence.
    pub text: String,
}

/// What the fan and pump channels of `devices` are left at when Candela lets go of
/// them to hand them back: each managed one gets its exit setting (a speed at which it
/// turns, should it stand now: [`Controller::leaves_at`]), as its worker
/// applies it (the running profile's settings and shared curves count), which
/// never goes below the channel's floor; and the channels that nothing takes over
/// stay at a speed. Unmanaged channels that something takes over are left out:
/// Candela never set them.
pub fn exits(state: &AppState, devices: &[DeviceSnapshot]) -> Vec<ChannelExit> {
    let (configs, curves, names) = {
        let cfg = lock(&state.config);
        let names: HashMap<String, String> = devices
            .iter()
            .map(|d| {
                let name = cfg
                    .device(&d.info.id)
                    .name
                    .unwrap_or_else(|| d.info.name.clone());
                (d.info.id.clone(), name)
            })
            .collect();
        (cfg.fans.clone(), cfg.fan_curves.clone(), names)
    };
    let configs = profiles::overlaid(state, configs, &curves);
    let status = lock(&state.fans.status).clone();
    // (Only the settings count here, not the sensors.)
    let unfit = |_: &str| false;
    let mut out = Vec::new();
    for d in devices {
        for ch in &d.fan_channels {
            let saved = configs
                .get(&d.info.id)
                .and_then(|m| m.get(&ch.id))
                .cloned()
                .unwrap_or_default();
            let cfg = curves::in_force(&saved, &d.info.id, ch, &curves, &unfit).cfg;
            let (after, duty) = if !cfg.managed() {
                if ch.can_hand_back {
                    continue;
                }
                ("as_is", None)
            } else {
                let st = status.get(&(d.info.id.clone(), ch.id.clone()));
                let left_at = st.and_then(|s| s.left_at);
                match cfg.exit_set(ch) {
                    Some(FanSet::Hardware) => ("hardware", None),
                    // Kept as it is in "hand back" mode: on its own control already.
                    None if cfg.mode == config::FanMode::Hardware => ("hardware", None),
                    // (More where the fan stands: it is started.)
                    Some(FanSet::Duty(x)) => ("duty", Some(left_at.unwrap_or(0.0).max(f64::from(x)))),
                    None if left_at.is_some() => ("duty", left_at),
                    _ => ("last_speed", st.and_then(|s| s.duty)),
                }
            };
            let duty = duty.map(round1);
            let device_name = names.get(&d.info.id).cloned().unwrap_or_default();
            let name = cfg.label.clone().unwrap_or_else(|| ch.name.clone());
            out.push(ChannelExit {
                text: exit_text(&name, &device_name, after, duty, ch.can_hand_back),
                device: d.info.id.clone(),
                device_name,
                channel: ch.id.clone(),
                name,
                kind: ch.kind,
                can_hand_back: ch.can_hand_back,
                after,
                duty,
            });
        }
    }
    out
}

/// A fan or pump channel whose curve follows a sensor of a device handed back
/// (`crate::handback`), and what it does meanwhile.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Follower {
    pub device: String,
    /// The device's name, as the website shows it.
    pub device_name: String,
    pub channel: String,
    /// The channel's name, as the Cooling page shows it.
    pub name: String,
    pub kind: FanKind,
    /// What it does: `fallback` (its speed for a lost sensor, `duty` %) or `others`
    /// (it follows its other sensors).
    pub after: &'static str,
    pub duty: Option<f64>,
    /// The same in a sentence.
    pub text: String,
}

/// The managed fan and pump channels of other devices whose curves follow a sensor
/// of the devices `ids` (`sensor:<device id>/…`): while those are handed back their
/// sensors are gone, so each follows its other sensors, or with none left runs at
/// its speed for a lost sensor (as it does whenever a sensor is lost). Graphics
/// cards count as they were last read (their drivers aren't opened for this).
pub fn sensor_followers(
    state: &AppState,
    ids: &std::collections::BTreeSet<String>,
) -> Vec<Follower> {
    if ids.is_empty() {
        return Vec::new();
    }
    let mut snaps = state.devices.snapshot();
    snaps.extend(gpu::known(state));
    let (configs, curves, names) = {
        let cfg = lock(&state.config);
        let names: HashMap<String, String> = snaps
            .iter()
            .map(|d| {
                let name = cfg
                    .device(&d.info.id)
                    .name
                    .unwrap_or_else(|| d.info.name.clone());
                (d.info.id.clone(), name)
            })
            .collect();
        (cfg.fans.clone(), cfg.fan_curves.clone(), names)
    };
    let configs = profiles::overlaid(state, configs, &curves);
    // The device handed back a sensor is of, and the sensor's own name.
    let source = |s: &str| -> Option<(String, String)> {
        let rest = s.strip_prefix("sensor:")?;
        ids.iter().find_map(|id| {
            let name = rest.strip_prefix(id.as_str())?.strip_prefix('/')?;
            Some((id.clone(), name.to_string()))
        })
    };
    let not_for_presets = NotForPresets::new(state);
    let unfit = |s: &str| not_for_presets.has(s);
    let mut out = Vec::new();
    for d in snaps.iter().filter(|d| !ids.contains(&d.info.id)) {
        for ch in &d.fan_channels {
            let saved = configs
                .get(&d.info.id)
                .and_then(|m| m.get(&ch.id))
                .cloned()
                .unwrap_or_default();
            let running = curves::in_force(&saved, &d.info.id, ch, &curves, &unfit);
            let Some((of, sensor)) = running.sensors().iter().find_map(|s| source(s)) else {
                continue;
            };
            let cfg = &running.cfg;
            // A curve left without a sensor asks for the fallback speed; of several
            // curves the others may ask for more.
            let left = |l: &curves::Line| l.sensors.iter().any(|s| source(s).is_none());
            let (after, duty) = if running.lines.iter().any(|l| !left(l)) {
                ("fallback", Some(round1(cfg.fallback_duty)))
            } else {
                ("others", None)
            };
            let several = running.lines.iter().any(left);
            let device_name = names.get(&d.info.id).cloned().unwrap_or_default();
            let name = cfg.label.clone().unwrap_or_else(|| ch.name.clone());
            let what = match duty {
                Some(x) if several => {
                    format!("it runs at {x} % (its speed for a lost sensor) or faster, as its other curves ask")
                }
                Some(x) => format!("it runs at {x} % (its speed for a lost sensor)"),
                None => "it follows its other sensors".to_string(),
            };
            let source_name = names.get(&of).cloned().unwrap_or(of);
            out.push(Follower {
                text: format!(
                    "{name} on {device_name} follows {source_name}'s {sensor}: {what} until you take {source_name} back."
                ),
                device: d.info.id.clone(),
                device_name,
                channel: ch.id.clone(),
                name,
                kind: ch.kind,
                after,
                duty,
            });
        }
    }
    out
}

/// "Pump on Galahad II LCD: stays at 100 % until you take the device back."
fn exit_text(
    name: &str,
    device: &str,
    after: &str,
    duty: Option<f64>,
    can_hand_back: bool,
) -> String {
    let what = match (after, duty) {
        ("hardware", _) => {
            "goes back to its own control (the motherboard or the device)".to_string()
        }
        ("duty", Some(d)) => format!("stays at {d} % until you take the device back"),
        ("last_speed", Some(d)) => {
            format!("stays at its last speed ({d} %) until you take the device back")
        }
        ("last_speed", None) => {
            "stays at its last speed until you take the device back".to_string()
        }
        _ => "stays as it is: Candela doesn't set its speed now".to_string(),
    };
    let alone = if can_hand_back {
        ""
    } else {
        ". Nothing else sets its speed"
    };
    format!("{name} on {device}: {what}{alone}.")
}

/// Whether the critical-temperature override is on this tick, and the temperatures a
/// test run goes by: those it judged, and the coolant's also where no curve follows it
/// (the run may slow down the radiator's fans). It judges the CPU and GPU temperatures
/// and the coolant of Candela's own coolers while any channel is managed, and what the
/// managed channels' curves follow (see [`safety`]), and logs when it starts and ends.
fn critical_override(
    state: &AppState,
    snaps: &[DeviceSnapshot],
    configs: &BTreeMap<String, BTreeMap<String, FanConfig>>,
    curves: &[FanCurve],
    settings: &FanSafety,
    signals: &candela_core::SignalBus,
) -> (bool, BTreeMap<Part, f64>) {
    let not_for_presets = NotForPresets::new(state);
    let unfit = |s: &str| not_for_presets.has(s);
    let mut used: Vec<String> = Vec::new();
    for snap in snaps {
        for ch in &snap.fan_channels {
            let saved = configs
                .get(&snap.info.id)
                .and_then(|m| m.get(&ch.id))
                .cloned()
                .unwrap_or_default();
            let running = curves::in_force(&saved, &snap.info.id, ch, curves, &unfit);
            if running.cfg.managed() && used.is_empty() {
                used.extend(["cpu.temp", "gpu.temp"].map(String::from));
            }
            // A preset leaves a coolant out, but its "too hot" level still counts.
            let left_out = (running.cfg.mode == config::FanMode::Preset).then_some(&running.cfg.sensors);
            for s in running.sensors().into_iter().chain(left_out.into_iter().flatten().cloned()) {
                if !used.contains(&s) {
                    used.push(s);
                }
            }
        }
    }
    // A calculated sensor (coolant minus room) counts by the real temperatures it
    // is made from.
    let used = crate::calculated::expand(&lock(&state.config).calculated_sensors, used);
    lock(&state.fans.followed).clone_from(&used);
    let reading = sensor_reading(state);
    let value = |name: &str| signals.get_current(name, SENSOR_MAX_AGE).map(f64::from);
    let mut temps = safety::temperatures(&used, &reading, &value);
    let mut o = lock(&state.fans.critical);
    let in_use = o.parts_in_use(&used, &reading);
    // The coolant of Candela's own coolers counts while any channel is managed, once
    // it reads plausible and steady, whether a curve follows it or not. A coolant the
    // curves follow that is gone keeps its hold: a cooler own reading can't end it.
    let own = if used.is_empty() { Vec::new() } else { own_coolant(state, signals) };
    if let Some(t) = lock(&state.fans.own_coolant).take(&own) {
        let blind = in_use.contains(&Part::Coolant) && !temps.contains_key(&Part::Coolant);
        if !blind || t > settings.critical(Part::Coolant) - settings.hysteresis {
            let held = temps.entry(Part::Coolant).or_insert(t);
            *held = held.max(t);
        }
    }
    let mut watched = safety::temperatures(&["aio.coolant_temp".to_string()], &reading, &value);
    watched.extend(&temps);
    let safety::Changes {
        started,
        ended,
        lost,
    } = o.update(settings, &temps, &in_use);
    for part in lost {
        tracing::warn!(
            "{} temperature is gone while too hot: full speed stays on until it is back and cooler",
            part.name()
        );
    }
    for (part, t) in started {
        tracing::warn!(
            "{} temperature {t:.1} °C reached its critical {:.0} °C: every managed fan and pump at full speed",
            part.name(),
            settings.critical(part)
        );
        state.history.event(
            crate::history::EventKind::FanSafety,
            "started",
            format!(
                "{} temperature {t:.1} °C reached its critical {:.0} °C: every fan and pump Candela controls runs at full speed",
                part.name(),
                settings.critical(part)
            ),
            Some(part.name()),
        );
    }
    for part in ended {
        tracing::info!("{} temperature back below its critical level", part.name());
        state.history.event(
            crate::history::EventKind::FanSafety,
            "ended",
            format!("{} temperature back below its critical level", part.name()),
            Some(part.name()),
        );
    }
    (o.active(), watched)
}

/// The coolant temperatures Candela's own coolers measure now: the screens' own
/// `aio.coolant_temp` (while the bus has it fresh, so a screen that stopped answering
/// doesn't count) and the devices' coolant sensors of this tick. Not what a script or
/// another program puts on the bus under the same name.
fn own_coolant(state: &AppState, signals: &candela_core::SignalBus) -> Vec<(String, f64)> {
    let mut out = Vec::new();
    if signals.get_current("aio.coolant_temp", SENSOR_MAX_AGE).is_some() {
        for s in state.lcds.snapshot() {
            for (name, v) in &s.readings {
                if name == "aio.coolant_temp" {
                    out.push((format!("{}/{name}", s.id), f64::from(*v)));
                }
            }
        }
    }
    for r in lock(&state.fans.device_sensors).iter() {
        let name = format!("sensor:{}", r.id);
        if safety::part_of(&name, Some(r)) == Some(Part::Coolant) {
            out.push((name, r.value));
        }
    }
    out
}

/// A sensor by its id, as the hardware monitor or a device that measures it has it.
fn sensor_reading(state: &AppState) -> impl Fn(&str) -> Option<SensorReading> + '_ {
    let device_sensors = lock(&state.fans.device_sensors).clone();
    move |id: &str| {
        device_sensors
            .iter()
            .find(|r| r.id == id)
            .cloned()
            .or_else(|| lock(&state.sensors).entries.get(id).map(|(e, _)| e.reading.clone()))
    }
}

/// Which signals are temperatures, so the curves' inputs are checked as such
/// ([`input`]): the friendly ones in °C (`cpu.temp`, ...), the LCD screens' readings
/// in °C, and raw sensors (`sensor:<id>`) of the temperature kind.
struct TemperatureSignals {
    named: HashSet<String>,
    sensors: HashSet<String>,
}

impl TemperatureSignals {
    fn new(state: &AppState) -> Self {
        let named = candela_sensors::alias_catalog()
            .into_iter()
            .chain(state.lcds.reading_catalog())
            .filter(|d| d.unit == "°C")
            .map(|d| d.name)
            .collect();
        let mut sensors: HashSet<String> = lock(&state.fans.device_sensors)
            .iter()
            .filter(|r| r.kind == SensorKind::Temperature)
            .map(|r| r.id.clone())
            .collect();
        sensors.extend(
            lock(&state.sensors)
                .entries
                .values()
                .filter(|(e, _)| e.reading.kind == SensorKind::Temperature)
                .map(|(e, _)| e.reading.id.clone()),
        );
        // Calculated sensors are checked as they are made (`calculated.rs`); a
        // difference may well be 0 or below.
        sensors.retain(|id| !crate::calculated::is_calc_reading(id));
        Self { named, sensors }
    }

    fn is(&self, name: &str) -> bool {
        match name.strip_prefix("sensor:") {
            Some(id) => self.sensors.contains(id),
            None => self.named.contains(name) || safety::part_of(name, None).is_some(),
        }
    }
}

/// Whether this PC gives a processor temperature: on Windows not without PawnIO and
/// administrator rights. A preset that would run on it instead of a coolant
/// ([`NotForPresets`]) would run at its fallback speed there, full speed, for good.
#[derive(Debug, Default)]
struct CpuTemp {
    /// The first round without one, of those no game's rule keeps Candela off PawnIO in.
    missing_since: Option<Instant>,
    /// It gave one in this run: a missing one is a lost sensor from then on.
    seen: bool,
    none: bool,
}

impl CpuTemp {
    fn look(&mut self, now: Instant, there: bool, off_pawnio: bool) {
        self.seen |= there;
        if self.seen {
            self.none = false;
        } else if off_pawnio {
            self.missing_since = None;
        } else {
            // (As long as a curve waits for its first value, so its fallback never runs.)
            let since = *self.missing_since.get_or_insert(now);
            self.none |= now.saturating_duration_since(since) >= control::LOST_AFTER;
        }
    }
}

/// The sensors a preset doesn't run on ([`curves::preset_sensors`]): a coolant, a calculated
/// difference (or one made from a coolant), and what isn't in °C. A sensor not known now
/// (its device not heard yet, say) isn't among them, so a preset never leaves out a
/// sensor only because the service has just started. On a PC without a processor temperature
/// ([`CpuTemp`]) a coolant isn't among them either: there is nothing better to run on.
struct NotForPresets(HashSet<String>);

impl NotForPresets {
    fn new(state: &AppState) -> Self {
        let coolant_counts = lock(&state.fans.cpu_temp).none;
        let mut out: HashSet<String> = candela_sensors::alias_catalog()
            .into_iter()
            .chain(state.lcds.reading_catalog())
            .filter(|d| d.unit != "°C")
            .map(|d| d.name)
            .collect();
        if !coolant_counts {
            out.insert("aio.coolant_temp".to_string());
        }
        let mut raw = lock(&state.fans.device_sensors).clone();
        raw.extend(lock(&state.sensors).entries.values().map(|(e, _)| e.reading.clone()));
        for r in raw.iter().filter(|r| !crate::calculated::is_calc_reading(&r.id)) {
            let name = format!("sensor:{}", r.id);
            let coolant = !coolant_counts && safety::part_of(&name, Some(r)) == Some(Part::Coolant);
            if r.kind != SensorKind::Temperature || coolant {
                out.insert(name);
            }
        }
        let defs = lock(&state.config).calculated_sensors.clone();
        let made = lock(&state.calculated).outcomes().clone();
        let mut calculated = HashSet::new();
        for d in &defs {
            let unit = made.get(&d.id).map(|o| o.unit.as_str()).filter(|u| !u.is_empty());
            let from_unfit = crate::calculated::expand(&defs, vec![d.signal()]).iter().any(|s| out.contains(s));
            if d.kind == crate::calculated::CalcKind::Difference || unit.is_some_and(|u| u != "°C") || from_unfit {
                calculated.insert(d.signal());
            }
        }
        out.extend(calculated);
        Self(out)
    }

    fn has(&self, name: &str) -> bool {
        self.0.contains(name)
    }
}

/// Whether a signal is a temperature, judged as the curves' inputs are: for
/// alerts, which check their values the same way.
pub(crate) fn temperature_check(state: &AppState) -> impl Fn(&str) -> bool + use<> {
    let t = TemperatureSignals::new(state);
    move |name: &str| t.is(name)
}

/// A channel's latest state (default before its first tick).
fn status_of(state: &AppState, key: &Key) -> ChannelStatus {
    lock(&state.fans.status)
        .get(key)
        .cloned()
        .unwrap_or_default()
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

/// A limit in percent, as a tidy JSON number.
fn pct(v: f32) -> f64 {
    (f64::from(v) * 100.0).round() / 100.0
}

/// A channel as alerts and the history name it: "Pump (iCUE H150i)", with the
/// names the user gave the channel and the device, else their own.
pub fn channel_title(cfg: &Config, snaps: &[DeviceSnapshot], device: &str, channel: &str) -> String {
    let (name, device) = names(cfg, snaps, device, channel);
    format!("{name} ({device})")
}

/// Every fan (no pump) that reports its speed, graphics cards' among them as last read,
/// each with its [`channel_title`].
pub fn with_speed(state: &AppState) -> Vec<(Key, String)> {
    let mut snaps = state.devices.snapshot();
    snaps.extend(gpu::known(state));
    let cfg = lock(&state.config);
    let fans = snaps.iter().flat_map(|s| s.fan_channels.iter().map(move |c| (s, c)));
    fans.filter(|(_, c)| c.has_rpm && c.kind == FanKind::Fan)
        .map(|(s, c)| ((s.info.id.clone(), c.id.clone()), channel_title(&cfg, &snaps, &s.info.id, &c.id)))
        .collect()
}

/// Each of `channels` as alerts name it: its own name and its device's (graphics
/// cards among them, as last read).
pub fn channel_names(state: &AppState, channels: &[Key]) -> Vec<(String, String)> {
    let mut snaps = state.devices.snapshot();
    snaps.extend(gpu::known(state));
    let cfg = lock(&state.config);
    channels.iter().map(|(d, c)| names(&cfg, &snaps, d, c)).collect()
}

/// A channel's name and its device's: the user's names, else their own.
fn names(cfg: &Config, snaps: &[DeviceSnapshot], device: &str, channel: &str) -> (String, String) {
    let snap = snaps.iter().find(|s| s.info.id == device);
    let label = cfg
        .fans
        .get(device)
        .and_then(|m| m.get(channel))
        .and_then(|f| f.label.clone())
        .filter(|l| !l.trim().is_empty())
        .or_else(|| snap?.fan_channels.iter().find(|ch| ch.id == channel).map(|ch| ch.name.clone()))
        .unwrap_or_else(|| channel.to_string());
    let device = snap.map_or_else(
        || cfg.devices.get(device).and_then(|x| x.name.clone()).unwrap_or_else(|| device.to_string()),
        |s| device_name(cfg, s),
    );
    (label, device)
}

/// The name the user gave the device, else its own.
fn device_name(cfg: &Config, snap: &DeviceSnapshot) -> String {
    cfg.devices
        .get(&snap.info.id)
        .and_then(|d| d.name.clone())
        .unwrap_or_else(|| snap.info.name.clone())
}

/// One channel as the API shows it.
fn channel_view(
    snap: &DeviceSnapshot,
    name: &str,
    ch: &FanChannel,
    saved: &FanConfig,
    st: Option<&ChannelStatus>,
) -> Value {
    let eff = saved.effective(ch);
    let fallback = ChannelStatus {
        state: if eff.managed() {
            FanState::Ok
        } else {
            FanState::Unmanaged
        },
        ..Default::default()
    };
    let st = st.unwrap_or(&fallback);
    json!({
        "device": snap.info.id,
        "device_name": name,
        "channel": ch.id,
        "name": ch.name,
        "label": eff.label,
        "connected": eff.connected,
        "kind": ch.kind,
        "fans": ch.fans,
        "has_rpm": ch.has_rpm,
        "rpm": st.rpm,
        "duty": st.duty.map(round1),
        "temp": st.temp.map(round1),
        "curves": st.curves,
        "state": st.state,
        "error": st.error,
        "off": st.off,
        "limits": {
            "min_duty": pct(ch.min_duty),
            "max_duty": pct(ch.max_duty),
            "floor": ch.floor.map(pct),
            "can_stop": ch.can_stop,
            "can_hand_back": ch.can_hand_back,
            "only_hands_back": ch.only_hands_back,
            "left_at_full": ch.left_at_full,
        },
        "config": eff,
        "unkept": saved.unkept,
    })
}

/// What a preset runs on now (`preset_sensors`, as [`curves::preset_sensors`] picks them;
/// null in another mode), by the settings in force (`overlaid`: the running profile's over the channel's own).
fn preset_view(
    v: &mut Value,
    overlaid: &BTreeMap<String, BTreeMap<String, FanConfig>>,
    device: &str,
    ch: &FanChannel,
    curves: &[FanCurve],
    unfit: &dyn Fn(&str) -> bool,
) {
    let saved = overlaid.get(device).and_then(|m| m.get(&ch.id)).cloned().unwrap_or_default();
    let runs = curves::in_force(&saved, device, ch, curves, unfit);
    let line = runs.lines.first().filter(|_| runs.cfg.mode == config::FanMode::Preset);
    v["preset_sensors"] = json!(line.map(|l| &l.sensors));
}

/// Every channel of every device, in device order.
/// Whether fan channel `channel` of device `device` is one the fan page lists
/// (a device's own, or a graphics card's). Blocking, as the page's list.
pub fn has_channel(state: &AppState, device: &str, channel: &str) -> bool {
    gpu::for_page(state, state.devices.snapshot())
        .iter()
        .any(|s| s.info.id == device && s.fan_channels.iter().any(|c| c.id == channel))
}

fn channel_views(state: &AppState) -> Vec<Value> {
    let cfg = lock(&state.config).clone();
    let status = lock(&state.fans.status).clone();
    let by_profile = profiles::now(state);
    let in_force = profiles::overlaid(state, cfg.fans.clone(), &cfg.fan_curves);
    let not_for_presets = NotForPresets::new(state);
    let unfit = |s: &str| not_for_presets.has(s);
    let mut out = Vec::new();
    for snap in gpu::for_page(state, state.devices.snapshot()) {
        let name = device_name(&cfg, &snap);
        for ch in &snap.fan_channels {
            let saved = cfg
                .fans
                .get(&snap.info.id)
                .and_then(|m| m.get(&ch.id))
                .cloned()
                .unwrap_or_default();
            // (A fan channel the user says has a pump shows as one.)
            let counted = measured::counted(ch, saved.says_pump());
            let pump_header = ch.kind == FanKind::Pump;
            let ch = &counted;
            let st = status.get(&(snap.info.id.clone(), ch.id.clone()));
            let mut v = channel_view(&snap, &name, ch, &saved, st);
            // Its device says it is a pump's: "Connected here" can't make it a fan.
            v["pump_header"] = json!(pump_header);
            preset_view(&mut v, &in_force, &snap.info.id, ch, &cfg.fan_curves, &unfit);
            measure::extend_view(state, &mut v, &snap, ch, &cfg.fan_measured, &in_force, st);
            gpu::extend_view(state, &mut v, &snap.info.id, &ch.id);
            profiles::extend_view(&by_profile, &mut v, &snap.info.id, ch, &saved);
            out.push(v);
        }
    }
    out
}

/// Short names for the friendly temperature signals.
fn short_name(signal: &str) -> Option<&'static str> {
    Some(match signal {
        "cpu.temp" => "CPU",
        "gpu.temp" => "GPU",
        "gpu.hotspot" => "GPU hot spot",
        "gpu.vram_temp" => "GPU memory",
        "wireview.temp" => "WireView",
        "aio.coolant_temp" => "AIO coolant",
        _ => return None,
    })
}

/// The temperatures a curve can follow, with their values: the friendly signals
/// (`cpu.temp`, ...), the devices' own sensors (an AIO's coolant), the LCD screens'
/// readings, then every raw temperature sensor (`sensor:<id>`). Other signals that
/// settings use come last, their value `null` when they have none now.
fn sensor_list(state: &AppState, wanted: &[String]) -> Vec<Value> {
    let bus = lock(&state.signals).clone();
    let fresh = |name: &str| {
        bus.get_current(name, SENSOR_MAX_AGE)
            .map(|v| round1(f64::from(v)))
    };
    let mut listed = HashSet::new();
    let mut out = Vec::new();
    let not_for_presets = NotForPresets::new(state);
    let mut push_unit = |id: String, name: String, hardware: Option<String>, value: Option<f64>, unit: &str| {
        if listed.insert(id.clone()) {
            // A preset doesn't run on it (`curves::preset_sensors`).
            let presets = !not_for_presets.has(&id);
            out.push(json!({ "id": id, "name": name, "hardware": hardware, "value": value, "unit": unit, "presets": presets }));
        }
    };
    let catalog = candela_sensors::alias_catalog();
    for d in catalog.iter().filter(|d| d.unit == "°C") {
        if let Some(v) = fresh(&d.name) {
            let name = short_name(&d.name).map_or(d.description.clone(), str::to_string);
            push_unit(d.name.clone(), name, None, Some(v), "°C");
        }
    }
    // The calculated sensors (coolant minus room, ...), whatever their unit, also
    // while they have no value.
    let calculated = lock(&state.config).calculated_sensors.clone();
    let made = lock(&state.calculated).outcomes().clone();
    for d in &calculated {
        let unit = made.get(&d.id).map_or("", |o| o.unit.as_str());
        let hardware = Some(crate::calculated::HARDWARE.to_string());
        push_unit(d.signal(), d.name.clone(), hardware, fresh(&d.signal()), unit);
    }
    let mut push = |id: String, name: String, hardware: Option<String>, value: Option<f64>| {
        push_unit(id, name, hardware, value, "°C")
    };
    let device_sensors = lock(&state.fans.device_sensors).clone();
    for r in device_sensors
        .iter()
        .filter(|r| r.kind == SensorKind::Temperature)
    {
        push(
            format!("sensor:{}", r.id),
            format!("{} · {}", r.hardware, r.label),
            Some(r.hardware.clone()),
            Some(round1(r.value)),
        );
    }
    for d in state
        .lcds
        .reading_catalog()
        .into_iter()
        .filter(|d| d.unit == "°C")
    {
        if let Some(v) = fresh(&d.name) {
            let name = short_name(&d.name).map_or(d.description.clone(), str::to_string);
            push(d.name, name, None, Some(v));
        }
    }
    let mut raw: Vec<SensorReading> = lock(&state.sensors)
        .entries
        .values()
        .filter(|(e, _)| e.reading.kind == SensorKind::Temperature)
        .map(|(e, _)| e.reading.clone())
        .collect();
    raw.sort_by(|a, b| (&a.hardware, &a.label).cmp(&(&b.hardware, &b.label)));
    for r in raw {
        push(
            format!("sensor:{}", r.id),
            format!("{} · {}", r.hardware, r.label),
            Some(r.hardware),
            Some(round1(r.value)),
        );
    }
    // Not only temperatures: a curve may follow a load (%) or a power (W).
    for d in catalog.iter().filter(|d| d.unit != "°C" && !d.unit.is_empty()) {
        if let Some(v) = fresh(&d.name) {
            push_unit(d.name.clone(), d.description.clone(), None, Some(v), &d.unit);
        }
    }
    let mut push = |id: String, name: String, hardware: Option<String>, value: Option<f64>| {
        push_unit(id, name, hardware, value, "°C")
    };
    for w in wanted {
        push(
            w.clone(),
            short_name(w).map_or(w.clone(), str::to_string),
            None,
            fresh(w),
        );
    }
    // A curve's axis spans a reading's usual range (a graphics card 0 to 600 W),
    // not what it reads at this moment.
    for v in &mut out {
        if let Some(d) = catalog.iter().find(|d| v["id"] == d.name.as_str()) {
            v["range"] = json!(d.range);
        }
    }
    out
}

fn presets_view() -> Vec<Value> {
    presets::PRESETS
        .iter()
        .map(|p| {
            json!({
                "id": p.id,
                "name": p.name,
                "kind": p.kind,
                "description": p.description,
                "sensor": config::DEFAULT_SENSOR,
                "points": p.points,
            })
        })
        .collect()
}

/// `GET /api/fans`.
pub fn view_all(state: &AppState) -> Value {
    let channels = channel_views(state);
    let cfg = lock(&state.config).clone();
    let mut wanted: Vec<String> = channels
        .iter()
        .filter(|c| matches!(c["config"]["mode"].as_str(), Some("preset" | "curve")))
        .filter_map(|c| c["config"]["sensor"].as_str().map(str::to_string))
        .chain(cfg.fan_curves.iter().flat_map(|c| c.sensors.iter().cloned()))
        .collect();
    wanted.sort();
    wanted.dedup();
    // How long ago fan control last ran (about once a second while it is alive).
    let tick_age_s = lock(&state.fans.ticked).map(|t| round1(t.elapsed().as_secs_f64()));
    // Devices with fan settings whose fans aren't there: not found, or failed to open.
    let missing: Vec<Value> = missing_now(state)
        .into_iter()
        .map(|m| {
            let channels: Vec<Value> =
                m.channels.iter().map(|(id, label, managed)| json!({ "channel": id, "label": label, "managed": managed })).collect();
            json!({ "device": m.device, "device_name": m.device_name, "error": m.error, "channels": channels })
        })
        .collect();
    json!({
        "tick_age_s": tick_age_s,
        "channels": channels,
        "missing": missing,
        "curves": cfg.fan_curves.iter().map(|c| curve_view(&cfg, c)).collect::<Vec<_>>(),
        "sensors": sensor_list(state, &wanted),
        "presets": presets_view(),
        "safety": safety_view(state, &cfg.fan_safety),
        "test": measure::view(state),
    })
}

/// The critical-temperature override's settings, and whether it is on now.
fn safety_view(state: &AppState, s: &FanSafety) -> Value {
    let o = lock(&state.fans.critical);
    let mut v = serde_json::to_value(s).unwrap_or_default();
    v["active"] = json!(o.active());
    v["reason"] = json!(o.reason());
    v
}

/// The parts critically hot for the alert "A part gets critically hot", judged now
/// ([`safety::AlertHeat`]): the CPU, the graphics card and the coolant (and what
/// the curves follow) against the levels of Cooling › Safety, whether Candela runs
/// a fan or not and also while the override is off. With the highest temperature
/// each reached. Called by the alerts each second while a rule on it is enabled.
pub fn too_hot(state: &AppState) -> Vec<(Part, f64)> {
    let (settings, calculated) = {
        let cfg = lock(&state.config);
        (cfg.fan_safety.in_force(), cfg.calculated_sensors.clone())
    };
    let mut used: Vec<String> = safety::ALERT_SIGNALS.map(String::from).to_vec();
    for s in lock(&state.fans.followed).iter() {
        if !used.contains(s) {
            used.push(s.clone());
        }
    }
    let used = crate::calculated::expand(&calculated, used);
    let reading = sensor_reading(state);
    let value = |name: &str| lock(&state.signals).get_current(name, SENSOR_MAX_AGE).map(f64::from);
    let temps = safety::temperatures(&used, &reading, &value);
    let fans = full_speed(state);
    let mut heat = lock(&state.fans.alert_heat);
    heat.update(&settings, &temps, fans);
    heat.hot()
}

/// Whether the override ran the fans at full speed while [`too_hot`] last found a
/// part too hot.
pub fn heat_with_fans(state: &AppState) -> bool {
    lock(&state.fans.alert_heat).with_fans()
}

/// Forgets what [`too_hot`] judged: no rule on it is enabled.
pub fn forget_heat(state: &AppState) {
    *lock(&state.fans.alert_heat) = safety::AlertHeat::default();
}

/// The parts [`too_hot`] had a temperature of in its last round.
pub fn heat_watched(state: &AppState) -> Vec<Part> {
    lock(&state.fans.alert_heat).watched()
}

/// Whether the override runs the fans at full speed now.
pub fn full_speed(state: &AppState) -> bool {
    lock(&state.fans.critical).active()
}

/// `GET /api/fans/safety`.
pub fn get_safety(state: &AppState) -> Value {
    let s = lock(&state.config).fan_safety.clone();
    safety_view(state, &s)
}

/// `PUT /api/fans/safety`: merges the request's fields into the override's
/// settings (`null` restores a default), saves them and applies them at once.
/// Blocking.
pub fn put_safety(state: &AppState, patch: &Map<String, Value>) -> Result<Value, PutError> {
    let next = {
        let mut cfg = lock(&state.config);
        let next = cfg.fan_safety.patched(patch).map_err(PutError::Invalid)?;
        cfg.fan_safety = next.clone();
        next
    };
    state.save_config();
    tick(state);
    Ok(safety_view(state, &next))
}

/* ───────────────────────── Shared curves ───────────────────────── */

/// The channels following shared curve `id`.
fn followers(cfg: &Config, id: &str) -> Vec<Key> {
    cfg.fans
        .iter()
        .flat_map(|(dev, chans)| {
            chans
                .iter()
                .filter(|(_, c)| c.follows(id))
                .map(move |(ch, _)| (dev.clone(), ch.clone()))
        })
        .collect()
}

/// A shared curve as the API shows it: its settings and the channels following it.
fn curve_view(cfg: &Config, c: &FanCurve) -> Value {
    let mut v = serde_json::to_value(c).unwrap_or_default();
    v["channels"] = followers(cfg, &c.id)
        .into_iter()
        .map(|(device, channel)| json!({ "device": device, "channel": channel }))
        .collect();
    v
}

/// The fan channels the devices have now, as a request can list them.
fn present_channels(state: &AppState) -> HashSet<Key> {
    gpu::for_change(state, state.devices.snapshot(), None)
        .iter()
        .flat_map(|s| s.fan_channels.iter().map(|c| (s.info.id.clone(), c.id.clone())))
        .collect()
}

/// The channels a request lists (`[{"device", "channel"}]`); each must be a fan
/// channel of a device that is there now (`present`), or already follow the curve
/// (`following`: listed again by a website that still shows a device that went away).
fn listed_channels(v: &Value, present: &HashSet<Key>, following: &[Key]) -> Result<Vec<Key>, PutError> {
    let list = v
        .as_array()
        .ok_or_else(|| PutError::Invalid("channels must be a list of {\"device\", \"channel\"}".into()))?;
    let mut out: Vec<Key> = Vec::new();
    for item in list {
        let (Some(device), Some(channel)) = (item["device"].as_str(), item["channel"].as_str()) else {
            return Err(PutError::Invalid("channels: each needs a device and a channel".into()));
        };
        let key = (device.to_string(), channel.to_string());
        if !present.contains(&key) && !following.contains(&key) {
            return Err(PutError::NotFound(format!("no fan channel {channel} on {device}")));
        }
        if !out.contains(&key) {
            out.push(key);
        }
    }
    Ok(out)
}

/// Makes `channels` follow curve `id`: a listed channel that doesn't yet switches to
/// it (its other settings kept, its other curves not), and channels that followed it
/// and aren't listed any more follow it no longer: their other curves run on, and one
/// without another is no longer managed (left at its exit setting). But only those in
/// `removable`: the request lists what the website shows, so a follower it can't show
/// (its device unplugged, or not found yet) is left following the curve rather than
/// dropped for not being listed. Returns how many are no longer managed.
fn assign(cfg: &mut Config, id: &str, channels: &[Key], removable: &dyn Fn(&Key) -> bool) -> usize {
    let mut let_go = 0;
    for (dev, chans) in cfg.fans.iter_mut() {
        for (ch, fc) in chans.iter_mut() {
            let key = (dev.clone(), ch.clone());
            if fc.follows(id) && !channels.contains(&key) && removable(&key) {
                fc.unfollow(id);
                let_go += usize::from(!fc.managed());
            }
        }
    }
    for (dev, ch) in channels {
        let fc = cfg.fans.entry(dev.clone()).or_default().entry(ch.clone()).or_default();
        if !fc.follows(id) {
            fc.follow_only(id);
        }
    }
    let_go
}

/// Splits a request into the curve's fields and the optional `channels` list.
fn split_body(body: &Map<String, Value>) -> (Map<String, Value>, Option<&Value>) {
    let mut fields = body.clone();
    fields.remove("channels");
    (fields, body.get("channels"))
}

/// `POST /api/fans/curves`: makes a shared curve from the Balanced fan curve on the
/// CPU temperature with the request's fields on top, and has `channels` (if given)
/// follow it. Blocking.
pub fn create_curve(state: &AppState, body: &Map<String, Value>) -> Result<Value, PutError> {
    let (fields, channels) = split_body(body);
    let present = present_channels(state);
    let channels = channels.map(|v| listed_channels(v, &present, &[])).transpose()?;
    gpu::check_listed(state, channels.as_deref().unwrap_or_default())?;
    let view = {
        let mut cfg = lock(&state.config);
        if cfg.fan_curves.len() >= curves::MAX_CURVES {
            return Err(PutError::Invalid(format!("at most {} curves", curves::MAX_CURVES)));
        }
        let named = curves::named(&serde_json::to_value(&*cfg).unwrap_or_default());
        let id = curves::new_id(&cfg.fan_curves, &named);
        let name = format!("Curve {}", cfg.fan_curves.len() + 1);
        let curve = FanCurve::starter(id.clone(), name).patched(&fields).map_err(PutError::Invalid)?;
        cfg.fan_curves.push(curve.clone());
        if let Some(list) = &channels {
            assign(&mut cfg, &id, list, &|k| present.contains(k));
        }
        curve_view(&cfg, &curve)
    };
    state.save_config();
    tick(state);
    Ok(view)
}

/// `PUT /api/fans/curves/{id}`: merges the request's fields into the curve and, with
/// `channels`, sets which channels follow it. Every channel following it runs the
/// new curve at once. Blocking.
pub fn update_curve(state: &AppState, id: &str, body: &Map<String, Value>) -> Result<Value, PutError> {
    let (fields, channels) = split_body(body);
    let present = present_channels(state);
    let following = followers(&lock(&state.config), id);
    let channels = channels.map(|v| listed_channels(v, &present, &following)).transpose()?;
    gpu::check_listed(state, channels.as_deref().unwrap_or_default())?;
    let view = {
        let mut cfg = lock(&state.config);
        let i = cfg
            .fan_curves
            .iter()
            .position(|c| c.id == id)
            .ok_or_else(|| PutError::NotFound(format!("no curve {id}")))?;
        let curve = cfg.fan_curves[i].patched(&fields).map_err(PutError::Invalid)?;
        cfg.fan_curves[i] = curve.clone();
        if let Some(list) = &channels {
            assign(&mut cfg, id, list, &|k| present.contains(k));
        }
        curve_view(&cfg, &curve)
    };
    state.save_config();
    tick(state);
    Ok(view)
}

/// `DELETE /api/fans/curves/{id}`: removes a curve no channel follows; with
/// `release`, the channels following it let go of it first (see [`assign`]): one that
/// follows others too runs on with those, the rest are no longer managed. Blocking.
pub fn delete_curve(state: &AppState, id: &str, release: bool) -> Result<Value, PutError> {
    let released = {
        let mut cfg = lock(&state.config);
        if !cfg.fan_curves.iter().any(|c| c.id == id) {
            return Err(PutError::NotFound(format!("no curve {id}")));
        }
        let users = followers(&cfg, id);
        if !users.is_empty() && !release {
            let names: Vec<String> = users.iter().map(|(d, c)| format!("{d}/{c}")).collect();
            return Err(PutError::Invalid(format!(
                "{} follow this curve ({}); choose another curve for them, or delete it with release",
                if users.len() == 1 { "1 channel".to_string() } else { format!("{} channels", users.len()) },
                names.join(", ")
            )));
        }
        // The curve goes, so every follower is let go, there or not.
        let released = assign(&mut cfg, id, &[], &|_| true);
        cfg.fan_curves.retain(|c| c.id != id);
        released
    };
    state.save_config();
    tick(state);
    Ok(json!({ "ok": true, "released": released }))
}

/// Why a settings change was refused.
#[derive(Debug, PartialEq)]
pub enum PutError {
    NotFound(String),
    Invalid(String),
    /// Needs administrator rights (a graphics card's fans).
    NeedsAdmin(String),
}

/// `PUT /api/fans/{device}/{channel}`: merges `patch` into the channel's saved
/// settings (`null` restores a default), checks them against the channel, saves
/// them, runs a tick so they apply at once, and returns the channel's view.
/// Blocking.
pub fn put(
    state: &AppState,
    device: &str,
    channel: &str,
    patch: &Map<String, Value>,
) -> Result<Value, PutError> {
    let snap = gpu::for_change(state, state.devices.snapshot(), Some(device))
        .into_iter()
        .find(|d| d.info.id == device)
        .ok_or_else(|| PutError::NotFound(format!("no device {device}")))?;
    let ch = snap
        .fan_channels
        .iter()
        .find(|c| c.id == channel)
        .cloned()
        .ok_or_else(|| {
            PutError::NotFound(format!("{} has no fan channel {channel}", snap.info.name))
        })?;
    let access = gpu::access(state, device);
    {
        let mut cfg = lock(&state.config);
        let current = cfg
            .fans
            .get(device)
            .and_then(|m| m.get(channel))
            .cloned()
            .unwrap_or_default();
        let patch = gpu::prepare(device, &current, patch)?;
        let mut new = current
            .patched(&patch)
            .and_then(|c| {
                let ch = measured::counted(&ch, c.says_pump());
                c.normalize(&ch)
            })
            .map_err(PutError::Invalid)?;
        gpu::check(&access, &new)?;
        new.note_profile(&current, &patch);
        curves::forget_deleted(&mut new, &patch, &cfg.fan_curves);
        if let Some(id) = curves::unknown(&new, &cfg.fan_curves) {
            return Err(PutError::Invalid(format!("curve: no curve {id:?}")));
        }
        cfg.fans
            .entry(device.to_string())
            .or_default()
            .insert(channel.to_string(), new);
    }
    state.save_config();
    tick(state);
    let cfg = lock(&state.config).clone();
    let saved = cfg.fans[device][channel].clone();
    let pump_header = ch.kind == FanKind::Pump;
    let ch = measured::counted(&ch, saved.says_pump());
    let st = status_of(state, &(device.to_string(), channel.to_string()));
    let mut v = channel_view(&snap, &device_name(&cfg, &snap), &ch, &saved, Some(&st));
    v["pump_header"] = json!(pump_header);
    let in_force = profiles::overlaid(state, cfg.fans.clone(), &cfg.fan_curves);
    measure::extend_view(state, &mut v, &snap, &ch, &cfg.fan_measured, &in_force, Some(&st));
    gpu::extend_view(state, &mut v, device, channel);
    let not_for_presets = NotForPresets::new(state);
    preset_view(&mut v, &in_force, device, &ch, &cfg.fan_curves, &|s: &str| not_for_presets.has(s));
    Ok(v)
}

/// The sensors devices measure (an AIO's coolant temperature) as a source for the
/// hardware monitor; the fan controller refreshes them every tick.
pub struct DeviceSensors(Arc<Mutex<Vec<SensorReading>>>);

impl DeviceSensors {
    pub fn new(fans: &FanManager) -> Self {
        Self(Arc::clone(&fans.device_sensors))
    }
}

impl SensorSource for DeviceSensors {
    fn name(&self) -> &str {
        "devices"
    }

    fn read(&mut self) -> anyhow::Result<Vec<SensorReading>> {
        Ok(lock(&self.0).clone())
    }
}

#[cfg(test)]
mod tests;

//! "Set up by measuring" on a microphone's page (`/api/micfx/measure`,
//! "Set up by measuring" in docs/develop/api/microphone-tests.md): two short takes of the microphone before any of
//! Candela's effects, the room ("Stay quiet", [`QUIET_SECONDS`]) and the voice
//! ("Talk normally", [`VOICE_SECONDS`]), and what to set from them
//! (`candela_micfx::measure`): where the microphone's own gain should be, the
//! automatic level, the noise removal's strength and the gate. Nothing is set
//! until the page applies it, with `PATCH /api/micfx` as one change.
//!
//! - **Before any effect**: a microphone with Candela's plugin and its effects
//!   on is recorded with them off for those seconds, as a comparison take does
//!   (`micfx_test.rs`): every app recording from it hears it untouched
//!   meanwhile, and its settings go back to the plugin when the takes end,
//!   fail or are stopped (and at the next start, should the service stop in
//!   between). Without the plugin a recording has none of them anyway.
//! - **The microphone's own gain** ([`GainPlace`]): an Elgato Wave Candela runs
//!   whose gain it may write (Wave XLR, XLR Dock, Neo) has it set through its
//!   driver; on a Wave:3 or Wave:1 the gain follows the dial and is never
//!   written (`candela-drivers`' elgato_wave), so the advice says which way to
//!   turn it; while Elgato's Wave Link runs, it keeps the microphone's gain, so
//!   the advice says what to set there and Candela writes nothing into it; any
//!   other microphone has its level in Windows (its endpoint volume) set.
//! - **One at a time**, and never with a test recording (409 either way).
//!
//! In demo mode the takes are made up (a room's hiss, then a quiet voice in
//! it) and Windows' level is pretended.

use crate::audio_link;
use crate::micfx::{self, Kind};
use crate::micfx_test::{self, Sound};
use crate::state::{AppState, lock};
use crate::web::{ApiError, ApiJson, ApiResult, Peer, St, blocking, from_this_pc};
use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use candela_audio::DeviceSnapshot;
use candela_core::OptionKind;
use candela_micfx::measure::{self, Advice, GainRange, Levels, QUIET_SECONDS, Unmeasured, VOICE_SECONDS};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// How long a result is kept.
pub const KEEP: Duration = Duration::from_secs(10 * 60);
/// The pause after the effects go off for the plugin to take it.
const SETTLE: Duration = Duration::from_millis(if cfg!(test) { 10 } else { 400 });
/// Windows' level for a microphone in the demo: where it starts, and its range.
const DEMO_LEVEL: GainRange = GainRange { now_db: 0.0, min_db: -10.0, max_db: 30.0 };

/// What a measurement does now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Idle,
    /// Recording the room.
    Quiet,
    /// Recording the voice.
    Voice,
    Done,
    Failed,
}

impl Phase {
    fn id(self) -> &'static str {
        match self {
            Phase::Idle => "idle",
            Phase::Quiet => "quiet",
            Phase::Voice => "voice",
            Phase::Done => "done",
            Phase::Failed => "failed",
        }
    }

    fn busy(self) -> bool {
        matches!(self, Phase::Quiet | Phase::Voice)
    }
}

#[derive(Debug)]
struct Run {
    generation: u64,
    phase: Phase,
    microphone: Option<String>,
    /// The effects are off for it now (its apps hear it untouched).
    bypass: bool,
    since: Option<Instant>,
    result: Option<Value>,
    /// Why it failed: the problem's id, and its words.
    problem: Option<&'static str>,
    error: Option<String>,
    finished: Option<Instant>,
    cancel: Arc<AtomicBool>,
}

impl Default for Run {
    fn default() -> Self {
        Run {
            generation: 0,
            phase: Phase::Idle,
            microphone: None,
            bypass: false,
            since: None,
            result: None,
            problem: None,
            error: None,
            finished: None,
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }
}

/// The service's measurement (`AppState::micfx_measure`): at most one.
#[derive(Debug, Default)]
pub struct Measurement {
    run: Mutex<Run>,
    /// Windows' level of each microphone in the demo, as set.
    demo_levels: Mutex<BTreeMap<String, f32>>,
}

impl Measurement {
    fn run(&self) -> MutexGuard<'_, Run> {
        let mut r = self.run.lock().unwrap_or_else(PoisonError::into_inner);
        if !r.phase.busy() && r.finished.is_some_and(|f| f.elapsed() >= KEEP) {
            let generation = r.generation;
            *r = Run { generation, ..Run::default() };
        }
        r
    }

    /// Whether one is being made.
    pub fn busy(&self) -> bool {
        self.run().phase.busy()
    }

    /// Whether microphone `id`'s effects are off for it now.
    pub fn bypassing(&self, id: &str) -> bool {
        let r = self.run();
        r.phase.busy() && r.bypass && r.microphone.as_deref() == Some(id)
    }

    /// The service stops: a measurement stops, and its microphone gets its
    /// effects back before the service goes.
    pub fn shutdown(&self, state: &AppState) {
        let bypassed = {
            let r = self.run();
            r.cancel.store(true, Ordering::Release);
            (r.phase.busy() && r.bypass).then(|| r.microphone.clone()).flatten()
        };
        if let Some(id) = bypassed
            && micfx_test::sound(state) == Ok(Sound::Windows)
        {
            micfx::resend_microphone(state, &id, false);
        }
    }

    fn view(&self, available: Result<(), String>) -> Value {
        let r = self.run();
        let phase_ms = match r.phase {
            Phase::Quiet => Some((QUIET_SECONDS * 1000.0) as u64),
            Phase::Voice => Some((VOICE_SECONDS * 1000.0) as u64),
            _ => None,
        };
        json!({
            "available": available.is_ok(),
            "why": available.err(),
            "state": r.phase.id(),
            "microphone": r.microphone,
            "bypass": r.bypass && r.phase.busy(),
            "elapsed_ms": r.since.filter(|_| r.phase.busy()).map(|t| t.elapsed().as_millis() as u64),
            "phase_ms": phase_ms,
            "quiet_ms": (QUIET_SECONDS * 1000.0) as u64,
            "voice_ms": (VOICE_SECONDS * 1000.0) as u64,
            "result": r.result,
            "problem": r.problem,
            "error": r.error,
        })
    }
}

/// Where a microphone's own gain is, and whether Candela sets it.
#[derive(Clone, Debug, PartialEq)]
pub enum GainPlace {
    /// Windows' level for the microphone (its endpoint volume).
    Windows(GainRange),
    /// The microphone's own gain, through Candela's driver: the device's id
    /// and name.
    Device { id: String, name: String, range: GainRange },
    /// The dial of an Elgato Wave:3 or Wave:1: the user turns it.
    Dial { name: String },
    /// Elgato's Wave Link keeps the gain: the user sets it there.
    WaveLink { name: String },
    /// Nothing Candela can read.
    Unknown,
}

impl GainPlace {
    fn id(&self) -> &'static str {
        match self {
            GainPlace::Windows(_) => "windows",
            GainPlace::Device { .. } => "device",
            GainPlace::Dial { .. } => "dial",
            GainPlace::WaveLink { .. } => "wavelink",
            GainPlace::Unknown => "unknown",
        }
    }

    /// The gain Candela sets, if it does.
    fn range(&self) -> Option<GainRange> {
        match self {
            GainPlace::Windows(r) | GainPlace::Device { range: r, .. } => Some(*r),
            _ => None,
        }
    }

    fn view(&self) -> Value {
        let name = match self {
            GainPlace::Device { name, .. } | GainPlace::Dial { name } | GainPlace::WaveLink { name } => Some(name.as_str()),
            _ => None,
        };
        let r = self.range();
        json!({
            "place": self.id(),
            "name": name,
            "now_db": r.map(|r| r.now_db),
            "min_db": r.map(|r| r.min_db),
            "max_db": r.map(|r| r.max_db),
        })
    }
}

/// Whether an Elgato Wave's gain follows its dial (the Wave:3 and the Wave:1;
/// not their MK.2 successors), by the name its driver gives it.
fn dial_model(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    (n.contains("wave:3") || n.contains("wave:1")) && !n.contains("mk.2") && !n.contains("mk2")
}

/// Where microphone `id`'s own gain is (`listed`: the sound devices, for its
/// hardware). Blocking: Windows' level is read.
pub(crate) fn gain_place(state: &AppState, id: &str, listed: Option<&DeviceSnapshot>) -> GainPlace {
    if state.micfx_demo.is_some() {
        let now = lock(&state.micfx_measure.demo_levels).get(id).copied().unwrap_or(DEMO_LEVEL.now_db);
        return GainPlace::Windows(GainRange { now_db: now, ..DEMO_LEVEL });
    }
    let input = listed.and_then(|snap| snap.list.inputs.iter().find(|d| d.id == id));
    let wave_link_runs = || {
        state.audio_apps.playing().iter().any(|e| crate::micfx_who::is_wave_link(e))
            || state.audio_apps.recordings().is_ok_and(|r| r.iter().any(|r| crate::micfx_who::is_wave_link(&r.exe)))
    };
    if let Some(input) = input {
        let devices = state.devices.snapshot();
        let owners = audio_link::owners(&devices);
        if let Some((owner, _)) = audio_link::link(&input.hardware, &owners)
            && let Some(d) = devices.iter().find(|d| d.info.id == owner.id && d.info.driver == candela_drivers::elgato_wave::DRIVER)
        {
            let name = d.info.name.clone();
            if state.devices.managed_by(&d.info.vendor).is_some() || wave_link_runs() {
                return GainPlace::WaveLink { name };
            }
            if dial_model(&name) {
                return GainPlace::Dial { name };
            }
            if let Some(o) = d.options.iter().find(|o| o.key == "gain")
                && let OptionKind::Number { min, max, .. } = o.kind
                && let Some(now) = o.value.as_f64()
            {
                return GainPlace::Device { id: d.info.id.clone(), name, range: GainRange { now_db: now as f32, min_db: min as f32, max_db: max as f32 } };
            }
        }
        // An Elgato Wave Candela's driver doesn't run (by the name Windows
        // gives it): Windows' level isn't written while Wave Link runs, and a
        // Wave:3's or Wave:1's follows its dial.
        let lower = input.name.to_ascii_lowercase();
        if lower.contains("wave") && !lower.contains("wave link") {
            if wave_link_runs() {
                return GainPlace::WaveLink { name: input.name.clone() };
            }
            if dial_model(&input.name) {
                return GainPlace::Dial { name: input.name.clone() };
            }
        }
    }
    match candela_audio::input_level(id) {
        Some(l) => GainPlace::Windows(GainRange { now_db: l.db, min_db: l.min_db, max_db: l.max_db }),
        None => GainPlace::Unknown,
    }
}

/// Sets microphone `id`'s own gain to `db` where [`gain_place`] finds it
/// (`PATCH /api/micfx`'s `microphone_gain_db`); why not where Candela doesn't
/// set it. Blocking.
pub(crate) fn set_gain(state: &AppState, id: &str, db: f64, listed: Option<&DeviceSnapshot>) -> Result<(), String> {
    if !db.is_finite() {
        return Err("micfx.microphone_gain_db must be a number of decibels".into());
    }
    let db = db as f32;
    match gain_place(state, id, listed) {
        GainPlace::Windows(r) => {
            let to = db.clamp(r.min_db.min(r.max_db), r.max_db.max(r.min_db));
            if state.micfx_demo.is_some() {
                lock(&state.micfx_measure.demo_levels).insert(id.to_string(), to);
                return Ok(());
            }
            candela_audio::set_input_level(id, to)
        }
        GainPlace::Device { id: device, range, .. } => {
            let to = f64::from(db.clamp(range.min_db, range.max_db));
            state.devices.set_option(&device, "gain", Some(json!(to)), false).map(|_| ())
        }
        GainPlace::Dial { name } => Err(format!("{name}'s gain follows its dial: turn the dial, Candela doesn't set it")),
        GainPlace::WaveLink { .. } => Err("Wave Link keeps this microphone's gain while it runs: set it in Wave Link".into()),
        GainPlace::Unknown => Err("Candela can't set this microphone's gain".into()),
    }
}

/// The result as the page shows it and applies it: the levels, the advice,
/// where the gain is, and what `PATCH /api/micfx` gets for it (`settings`,
/// `noise_strength` and, where Candela sets the gain, `microphone_gain_db`).
pub fn result_view(levels: &Levels, advice: &Advice, place: &GainPlace) -> Value {
    // The gate stays off: the noise removal's own expander quiets the pauses
    // (`noise.expand_db`, part of the strength), and a gate ahead of it would cut
    // word edges the expander keeps. The advice still says where a gate would sit.
    let gate = json!({ "on": false });
    let round = |x: f32| (f64::from(x) * 10.0).round() / 10.0;
    json!({
        "levels": {
            "room_db": round(levels.room_db),
            "voice_db": round(levels.voice_db),
            "voice_peak_db": round(levels.voice_peak_db),
            "max_peak_db": round(levels.max_peak_db),
            "voice_seconds": round(levels.voice_seconds),
            "clipped": levels.clipped,
        },
        "advice": {
            "distance_db": round(advice.distance_db),
            "too_far": advice.too_far,
            "gain_change_db": advice.gain_change_db,
            "gain_to_db": advice.gain_to_db,
            "gain_short_db": advice.gain_short_db,
            "noise_strength": advice.noise.id(),
            "target_db": advice.target_db,
            "gate_on": advice.gate_on,
            "gate_threshold_db": advice.gate_threshold_db,
        },
        "gain": place.view(),
        "apply": {
            "settings": { "input_gain": { "on": true, "auto": true, "target_db": advice.target_db }, "gate": gate },
            "noise_strength": advice.noise.id(),
            "microphone_gain_db": advice.gain_to_db,
        },
    })
}

pub fn routes() -> Router<Arc<AppState>> {
    Router::new().route("/api/micfx/measure", get(get_status).post(start).delete(discard))
}

fn available(s: &AppState) -> Result<(), String> {
    micfx_test::sound(s).map(|_| ()).map_err(|e| e.replace("Test recordings", "Measuring"))
}

/// `GET /api/micfx/measure` (this PC only): the measurement's state and result.
async fn get_status(State(s): St, peer: Option<Peer>) -> ApiResult {
    from_this_pc(peer)?;
    Ok(Json(s.micfx_measure.view(available(&s))))
}

/// `DELETE /api/micfx/measure` (this PC only): stops it (the microphone's
/// effects come back) and forgets the result.
async fn discard(State(s): St, peer: Option<Peer>) -> ApiResult {
    from_this_pc(peer)?;
    {
        let mut r = s.micfx_measure.run();
        r.cancel.store(true, Ordering::Release);
        let generation = r.generation + 1;
        *r = Run { generation, ..Run::default() };
    }
    Ok(Json(s.micfx_measure.view(available(&s))))
}

/// `POST /api/micfx/measure` (this PC only, with the module installed):
/// `{"microphone": id}` starts measuring it and answers the state at once;
/// 409 while a measurement or a test recording runs.
async fn start(State(s): St, peer: Option<Peer>, ApiJson(body): ApiJson<Map<String, Value>>) -> ApiResult {
    micfx::gate(&s, peer)?;
    let mut microphone = None;
    for (key, value) in &body {
        match key.as_str() {
            "microphone" => {
                let wrong = || ApiError::bad("micfx.microphone must be a microphone's id, as the sound devices list it");
                microphone = Some(value.as_str().filter(|v| micfx::valid_id(v)).ok_or_else(wrong)?.to_string());
            }
            other => return Err(ApiError::bad(format!("unknown measuring setting {other:?}"))),
        }
    }
    let microphone = microphone.ok_or_else(|| ApiError::bad("micfx.microphone is missing: the id of the microphone to measure"))?;
    let sound = micfx_test::sound(&s).map_err(|e| ApiError::bad(e.replace("Test recordings", "Measuring")))?;
    let added = match sound {
        Sound::Demo => s.micfx_demo.as_ref().is_some_and(|d| d.host(&microphone, false, None).added),
        Sound::Windows => {
            let endpoint = micfx::endpoint_of(Kind::Microphone, &microphone)
                .ok_or_else(|| ApiError::bad("micfx.microphone must be a microphone's id as Windows lists it (a recording device)"))?;
            blocking(move || crate::micfx_host::added(&endpoint)).await?
        }
    };
    let bypass = added && lock(&s.config).micfx.get(&microphone).is_some_and(|m| m.enabled);
    if s.micfx_test.busy() {
        return Err(ApiError::busy("A test recording is being made or played; measure once it is done"));
    }
    // Read before the run is marked as begun: a failure here leaves nothing running.
    let listed = micfx::listed(&s).await?;
    let (generation, cancel) = {
        let mut r = s.micfx_measure.run();
        if r.phase.busy() {
            return Err(ApiError::busy("This microphone is being measured already"));
        }
        let generation = r.generation + 1;
        *r = Run { generation, phase: Phase::Quiet, microphone: Some(microphone.clone()), bypass, since: Some(Instant::now()), ..Run::default() };
        (generation, Arc::clone(&r.cancel))
    };
    let job = Job { state: Arc::clone(&s), generation, cancel, sound, bypass };
    let spawned = std::thread::Builder::new().name("micfx-measure".into()).spawn(move || job.measure(&microphone, listed.as_ref()));
    if let Err(e) = spawned {
        let mut r = s.micfx_measure.run();
        r.phase = Phase::Failed;
        r.error = Some(format!("The measurement didn't start: {e}"));
    }
    Ok(Json(s.micfx_measure.view(Ok(()))))
}

struct Job {
    state: Arc<AppState>,
    generation: u64,
    cancel: Arc<AtomicBool>,
    sound: Sound,
    bypass: bool,
}

/// Writes the microphone's settings for its plugin as the configuration has
/// them when dropped: the effects come back whatever happened.
struct Restore<'a> {
    state: &'a AppState,
    microphone: &'a str,
}

impl Drop for Restore<'_> {
    fn drop(&mut self) {
        micfx::resend_microphone(self.state, self.microphone, false);
    }
}

impl Job {
    fn update(&self, f: impl FnOnce(&mut Run)) {
        let mut r = self.state.micfx_measure.run();
        if r.generation == self.generation {
            f(&mut r);
        }
    }

    fn record(&self, microphone: &str, seconds: f32, voice: bool) -> Result<micfx_test::Take, String> {
        match self.sound {
            Sound::Demo => demo_take(seconds, voice, &self.cancel),
            #[cfg(windows)]
            Sound::Windows => crate::micfx_host::sound_win::record(microphone, seconds, &self.cancel),
            #[cfg(not(windows))]
            Sound::Windows => {
                let _ = microphone;
                Err("Measuring works on Windows only".to_string())
            }
        }
    }

    fn takes(&self, microphone: &str) -> Result<(micfx_test::Take, micfx_test::Take), String> {
        // The effects off on the plugin (the demo's has none to switch).
        let _restore = (self.bypass && self.sound == Sound::Windows).then(|| {
            micfx::resend_microphone(&self.state, microphone, true);
            std::thread::sleep(SETTLE);
            Restore { state: &self.state, microphone }
        });
        self.update(|r| r.since = Some(Instant::now()));
        let quiet = self.record(microphone, QUIET_SECONDS, false)?;
        self.update(|r| {
            r.phase = Phase::Voice;
            r.since = Some(Instant::now());
        });
        let voice = self.record(microphone, VOICE_SECONDS, true)?;
        Ok((quiet, voice))
    }

    fn measure(self, microphone: &str, listed: Option<&DeviceSnapshot>) {
        let done = self.takes(microphone).and_then(|(quiet, voice)| {
            if quiet.rate != voice.rate {
                return Err("The microphone's rate changed while it was measured; measure again".to_string());
            }
            measure::levels(quiet.rate, quiet.samples(), voice.samples()).map_err(|u| u.id().to_string())
        });
        let place = gain_place(&self.state, microphone, listed);
        self.update(|r| {
            r.since = None;
            r.finished = Some(Instant::now());
            match done {
                Ok(levels) => {
                    let advice = measure::advise(&levels, place.range());
                    r.result = Some(result_view(&levels, &advice, &place));
                    r.phase = Phase::Done;
                }
                Err(e) => {
                    let problem = [Unmeasured::Silent, Unmeasured::NoVoice, Unmeasured::TooShort].into_iter().find(|u| u.id() == e);
                    r.problem = Some(problem.map_or("failed", Unmeasured::id));
                    r.error = Some(problem.map_or(e, |u| u.words().to_string()));
                    r.phase = Phase::Failed;
                }
            }
        });
    }
}

/// The demo's takes: a room's hiss (about -56 dBFS), and in it a quiet voice
/// (syllables of a buzz peaking near -27 dBFS).
fn demo_take(seconds: f32, voice: bool, cancel: &AtomicBool) -> Result<micfx_test::Take, String> {
    if !micfx_test::wait(seconds, cancel) {
        return Err("The measurement was stopped".to_string());
    }
    let rate = 48_000u32;
    let mut seed = if voice { 0x9e37_79b9_7f4a_7c15u64 } else { 0x2545_f491_4f6c_dd1du64 };
    let samples = (0..(rate as f32 * seconds) as usize)
        .map(|i| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let n = ((seed >> 40) as f32 / (1u64 << 24) as f32 * 2.0 - 1.0) * 0.0026;
            let t = i as f32 / rate as f32;
            let speaking = voice && t.fract() < 0.6;
            let v: f32 = (1..6).map(|h| (std::f32::consts::TAU * 140.0 * h as f32 * t).sin() / h as f32).sum();
            n + if speaking { v * 0.025 } else { 0.0 }
        })
        .collect();
    Ok(micfx_test::Take::new(rate, samples))
}

/// What `PATCH /api/micfx` does with `microphone_gain_db`: checked as a
/// number here, set by [`set_gain`].
pub(crate) fn gain_value(v: &Value) -> Result<f64, ApiError> {
    v.as_f64().filter(|d| d.is_finite() && (-200.0..=200.0).contains(d)).ok_or_else(|| ApiError::bad("micfx.microphone_gain_db must be a number of decibels"))
}

/// The strength the advice names, as `PATCH /api/micfx` takes it.
#[cfg(test)]
fn strength(v: &Value) -> Option<candela_micfx::settings::NoiseStrength> {
    use candela_micfx::settings::NoiseStrength;
    v["apply"]["noise_strength"].as_str().and_then(NoiseStrength::from_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_demos_takes_measure_as_a_quiet_voice_in_a_room() {
        let never = AtomicBool::new(false);
        let quiet = demo_take(4.0, false, &never).unwrap();
        let voice = demo_take(6.0, true, &never).unwrap();
        let l = measure::levels(quiet.rate, quiet.samples(), voice.samples()).unwrap();
        assert!((-58.0..=-54.0).contains(&l.room_db), "{l:?}");
        assert!((-30.0..=-24.0).contains(&l.voice_peak_db), "{l:?}");
        let a = measure::advise(&l, Some(DEMO_LEVEL));
        let v = result_view(&l, &a, &GainPlace::Windows(DEMO_LEVEL));
        assert!(v["apply"]["microphone_gain_db"].as_f64().unwrap() > 10.0, "{v}");
        assert_eq!(strength(&v), Some(candela_micfx::settings::NoiseStrength::Medium));
        assert_eq!(v["gain"]["place"], "windows");
        assert_eq!(v["apply"]["settings"]["input_gain"], json!({ "on": true, "auto": true, "target_db": -20.0 }));
        assert_eq!(v["apply"]["settings"]["gate"]["on"], false);
        let stop = AtomicBool::new(true);
        assert!(demo_take(1.0, true, &stop).is_err());
    }

    #[test]
    fn where_the_gain_is_decides_whether_candela_sets_it() {
        let levels = Levels { room_db: -60.0, voice_db: -36.0, voice_peak_db: -30.0, max_peak_db: -26.0, voice_seconds: 3.0, clipped: 0 };
        for (place, sets) in [
            (GainPlace::Windows(DEMO_LEVEL), true),
            (GainPlace::Device { id: "elgato_wave:x".into(), name: "Wave XLR".into(), range: GainRange { now_db: 20.0, min_db: 0.0, max_db: 75.0 } }, true),
            (GainPlace::Dial { name: "Wave:3".into() }, false),
            (GainPlace::WaveLink { name: "Wave:3".into() }, false),
            (GainPlace::Unknown, false),
        ] {
            let a = measure::advise(&levels, place.range());
            let v = result_view(&levels, &a, &place);
            assert_eq!(v["advice"]["gain_change_db"], 18.0);
            assert_eq!(v["apply"]["microphone_gain_db"].is_number(), sets, "{place:?}");
            assert_eq!(v["gain"]["place"], place.id());
        }
        assert!(dial_model("Elgato Wave:3") && dial_model("Wave:1"));
        assert!(!dial_model("Wave:3 MK.2") && !dial_model("Wave XLR") && !dial_model("Wave Neo"));
    }

    #[test]
    fn a_gain_value_is_a_number_of_decibels() {
        assert_eq!(gain_value(&json!(12.5)).unwrap(), 12.5);
        assert!(gain_value(&json!("12")).is_err());
        assert!(gain_value(&json!(1e9)).is_err());
    }
}

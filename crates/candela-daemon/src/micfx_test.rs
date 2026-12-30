//! A test recording of a microphone's effects (`/api/micfx/test-recording`,
//! "Test recordings" in docs/develop/api/microphone-tests.md): five seconds from the microphone as every
//! app gets them, so after Candela's effects, kept in memory to play on an
//! output or in the page (a WAV file), and dropped after [`KEEP`], at the next
//! recording, or when the page discards it.
//!
//! - **Compare** records a second take straight after the first with the
//!   microphone's effects off: the service writes its settings with the effects
//!   off for the plugin (every app recording it hears the sound untouched for
//!   those seconds), then writes them back as the configuration has them, also
//!   when the take fails or is stopped; a service that stops in between writes
//!   them at its next start (`micfx::sync`). The user says the same thing twice:
//!   two takes, not the same sound twice (the plugin's dry sound would need a
//!   second stream out of Windows' audio engine, which only the stream slot
//!   offers).
//! - **Plain**: on a microphone without Candela's audio plugin, one take of the
//!   microphone as it is, without Candela's effects (the same shared stream,
//!   which then has none of them), so the user hears it before adding the
//!   plugin; no comparison.
//! - **One at a time**: a recording, or a playback, makes the others wait (409).
//! - **Where**: Windows, with Candela's effects on a microphone with Candela's
//!   audio plugin on it, plain on one without (`micfx_host::sound_win`); in demo
//!   mode a pretended one (a made-up voice with noise, less of it with the
//!   effects) that opens no sound device; nowhere else yet.
//!
//! The recordings stay in the service's memory and go only to this PC: every
//! route refuses other computers.

use crate::micfx::{self, Kind};
use crate::state::AppState;
use crate::web::{ApiError, ApiJson, ApiResult, Peer, St, from_this_pc};
use axum::extract::{Path, State};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{Map, Value, json};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// A take's length unless the request asks for another, and the limits.
pub const SECONDS: f32 = 5.0;
pub const MIN_SECONDS: f32 = 1.0;
pub const MAX_SECONDS: f32 = 10.0;
/// How long the takes are kept after the last one.
pub const KEEP: Duration = Duration::from_secs(10 * 60);
/// The pause after the effects go off (or back on) for the plugin to take the
/// settings and fade, before the next take.
const SETTLE: Duration = Duration::from_millis(if cfg!(test) { 10 } else { 400 });
/// The pause between two takes played one after the other.
const GAP: Duration = Duration::from_millis(if cfg!(test) { 10 } else { 600 });

/// Which take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TakeId {
    /// The microphone as apps get it, with its effects as set.
    Effects,
    /// The same microphone with its effects off (compare).
    EffectsOff,
    /// A microphone without Candela's audio plugin, as it is: without
    /// Candela's effects.
    Plain,
}

impl TakeId {
    pub fn id(self) -> &'static str {
        match self {
            TakeId::Effects => "effects",
            TakeId::EffectsOff => "effects_off",
            TakeId::Plain => "plain",
        }
    }

    fn name(self) -> &'static str {
        match self {
            TakeId::Effects => "With effects",
            TakeId::EffectsOff => "Effects off",
            TakeId::Plain => "Without Candela's effects",
        }
    }

    fn from_id(id: &str) -> Option<TakeId> {
        [TakeId::Effects, TakeId::EffectsOff, TakeId::Plain].into_iter().find(|t| t.id() == id)
    }
}

/// One channel of sound at `rate`.
#[derive(Clone, Debug, PartialEq)]
pub struct Take {
    pub rate: u32,
    samples: Vec<f32>,
}

impl Take {
    /// `samples` at `rate`, anything that isn't a number as silence and all
    /// within full scale.
    pub fn new(rate: u32, mut samples: Vec<f32>) -> Take {
        for s in &mut samples {
            *s = if s.is_finite() { s.clamp(-1.0, 1.0) } else { 0.0 };
        }
        Take { rate: rate.max(1), samples }
    }

    /// Its samples (played on Windows, read by the tests).
    #[cfg_attr(not(any(windows, test)), allow(dead_code))]
    pub fn samples(&self) -> &[f32] {
        &self.samples
    }

    pub fn seconds(&self) -> f32 {
        self.samples.len() as f32 / self.rate as f32
    }

    /// The loudest sample in dB below full scale (`None`: silence).
    fn peak_db(&self) -> Option<f64> {
        let peak = self.samples.iter().fold(0f32, |m, s| m.max(s.abs()));
        (peak > 0.0).then(|| (20.0 * f64::from(peak).log10() * 10.0).round() / 10.0)
    }

    /// As a WAV file: 16-bit PCM, one channel.
    pub fn wav(&self) -> Vec<u8> {
        let data = (self.samples.len() * 2) as u32;
        let mut out = Vec::with_capacity(44 + data as usize);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&self.rate.to_le_bytes());
        out.extend_from_slice(&(self.rate * 2).to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data.to_le_bytes());
        for s in &self.samples {
            out.extend_from_slice(&((s * 32767.0).round() as i16).to_le_bytes());
        }
        out
    }
}

/// Where takes are recorded and played.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sound {
    /// Windows' devices, through Candela's audio plugin (or, plain, without it).
    Windows,
    /// The demo's pretended microphone and outputs.
    Demo,
}

impl Sound {
    fn record(self, microphone: &str, seconds: f32, effects: bool, cancel: &AtomicBool) -> Result<Take, String> {
        match self {
            Sound::Demo => demo_record(seconds, effects, cancel),
            #[cfg(windows)]
            Sound::Windows => crate::micfx_host::sound_win::record(microphone, seconds, cancel),
            #[cfg(not(windows))]
            Sound::Windows => {
                let _ = microphone;
                Err("Test recordings work on Windows only".to_string())
            }
        }
    }

    fn play(self, output: Option<&str>, take: &Take, cancel: &AtomicBool) -> Result<(), String> {
        match self {
            Sound::Demo => wait(take.seconds(), cancel).then_some(()).ok_or_else(|| "The playback was stopped".to_string()),
            #[cfg(windows)]
            Sound::Windows => {
                use crate::micfx_host::sound_win::{Pcm, play};
                play(output, &Pcm { rate: take.rate, channels: 1, samples: take.samples() }, cancel)
            }
            #[cfg(not(windows))]
            Sound::Windows => {
                let _ = output;
                Err("Test recordings work on Windows only".to_string())
            }
        }
    }
}

/// Waits `seconds` (a fiftieth of them in the tests) unless `cancel` is set:
/// whether it waited them out.
pub(crate) fn wait(seconds: f32, cancel: &AtomicBool) -> bool {
    let end = Instant::now() + Duration::from_secs_f32(if cfg!(test) { seconds / 50.0 } else { seconds });
    while Instant::now() < end {
        if cancel.load(Ordering::Acquire) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    !cancel.load(Ordering::Acquire)
}

/// The demo's take: a made-up voice (syllables of a buzz) over noise, the
/// noise 20 dB lower with the effects.
fn demo_record(seconds: f32, effects: bool, cancel: &AtomicBool) -> Result<Take, String> {
    if !wait(seconds, cancel) {
        return Err("The recording was stopped".to_string());
    }
    let rate = 48_000u32;
    let noise = if effects { 0.002 } else { 0.02 };
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let samples = (0..(rate as f32 * seconds) as usize)
        .map(|i| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let n = ((seed >> 40) as f32 / (1u64 << 24) as f32 * 2.0 - 1.0) * noise;
            let t = i as f32 / rate as f32;
            let speaking = t.fract() < 0.6;
            let voice: f32 = (1..6).map(|h| (std::f32::consts::TAU * 140.0 * h as f32 * t).sin() / h as f32).sum();
            n + if speaking { voice * 0.08 } else { 0.0 }
        })
        .collect();
    Ok(Take::new(rate, samples))
}

/// What a test recording does now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Doing {
    Idle,
    Recording(TakeId),
    Playing(TakeId),
    Ready,
    Failed,
}

impl Doing {
    fn busy(self) -> bool {
        matches!(self, Doing::Recording(_) | Doing::Playing(_))
    }
}

/// The test recording: at most one, with its takes.
#[derive(Debug)]
struct Session {
    /// Counts recordings, so a late thread or timer can tell it's not theirs.
    generation: u64,
    doing: Doing,
    microphone: Option<String>,
    seconds: f32,
    compare: bool,
    /// A plain take: the microphone without Candela's effects.
    plain: bool,
    /// When the current recording or playback began.
    since: Option<Instant>,
    takes: Vec<(TakeId, Take)>,
    error: Option<String>,
    /// When the last take was made, for [`KEEP`].
    finished: Option<Instant>,
    cancel: Arc<AtomicBool>,
}

impl Default for Session {
    fn default() -> Self {
        Session {
            generation: 0,
            doing: Doing::Idle,
            microphone: None,
            seconds: SECONDS,
            compare: false,
            plain: false,
            since: None,
            takes: Vec::new(),
            error: None,
            finished: None,
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }
}

/// The service's test recording (`AppState::micfx_test`).
#[derive(Debug, Default)]
pub struct TestRecording {
    session: Mutex<Session>,
}

impl TestRecording {
    fn session(&self) -> MutexGuard<'_, Session> {
        let mut s = self.session.lock().unwrap_or_else(PoisonError::into_inner);
        // Kept too long: gone.
        if !s.doing.busy() && s.finished.is_some_and(|f| f.elapsed() >= KEEP) {
            let generation = s.generation;
            *s = Session { generation, ..Session::default() };
        }
        s
    }

    /// The service stops: a recording stops, and a comparison take's
    /// microphone gets its effects back before the service goes (its recording
    /// thread isn't waited for).
    pub fn shutdown(&self, state: &AppState) {
        let bypassed = {
            let s = self.session();
            s.cancel.store(true, Ordering::Release);
            (s.doing == Doing::Recording(TakeId::EffectsOff)).then(|| s.microphone.clone()).flatten()
        };
        if let Some(id) = bypassed
            && sound(state) == Ok(Sound::Windows)
        {
            micfx::resend_microphone(state, &id, false);
        }
    }

    /// Whether a recording is being made or played.
    pub fn busy(&self) -> bool {
        self.session().doing.busy()
    }

    /// Whether microphone `id`'s effects are off for a comparison take now: its
    /// plugin runs it untouched on purpose.
    pub fn bypassing(&self, id: &str) -> bool {
        let s = self.session();
        s.doing == Doing::Recording(TakeId::EffectsOff) && s.microphone.as_deref() == Some(id)
    }

    /// The status as the API gives it.
    fn view(&self, available: Result<(), String>) -> Value {
        let s = self.session();
        let (state, phase, playing) = match s.doing {
            Doing::Idle => ("idle", None, None),
            Doing::Recording(t) => ("recording", Some(t.id()), None),
            Doing::Playing(t) => ("playing", None, Some(t.id())),
            Doing::Ready => ("ready", None, None),
            Doing::Failed => ("failed", None, None),
        };
        let takes: Vec<Value> = s
            .takes
            .iter()
            .map(|(id, t)| {
                json!({
                    "id": id.id(),
                    "name": id.name(),
                    "seconds": (t.seconds() * 100.0).round() / 100.0,
                    "rate": t.rate,
                    "peak_db": t.peak_db(),
                    // A new address for each recording, so a page's player never
                    // keeps an earlier one.
                    "url": format!("/api/micfx/test-recording/{}.wav?recording={}", id.id(), s.generation),
                })
            })
            .collect();
        let expires = s.finished.filter(|_| !s.takes.is_empty() && !s.doing.busy()).map(|f| KEEP.saturating_sub(f.elapsed()).as_millis() as u64);
        json!({
            "available": available.is_ok(),
            "why": available.err(),
            "state": state,
            "microphone": s.microphone,
            "phase": phase,
            "playing": playing,
            "seconds": s.seconds,
            "compare": s.compare,
            "plain": s.plain,
            "elapsed_ms": s.since.filter(|_| s.doing.busy()).map(|t| t.elapsed().as_millis() as u64),
            "takes": takes,
            "error": s.error,
            "expires_in_ms": expires,
        })
    }
}

/// Where test recordings can be made here, or why not.
pub(crate) fn sound(s: &AppState) -> Result<Sound, String> {
    if s.micfx_demo.is_some() {
        return Ok(Sound::Demo);
    }
    crate::micfx_host::available().map_err(|why| format!("Test recordings need Candela's audio plugin: {why}"))?;
    Ok(Sound::Windows)
}

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/micfx/test-recording", get(get_status).post(start).delete(discard))
        .route("/api/micfx/test-recording/play", post(play))
        .route("/api/micfx/test-recording/{file}", get(get_wav))
}

/// `GET /api/micfx/test-recording` (this PC only): the test recording's state
/// and takes.
async fn get_status(State(s): St, peer: Option<Peer>) -> ApiResult {
    from_this_pc(peer)?;
    Ok(Json(s.micfx_test.view(sound(&s).map(|_| ()))))
}

/// An output a request names: an output's id as the sound devices list it, or
/// `default`; `None` for the default output.
fn output_named(value: &Value, key: &str) -> Result<Option<String>, ApiError> {
    let wrong = || ApiError::bad(format!(r#"micfx.{key} must be an output's id, as the sound devices list it, or "default""#));
    let id = value.as_str().ok_or_else(wrong)?;
    if id == "default" {
        return Ok(None);
    }
    if !micfx::valid_id(id) {
        return Err(wrong());
    }
    Ok(Some(id.to_string()))
}

/// `POST /api/micfx/test-recording` (this PC only, with the module installed):
/// `{"microphone": id}` with optionally `"seconds"` (1 to 10, 5 without),
/// `"compare": true` (a second take with the effects off), `"plain": true` (a
/// microphone without Candela's audio plugin: one take without Candela's
/// effects) and `"play_on"` (an output's id or `"default"`: the takes played
/// there once recorded). Starts the recording and answers the status at once;
/// 409 while one records or plays.
async fn start(State(s): St, peer: Option<Peer>, ApiJson(body): ApiJson<Map<String, Value>>) -> ApiResult {
    micfx::gate(&s, peer)?;
    let mut microphone = None;
    let mut seconds = SECONDS;
    let mut compare = false;
    let mut plain = false;
    let mut play_on = None;
    for (key, value) in &body {
        match key.as_str() {
            "microphone" => {
                let wrong = || ApiError::bad("micfx.microphone must be a microphone's id, as the sound devices list it");
                microphone = Some(value.as_str().filter(|v| micfx::valid_id(v)).ok_or_else(wrong)?.to_string());
            }
            "seconds" => {
                let wrong = || ApiError::bad(format!("micfx.seconds must be between {MIN_SECONDS} and {MAX_SECONDS}"));
                let v = value.as_f64().ok_or_else(wrong)? as f32;
                if !(MIN_SECONDS..=MAX_SECONDS).contains(&v) {
                    return Err(wrong());
                }
                seconds = v;
            }
            "compare" => compare = value.as_bool().ok_or_else(|| ApiError::bad("micfx.compare must be true or false"))?,
            "plain" => plain = value.as_bool().ok_or_else(|| ApiError::bad("micfx.plain must be true or false"))?,
            "play_on" if value.is_null() => play_on = None,
            "play_on" => play_on = Some(output_named(value, "play_on")?),
            other => return Err(ApiError::bad(format!("unknown test recording setting {other:?}"))),
        }
    }
    let Some(microphone) = microphone else {
        return Err(ApiError::bad("micfx.microphone is missing: the id of the microphone to record"));
    };
    if plain && compare {
        return Err(ApiError::bad("A recording without Candela's effects has nothing to compare: ask for one or the other"));
    }
    let sound = sound(&s).map_err(ApiError::bad)?;
    if sound == Sound::Windows {
        let Some(endpoint) = micfx::endpoint_of(Kind::Microphone, &microphone) else {
            return Err(ApiError::bad("micfx.microphone must be a microphone's id as Windows lists it (a recording device)"));
        };
        let added = crate::web::blocking(move || crate::micfx_host::added(&endpoint)).await?;
        if !added && !plain {
            return Err(ApiError::bad(
                "Candela's audio plugin isn't on this microphone, so a recording would have no effects: add it first, or record \
                 it without Candela's effects",
            ));
        }
        if added && plain {
            return Err(ApiError::bad("Candela's audio plugin is on this microphone, so every recording has its effects"));
        }
    }
    if compare && !crate::state::lock(&s.config).micfx.get(&microphone).is_some_and(|m| m.enabled) {
        return Err(ApiError::bad("This microphone's effects are off, so there is nothing to compare: switch them on first"));
    }
    let (generation, cancel) = {
        if s.micfx_measure.busy() {
            return Err(ApiError::busy("A microphone is being measured; try again once it is done"));
        }
        let mut session = s.micfx_test.session();
        if session.doing.busy() {
            return Err(ApiError::busy("A test recording is being made or played already; try again once it is done"));
        }
        let generation = session.generation + 1;
        *session = Session {
            generation,
            doing: Doing::Recording(if plain { TakeId::Plain } else { TakeId::Effects }),
            microphone: Some(microphone.clone()),
            seconds,
            compare,
            plain,
            since: Some(Instant::now()),
            ..Session::default()
        };
        (generation, Arc::clone(&session.cancel))
    };
    let job = Job { state: Arc::clone(&s), generation, cancel, sound, runtime: tokio::runtime::Handle::current() };
    let spawned = std::thread::Builder::new().name("micfx-test".into()).spawn(move || job.record(&microphone, seconds, compare, plain, play_on));
    if let Err(e) = spawned {
        let mut session = s.micfx_test.session();
        session.doing = Doing::Failed;
        session.error = Some(format!("The recording didn't start: {e}"));
    }
    Ok(Json(s.micfx_test.view(Ok(()))))
}

/// A recording or playback in its own thread.
struct Job {
    state: Arc<AppState>,
    generation: u64,
    cancel: Arc<AtomicBool>,
    sound: Sound,
    runtime: tokio::runtime::Handle,
}

/// Writes a microphone's settings for its plugin as the configuration has them
/// when dropped: after a comparison take, whatever happened.
struct Restore<'a> {
    state: &'a AppState,
    microphone: &'a str,
    sound: Sound,
}

impl Drop for Restore<'_> {
    fn drop(&mut self) {
        if self.sound == Sound::Windows {
            micfx::resend_microphone(self.state, self.microphone, false);
        }
    }
}

impl Job {
    /// Changes the session if it is still this job's.
    fn update(&self, f: impl FnOnce(&mut Session)) {
        let mut s = self.state.micfx_test.session();
        if s.generation == self.generation {
            f(&mut s);
        }
    }

    fn record(self, microphone: &str, seconds: f32, compare: bool, plain: bool, play_on: Option<Option<String>>) {
        let takes = if plain { self.plain(microphone, seconds) } else { self.takes(microphone, seconds, compare) };
        let done = takes.and_then(|takes| {
            self.update(|s| s.takes.clone_from(&takes));
            match &play_on {
                Some(output) => self.play_all(output.as_deref(), &takes),
                None => Ok(()),
            }
        });
        self.finish(done);
    }

    /// The one take of a microphone without Candela's audio plugin: as it is.
    fn plain(&self, microphone: &str, seconds: f32) -> Result<Vec<(TakeId, Take)>, String> {
        Ok(vec![(TakeId::Plain, self.sound.record(microphone, seconds, false, &self.cancel)?)])
    }

    /// The takes: with the effects, then (compare) with them off.
    fn takes(&self, microphone: &str, seconds: f32, compare: bool) -> Result<Vec<(TakeId, Take)>, String> {
        let mut takes = vec![(TakeId::Effects, self.sound.record(microphone, seconds, true, &self.cancel)?)];
        if compare {
            self.update(|s| {
                s.takes.clone_from(&takes);
                s.doing = Doing::Recording(TakeId::EffectsOff);
                s.since = Some(Instant::now());
            });
            let _restore = Restore { state: &self.state, microphone, sound: self.sound };
            if self.sound == Sound::Windows {
                micfx::resend_microphone(&self.state, microphone, true);
            }
            std::thread::sleep(SETTLE);
            takes.push((TakeId::EffectsOff, self.sound.record(microphone, seconds, false, &self.cancel)?));
        }
        Ok(takes)
    }

    fn play_all(&self, output: Option<&str>, takes: &[(TakeId, Take)]) -> Result<(), String> {
        for (i, (id, take)) in takes.iter().enumerate() {
            if i > 0 {
                std::thread::sleep(GAP);
            }
            self.update(|s| {
                s.doing = Doing::Playing(*id);
                s.since = Some(Instant::now());
            });
            self.sound.play(output, take, &self.cancel)?;
        }
        Ok(())
    }

    /// Ready (or failed, saying why), kept for [`KEEP`].
    fn finish(self, done: Result<(), String>) {
        self.update(|s| {
            s.doing = if done.is_ok() { Doing::Ready } else { Doing::Failed };
            s.error = done.err();
            s.since = None;
            s.finished = Some(Instant::now());
        });
        let state = Arc::clone(&self.state);
        let generation = self.generation;
        self.runtime.spawn(async move {
            tokio::time::sleep(KEEP).await;
            let mut s = state.micfx_test.session();
            if s.generation == generation && !s.doing.busy() {
                *s = Session { generation, ..Session::default() };
            }
        });
    }
}

/// `POST /api/micfx/test-recording/play` (this PC only): `{"take": "effects" |
/// "effects_off" | "plain", "output": id | "default"}` plays a take on that output;
/// answers the status at once. 409 while a recording or playback runs, 404
/// without that take.
async fn play(State(s): St, peer: Option<Peer>, ApiJson(body): ApiJson<Map<String, Value>>) -> ApiResult {
    micfx::gate(&s, peer)?;
    let mut take = None;
    let mut output = None;
    for (key, value) in &body {
        match key.as_str() {
            "take" => {
                let wrong = || ApiError::bad(r#"micfx.take must be "effects", "effects_off" or "plain""#);
                take = Some(value.as_str().and_then(TakeId::from_id).ok_or_else(wrong)?);
            }
            "output" => output = Some(output_named(value, "output")?),
            other => return Err(ApiError::bad(format!("unknown test recording setting {other:?}"))),
        }
    }
    let Some(take) = take else {
        return Err(ApiError::bad(r#"micfx.take is missing: "effects", "effects_off" or "plain""#));
    };
    let Some(output) = output else {
        return Err(ApiError::bad(r#"micfx.output is missing: an output's id, or "default""#));
    };
    let sound = sound(&s).map_err(ApiError::bad)?;
    let (generation, cancel, sound_take) = {
        if s.micfx_measure.busy() {
            return Err(ApiError::busy("A microphone is being measured; try again once it is done"));
        }
        let mut session = s.micfx_test.session();
        if session.doing.busy() {
            return Err(ApiError::busy("A test recording is being made or played already; try again once it is done"));
        }
        let Some(t) = session.takes.iter().find(|(id, _)| *id == take).map(|(_, t)| t.clone()) else {
            return Err(ApiError::not_found(format!("there is no {} take to play", take.id())));
        };
        session.doing = Doing::Playing(take);
        session.since = Some(Instant::now());
        session.error = None;
        session.cancel = Arc::new(AtomicBool::new(false));
        (session.generation, Arc::clone(&session.cancel), t)
    };
    let job = Job { state: Arc::clone(&s), generation, cancel, sound, runtime: tokio::runtime::Handle::current() };
    let spawned = std::thread::Builder::new().name("micfx-test".into()).spawn(move || {
        let played = job.sound.play(output.as_deref(), &sound_take, &job.cancel);
        job.update(|s| {
            s.doing = if played.is_ok() { Doing::Ready } else { Doing::Failed };
            s.error = played.err();
            s.since = None;
            s.finished = Some(Instant::now());
        });
    });
    if let Err(e) = spawned {
        let mut session = s.micfx_test.session();
        session.doing = Doing::Failed;
        session.error = Some(format!("The playback didn't start: {e}"));
    }
    Ok(Json(s.micfx_test.view(Ok(()))))
}

/// `DELETE /api/micfx/test-recording` (this PC only): stops what runs (a
/// comparison's settings are written back) and drops the takes.
async fn discard(State(s): St, peer: Option<Peer>) -> ApiResult {
    from_this_pc(peer)?;
    {
        let mut session = s.micfx_test.session();
        session.cancel.store(true, Ordering::Release);
        let generation = session.generation + 1;
        *session = Session { generation, ..Session::default() };
    }
    Ok(Json(s.micfx_test.view(sound(&s).map(|_| ()))))
}

/// `GET /api/micfx/test-recording/{take}.wav` (this PC only): a take as a WAV
/// file (16-bit, one channel), for the page to play; never stored by the
/// browser.
async fn get_wav(State(s): St, peer: Option<Peer>, Path(file): Path<String>) -> Result<Response, ApiError> {
    from_this_pc(peer)?;
    let take = file.strip_suffix(".wav").and_then(TakeId::from_id).ok_or_else(|| ApiError::not_found("no such take"))?;
    let wav = {
        let session = s.micfx_test.session();
        let t = session.takes.iter().find(|(id, _)| *id == take).map(|(_, t)| t.clone());
        t.ok_or_else(|| ApiError::not_found(format!("there is no {} take", take.id())))?.wav()
    };
    use axum::http::header;
    Ok(([(header::CONTENT_TYPE, "audio/wav"), (header::CACHE_CONTROL, "no-store")], wav).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_take_is_a_wav_file_of_16_bit_samples() {
        let t = Take::new(48_000, vec![0.0, 0.5, -1.0, 2.0, f32::NAN]);
        assert_eq!(t.samples(), [0.0, 0.5, -1.0, 1.0, 0.0], "within full scale, numbers only");
        let wav = t.wav();
        assert_eq!(wav.len(), 44 + 10);
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(wav[4..8].try_into().unwrap()), 36 + 10);
        assert_eq!(&wav[8..16], b"WAVEfmt ");
        assert_eq!(u16::from_le_bytes([wav[20], wav[21]]), 1, "PCM");
        assert_eq!(u16::from_le_bytes([wav[22], wav[23]]), 1, "one channel");
        assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 48_000);
        assert_eq!(u32::from_le_bytes(wav[28..32].try_into().unwrap()), 96_000);
        assert_eq!(&wav[36..40], b"data");
        let samples: Vec<i16> = wav[44..].chunks(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
        assert_eq!(samples, [0, 16384, -32767, 32767, 0]);
        assert_eq!(t.peak_db(), Some(0.0));
        assert_eq!(Take::new(8000, vec![0.0; 8000]).peak_db(), None);
        assert_eq!(Take::new(8000, vec![0.0; 4000]).seconds(), 0.5);
    }

    #[test]
    fn the_demos_take_has_less_noise_with_the_effects() {
        let never = AtomicBool::new(false);
        let quiet = |t: &Take| {
            // The pauses: from 0.6 to 1 s of each second.
            let pause: Vec<f32> = t.samples().iter().enumerate().filter(|(i, _)| (*i as f32 / 48_000.0).fract() > 0.65).map(|(_, s)| *s).collect();
            (pause.iter().map(|s| s * s).sum::<f32>() / pause.len() as f32).sqrt()
        };
        let on = demo_record(2.0, true, &never).unwrap();
        let off = demo_record(2.0, false, &never).unwrap();
        assert_eq!((on.rate, on.samples().len()), (48_000, 96_000));
        assert!(quiet(&off) > 5.0 * quiet(&on));
        let stop = AtomicBool::new(true);
        assert!(demo_record(1.0, true, &stop).is_err());
    }
}

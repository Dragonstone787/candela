//! Sound and the media session, for lighting and LCD screens.
//!
//! - The `audio.*` signals: loudness, peak, beat, bass, mid, treble and 16 spectrum
//!   bands of what the PC plays (see `candela-audio`), about 60 times a second.
//! - `media.playing` (a signal, 1 or 0) and the texts `media.title` and
//!   `media.artist` for LCD templates: the media session playing now. Its cover,
//!   decoded once per song, for dashboards (`media.art`), and small
//!   ([`MediaArt`]) for the on-screen display and the website
//!   (`GET /api/media/art`). Only the picture the media session hands out:
//!   nothing is fetched from anywhere.
//!
//! The sound comes from the sources chosen in `audio.sources` (the Audio page:
//! the default output, chosen output and input devices, one app), mixed; an audio
//! layer may have a source of its own, captured separately and published under
//! `audio.src.<tag>.*` (see [`candela_core::audio::AudioSourceRef`]).
//! `GET /api/audio/devices` lists what there is to choose, with live levels.
//!
//! Both sources run only while something uses them and `audio.enabled` is on:
//! - an audio layer, or a binding to an `audio.*` or `media.*` signal, in the
//!   active scene: the render loop calls [`AudioService::update`] every frame;
//! - an LCD screen showing one of their values: screens read values through
//!   [`TextSignals::values`], which notes it.
//!
//! When nothing has used them for [`LINGER`], they stop and their signals and texts
//! go away (bindings then use their fallbacks; audio layers go dark). Where the
//! platform has no backend (Linux), they report `unsupported` and run no thread; in
//! demo mode there, a generated song and made-up media stand in.

mod album;

use crate::state::{AppState, lock};
use crate::web::{ApiError, ApiJson, ApiResult, Peer, St, blocking, from_this_pc};
use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use axum::extract::Query;
use candela_audio::{
    AudioCapture, AudioValues, CaptureConfig, CaptureStatus, DeviceMonitor, DeviceSource,
    MediaSource, MediaStatus, MediaWatcher, NowPlaying, Sink, SoundSource, Synthetic,
};
use candela_core::audio::{
    AUDIO_PREFIX, AudioDemand, AudioSourceRef, BEAT, MEDIA_ARTIST, MEDIA_PLAYING, MEDIA_PREFIX, MEDIA_TITLE,
    source_signal,
};
use candela_core::{Engine, Rgb, SignalBus, SignalDesc};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Sources keep running this long after the last use, so editing a scene (a layer
/// switched off and on) doesn't restart them.
pub const LINGER: Duration = Duration::from_secs(2);
/// A screen that read an audio or media value this recently still uses it. Screens
/// read their values at least once a second.
const SCREEN_USE: Duration = Duration::from_secs(5);
/// At most this often the analysis goes on the signal bus (about 60 times a
/// second); a beat between two publishes is never lost.
const PUBLISH_EVERY: Duration = Duration::from_millis(15);
/// At most this many audio layers' own sources are listened to at once (besides
/// the global choice); more are left dark, and the status says so.
pub const MAX_LAYER_SOURCES: usize = 4;
/// At most this many sources make up the global choice.
pub const MAX_SOURCES: usize = 8;
/// How long `GET /api/audio/devices` waits for the first look at the devices.
const DEVICES_WAIT: Duration = Duration::from_millis(1500);

fn d_true() -> bool {
    true
}

fn d_sources() -> Vec<AudioSourceRef> {
    vec![AudioSourceRef::DefaultOutput]
}

/// The `audio` settings.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioConfig {
    /// Allow listening to what plays and reading the media session. Nothing runs
    /// until something uses their values either way.
    #[serde(default = "d_true")]
    pub enabled: bool,
    /// Show sound alike at any volume (the reference follows the recent loudness);
    /// off: full scale is the reference.
    #[serde(default = "d_true")]
    pub auto_gain: bool,
    /// Read the song playing (`media.*`).
    #[serde(default = "d_true")]
    pub now_playing: bool,
    /// What the `audio.*` signals listen to, mixed: the default output (the
    /// default), output and input devices, at most one app.
    #[serde(default = "d_sources")]
    pub sources: Vec<AudioSourceRef>,
    /// Audio layers may listen to input devices (microphones) of their own. Off by
    /// default and set from this PC only, like whether Candela listens at all: a
    /// scene can be changed from other computers.
    #[serde(default)]
    pub layer_inputs: bool,
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            auto_gain: true,
            now_playing: true,
            sources: d_sources(),
            layer_inputs: false,
        }
    }
}

/// Refuses a choice of sources the service can't listen to: none, too many, the
/// same one twice, more than one app, or a bad id.
pub fn check_sources(sources: &[AudioSourceRef]) -> Result<(), String> {
    if sources.is_empty() {
        return Err("choose at least one sound source".into());
    }
    if sources.len() > MAX_SOURCES {
        return Err(format!("at most {MAX_SOURCES} sound sources"));
    }
    let mut keys = std::collections::HashSet::new();
    for s in sources {
        s.validate()?;
        if !keys.insert(s.key()) {
            return Err(format!("{} is chosen twice", s.label()));
        }
    }
    if sources
        .iter()
        .filter(|s| matches!(s, AudioSourceRef::App { .. }))
        .count()
        > 1
    {
        return Err("only one app can be listened to".into());
    }
    Ok(())
}

/// Text values for LCD templates (the song playing), and when screens last read
/// audio or media values, which keeps those sources running.
#[derive(Default)]
pub struct TextSignals {
    texts: Mutex<BTreeMap<String, String>>,
    /// When a screen last read an `audio.*` and a `media.*` value.
    reads: Mutex<(Option<Instant>, Option<Instant>)>,
    /// The cover of the song playing, decoded, and a number that changes with it.
    art: Mutex<(u64, Option<Arc<candela_lcd::picture::Picture>>)>,
    /// The same cover made small.
    small_art: Mutex<Option<Arc<MediaArt>>>,
    /// The colours of the last cover, and when it went.
    album: Mutex<(Arc<[Rgb]>, Option<Instant>)>,
}

/// How long the colours of a cover stay once it is gone: between two songs there is
/// often none for a moment.
const ALBUM_STAYS: Duration = Duration::from_secs(4);


/// The side of the small cover, in pixels at most.
pub const ART_SIDE: u32 = 128;

/// The cover of the song playing made small, for the on-screen display and the
/// website: its middle square, at most [`ART_SIDE`] pixels a side, made once per
/// song.
pub struct MediaArt {
    /// Changes with the picture (a hash of its pixels), so the website can keep
    /// it for good under its key.
    pub key: String,
    pub picture: Arc<candela_osd::CoverPicture>,
    /// Its colours, for lighting in them (see `album`).
    colours: Arc<[Rgb]>,
    /// The PNG, made the first time it is asked for.
    png: std::sync::OnceLock<Vec<u8>>,
}

impl MediaArt {
    /// The small cover of `picture` (its first frame); `None` for an empty one.
    pub fn of(picture: &candela_lcd::picture::Picture) -> Option<Self> {
        use candela_lcd::picture::Picture;
        let (w, h) = (picture.width(), picture.height());
        let side = w.min(h);
        if side == 0 {
            return None;
        }
        // The middle square: a video's wide thumbnail loses its sides.
        let (x0, y0) = ((w - side) / 2, (h - side) / 2);
        let rgba = picture.frame_rgba(0);
        let mut square = Vec::with_capacity((side * side * 4) as usize);
        for y in y0..y0 + side {
            let start = ((y * w + x0) * 4) as usize;
            square.extend_from_slice(rgba.get(start..start + (side * 4) as usize)?);
        }
        let small = Picture::still(side, side, square)?.fit_within(ART_SIDE, ART_SIDE);
        let pixels = small.frame_rgba(0).into_owned();
        let key = format!("{:08x}{:02x}", candela_lcd::encode::crc32(&pixels), small.width() & 0xff);
        let colours = album::colours(&pixels).into();
        let picture = candela_osd::CoverPicture::new(small.width(), small.height(), pixels)?;
        Some(Self {
            key,
            colours,
            picture: Arc::new(picture),
            png: std::sync::OnceLock::new(),
        })
    }

    /// The small cover as a PNG.
    pub fn png(&self) -> &[u8] {
        self.png.get_or_init(|| {
            let p = &self.picture;
            candela_lcd::Frame::from_rgba(p.width, p.height, p.rgba.clone())
                .map(|f| candela_lcd::encode::encode_png_rgba(&f, 6))
                .unwrap_or_default()
        })
    }
}

impl TextSignals {
    /// Sets the cover of the song playing (`None`: there is none), and its small
    /// one.
    pub fn set_art(&self, art: Option<Arc<candela_lcd::picture::Picture>>) {
        *lock(&self.small_art) = art.as_deref().and_then(MediaArt::of).map(Arc::new);
        let mut a = lock(&self.art);
        a.0 += 1;
        a.1 = art;
    }

    /// The small cover of the song playing, if it has one. Reading it doesn't
    /// count as a use of the media session.
    pub fn media_art(&self) -> Option<Arc<MediaArt>> {
        lock(&self.small_art).clone()
    }

    /// The colours of the cover of the song playing, the one there is most of first;
    /// empty without one.
    pub fn album(&self, now: Instant) -> Arc<[Rgb]> {
        let art = self.media_art();
        let mut kept = lock(&self.album);
        match art {
            Some(art) => *kept = (Arc::clone(&art.colours), None),
            None if !kept.0.is_empty() && now.saturating_duration_since(*kept.1.get_or_insert(now)) >= ALBUM_STAYS => {
                *kept = Default::default();
            }
            None => {}
        }
        Arc::clone(&kept.0)
    }

    /// The cover of the song playing and its number, which changes with it. A
    /// screen that shows it also reads a `media.*` name, which keeps the media
    /// watcher running.
    pub fn art(&self) -> (u64, Option<Arc<candela_lcd::picture::Picture>>) {
        let a = lock(&self.art);
        (a.0, a.1.clone())
    }

    pub fn set(&self, name: &str, text: &str) {
        let mut texts = lock(&self.texts);
        if texts.get(name).map(String::as_str) != Some(text) {
            texts.insert(name.to_string(), text.to_string());
        }
    }

    pub fn remove_prefix(&self, prefix: &str) {
        lock(&self.texts).retain(|k, _| !k.starts_with(prefix));
    }

    pub fn snapshot(&self) -> BTreeMap<String, String> {
        lock(&self.texts).clone()
    }

    /// What a screen shows for `names`: their numbers from `bus`, and the texts
    /// among them. Notes that the screen uses audio or media values.
    pub fn values(&self, bus: &SignalBus, names: &[String]) -> ShownValues {
        let audio = names.iter().any(|n| n.starts_with(AUDIO_PREFIX));
        let media = names.iter().any(|n| n.starts_with(MEDIA_PREFIX));
        if audio || media {
            let now = Instant::now();
            let mut reads = lock(&self.reads);
            if audio {
                reads.0 = Some(now);
            }
            if media {
                reads.1 = Some(now);
            }
        }
        let numbers = names
            .iter()
            .filter_map(|n| bus.get(n).map(|v| (n.clone(), v)))
            .collect();
        let texts = if media {
            let all = lock(&self.texts);
            names
                .iter()
                .filter_map(|n| all.get(n).map(|t| (n.clone(), t.clone())))
                .collect()
        } else {
            HashMap::new()
        };
        ShownValues {
            numbers,
            texts,
            local_time: None,
        }
    }

    /// What screens used within `within`.
    pub fn demand(&self, within: Duration) -> AudioDemand {
        let recent = |t: Option<Instant>| t.is_some_and(|t| t.elapsed() < within);
        let reads = *lock(&self.reads);
        AudioDemand {
            audio: recent(reads.0),
            media: recent(reads.1),
        }
    }
}

/// Values for an LCD dashboard or hardware-monitor template: numbers from the
/// signal bus, where a field shows words texts, and where it shows the time the
/// local time.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShownValues {
    numbers: HashMap<String, f32>,
    texts: HashMap<String, String>,
    local_time: Option<candela_lcd::render::LocalTime>,
}

impl ShownValues {
    pub fn set_local_time(&mut self, t: candela_lcd::render::LocalTime) {
        self.local_time = Some(t);
    }
}

impl candela_lcd::render::Values for ShownValues {
    fn value(&self, name: &str) -> Option<f64> {
        self.numbers.get(name).map(|v| f64::from(*v))
    }

    fn text(&self, name: &str) -> Option<&str> {
        self.texts.get(name).map(String::as_str)
    }

    fn local_time(&self) -> Option<candela_lcd::render::LocalTime> {
        self.local_time
    }
}

/// A running source and since when nothing used it.
struct Running<T> {
    source: T,
    unused_since: Option<Instant>,
}

impl<T> Running<T> {
    fn new(source: T) -> Self {
        Self {
            source,
            unused_since: None,
        }
    }

    /// Records whether it is used now; true once it has gone unused for [`LINGER`].
    fn done(&mut self, used: bool, now: Instant) -> bool {
        if used {
            self.unused_since = None;
            return false;
        }
        now.saturating_duration_since(*self.unused_since.get_or_insert(now)) >= LINGER
    }
}

/// An audio layer's own source, listened to apart from the global choice.
struct LayerCapture {
    source: AudioSourceRef,
    running: Running<AudioCapture>,
}

/// Why an audio layer's own source isn't listened to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SkipReason {
    /// More than [`MAX_LAYER_SOURCES`] at once.
    TooMany,
    /// A microphone, and layers may not use microphones (`layer_inputs`).
    InputsOff,
}

/// An audio layer's own source that isn't listened to, for `GET /api/audio`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SkippedSource {
    pub source: AudioSourceRef,
    pub label: String,
    pub reason: SkipReason,
}

/// The status of an audio layer's own source, for `GET /api/audio`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LayerSourceStatus {
    pub source: AudioSourceRef,
    pub label: String,
    pub capture: CaptureStatus,
}

struct Inner {
    settings: AudioConfig,
    capture: Option<Running<AudioCapture>>,
    /// Audio layers' own sources, by key.
    layers: BTreeMap<String, LayerCapture>,
    /// Their turns, kept so a restarted source's sink supersedes the old one's.
    layer_turns: HashMap<String, Turn>,
    /// Sources wanted but not listened to.
    layers_skipped: Vec<SkippedSource>,
    media: Option<Running<MediaWatcher>>,
    /// What used the sources at the last update.
    demand: AudioDemand,
}

/// Which run of a source may publish: bumped whenever one starts, so a source
/// that is still winding down can neither put back nor take away the values of
/// the one that replaced it.
#[derive(Clone, Default)]
struct Turn(Arc<AtomicU64>);

impl Turn {
    /// A new run; the previous ones lose their turn.
    fn next(&self) -> u64 {
        self.0.fetch_add(1, Ordering::AcqRel) + 1
    }

    fn is(&self, run: u64) -> bool {
        self.0.load(Ordering::Acquire) == run
    }
}

/// Starts and stops the audio capture and the media watcher as they are used.
pub struct AudioService {
    /// Demo mode without a native backend: generated songs stand in for the
    /// sources (one per source, so layers' own sources differ).
    synthetic: bool,
    media: MediaSource,
    devices: DeviceMonitor,
    texts: Arc<TextSignals>,
    inner: Mutex<Inner>,
    capture_turn: Turn,
    media_turn: Turn,
}

impl AudioService {
    /// The native sources, or in demo mode where there are none, a generated song
    /// and made-up media.
    pub fn new(settings: &AudioConfig, demo: bool) -> Self {
        let synthetic = demo && !candela_audio::capture_supported();
        let media = if demo && !candela_audio::media_supported() {
            MediaSource::demo()
        } else {
            MediaSource::Native
        };
        Self::with_sources(settings, synthetic, media)
    }

    fn with_sources(settings: &AudioConfig, synthetic: bool, media: MediaSource) -> Self {
        Self {
            synthetic,
            media,
            devices: DeviceMonitor::new(if synthetic {
                DeviceSource::Demo
            } else {
                DeviceSource::Native
            }),
            texts: Arc::default(),
            inner: Mutex::new(Inner {
                settings: settings.clone(),
                capture: None,
                layers: BTreeMap::new(),
                layer_turns: HashMap::new(),
                layers_skipped: Vec::new(),
                media: None,
                demand: AudioDemand::default(),
            }),
            capture_turn: Turn::default(),
            media_turn: Turn::default(),
        }
    }

    /// What a capture of `sources` listens to: those, or in demo mode a song.
    fn sound(&self, sources: &[AudioSourceRef]) -> SoundSource {
        // A configuration edited by hand to choose nothing: the default output.
        let sources = if sources.is_empty() {
            &[AudioSourceRef::DefaultOutput][..]
        } else {
            sources
        };
        if !self.synthetic {
            return SoundSource::Native(sources.to_vec());
        }
        SoundSource::Synthetic(match sources {
            [one] => Synthetic::demo_for(one),
            _ => Synthetic::demo(),
        })
    }

    /// The text values and screen reads, shared with the LCD workers.
    pub fn texts(&self) -> Arc<TextSignals> {
        Arc::clone(&self.texts)
    }

    /// Applies new settings: off stops the sources at once; a new auto-gain setting
    /// restarts the capture (from the next update).
    pub fn set_settings(&self, settings: &AudioConfig) {
        let mut inner = lock(&self.inner);
        if settings.auto_gain != inner.settings.auto_gain {
            inner.capture = None;
            inner.layers.clear();
        }
        if settings.sources != inner.settings.sources {
            inner.capture = None;
        }
        if !settings.layer_inputs {
            inner.layers.retain(|_, l| !l.source.is_input());
        }
        if !settings.enabled {
            inner.capture = None;
            inner.layers.clear();
            inner.media = None;
        }
        if !settings.now_playing {
            inner.media = None;
        }
        inner.settings = settings.clone();
    }

    /// Starts or stops the sources for what uses them now: the engine's scene, and
    /// screens that read their values lately. Called by the render loop every
    /// frame; returns at once (starting spawns a thread, stopping only signals it).
    /// With the lights off ([`Engine::is_dark`]) the scene uses nothing.
    pub fn update(&self, engine: &Engine, signals: &Arc<Mutex<SignalBus>>) {
        let devices = engine.devices();
        let present = |id: &str| devices.iter().any(|d| d.id == id);
        let (mut scene, layers) = if engine.is_dark() {
            Default::default()
        } else {
            (engine.drawn_scene().audio_demand_for(present), engine.drawn_scene().audio_sources_for(present))
        };
        // A reaction on the beat: its threshold needs the sound too.
        let drawn = engine.drawn_scene();
        if !engine.is_dark() && !scene.audio && drawn.reactions.iter().any(|r| r.enabled) {
            scene.audio = drawn.reacts_to_audio(lock(signals).thresholds());
        }
        let screens = self.texts.demand(SCREEN_USE);
        let demand = AudioDemand {
            audio: scene.audio || screens.audio,
            media: scene.media || screens.media,
        };
        self.apply(demand, &layers, signals, Instant::now());
    }

    fn apply(
        &self,
        demand: AudioDemand,
        layers: &BTreeMap<String, AudioSourceRef>,
        signals: &Arc<Mutex<SignalBus>>,
        now: Instant,
    ) {
        let mut inner = lock(&self.inner);
        inner.demand = demand;
        self.apply_layers(&mut inner, layers, signals, now);
        let s = inner.settings.clone();
        let want_audio = s.enabled && demand.audio;
        let want_media = s.enabled && s.now_playing && demand.media;
        if inner
            .capture
            .as_mut()
            .is_some_and(|c| c.done(want_audio, now))
        {
            // Dropping it stops the thread, which then takes its signals away.
            inner.capture = None;
        }
        if want_audio && inner.capture.is_none() {
            let config = CaptureConfig {
                source: self.sound(&s.sources),
                auto_gain: s.auto_gain,
            };
            let sink = audio_sink(Arc::clone(signals), self.capture_turn.clone(), None);
            inner.capture = Some(Running::new(AudioCapture::start(config, sink)));
        }
        if inner
            .media
            .as_mut()
            .is_some_and(|m| m.done(want_media, now))
        {
            inner.media = None;
        }
        if want_media && inner.media.is_none() {
            let sink = media_sink(
                Arc::clone(signals),
                Arc::clone(&self.texts),
                self.media_turn.clone(),
            );
            inner.media = Some(Running::new(MediaWatcher::start(self.media.clone(), sink)));
        }
    }

    /// Starts and stops the audio layers' own sources: each runs while a layer
    /// uses it (and lingers like the others), at most [`MAX_LAYER_SOURCES`].
    fn apply_layers(
        &self,
        inner: &mut Inner,
        wanted: &BTreeMap<String, AudioSourceRef>,
        signals: &Arc<Mutex<SignalBus>>,
        now: Instant,
    ) {
        let enabled = inner.settings.enabled;
        let inputs = inner.settings.layer_inputs;
        inner.layers.retain(|key, l| {
            let used = enabled && (inputs || !l.source.is_input()) && wanted.contains_key(key);
            !l.running.done(used, now)
        });
        inner.layers_skipped.clear();
        if !enabled {
            return;
        }
        for (key, source) in wanted {
            if inner.layers.contains_key(key) {
                continue;
            }
            let skip = if source.is_input() && !inputs {
                Some(SkipReason::InputsOff)
            } else if inner.layers.len() >= MAX_LAYER_SOURCES {
                Some(SkipReason::TooMany)
            } else {
                None
            };
            if let Some(reason) = skip {
                inner.layers_skipped.push(SkippedSource {
                    source: source.clone(),
                    label: source.label(),
                    reason,
                });
                continue;
            }
            let turn = inner.layer_turns.entry(key.clone()).or_default().clone();
            let config = CaptureConfig {
                source: self.sound(std::slice::from_ref(source)),
                auto_gain: inner.settings.auto_gain,
            };
            let sink = audio_sink(Arc::clone(signals), turn, Some(source.signal_prefix()));
            inner.layers.insert(
                key.clone(),
                LayerCapture {
                    source: source.clone(),
                    running: Running::new(AudioCapture::start(config, sink)),
                },
            );
        }
    }

    /// The audio layers' own sources and their status, and those left out.
    pub fn layer_sources(&self) -> (Vec<LayerSourceStatus>, Vec<SkippedSource>) {
        let inner = lock(&self.inner);
        let running = inner
            .layers
            .values()
            .map(|l| LayerSourceStatus {
                label: l.source.label(),
                source: l.source.clone(),
                capture: l.running.source.status(),
            })
            .collect();
        (running, inner.layers_skipped.clone())
    }

    /// Whether the devices are the demo's made-up ones (demo mode where the
    /// system's can't be listed).
    pub fn demo_devices(&self) -> bool {
        self.synthetic
    }

    /// The devices and apps there are, with their levels (inputs' only with
    /// `inputs`: all but those on Bluetooth); waits a moment for the first look. Blocking.
    pub fn devices(&self, inputs: bool) -> Option<candela_audio::DeviceSnapshot> {
        self.devices_measuring(&if inputs { candela_audio::Inputs::all() } else { candela_audio::Inputs::none() })
    }

    /// The same, with the levels of the inputs `inputs` asks for.
    pub fn devices_measuring(&self, inputs: &candela_audio::Inputs) -> Option<candela_audio::DeviceSnapshot> {
        self.devices.get(inputs, DEVICES_WAIT)
    }

    /// The status for `GET /api/audio`.
    pub fn status(&self) -> (AudioConfig, AudioDemand, CaptureStatus, MediaStatus) {
        let inner = lock(&self.inner);
        let capture = inner
            .capture
            .as_ref()
            .map_or_else(CaptureStatus::idle, |c| c.source.status());
        let media = inner
            .media
            .as_ref()
            .map_or_else(MediaStatus::idle, |m| m.source.status());
        (inner.settings.clone(), inner.demand, capture, media)
    }

    /// Stops both sources and waits for the capture thread (shutting down).
    pub fn shutdown(&self) {
        let (capture, layers, media) = {
            let mut inner = lock(&self.inner);
            (
                inner.capture.take(),
                std::mem::take(&mut inner.layers),
                inner.media.take(),
            )
        };
        if let Some(c) = capture {
            c.source.stop();
        }
        for l in layers.into_values() {
            l.running.source.stop();
        }
        // Not waited for: reading the session may wait on another app.
        drop(media);
    }
}

/// Puts the analysis on the signal bus, at most every [`PUBLISH_EVERY`]; takes
/// its signals away when the values go. Only while it has the turn. With a
/// `prefix` (an audio layer's own source), the signals are named under it.
fn audio_sink(signals: Arc<Mutex<SignalBus>>, turn: Turn, prefix: Option<String>) -> Sink {
    let run = turn.next();
    let mut last: Option<Instant> = None;
    let mut beat = 0.0f32;
    // The names published, in the order of `AudioValues::signals`.
    let names: Vec<String> = AudioValues::default()
        .signals()
        .map(|(n, _)| source_signal(prefix.as_deref(), n))
        .collect();
    Box::new(move |values: Option<&AudioValues>| match values {
        _ if !turn.is(run) => {}
        Some(v) => {
            // The strongest beat since the last publish, so none is missed.
            beat = beat.max(v.beat);
            if last.is_some_and(|t| t.elapsed() < PUBLISH_EVERY) {
                return;
            }
            last = Some(Instant::now());
            let mut bus = lock(&signals);
            for ((name, x), out) in v.signals().zip(&names) {
                bus.set(out.as_str(), if name == BEAT { beat } else { x });
            }
            beat = 0.0;
        }
        None => {
            let mut bus = lock(&signals);
            match &prefix {
                Some(p) => bus.remove_prefix(p),
                // Only the global names: layers' own sources live under `audio.src.`.
                None => {
                    for n in &names {
                        bus.remove_prefix(n);
                    }
                }
            }
            last = None;
            beat = 0.0;
        }
    })
}

/// Puts what plays on the signal bus (`media.playing`) and into the texts, and
/// its cover where dashboards find it; takes them away when the watcher stops.
/// Only while it has the turn.
fn media_sink(
    signals: Arc<Mutex<SignalBus>>,
    texts: Arc<TextSignals>,
    turn: Turn,
) -> candela_audio::MediaSink {
    let run = turn.next();
    let mut cover: Option<Arc<candela_audio::CoverArt>> = None;
    Box::new(move |now: Option<&NowPlaying>| match now {
        _ if !turn.is(run) => {}
        Some(n) => {
            lock(&signals).set(MEDIA_PLAYING, if n.playing { 1.0 } else { 0.0 });
            texts.set(MEDIA_TITLE, &n.title);
            texts.set(MEDIA_ARTIST, &n.artist);
            // Decoded once per cover, not every time the same song is handed out.
            if cover != n.art {
                cover = n.art.clone();
                texts.set_art(cover.as_deref().and_then(cover_picture));
            }
        }
        None => {
            lock(&signals).remove_prefix(MEDIA_PREFIX);
            texts.remove_prefix(MEDIA_PREFIX);
            if cover.take().is_some() {
                texts.set_art(None);
            }
        }
    })
}

/// A cover as dashboards draw it; `None` when it can't be read (logged).
fn cover_picture(art: &candela_audio::CoverArt) -> Option<Arc<candela_lcd::picture::Picture>> {
    use candela_lcd::picture::{Limits, Picture, decode};
    let picture = match art {
        candela_audio::CoverArt::Encoded(bytes) => {
            // Covers are small: no need to keep more than a big screen shows.
            let limits = Limits {
                max_bytes: candela_audio::MAX_ART,
                still_side: 1024,
                ..Limits::default()
            };
            decode(bytes, &limits).map_err(|e| tracing::debug!("cover: {e}")).ok()
        }
        candela_audio::CoverArt::Rgba { width, height, rgba } => Picture::still(*width, *height, rgba.clone()),
    };
    picture.map(Arc::new)
}

/// The audio and media signals, for the binding pickers (`GET /api/signals`).
pub fn signal_catalog() -> Vec<SignalDesc> {
    use candela_core::audio::{BANDS, BASS, LEVEL, MID, PEAK, TREBLE};
    let desc = |name: &str, description: String| SignalDesc {
        name: name.to_string(),
        description,
        unit: String::new(),
        range: [0.0, 1.0],
    };
    let mut out = vec![
        desc(LEVEL, "Sound: loudness of what the PC plays".into()),
        desc(PEAK, "Sound: peak level".into()),
        desc(BEAT, "Sound: 1 on a beat, then fading".into()),
        desc(
            BASS,
            format!("Sound: bass (below {} Hz)", candela_audio::BASS_MID_HZ),
        ),
        desc(
            MID,
            format!(
                "Sound: mid ({} Hz to {} kHz)",
                candela_audio::BASS_MID_HZ,
                candela_audio::MID_TREBLE_HZ / 1000.0
            ),
        ),
        desc(
            TREBLE,
            format!(
                "Sound: treble (above {} kHz)",
                candela_audio::MID_TREBLE_HZ / 1000.0
            ),
        ),
    ];
    for (i, name) in BANDS.iter().enumerate() {
        let (lo, hi) = candela_audio::band_range(i);
        out.push(desc(
            name,
            format!("Sound: band {} of 16 ({} to {})", i + 1, hz(lo), hz(hi)),
        ));
    }
    out.push(desc(
        MEDIA_PLAYING,
        "Media: 1 while the song or video plays, 0 when paused".into(),
    ));
    out
}

/// "44 Hz", "2.2 kHz".
fn hz(f: f32) -> String {
    if f >= 1000.0 {
        format!("{:.1} kHz", f / 1000.0)
    } else {
        format!("{f:.0} Hz")
    }
}

/// The text values, for LCD templates' `{...}` fields.
fn text_catalog() -> Value {
    json!([
        { "name": MEDIA_TITLE, "description": "Media: title of the song or video playing" },
        { "name": MEDIA_ARTIST, "description": "Media: its artist" },
    ])
}

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/audio", get(get_audio).patch(patch_audio))
        .route("/api/audio/devices", get(get_devices))
        .route("/api/media/art", get(get_media_art))
}

#[derive(Deserialize)]
struct ArtQuery {
    /// The key `GET /api/audio` gave (`media.art`).
    #[serde(default)]
    v: Option<String>,
}

/// `GET /api/media/art[?v=<key>]`: the cover of the song playing, small, as a
/// PNG; kept for good when asked by its key (`media.art` of `GET /api/audio`),
/// otherwise not kept. 404 while nothing playing has one.
async fn get_media_art(
    State(s): St,
    peer: Option<Peer>,
    Query(q): Query<ArtQuery>,
) -> Result<axum::response::Response, ApiError> {
    use axum::http::header;
    // What plays here stays here.
    from_this_pc(peer)?;
    use axum::response::IntoResponse;
    let Some(art) = s.audio.texts.media_art() else {
        return Err(ApiError::not_found("nothing playing has a cover"));
    };
    let keep = q.v.as_deref() == Some(art.key.as_str());
    let st = Arc::clone(&art);
    let png = blocking(move || st.png().to_vec()).await?;
    Ok((
        [
            (header::CONTENT_TYPE, "image/png".to_string()),
            (
                header::CACHE_CONTROL,
                if keep { "private, max-age=31536000, immutable" } else { "no-store" }.to_string(),
            ),
            (header::ETAG, format!("\"{}\"", art.key)),
        ],
        png,
    )
        .into_response())
}

/// `GET /api/audio/devices` options.
#[derive(Deserialize)]
struct DevicesQuery {
    /// Measure the input devices too, all but those on Bluetooth (opens them while
    /// asked; this PC only).
    #[serde(default)]
    inputs: bool,
    /// Measure this input, Bluetooth or not (this PC only).
    #[serde(default)]
    input: Option<String>,
}

/// `GET /api/audio/devices`: the output and input devices and the apps playing,
/// with their levels; asking keeps the levels coming for a few seconds. Other
/// computers get the devices only: which apps run, and how loud anything is
/// here, are for this PC.
async fn get_devices(
    State(s): St,
    peer: Option<Peer>,
    Query(q): Query<DevicesQuery>,
) -> ApiResult {
    let here = from_this_pc(peer).is_ok();
    // Opening the microphones is for the person at this PC only.
    let mut measured = candela_audio::Inputs::none();
    if here {
        measured.all = q.inputs;
        measured.ids.extend(q.input.filter(|id| !id.is_empty()));
    }
    let inputs = measured.any();
    let st = Arc::clone(&s);
    let snap = blocking(move || st.audio.devices_measuring(&measured)).await?;
    let Some(snap) = snap else {
        return Err(ApiError::busy("the sound devices are still being listed; ask again"));
    };
    // Each device with the Candela device it belongs to (a headset's battery and
    // settings), see audio_link.rs.
    let owners = crate::audio_link::owners(&s.devices.snapshot());
    let view = |list: &[candela_audio::AudioDevice]| {
        list.iter().map(|d| crate::audio_link::device_view(d, &owners)).collect::<Vec<_>>()
    };
    Ok(Json(json!({
        "supported": snap.error.is_none(),
        "error": snap.error,
        "outputs": view(&snap.list.outputs),
        "inputs": view(&snap.list.inputs),
        "apps": if here { json!(snap.list.apps) } else { json!([]) },
        "app_capture": snap.list.app_capture,
        "levels": if here { json!(snap.levels) } else { json!({}) },
        "this_pc": here,
        "inputs_measured": inputs,
        "meter_range_db": candela_audio::METER_RANGE_DB,
    })))
}

/// `GET /api/audio`: the settings, what uses the sources and their status.
/// Other computers aren't told the song or video playing (`media`, `texts`).
async fn get_audio(State(s): St, peer: Option<Peer>) -> Json<Value> {
    let here = from_this_pc(peer).is_ok();
    let (settings, demand, capture, media) = s.audio.status();
    let (layers, skipped) = s.audio.layer_sources();
    // The small cover's key: `GET /api/media/art?v=<key>` keeps for good.
    let mut media = if here { json!(media) } else { Value::Null };
    if here {
        media["art"] = json!(s.audio.texts.media_art().map(|a| a.key.clone()));
    }
    Json(json!({
        "layer_sources": layers,
        "layer_sources_skipped": skipped,
        "settings": settings,
        "supported": {
            "capture": candela_audio::capture_supported(),
            "media": candela_audio::media_supported(),
        },
        "in_use": { "audio": demand.audio, "media": demand.media },
        "capture": capture,
        "media": media,
        "texts": if here { json!(s.audio.texts.snapshot()) } else { json!({}) },
        "text_catalog": text_catalog(),
    }))
}

/// `PATCH /api/audio` with some of the settings (`enabled`, `auto_gain`,
/// `now_playing`, `sources`). From this PC only: it decides whether Candela listens.
async fn patch_audio(
    State(s): St,
    peer: Option<Peer>,
    ApiJson(body): ApiJson<Map<String, Value>>,
) -> ApiResult {
    from_this_pc(peer)?;
    let current = lock(&s.config).audio.clone();
    let next = patched(&current, &body)?;
    if next != current {
        lock(&s.config).audio = next.clone();
        s.audio.set_settings(&next);
        let st = Arc::clone(&s);
        blocking(move || st.save_config()).await?;
    }
    Ok(Json(json!({ "ok": true, "settings": next })))
}

/// `current` with the fields of `patch`, each a boolean.
fn patched(current: &AudioConfig, patch: &Map<String, Value>) -> Result<AudioConfig, ApiError> {
    let mut next = current.clone();
    for (key, value) in patch {
        if key == "sources" {
            let sources: Vec<AudioSourceRef> = serde_json::from_value(value.clone())
                .map_err(|e| ApiError::bad(format!("audio.sources: {e}")))?;
            check_sources(&sources).map_err(ApiError::bad)?;
            next.sources = sources;
            continue;
        }
        let field = match key.as_str() {
            "enabled" => &mut next.enabled,
            "auto_gain" => &mut next.auto_gain,
            "now_playing" => &mut next.now_playing,
            "layer_inputs" => &mut next.layer_inputs,
            other => return Err(ApiError::bad(format!("unknown audio setting {other:?}"))),
        };
        *field = value
            .as_bool()
            .ok_or_else(|| ApiError::bad(format!("audio.{key} must be true or false")))?;
    }
    Ok(next)
}

#[cfg(test)]
mod tests {
    use super::*;
    use candela_core::audio::{AudioSpec, LEVEL};
    use candela_core::effects::EffectSpec;
    use candela_core::{LayerSpec, SceneSpec};
    use candela_lcd::render::Values;

    fn bus() -> Arc<Mutex<SignalBus>> {
        Arc::new(Mutex::new(SignalBus::new()))
    }

    fn wait_until(what: &str, mut ok: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while !ok() {
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn settings_json_and_patches() {
        let s: AudioConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(s, AudioConfig::default());
        assert_eq!(
            serde_json::to_value(&s).unwrap(),
            json!({ "enabled": true, "auto_gain": true, "now_playing": true,
                    "sources": [ { "kind": "default_output" } ], "layer_inputs": false })
        );
        let body = |v: Value| v.as_object().unwrap().clone();
        let off = patched(&s, &body(json!({ "enabled": false }))).unwrap();
        assert!(!off.enabled && off.auto_gain);
        assert!(patched(&s, &body(json!({ "enabled": 1 }))).is_err());
        assert!(patched(&s, &body(json!({ "volume": true }))).is_err());
    }

    /// The generated song and made-up media, on every platform.
    fn demo_service() -> AudioService {
        AudioService::with_sources(&AudioConfig::default(), true, MediaSource::demo())
    }

    #[test]
    fn the_demo_devices_come_in_demo_mode_only() {
        let demo = demo_service();
        assert!(demo.demo_devices());
        let snap = demo.devices(true).expect("a first look");
        let ids: Vec<&str> = snap.list.outputs.iter().chain(&snap.list.inputs).map(|d| d.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "demo-out-speakers",
                "demo-out-headset",
                "demo-out-monitor",
                "demo-out-cable",
                "demo-in-mic",
                "demo-in-headset",
                "demo-in-line",
                "demo-in-cable",
            ]
        );
        // Outside demo mode the system's devices are listed (none where they can't
        // be), never the demo's.
        let native = AudioService::new(&AudioConfig::default(), false);
        assert!(!native.demo_devices());
        if let Some(snap) = native.devices(false) {
            assert!(!snap.list.outputs.iter().chain(&snap.list.inputs).any(|d| d.id.starts_with("demo-")));
        }
    }

    #[test]
    fn sources_run_only_while_used_and_enabled() {
        let service = demo_service();
        let signals = bus();
        let t0 = Instant::now();
        let none = AudioDemand::default();
        let both = AudioDemand {
            audio: true,
            media: true,
        };
        service.apply(none, &BTreeMap::new(), &signals, t0);
        let (_, _, capture, media) = service.status();
        assert!(
            !capture.active && !media.active,
            "nothing runs while unused"
        );
        service.apply(both, &BTreeMap::new(), &signals, t0);
        let (_, demand, capture, media) = service.status();
        assert_eq!(demand, both);
        assert!(capture.active && media.active, "{capture:?} {media:?}");
        wait_until("sound values", || lock(&signals).get(LEVEL).is_some());
        wait_until("the song playing", || {
            lock(&signals).get(MEDIA_PLAYING).is_some()
        });
        assert!(service.texts().snapshot().contains_key(MEDIA_TITLE));
        // No longer used: kept for a moment, then stopped, and the values go.
        service.apply(none, &BTreeMap::new(), &signals, t0 + Duration::from_secs(1));
        assert!(service.status().2.active, "lingers");
        service.apply(none, &BTreeMap::new(), &signals, t0 + Duration::from_secs(4));
        let (_, _, capture, media) = service.status();
        assert!(!capture.active && !media.active);
        wait_until("the values to go", || {
            let bus = lock(&signals);
            bus.get(LEVEL).is_none() && bus.get(MEDIA_PLAYING).is_none()
        });
        assert!(service.texts().snapshot().is_empty());
        // Turned off: nothing starts even though something wants it.
        service.set_settings(&AudioConfig {
            enabled: false,
            ..AudioConfig::default()
        });
        service.apply(both, &BTreeMap::new(), &signals, t0 + Duration::from_secs(5));
        let (_, _, capture, media) = service.status();
        assert!(!capture.active && !media.active);
        // Back on, without the song playing: only sound.
        service.set_settings(&AudioConfig {
            now_playing: false,
            ..AudioConfig::default()
        });
        service.apply(both, &BTreeMap::new(), &signals, t0 + Duration::from_secs(6));
        let (_, _, capture, media) = service.status();
        assert!(capture.active && !media.active);
        service.shutdown();
        assert!(!service.status().2.active);
    }

    #[cfg(not(windows))]
    #[test]
    fn without_demo_mode_linux_reports_unsupported_and_publishes_nothing() {
        let service = AudioService::new(&AudioConfig::default(), false);
        let signals = bus();
        service.apply(
            AudioDemand {
                audio: true,
                media: true,
            },
            &BTreeMap::new(),
            &signals,
            Instant::now(),
        );
        let (_, _, capture, media) = service.status();
        assert_eq!(
            serde_json::to_value(&capture).unwrap()["state"],
            "unsupported"
        );
        assert_eq!(
            serde_json::to_value(&media).unwrap()["state"],
            "unsupported"
        );
        assert!(!capture.active && !media.active, "no threads");
        std::thread::sleep(Duration::from_millis(50));
        assert!(lock(&signals).is_empty());
    }

    #[test]
    fn the_render_loop_reads_demand_from_the_scene() {
        let service = demo_service();
        let signals = bus();
        let mut engine = Engine::new();
        service.update(&engine, &signals);
        assert_eq!(service.status().1, AudioDemand::default());
        let mut scene = SceneSpec::default();
        scene.layers.push(LayerSpec::new(
            "sound",
            EffectSpec::Audio(AudioSpec::default()),
        ));
        engine.set_scene(scene).unwrap();
        service.update(&engine, &signals);
        let (_, demand, capture, _) = service.status();
        assert!(demand.audio && !demand.media && capture.active);
        service.shutdown();
    }

    #[test]
    fn a_reaction_on_the_beat_starts_the_sound_without_an_audio_layer() {
        let service = demo_service();
        let signals = bus();
        lock(&signals).set_thresholds(vec![
            serde_json::from_value(json!({"signal": "audio.beat", "above": 0.5, "hysteresis": 0.3, "event": "on_beat"}))
                .unwrap(),
        ]);
        let mut engine = Engine::new();
        let mut scene = SceneSpec::default();
        scene.reactions.push(
            serde_json::from_value(json!({"event": "on_beat", "effect": {"type": "ripple", "color": "#ffffff"}})).unwrap(),
        );
        engine.set_scene(scene.clone()).unwrap();
        service.update(&engine, &signals);
        let (_, demand, capture, _) = service.status();
        assert!(demand.audio && capture.active, "the beat is listened for");
        // A reaction to something else leaves the sound off.
        scene.reactions[0].event = "gpu_hot".into();
        engine.set_scene(scene).unwrap();
        service.update(&engine, &signals);
        assert!(!service.status().1.audio);
        service.shutdown();
    }

    #[test]
    fn screens_reading_values_count_as_use_and_get_texts() {
        let texts = TextSignals::default();
        let mut bus = SignalBus::new();
        bus.set("cpu.temp", 50.0);
        bus.set(MEDIA_PLAYING, 1.0);
        texts.set(MEDIA_TITLE, "Song");
        let plain = texts.values(&bus, &["cpu.temp".into()]);
        assert_eq!(plain.value("cpu.temp"), Some(50.0));
        assert_eq!(
            texts.demand(SCREEN_USE),
            AudioDemand::default(),
            "other values aren't a use"
        );
        let names: Vec<String> = vec![
            MEDIA_TITLE.into(),
            MEDIA_PLAYING.into(),
            "audio.band.3".into(),
        ];
        let shown = texts.values(&bus, &names);
        assert_eq!(shown.text(MEDIA_TITLE), Some("Song"));
        assert_eq!(shown.value(MEDIA_PLAYING), Some(1.0));
        assert_eq!(shown.value("audio.band.3"), None);
        assert_eq!(
            texts.demand(SCREEN_USE),
            AudioDemand {
                audio: true,
                media: true
            }
        );
        assert_eq!(
            texts.demand(Duration::ZERO),
            AudioDemand::default(),
            "a read long ago"
        );
        assert_eq!(
            candela_lcd::render::format_template("{media.title} ({media.playing})", &shown),
            "Song (1)"
        );
        // Values compare, so a dashboard redraws when the song changes.
        texts.set(MEDIA_TITLE, "Next");
        assert_ne!(texts.values(&bus, &names), shown);
    }

    #[test]
    fn a_source_winding_down_leaves_its_successors_values_alone() {
        let signals = bus();
        let turn = Turn::default();
        let mut old = audio_sink(Arc::clone(&signals), turn.clone(), None);
        let mut new = audio_sink(Arc::clone(&signals), turn.clone(), None);
        let v = AudioValues {
            level: 0.5,
            ..AudioValues::default()
        };
        new(Some(&v));
        old(None);
        old(Some(&AudioValues::default()));
        assert_eq!(lock(&signals).get(LEVEL), Some(0.5));
        let texts = Arc::new(TextSignals::default());
        let turn = Turn::default();
        let mut old = media_sink(Arc::clone(&signals), Arc::clone(&texts), turn.clone());
        let mut new = media_sink(Arc::clone(&signals), Arc::clone(&texts), turn);
        let song = NowPlaying {
            title: "Now".into(),
            playing: true,
            ..NowPlaying::default()
        };
        new(Some(&song));
        old(None);
        assert_eq!(lock(&signals).get(MEDIA_PLAYING), Some(1.0));
        assert_eq!(texts.snapshot()[MEDIA_TITLE], "Now");
        new(None);
        assert!(texts.snapshot().is_empty() && lock(&signals).get(MEDIA_PLAYING).is_none());
    }

    #[test]
    fn the_cover_is_decoded_once_per_song() {
        let (signals, texts) = (bus(), Arc::new(TextSignals::default()));
        let mut sink = media_sink(Arc::clone(&signals), Arc::clone(&texts), Turn::default());
        let at = Instant::now();
        assert!(texts.album(at).is_empty());
        let cover = |v: u8| {
            Some(Arc::new(candela_audio::CoverArt::Rgba {
                width: 2,
                height: 2,
                rgba: [v, v, v, 255].repeat(4),
            }))
        };
        let mut song = NowPlaying {
            title: "Now".into(),
            art: cover(10),
            ..NowPlaying::default()
        };
        let (start, _) = texts.art();
        sink(Some(&song));
        let (seq, art) = texts.art();
        assert!(seq > start && art.is_some_and(|p| p.width() == 2 && p.frame_rgba(0)[0] == 10));
        // Handed out again (the same song, or another copy of the same cover).
        sink(Some(&song));
        song.art = cover(10);
        sink(Some(&song));
        assert_eq!(texts.art().0, seq);
        // A new cover, then none: an unreadable one counts as none too.
        song.art = cover(99);
        sink(Some(&song));
        assert_eq!(texts.art().1.unwrap().frame_rgba(0)[0], 99);
        assert_eq!(*texts.album(at), [Rgb::WHITE], "a grey cover lights in white");
        song.art = Some(Arc::new(candela_audio::CoverArt::Encoded(b"not a picture".to_vec())));
        sink(Some(&song));
        assert!(texts.art().1.is_none());
        // The colours stay a moment longer: the next song's cover often comes late.
        assert_eq!(texts.album(at).len(), 1);
        assert_eq!(texts.album(at + ALBUM_STAYS / 2).len(), 1);
        assert!(texts.album(at + ALBUM_STAYS).is_empty());
        song.art = cover(1);
        sink(Some(&song));
        sink(None);
        assert!(texts.art().1.is_none());
    }

    #[test]
    fn beats_between_publishes_are_kept() {
        let signals = bus();
        let mut sink = audio_sink(Arc::clone(&signals), Turn::default(), None);
        let quiet = AudioValues::default();
        let beat = AudioValues { beat: 1.0, ..quiet };
        sink(Some(&quiet));
        // Within one publish interval: the beat isn't published yet, then is.
        sink(Some(&beat));
        sink(Some(&AudioValues { beat: 0.9, ..quiet }));
        std::thread::sleep(PUBLISH_EVERY);
        sink(Some(&AudioValues { beat: 0.5, ..quiet }));
        assert_eq!(lock(&signals).get(BEAT), Some(1.0));
        assert_eq!(lock(&signals).len(), 22);
        sink(None);
        assert!(lock(&signals).is_empty());
    }

    /// The service in demo mode, its configuration in a folder of its own, and a
    /// way to call its website from this PC or another one.
    struct App {
        state: Arc<AppState>,
        dir: std::path::PathBuf,
    }

    impl App {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("candela-audio-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            let overrides = crate::config::Overrides {
                demo: true,
                no_hid: true,
                ..Default::default()
            };
            let mut cfg = crate::config::Config::default();
            cfg.ensure_profiles();
            let state = AppState::new(cfg, dir.join("config.json"), overrides);
            Self { state, dir }
        }

        async fn call(
            &self,
            method: &str,
            uri: &str,
            body: Option<Value>,
            from: [u8; 4],
        ) -> (axum::http::StatusCode, Value) {
            use tower::ServiceExt;
            let mut req = axum::http::Request::builder()
                .method(method)
                .uri(uri)
                .header("host", "127.0.0.1:7733")
                .header("content-type", "application/json")
                .body(axum::body::Body::from(
                    body.map(|b| b.to_string()).unwrap_or_default(),
                ))
                .unwrap();
            req.extensions_mut()
                .insert(axum::extract::ConnectInfo(std::net::SocketAddr::from((
                    from, 50_000,
                ))));
            crate::web::pairing::pair_for_test(&self.state, &mut req);
            let resp = crate::web::router(Arc::clone(&self.state))
                .oneshot(req)
                .await
                .unwrap();
            let status = resp.status();
            let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20)
                .await
                .unwrap();
            (
                status,
                serde_json::from_slice(&bytes).unwrap_or(Value::Null),
            )
        }

        /// One render frame's worth of [`AudioService::update`].
        #[cfg(not(windows))]
        fn frame(&self) {
            let engine = lock(&self.state.engine);
            self.state.audio.update(&engine, &self.state.signals);
        }
    }

    impl Drop for App {
        fn drop(&mut self) {
            self.state.audio.shutdown();
            self.state.lcds.stop_all(Duration::from_secs(2));
            self.state.devices.stop_all();
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    const HERE: [u8; 4] = [127, 0, 0, 1];

    #[tokio::test]
    async fn the_audio_page_shows_and_changes_the_settings() {
        let app = App::new("settings");
        let (status, v) = app.call("GET", "/api/audio", None, HERE).await;
        assert_eq!(status, 200, "{v}");
        assert_eq!(
            v["settings"],
            json!({ "enabled": true, "auto_gain": true, "now_playing": true,
                    "sources": [ { "kind": "default_output" } ], "layer_inputs": false })
        );
        assert_eq!(v["in_use"], json!({ "audio": false, "media": false }));
        assert_eq!(v["capture"]["state"], "idle");
        assert_eq!(v["media"]["state"], "idle");
        assert_eq!(
            v["supported"]["capture"],
            candela_audio::capture_supported()
        );
        assert_eq!(v["text_catalog"][0]["name"], MEDIA_TITLE);
        // Changed from this PC: saved.
        let (status, v) = app
            .call(
                "PATCH",
                "/api/audio",
                Some(json!({ "auto_gain": false })),
                HERE,
            )
            .await;
        assert_eq!(status, 200, "{v}");
        assert_eq!(v["settings"]["auto_gain"], false);
        assert!(!lock(&app.state.config).audio.auto_gain);
        let saved = crate::config::Config::load(&app.state.config_path).unwrap();
        assert!(!saved.audio.auto_gain && saved.audio.enabled);
        // Mistakes, and other computers, are refused.
        for (body, from, want) in [
            (json!({ "enabled": "no" }), HERE, 400),
            (json!({ "volume": 3 }), HERE, 400),
            (json!({ "enabled": false }), [192, 168, 1, 50], 403),
        ] {
            let (status, v) = app.call("PATCH", "/api/audio", Some(body), from).await;
            assert_eq!(status, want, "{v}");
        }
        assert!(lock(&app.state.config).audio.enabled);
    }

    // Not on Windows: demo mode there listens to the real output device and media
    // controls, which test machines (CI's runners) don't have.
    #[cfg(not(windows))]
    #[tokio::test]
    async fn an_audio_layer_starts_the_sound_and_its_signals_reach_the_api() {
        let app = App::new("layer");
        let (status, v) = app.call("GET", "/api/signals", None, HERE).await;
        assert_eq!(status, 200);
        let catalog = v["catalog"].as_array().unwrap();
        assert!(catalog.iter().any(|d| d["name"] == "audio.band.15"), "{v}");
        assert!(catalog.iter().any(|d| d["name"] == MEDIA_PLAYING));
        app.frame();
        assert_eq!(
            app.state.audio.status().1,
            AudioDemand::default(),
            "nothing uses sound yet"
        );
        let scene = json!({ "layers": [ { "name": "Sound", "effect": { "type": "audio", "mode": "spectrum" } } ] });
        let (status, v) = app.call("PUT", "/api/scene", Some(scene), HERE).await;
        assert_eq!(status, 200, "{v}");
        app.frame();
        let (_, v) = app.call("GET", "/api/audio", None, HERE).await;
        assert_eq!(v["in_use"]["audio"], true);
        assert_eq!(v["capture"]["active"], true, "{v}");
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let (_, v) = app.call("GET", "/api/signals", None, HERE).await;
            if v["signals"]["audio.level"].is_number() {
                assert!(v["signals"]["audio.band.0"].is_number());
                break;
            }
            assert!(Instant::now() < deadline, "no sound signals: {v}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        // Turned off on the audio page: capture stops at once and the values go.
        let (status, _) = app
            .call(
                "PATCH",
                "/api/audio",
                Some(json!({ "enabled": false })),
                HERE,
            )
            .await;
        assert_eq!(status, 200);
        app.frame();
        let (_, v) = app.call("GET", "/api/audio", None, HERE).await;
        assert_eq!(v["capture"]["state"], "idle", "{v}");
        let deadline = Instant::now() + Duration::from_secs(30);
        while lock(&app.state.signals).get(LEVEL).is_some() {
            assert!(Instant::now() < deadline, "the values stay");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// The whole way for LCD text: a screen's template reads `media.*`, which starts
    /// the media watcher (made-up songs in demo mode), whose texts fill the template.
    // Not on Windows: demo mode there listens to the real output device and media
    // controls, which test machines (CI's runners) don't have.
    #[cfg(not(windows))]
    #[tokio::test]
    async fn a_screen_showing_the_song_starts_the_media_watcher() {
        let app = App::new("lcd-song");
        app.state.rescan();
        let panel = "/api/lcds/virtual_lcd%3Amotherboard";
        let slots =
            json!([ { "label": "{media.artist}", "value": "{media.title} {media.playing}" } ]);
        let (status, v) = app
            .call(
                "PATCH",
                panel,
                Some(json!({ "hw_monitor": { "slots": slots } })),
                HERE,
            )
            .await;
        assert_eq!(status, 200, "{v}");
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            // The render loop's part.
            app.frame();
            let (_, v) = app.call("GET", panel, None, HERE).await;
            let slot = &v["status"]["slots"][0];
            if slot["value"] == "Candlelight 1" {
                assert_eq!(slot["label"], "The Demo Devices");
                break;
            }
            assert!(Instant::now() < deadline, "the song never showed: {v}");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let (_, v) = app.call("GET", "/api/audio", None, HERE).await;
        assert_eq!(v["in_use"], json!({ "audio": false, "media": true }), "{v}");
        assert_eq!(v["texts"][MEDIA_TITLE], "Candlelight");
        assert_eq!(v["media"]["now"]["artist"], "The Demo Devices");
    }

    #[test]
    fn source_choices_are_checked() {
        let body = |v: Value| v.as_object().unwrap().clone();
        let s = AudioConfig::default();
        let mic = json!({ "kind": "input", "id": "{mic}", "name": "Microphone" });
        let next = patched(
            &s,
            &body(json!({ "sources": [ { "kind": "default_output" }, mic ] })),
        )
        .unwrap();
        assert_eq!(next.sources.len(), 2);
        assert_eq!(next.sources[1].label(), "Microphone");
        for bad in [
            json!([]),
            json!([mic, mic]),
            json!([ { "kind": "app", "exe": "a.exe" }, { "kind": "app", "exe": "b.exe" } ]),
            json!([ { "kind": "output", "id": "" } ]),
            json!([ { "kind": "speaker" } ]),
            json!("default_output"),
        ] {
            assert!(
                patched(&s, &body(json!({ "sources": bad }))).is_err(),
                "{bad}"
            );
        }
        // Older configurations without `sources` listen to the default output.
        let old: AudioConfig = serde_json::from_value(json!({ "enabled": true })).unwrap();
        assert_eq!(old.sources, [AudioSourceRef::DefaultOutput]);
    }

    #[test]
    fn a_layers_own_source_runs_apart_and_publishes_under_its_prefix() {
        let service = demo_service();
        let signals = bus();
        let t0 = Instant::now();
        let mic = AudioSourceRef::DefaultInput;
        let prefix = mic.signal_prefix();
        let layers = BTreeMap::from([(mic.key(), mic.clone())]);
        // Microphones for layers are off until allowed on this PC.
        service.apply(AudioDemand::default(), &layers, &signals, t0);
        let (running, skipped) = service.layer_sources();
        assert!(running.is_empty());
        assert_eq!(skipped[0].reason, SkipReason::InputsOff);
        service.set_settings(&AudioConfig {
            layer_inputs: true,
            ..AudioConfig::default()
        });
        service.apply(AudioDemand::default(), &layers, &signals, t0);
        let (_, _, global, _) = service.status();
        assert!(!global.active, "the global choice isn't used");
        let (running, skipped) = service.layer_sources();
        assert_eq!(running.len(), 1);
        assert!(running[0].capture.active && skipped.is_empty());
        assert_eq!(running[0].label, "the default input");
        let own = format!("{prefix}level");
        wait_until("the layer's sound", || lock(&signals).get(&own).is_some());
        assert!(lock(&signals).get(LEVEL).is_none());
        // The global sound starting and stopping leaves the layer's alone.
        let audio = AudioDemand {
            audio: true,
            media: false,
        };
        service.apply(audio, &layers, &signals, t0);
        wait_until("the global sound", || lock(&signals).get(LEVEL).is_some());
        service.apply(AudioDemand::default(), &layers, &signals, t0 + Duration::from_secs(1));
        service.apply(AudioDemand::default(), &layers, &signals, t0 + Duration::from_secs(5));
        wait_until("the global sound to go", || lock(&signals).get(LEVEL).is_none());
        std::thread::sleep(Duration::from_millis(50));
        assert!(lock(&signals).get(&own).is_some(), "the layer's stays");
        // Over the limit: left out, and said so.
        let many: BTreeMap<String, AudioSourceRef> = (0..MAX_LAYER_SOURCES + 2)
            .map(|i| AudioSourceRef::Input {
                id: format!("mic{i}"),
                name: String::new(),
            })
            .map(|r| (r.key(), r))
            .collect();
        service.apply(AudioDemand::default(), &many, &signals, t0 + Duration::from_secs(5));
        let (running, skipped) = service.layer_sources();
        assert_eq!(running.len(), MAX_LAYER_SOURCES);
        assert!(!skipped.is_empty());
        // Unused: lingers, then stops, and its values go.
        service.apply(AudioDemand::default(), &BTreeMap::new(), &signals, t0 + Duration::from_secs(6));
        service.apply(AudioDemand::default(), &BTreeMap::new(), &signals, t0 + Duration::from_secs(9));
        assert!(service.layer_sources().0.is_empty());
        wait_until("the layer's values to go", || {
            !lock(&signals)
                .snapshot()
                .keys()
                .any(|k| k.starts_with(candela_core::audio::SOURCE_PREFIX))
        });
        service.shutdown();
    }

    #[tokio::test]
    async fn the_devices_are_listed_with_levels() {
        let app = App::new("devices");
        let (status, v) = app
            .call("GET", "/api/audio/devices?inputs=true", None, HERE)
            .await;
        assert_eq!(status, 200, "{v}");
        if candela_audio::capture_supported() {
            // Windows test machines may have no sound devices; the shape is enough.
            assert!(v["outputs"].is_array() && v["levels"].is_object(), "{v}");
            return;
        }
        // Demo mode here: made-up devices with levels.
        assert_eq!(v["supported"], true, "{v}");
        assert!(v["outputs"].as_array().unwrap().len() >= 2);
        assert_eq!(v["apps"][0]["exe"], "spotify.exe");
        assert_eq!(v["inputs_measured"], true);
        // From another computer: listed, but the microphones aren't opened.
        let (status, v) = app
            .call("GET", "/api/audio/devices?inputs=true", None, [192, 168, 1, 50])
            .await;
        assert_eq!(status, 200, "{v}");
        assert_eq!(v["inputs_measured"], false);
        assert!(v["apps"].as_array().unwrap().is_empty() && v["levels"] == json!({}));
        assert_eq!(v["this_pc"], false);
        assert!(!v["outputs"].as_array().unwrap().is_empty());
        // Choosing a source from them is saved.
        let mic = &v["inputs"][0];
        let sources = json!([ { "kind": "default_output" },
                              { "kind": "input", "id": mic["id"], "name": mic["name"] } ]);
        let (status, v) = app
            .call("PATCH", "/api/audio", Some(json!({ "sources": sources })), HERE)
            .await;
        assert_eq!(status, 200, "{v}");
        assert_eq!(lock(&app.state.config).audio.sources.len(), 2);
    }

    #[test]
    fn the_catalog_names_every_signal() {
        let catalog = signal_catalog();
        assert_eq!(catalog.len(), 23);
        let names: Vec<&str> = catalog.iter().map(|d| d.name.as_str()).collect();
        let v = AudioValues::default();
        for (name, _) in v.signals() {
            assert!(names.contains(&name), "{name}");
        }
        assert!(names.contains(&MEDIA_PLAYING));
        assert_eq!(
            catalog[6].description,
            "Sound: band 1 of 16 (30 Hz to 44 Hz)"
        );
        assert!(catalog.iter().all(|d| d.range == [0.0, 1.0]));
    }
}

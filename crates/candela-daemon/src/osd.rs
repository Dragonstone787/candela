//! The on-screen display (OSD): what it shows, when, its settings and its API.
//! The windows, the frame-rate sources and the drawing live in `candela-osd`.
//!
//! - **Layers** ([`LayerConfig`]): blocks of their own, each placed by a point of
//!   a monitor and an offset, with its own size, opacity and plate. A metrics
//!   layer shows the user's list ([`MetricSpec`]): the frame rate and frame time
//!   of the app in front; GPU and CPU values from the hardware monitor's signals
//!   (`gpu.temp`, `cpu.load`, ...); the GPU memory clock, VRAM and RAM in use,
//!   which only the sensor table has; and any signal by name (a game's
//!   `wt.speed`). Neighbours of one group (GPU, CPU) share a row. A now-playing
//!   layer shows the song or video playing (the media session), all the time or
//!   for a few seconds per song; a volume layer shows the system volume for a few
//!   seconds when it changes; a notifications layer shows Candela's alerts and
//!   Windows' notifications (`notifications`).
//! - **Groups** ([`GroupConfig`]): layers placed together, each under (or above,
//!   or beside) the one before, as one window (`candela_osd::scene`); with one
//!   plate behind them all, or one per item in the group's style. A layer in a
//!   group is placed by it, and takes its background unless it has its own. A
//!   main group can hold sub-groups among its layers (one level): each is one
//!   item of it, with the main group's arrangement and background unless it has
//!   its own; a sub-group with nothing to show takes no room.
//! - **Which games**: a group and a layer show over every program, only over the
//!   programs they list, or over all but those ([`When`]); a layer follows its
//!   group, and a sub-group its main group, unless it says otherwise.
//! - **Look**: one text style every item inherits (colours, sizes, bold); each
//!   item can change any of it, and its rules ("value above 1000: red") change
//!   colours while they hold, the first that holds winning.
//! - **When**: while `enabled`, unless hidden with the show/hide key, over the
//!   windows `show_on` says (all, only fullscreen ones, or only the programs
//!   named); always over programs in `allow` and those a group or layer shows
//!   only in, never over those in `block`.
//!   `POST /api/osd/preview` shows every layer that is on for a few seconds
//!   whatever the rest says. The show/hide key is one of the hotkeys' (`hotkeys.rs`),
//!   registered while the OSD is on.
//! - **Notes** ([`note`]): what a hotkey did, for a moment, as a card where the
//!   notifications are, whether the OSD is on or not. So too alerts of a grave kind
//!   ([`alert_apart`], `notifications`), unless `grave_alerts` is off.
//! - **Frame rate**: a thread polls [`candela_osd::FrameRate`] four times a second
//!   while the OSD shows a frame-rate metric or the settings want frames
//!   ([`frames_wanted`]: `fps_signals`, a metrics layer that is on with a frame-rate
//!   item, or the games' records), and publishes `game.fps` and `game.frame_time`.
//!   What the settings want is counted from the service's start, not from when a
//!   game is in front: a game's anti-cheat may refuse a counting session made while
//!   it runs. The thread ends, and with it the ETW session, a few seconds after
//!   nothing needs it. With Windows' graphics events (not RTSS) it also has each
//!   frame's time: the 1 % and 0.1 % lows of the last ten seconds
//!   (`game.fps_low_1`, `game.fps_low_01`, see `candela_osd::frametimes` for how)
//!   and the frame-time graph.
//! - **The page's preview**: `GET /api/osd/layers/{id}/picture` draws a layer as
//!   the overlay would, with the values now, as a PNG (also where there is no
//!   overlay). A now-playing layer's cover is the media session's own picture
//!   (see `audio`), a neutral square in the picture where there is none.
//!
//! Off, nothing runs: no window, no thread. Elsewhere than on Windows the
//! settings are kept but nothing is shown ("not supported on this system").

mod block;
mod config;
mod notifications;
mod words;

pub(crate) use block::*;
pub use config::{GroupConfig, LayerConfig, LayerKind, LayerShow, OsdConfig, ShowOn, When, migrate, uncover};
#[cfg(test)]
pub(crate) use config::Follow;
pub(crate) use config::{MAX_GAP, MAX_GROUPS, MAX_LAYERS, MAX_METRICS, MAX_OFFSET, MAX_REFRESH_MS, MIN_REFRESH_MS, patched, same_program};

use crate::language::Lang;
use crate::quick::{Display, Refused};
use crate::state::{AppState, lock};
use crate::web::{ApiError, ApiJson, ApiResult, Peer, St, blocking, from_this_pc};
use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use candela_core::SignalDesc;
use candela_core::audio::{MEDIA_ARTIST, MEDIA_PLAYING, MEDIA_TITLE};
use candela_lcd::render::Values;
use candela_osd::{
    Block, Content, Context, Cover, Foreground, FrameStats, Hotkey, Look, Lows, Member, MonitorChoice,
    NoRate, Overlay, Reading, Row, Scene, Tick, View,
};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[cfg(test)]
mod tests;

/// How long an answer to "is this program a game?" holds: a game added to the
/// library or to an automatic rule while it is in front counts after this.
const KNOWN_GAME_FOR: Duration = Duration::from_secs(5);

/// The frame rate of the app in front, while measured.
pub const FPS_SIGNAL: &str = "game.fps";
/// Its frame time, in milliseconds.
pub const FRAME_TIME_SIGNAL: &str = "game.frame_time";
/// Its 1 % and 0.1 % lows (frame rates), from Windows' graphics events only.
pub const FPS_LOW_1_SIGNAL: &str = "game.fps_low_1";
pub const FPS_LOW_01_SIGNAL: &str = "game.fps_low_01";

/// How often the frame-rate thread looks.
const FRAME_POLL: Duration = Duration::from_millis(250);
/// The OSD counts as showing the frame rate this long after it last did.
const FPS_WANTED_FOR: Duration = Duration::from_secs(2);
/// The frame-rate thread, and the one that looks for Windows' notifications, end
/// this long after nothing needs them (hiding the OSD for a moment doesn't stop and
/// restart the ETW session).
const HELPER_IDLE_STOP: Duration = Duration::from_secs(5);
/// The hardware monitor's signals older than this are gone (their source
/// stopped); game signals are kept until their game removes them.
const SENSOR_FRESH: Duration = Duration::from_secs(10);
/// Preview length: default and longest, in seconds.
const PREVIEW_S: u64 = 6;
const PREVIEW_MAX_S: u64 = 30;
/// In demo mode without a system volume, the made-up one changes this often.
const DEMO_VOLUME_EVERY: Duration = Duration::from_secs(9);
/// The page's pictures: their scale (on top of the layer's), least and most.
const PICTURE_SCALE: (f32, f32) = (0.25, 4.0);

/* ───────────────────────── What a layer shows ───────────────────────── */

/// Reads this tick's values for `items`; what stands in for one is in `lang`.
fn sample(state: &AppState, items: &[Item], lang: Lang) -> Sample {
    let mut s = Sample::default();
    {
        let bus = lock(&state.signals);
        for (name, friendly) in signal_names(items) {
            let v = if friendly {
                bus.get_fresh(name, SENSOR_FRESH)
            } else {
                bus.get(name)
            };
            if let Some(v) = v {
                s.signals.insert(name.to_string(), f64::from(v));
            }
        }
    }
    let from_table = table_metrics(items);
    if !from_table.is_empty() {
        let table = lock(&state.sensors);
        for m in from_table {
            if let Some(v) = from_sensors(m, table.entries.values().map(|(e, _)| &e.reading)) {
                s.sensors.insert(m, v);
            }
        }
    }
    if items.iter().any(Item::is_frames) {
        let reading = lock(&state.osd.frames).clone();
        s.frames = reading.as_ref().and_then(Reading::stats);
        let why = match &reading {
            Some(r) => r.note(),
            None => (!candela_osd::SUPPORTED).then_some(NoRate::NotHere),
        };
        s.frame_note = why.map(|why| words::no_rate(lang, why));
        if let Some(r) = reading {
            let from_rtss = candela_osd::frames::source(r.etw, r.rtss) == Some(candela_osd::frames::Source::Rtss);
            s.lows_note = from_rtss.then(|| lang.of_text(&words::NOT_WITH_RTSS));
            (s.lows, s.graph) = (r.lows, r.graph);
        }
    }
    s
}

/// What plays now: title, artist, and whether it plays. Reading it counts as a
/// use of the media session, which keeps it watched (see `audio`).
pub(crate) fn now_playing(state: &AppState) -> (String, String, bool) {
    let texts = state.audio.texts();
    let bus = lock(&state.signals);
    let names = [MEDIA_TITLE.to_string(), MEDIA_ARTIST.to_string(), MEDIA_PLAYING.to_string()];
    let v = texts.values(&bus, &names);
    (
        v.text(MEDIA_TITLE).unwrap_or_default().to_string(),
        v.text(MEDIA_ARTIST).unwrap_or_default().to_string(),
        v.value(MEDIA_PLAYING).is_some_and(|p| p >= 0.5),
    )
}

/// The system volume now; made up in demo mode where there is none, or once it was
/// set there ([`set_volume`]).
pub(crate) fn volume(state: &AppState) -> Option<candela_audio::Volume> {
    if let Some(v) = *lock(&state.osd.demo_volume) {
        return Some(v);
    }
    if candela_audio::volume_supported() {
        return candela_audio::master_volume();
    }
    let demo = state.overrides.demo(&lock(&state.config));
    demo.then(|| {
        let born = *state.osd.born.get_or_init(Instant::now);
        candela_audio::demo_volume(born.elapsed(), DEMO_VOLUME_EVERY)
    })
}

/// Sets the system volume (`level`, 0 to 1) or whether it is muted; what it is then.
pub(crate) fn set_volume(state: &AppState, level: Option<f32>, muted: Option<bool>) -> Result<candela_audio::Volume, String> {
    let set = |v: candela_audio::Volume| candela_audio::Volume {
        level: level.unwrap_or(v.level).clamp(0.0, 1.0),
        muted: muted.unwrap_or(v.muted),
    };
    if let Some(v) = change_demo_volume(state, set) {
        return Ok(v);
    }
    if let Some(level) = level {
        candela_audio::set_master_volume(level)?;
    }
    if let Some(muted) = muted {
        candela_audio::set_master_mute(muted)?;
    }
    candela_audio::master_volume().ok_or_else(|| candela_audio::NO_OUTPUT.into())
}

/// Does what a keyboard's volume key does; what the volume is then.
pub(crate) fn press_volume(state: &AppState, key: candela_audio::VolumeKey) -> Result<candela_audio::Volume, String> {
    change_demo_volume(state, |v| v.after(key)).map_or_else(|| candela_audio::press_volume(key), Ok)
}

/// In demo mode only what the demo shows changes, never the PC's own volume; `None`
/// outside it.
fn change_demo_volume(state: &AppState, to: impl FnOnce(candela_audio::Volume) -> candela_audio::Volume) -> Option<candela_audio::Volume> {
    if !state.overrides.demo(&lock(&state.config)) {
        return None;
    }
    let v = to(volume(state).unwrap_or(candela_audio::Volume { level: 0.4, muted: false }));
    *lock(&state.osd.demo_volume) = Some(v);
    Some(v)
}

/// The last value seen of something and when it last changed.
#[derive(Default)]
struct Seen<T> {
    last: Option<T>,
    changed: Option<Instant>,
}

impl<T: PartialEq> Seen<T> {
    /// Notes `now`; true when it differs from the last value seen (the first
    /// value isn't a change). `counts` says whether this change shows the layer.
    fn note(&mut self, now: T, counts: bool) -> bool {
        let changed = self.last.as_ref().is_some_and(|l| *l != now);
        if changed && counts {
            self.changed = Some(Instant::now());
        }
        self.last = Some(now);
        changed
    }

    /// Whether it changed within `secs` seconds.
    fn recent(&self, secs: u32) -> bool {
        self.changed
            .is_some_and(|t| t.elapsed() < Duration::from_secs(u64::from(secs)))
    }
}

/// What a layer's block is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Want {
    /// The overlay; `force` shows the layers that show on change too (a preview).
    Overlay { force: bool },
    /// The page's picture: always a block, with a sample where nothing plays.
    /// Only asked from this PC (`local`) does it start measuring the frame rate
    /// and show the song playing and the volume; elsewhere those are samples.
    Picture { local: bool },
}

/// The block of `layer` now, or `None` when it shows nothing (a notifications layer
/// has cards instead: see [`layer_scene`] and [`member`]).
fn layer_block(state: &Arc<AppState>, cfg: &OsdConfig, layer: &LayerConfig, want: Want) -> Option<Block> {
    let picture = matches!(want, Want::Picture { .. });
    let force = picture || want == Want::Overlay { force: true };
    let lang = Lang::of_screen(&lock(&state.config));
    let cover_sample = layer.cover.then_some(Cover::Sample);
    let sample_song = || now_playing_block(lang.of_text(&words::SONG_TITLE), lang.of_text(&words::ARTIST), &cfg.style, cover_sample.clone());
    match layer.kind {
        LayerKind::Metrics => {
            let items = items(&layer.metrics);
            if items.iter().any(Item::is_frames) && want != (Want::Picture { local: false }) {
                *lock(&state.osd.fps_shown) = Some(Instant::now());
                ensure_frames(state);
            }
            let sample = sample(state, &items, lang);
            let mut block = build_block(&items, &sample, &cfg.style, lang, |name| unit_of(state, name));
            block.line = layer.line;
            if matches!(want, Want::Overlay { .. }) {
                lock(&state.osd.room).keep(&layer.id, &mut block);
            }
            if block.rows.is_empty() {
                return picture.then(|| Block {
                    rows: vec![Row::new("", Content::Note(lang.of_text(&words::NOTHING_YET).into()))],
                    ..Block::default()
                });
            }
            Some(block)
        }
        LayerKind::NowPlaying if want == (Want::Picture { local: false }) => Some(sample_song()),
        LayerKind::Volume if want == (Want::Picture { local: false }) => {
            Some(volume_block(0.5, false, &cfg.style, lang))
        }
        LayerKind::NowPlaying => {
            let (title, artist, playing) = now_playing(state);
            let recent = {
                let mut seen = lock(&state.osd.media);
                seen.note((title.clone(), artist.clone(), playing), playing && !title.is_empty());
                seen.recent(layer.seconds)
            };
            // The song's cover; the page's picture shows a sample square where it has none.
            let cover = || {
                if !layer.cover {
                    return None;
                }
                let art = state.audio.texts().media_art();
                art.map(|a| Cover::Picture(Arc::clone(&a.picture)))
                    .or(picture.then_some(Cover::Sample))
            };
            if title.is_empty() {
                return picture.then(sample_song);
            }
            let shows = force
                || match layer.show {
                    LayerShow::Always => playing,
                    LayerShow::OnChange => recent && playing,
                };
            shows.then(|| now_playing_block(&title, &artist, &cfg.style, cover()))
        }
        LayerKind::Volume => {
            let v = volume(state);
            let recent = {
                let mut seen = lock(&state.osd.volume);
                if let Some(v) = v {
                    seen.note(((v.level * 100.0).round() as i32, v.muted), true);
                }
                seen.recent(layer.seconds)
            };
            let Some(v) = v else {
                return picture.then(|| volume_block(0.5, false, &cfg.style, lang));
            };
            let shows = force || layer.show == LayerShow::Always || recent;
            shows.then(|| volume_block(v.level, v.muted, &cfg.style, lang))
        }
        LayerKind::Notifications | LayerKind::Unknown => None,
    }
}

/// What `layer`, on its own, shows now; `None` for nothing.
fn layer_scene(state: &Arc<AppState>, cfg: &OsdConfig, layer: &LayerConfig, want: Want) -> Option<Scene> {
    if layer.kind == LayerKind::Notifications {
        return notifications::scene(state, cfg, layer, want);
    }
    let block = layer_block(state, cfg, layer, want)?;
    Some(Scene::single(layer.id.clone(), block, layer.background.backdrop()))
}

/// What `layer` shows now as a part of its group's scene; `None` for nothing.
fn member(state: &Arc<AppState>, cfg: &OsdConfig, l: &LayerConfig, want: Want) -> Option<Member> {
    if l.kind == LayerKind::Notifications {
        let cards = notifications::scene(state, cfg, l, want)?;
        return Some(Member::group(l.id.clone(), cards, l.scale, l.opacity));
    }
    let block = layer_block(state, cfg, l, want)?;
    Some(Member::layer(l.id.clone(), block, l.scale, l.opacity, cfg.backdrop_of(l)))
}

fn look(layer: &LayerConfig) -> Look {
    Look {
        anchor: layer.anchor,
        offset: layer.offset,
        scale: layer.scale,
        opacity: layer.opacity,
        monitor: MonitorChoice::parse(&layer.monitor),
    }
}

fn group_look(g: &GroupConfig) -> Look {
    Look {
        anchor: g.anchor,
        offset: g.offset,
        scale: g.scale,
        opacity: g.opacity,
        monitor: MonitorChoice::parse(&g.monitor),
    }
}

/// The window key of group `id` (layer ids have no `:`).
pub(crate) fn group_key(id: &str) -> String {
    format!("group:{id}")
}

/// The scene of group `g`: its layers and (a main group's) sub-groups in the
/// order of the layers (a sub-group where its first layer lies), each layer as
/// `layer` makes it (`None`: it shows nothing now). A sub-group that is off or
/// shows nothing takes no room.
fn group_scene(cfg: &OsdConfig, g: &GroupConfig, layer: &mut impl FnMut(&LayerConfig) -> Option<Member>) -> Scene {
    let mut members = Vec::new();
    let mut done: Vec<&str> = Vec::new();
    for l in &cfg.layers {
        if l.group == g.id {
            members.extend(layer(l));
            continue;
        }
        let Some(sub) = cfg.group(&l.group).filter(|s| cfg.parent_of(s).is_some_and(|p| p.id == g.id)) else {
            continue;
        };
        if done.contains(&sub.id.as_str()) {
            continue;
        }
        done.push(&sub.id);
        if !sub.enabled {
            continue;
        }
        let inner = group_scene(cfg, sub, layer);
        if !inner.members.is_empty() {
            members.push(Member::group(group_key(&sub.id), inner, sub.scale, sub.opacity));
        }
    }
    Scene { members, stack: cfg.look_of(g).stack() }
}

/// The views of the layers and groups that are on and show something now, over
/// `front` (`None` with `all`: every layer that is on, whatever programs it
/// names: a preview).
fn views(state: &Arc<AppState>, cfg: &OsdConfig, force: bool, front: Option<&Foreground>, all: bool) -> Vec<View> {
    let game = !all && in_game(state, cfg, front);
    if !all {
        lock(&state.osd.room).over(front.map_or("", |f| f.process.as_str()));
    }
    let shows = |l: &LayerConfig| l.enabled && (all || layer_shows_over(cfg, l, front, game));
    let mut out = Vec::new();
    let mut groups_done: Vec<&str> = Vec::new();
    for l in &cfg.layers {
        match main_group_of(cfg, l) {
            Some(g) => {
                // A group is drawn where its first layer (or its first
                // sub-group's) lies in the order.
                if groups_done.contains(&g.id.as_str()) {
                    continue;
                }
                groups_done.push(&g.id);
                if !g.enabled {
                    continue;
                }
                let scene = group_scene(cfg, g, &mut |m| {
                    shows(m).then(|| member(state, cfg, m, Want::Overlay { force })).flatten()
                });
                if !scene.members.is_empty() {
                    out.push(View { key: group_key(&g.id), scene, look: group_look(g) });
                }
            }
            None if shows(l) => {
                if let Some(scene) = layer_scene(state, cfg, l, Want::Overlay { force }) {
                    out.push(View { key: l.id.clone(), scene, look: look(l) });
                }
            }
            None => {}
        }
    }
    out
}

/* ───────────────────────── When it shows ───────────────────────── */

/// Whether `programs` names the program of `front`.
fn names(programs: &[String], front: Option<&Foreground>) -> bool {
    front.is_some_and(|f| programs.iter().any(|p| same_program(p, &f.process)))
}

/// Whether a rule lets something show over `front` (`game`: see [`in_game`]).
fn rule_holds(when: When, programs: &[String], front: Option<&Foreground>, game: bool) -> bool {
    match when {
        When::Group | When::Always => true,
        When::Games => game,
        When::Only => names(programs, front),
        When::Except => !names(programs, front),
    }
}

/// The group `layer` is in: `None` on its own (or naming a group there isn't).
pub(crate) fn group_of<'a>(cfg: &'a OsdConfig, layer: &LayerConfig) -> Option<&'a GroupConfig> {
    cfg.group(&layer.group)
}

/// The group that places `layer`: its group's main group, or its group.
pub(crate) fn main_group_of<'a>(cfg: &'a OsdConfig, layer: &LayerConfig) -> Option<&'a GroupConfig> {
    let g = group_of(cfg, layer)?;
    Some(cfg.parent_of(g).unwrap_or(g))
}

/// The rule group `g` shows by: its own, or (a sub-group's `group`) its main
/// group's.
fn group_rule<'a>(cfg: &'a OsdConfig, g: &'a GroupConfig) -> (When, &'a [String]) {
    match (g.when, cfg.parent_of(g)) {
        (When::Group, Some(p)) => (p.when, &p.programs),
        (when, _) => (when, &g.programs),
    }
}

/// Whether `layer` shows over `front` by the programs it (or its group, or its
/// main group) names, or by `game` (see [`in_game`]). (The OSD as a whole must
/// show there too: see [`shows_over`].)
pub(crate) fn layer_shows_over(cfg: &OsdConfig, layer: &LayerConfig, front: Option<&Foreground>, game: bool) -> bool {
    match (layer.when, group_of(cfg, layer)) {
        (When::Group, Some(g)) => {
            let (when, programs) = group_rule(cfg, g);
            rule_holds(when, programs, front, game)
        }
        (when, _) => rule_holds(when, &layer.programs, front, game),
    }
}

/// Whether a group is on, and its main group too.
fn group_on(cfg: &OsdConfig, g: &GroupConfig) -> bool {
    g.enabled && cfg.parent_of(g).is_none_or(|p| p.enabled)
}

/// Whether a group or a layer that is on shows only over the program of `front`
/// and names it: then the OSD shows over it whatever `show_on` says.
fn wanted_over(cfg: &OsdConfig, front: Option<&Foreground>) -> bool {
    let groups = cfg
        .groups
        .iter()
        .any(|g| group_on(cfg, g) && g.when == When::Only && names(&g.programs, front));
    groups
        || cfg
            .layers
            .iter()
            .any(|l| l.enabled && l.when == When::Only && names(&l.programs, front))
}

/// Whether the OSD shows over `front` (the window in front; `None`: there is
/// none, or it can't be known): never over a program in `block`, always over one
/// in `allow` or one a group or a layer shows only over, else as `show_on` says.
pub(crate) fn shows_over(cfg: &OsdConfig, front: Option<&Foreground>) -> bool {
    if names(&cfg.block, front) {
        return false;
    }
    if names(&cfg.allow, front) || wanted_over(cfg, front) {
        return true;
    }
    match cfg.show_on {
        ShowOn::All => true,
        ShowOn::Fullscreen => front.is_some_and(|f| f.fullscreen),
        ShowOn::Listed => false,
    }
}

/// Whether something that is on shows by [`When::Games`].
fn names_games(cfg: &OsdConfig) -> bool {
    cfg.groups.iter().any(|g| group_on(cfg, g) && g.when == When::Games)
        || cfg.layers.iter().any(|l| l.enabled && l.when == When::Games)
}

/// Whether `front` counts for [`When::Games`]: it fills its monitor, or its program
/// is one Candela knows as a game.
fn in_game(state: &AppState, cfg: &OsdConfig, front: Option<&Foreground>) -> bool {
    front.is_some_and(|f| f.fullscreen || (names_games(cfg) && known_game(state, &f.process)))
}

/// Whether Candela knows `process` as a game. The list is put together anew on
/// every call, so the last answer is kept for [`KNOWN_GAME_FOR`].
fn known_game(state: &AppState, process: &str) -> bool {
    if process.is_empty() {
        return false;
    }
    if let Some((p, at, known)) = lock(&state.osd.known_game).as_ref()
        && p == process
        && at.elapsed() < KNOWN_GAME_FOR
    {
        return *known;
    }
    let known = crate::game_hold::game_programs(state).iter().any(|p| same_program(p, process))
        || crate::programs::plays_installed(&state.game_ctx.processes, process);
    *lock(&state.osd.known_game) = Some((process.to_string(), Instant::now(), known));
    known
}

/// The front a preview or a picture as over `program` stands for: that program in
/// fullscreen; `-` is any program nothing names, no game, in a window.
fn as_over(program: &str) -> Foreground {
    Foreground { process: program.to_string(), fullscreen: program != "-" }
}

/// Whether showing the OSD depends on which program is in front: only with a
/// program on one of the lists, or something that shows only in games (one can run
/// in a window). Without, the program's name is never looked up.
pub(crate) fn asks_which_program(cfg: &OsdConfig) -> bool {
    let rule = |when: When, programs: &[String]| matches!(when, When::Only | When::Except) && !programs.is_empty();
    !cfg.allow.is_empty()
        || !cfg.block.is_empty()
        || names_games(cfg)
        || cfg.groups.iter().any(|g| group_on(cfg, g) && rule(g.when, &g.programs))
        || cfg.layers.iter().any(|l| l.enabled && rule(l.when, &l.programs))
}

/// The window in front (tests set one), with its program's name when `name`. The
/// name comes from the process list; the program's process is never opened.
fn foreground(state: &AppState, name: bool) -> Option<Foreground> {
    #[cfg(test)]
    if let Some(f) = lock(&state.osd.fake_front).clone() {
        return f.map(|f| Foreground { process: if name { f.process } else { String::new() }, ..f });
    }
    let _ = state;
    candela_osd::foreground::foreground_with(name)
}

/* ───────────────────────── The service ───────────────────────── */

/// The OSD's running parts, in [`AppState`].
#[derive(Default)]
pub struct OsdService {
    overlay: Mutex<Option<Overlay>>,
    preview_until: Mutex<Option<Instant>>,
    /// The program a preview shows the OSD as over (`None`: every layer).
    preview_program: Mutex<Option<String>>,
    /// The frame-rate thread's latest look at the app in front.
    frames: Mutex<Option<Reading>>,
    /// When the OSD last showed a frame-rate metric.
    fps_shown: Mutex<Option<Instant>>,
    frame_helper: Helper,
    notifications: notifications::Notifications,
    /// The OSD is on but the window in front isn't one it shows over.
    waiting: AtomicBool,
    /// The song playing and the volume as last seen, for the on-change layers.
    media: Mutex<Seen<(String, String, bool)>>,
    volume: Mutex<Seen<(i32, bool)>>,
    /// When the service first looked at the volume (the demo's clock).
    born: OnceLock<Instant>,
    /// The volume as set in demo mode, instead of the made-up steps.
    demo_volume: Mutex<Option<candela_audio::Volume>>,
    /// The program last asked about in [`known_game`], when, and the answer.
    known_game: Mutex<Option<(String, Instant, bool)>>,
    /// The room each number has needed over each program (see [`block::Room`]).
    room: Mutex<block::Room>,
    /// The window in front, as tests want it (`Some(None)`: none).
    #[cfg(test)]
    pub(crate) fake_front: Mutex<Option<Option<Foreground>>>,
}

impl OsdService {
    fn previewing(&self) -> Option<Duration> {
        lock(&self.preview_until).and_then(|t| t.checked_duration_since(Instant::now()))
    }

    fn fps_wanted(&self) -> bool {
        lock(&self.fps_shown).is_some_and(|t| t.elapsed() < FPS_WANTED_FOR)
    }

    /// Closes the windows and ends the threads (the service is stopping).
    pub fn shutdown(&self) {
        let overlay = lock(&self.overlay).take();
        if let Some(o) = overlay {
            o.stop();
        }
        self.notifications.shutdown();
        self.frame_helper.stop();
    }
}

/// A thread that runs while something needs it.
#[derive(Default)]
struct Helper {
    /// Bumped to end the thread.
    generation: AtomicU64,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl Helper {
    /// Starts `run`, given its generation, unless it runs.
    fn ensure(&self, name: &str, run: impl FnOnce(u64) + Send + 'static) {
        let mut slot = lock(&self.thread);
        if slot.as_ref().is_some_and(|t| !t.is_finished()) {
            return;
        }
        if let Some(old) = slot.take() {
            let _ = old.join();
        }
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        match std::thread::Builder::new().name(name.into()).spawn(move || run(generation)) {
            Ok(t) => *slot = Some(t),
            Err(e) => tracing::warn!("cannot start the {name} thread: {e}"),
        }
    }

    fn is_running(&self) -> bool {
        lock(&self.thread).as_ref().is_some_and(|t| !t.is_finished())
    }

    /// Whether the thread of `generation` should go on.
    fn is_current(&self, generation: u64) -> bool {
        self.generation.load(Ordering::SeqCst) == generation
    }

    /// Tells the thread to end.
    fn end(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
    }

    /// Ends the thread and waits for it.
    fn stop(&self) {
        self.end();
        let thread = lock(&self.thread).take();
        if let Some(t) = thread {
            let _ = t.join();
        }
    }
}

/// Brings the OSD in line with its settings: starts or stops the overlay, and the
/// frame-rate thread when the settings want frames. Called at start and after every
/// change.
pub fn apply(state: &Arc<AppState>) {
    if !candela_osd::SUPPORTED {
        return;
    }
    lasting_monitors(state);
    let cfg = lock(&state.config).osd.clone();
    if cfg.enabled || state.osd.previewing().is_some() || notes_wanted(state, &cfg) {
        ensure_overlay(state);
    } else {
        let overlay = lock(&state.osd.overlay).take();
        if let Some(o) = overlay {
            o.stop();
            tracing::info!("on-screen display off");
        }
    }
    count_frames_if_wanted(state);
}

/// Whether the settings want frames counted, all the time from the service's start:
/// `fps_signals`, a metrics layer that is on (in a group that is on) with a frame-rate
/// item while the OSD is on, or the games' records measuring the frame rate.
pub(crate) fn frames_wanted(config: &crate::config::Config) -> bool {
    let osd = &config.osd;
    let layer = |l: &LayerConfig| {
        l.enabled
            && l.kind == LayerKind::Metrics
            && group_of(osd, l).is_none_or(|g| group_on(osd, g))
            && items(&l.metrics).iter().any(Item::is_frames)
    };
    osd.fps_signals || (osd.enabled && osd.layers.iter().any(layer)) || (config.history.enabled && config.history.game_frames)
}

/// Starts counting frames when the settings want them (see [`frames_wanted`]); the
/// thread ends by itself once nothing does. Called after a change of the OSD's or the
/// history's settings.
pub fn count_frames_if_wanted(state: &Arc<AppState>) {
    if frames_wanted(&lock(&state.config)) {
        ensure_frames(state);
    }
}

/// Settings from before monitors had lasting ids name one by its number, which
/// moves: the monitor it means now is kept instead.
fn lasting_monitors(state: &AppState) {
    if !lock(&state.config).osd.has_numbered_monitor() {
        return;
    }
    let names = candela_displays::names();
    if lock(&state.config).osd.use_lasting_monitors(&names) {
        state.save_config();
    }
}

/// Shows the OSD for `seconds`, whatever its settings say: every layer that is
/// on, or those that show over `program`.
fn preview(state: &Arc<AppState>, seconds: u64, program: Option<String>) {
    *lock(&state.osd.preview_program) = program;
    *lock(&state.osd.preview_until) = Some(Instant::now() + Duration::from_secs(seconds));
    ensure_overlay(state);
}

/// Shows the OSD or hides it, as its key and quick control's `display_toggle` do;
/// switches it on when it is off.
pub fn toggle(state: &Arc<AppState>) -> Result<Display, Refused> {
    if !candela_osd::SUPPORTED {
        return Err(Refused::Unavailable(candela_osd::NOT_SUPPORTED.into()));
    }
    let was_on = std::mem::replace(&mut lock(&state.config).osd.enabled, true);
    let shows = if was_on {
        lock(&state.osd.overlay).as_ref().is_none_or(Overlay::toggle)
    } else {
        state.save_config();
        true
    };
    ensure_overlay(state);
    let cfg = lock(&state.config).osd.clone();
    Ok(match shows {
        false => Display::Hidden,
        true if shows_over(&cfg, foreground(state, asks_which_program(&cfg)).as_ref()) => Display::Shown,
        true => Display::Waiting,
    })
}

/// Shows `text` for a moment, whether the OSD is on or not: what a hotkey did. Like the
/// OSD, never over a program in `block`.
pub fn note(state: &Arc<AppState>, text: &str) {
    if !candela_osd::SUPPORTED {
        return;
    }
    state.osd.notifications.say(text);
    ensure_overlay(state);
}

/// An alert of a grave kind came on, or a countdown started: its card shows over the
/// game also while the OSD is off or hidden, unless `grave_alerts` is off. Like the
/// OSD, never over a program in `block`.
pub fn alert_apart(state: &Arc<AppState>) {
    if !candela_osd::SUPPORTED {
        return;
    }
    let cfg = lock(&state.config).osd.clone();
    if cfg.grave_alerts && notifications::grave_wanted(state, &cfg) {
        ensure_overlay(state);
    }
}

/// Whether a note or a grave alert keeps the overlay running while the OSD is off.
fn notes_wanted(state: &AppState, cfg: &OsdConfig) -> bool {
    state.osd.notifications.said(notifications::NOTE_LINGER).is_some() || notifications::grave_wanted(state, cfg)
}

fn ensure_overlay(state: &Arc<AppState>) {
    let mut slot = lock(&state.osd.overlay);
    if let Some(o) = slot.as_ref().filter(|o| o.is_running()) {
        o.wake();
        return;
    }
    // One that ended by itself (a preview over) is cleaned up first.
    if let Some(old) = slot.take() {
        old.stop();
    }
    let weak = Arc::downgrade(state);
    match Overlay::start(move |ctx| tick(&weak, ctx)) {
        Ok(o) => {
            tracing::info!("on-screen display on");
            *slot = Some(o);
        }
        Err(e) => tracing::warn!("on-screen display: {e}"),
    }
}

/// The overlay's source: what to show now. Runs on the overlay's thread.
fn tick(weak: &Weak<AppState>, ctx: &Context) -> Tick {
    let Some(state) = weak.upgrade() else {
        return Tick::stop();
    };
    if state.shutdown.load(Ordering::Relaxed) {
        return Tick::stop();
    }
    let cfg = lock(&state.config).osd.clone();
    let preview = state.osd.previewing().is_some();
    if !cfg.enabled && !preview && !notes_wanted(&state, &cfg) {
        return Tick::stop();
    }
    let front = foreground(&state, asks_which_program(&cfg));
    let waiting = cfg.enabled && !shows_over(&cfg, front.as_ref());
    state.osd.waiting.store(waiting, Ordering::Relaxed);
    let show = preview || (cfg.enabled && !ctx.hidden && !waiting);
    let mut views = if !show {
        Vec::new()
    } else if preview {
        // A preview as over one program, or of every layer that is on.
        match lock(&state.osd.preview_program).clone() {
            Some(process) => {
                let as_if = as_over(&process);
                views(&state, &cfg, true, Some(&as_if), false)
            }
            None => views(&state, &cfg, true, None, true),
        }
    } else {
        views(&state, &cfg, false, front.as_ref(), false)
    };
    if !names(&cfg.block, front.as_ref()) {
        // Above everything else.
        views.extend(notifications::apart(&state, &cfg, &views));
    }
    Tick {
        views,
        period: Some(Duration::from_millis(u64::from(cfg.refresh_ms))),
        stop: false,
    }
}

/* ───────────────────────── Frame rate ───────────────────────── */

/// Starts the frame-rate thread unless it runs.
fn ensure_frames(state: &Arc<AppState>) {
    if candela_osd::SUPPORTED {
        let weak = Arc::downgrade(state);
        state.osd.frame_helper.ensure("frame-rate", move |generation| frame_loop(&weak, generation));
    }
}

/// Measures the frame rate for the record of a game that runs (`sessions.rs`), as long
/// as that wants it.
pub fn measure_frames(state: &Arc<AppState>) {
    ensure_frames(state);
}

/// Why the frame rate can't be measured now, as far as was tried.
pub fn frames_problem(state: &AppState) -> Option<String> {
    if !candela_osd::SUPPORTED {
        return Some(candela_osd::NOT_SUPPORTED.to_string());
    }
    lock(&state.osd.frames).as_ref().and_then(|r| r.problem.clone())
}

/// The frame-rate thread: measures while something needs it, then says that
/// nothing measures any more (after the ETW session has stopped).
fn frame_loop(weak: &Weak<AppState>, generation: u64) {
    let published = measure(weak, generation);
    if let Some(state) = weak.upgrade()
        && state.osd.frame_helper.is_current(generation)
    {
        publish(&state, None, published);
        *lock(&state.osd.frames) = None;
    }
}

/// Polls the frame rate while something needs it and publishes it as signals;
/// returns whether the signals are set. The sources (and the ETW session) end
/// with it.
fn measure(weak: &Weak<AppState>, generation: u64) -> bool {
    let mut source = candela_osd::FrameRate::new();
    let mut idle_since: Option<Instant> = None;
    let mut published = false;
    let mut lows_published = false;
    loop {
        let Some(state) = weak.upgrade() else {
            return published;
        };
        let current =
            || !state.shutdown.load(Ordering::Relaxed) && state.osd.frame_helper.is_current(generation);
        if !current() {
            return published;
        }
        let wanted =
            state.osd.fps_wanted() || state.sessions.wants_frames() || state.gpu_bench.frames.wanted() || frames_wanted(&lock(&state.config));
        if wanted {
            idle_since = None;
        } else if idle_since.get_or_insert_with(Instant::now).elapsed() >= HELPER_IDLE_STOP {
            return published;
        }
        let reading = source.poll();
        let may_be_game = |p: &str| crate::programs::may_be_game(&state.game_ctx.processes, p);
        state.sessions.frames(reading.process.as_deref(), source.news(), may_be_game);
        state.gpu_bench.frames.saw(reading.process.as_deref(), source.news());
        published = publish(&state, reading.stats(), published);
        lows_published = publish_lows(&state, reading.lows, lows_published);
        *lock(&state.osd.frames) = Some(reading);
        let deadline = Instant::now() + FRAME_POLL;
        state.shutdown.wait_while(deadline, current);
    }
}

/// Sets or removes the frame-rate signals; returns whether they are set.
fn publish(state: &AppState, stats: Option<FrameStats>, published: bool) -> bool {
    let mut bus = lock(&state.signals);
    match stats {
        Some(s) => {
            bus.set(FPS_SIGNAL, s.fps);
            bus.set(FRAME_TIME_SIGNAL, s.frame_time_ms);
            true
        }
        None => {
            if published {
                bus.remove_prefix(FPS_SIGNAL);
                bus.remove_prefix(FRAME_TIME_SIGNAL);
            }
            false
        }
    }
}

/// Sets or removes the lows' signals; returns whether they are set. (The thread
/// removes them with `game.fps` when it ends.)
fn publish_lows(state: &AppState, lows: Option<Lows>, published: bool) -> bool {
    let mut bus = lock(&state.signals);
    match lows {
        Some(l) => {
            bus.set(FPS_LOW_1_SIGNAL, l.low_1);
            bus.set(FPS_LOW_01_SIGNAL, l.low_01);
            true
        }
        None => {
            if published {
                bus.remove_prefix(FPS_LOW_1_SIGNAL);
                bus.remove_prefix(FPS_LOW_01_SIGNAL);
            }
            false
        }
    }
}

/// A signal's unit from the catalog (friendly signals, games, LCD readings).
fn unit_of(state: &AppState, name: &str) -> Option<String> {
    static ALIASES: OnceLock<Vec<SignalDesc>> = OnceLock::new();
    let aliases = ALIASES.get_or_init(candela_sensors::alias_catalog);
    if let Some(d) = aliases.iter().find(|d| d.name == name) {
        return Some(d.unit.clone());
    }
    if let Some(d) = signal_catalog().into_iter().find(|d| d.name == name) {
        return Some(d.unit);
    }
    if let Some(d) = crate::lcd::reading_desc(name) {
        return Some(d.unit);
    }
    lock(&state.games)
        .values()
        .flat_map(|g| g.signals.iter())
        .find(|d| d.name == name)
        .map(|d| d.unit.clone())
}

/// The signals the OSD publishes, for the catalog of `GET /api/signals`.
pub fn signal_catalog() -> Vec<SignalDesc> {
    if !candela_osd::SUPPORTED {
        return Vec::new();
    }
    vec![
        SignalDesc {
            name: FPS_SIGNAL.into(),
            description: "Frame rate of the app in front (while measured: the OSD shows it, or \
                          osd.fps_signals is on)"
                .into(),
            unit: "fps".into(),
            range: [0.0, 240.0],
        },
        SignalDesc {
            name: FRAME_TIME_SIGNAL.into(),
            description: "Frame time of the app in front, in milliseconds".into(),
            unit: "ms".into(),
            range: [0.0, 50.0],
        },
        SignalDesc {
            name: FPS_LOW_1_SIGNAL.into(),
            description: "1 % low of the app in front: the frame rate of its slowest 1 % of frames in the \
                          last 10 seconds (from Windows' graphics events, with administrator rights)"
                .into(),
            unit: "fps".into(),
            range: [0.0, 240.0],
        },
        SignalDesc {
            name: FPS_LOW_01_SIGNAL.into(),
            description: "0.1 % low of the app in front: the frame rate of its slowest 0.1 % of frames in \
                          the last 10 seconds"
                .into(),
            unit: "fps".into(),
            range: [0.0, 240.0],
        },
    ]
}

/* ───────────────────────── Settings and API ───────────────────────── */

/// Programs Candela knows as games: those of the automatic profile rules that count
/// as games ([`candela_games::AutoProfileRule::is_game`]).
fn known_programs(state: &AppState) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for r in lock(&state.config).games.auto_profiles.iter().filter(|r| r.is_game()) {
        let p = r.process.trim();
        if !p.is_empty() && !out.iter().any(|x| same_program(x, p)) {
            out.push(p.to_string());
        }
    }
    out
}

/// `GET /api/osd` without the monitors. The window in front and the known
/// programs only for this PC (`local`), like `GET /api/processes`.
fn view(state: &AppState, monitors: Vec<candela_osd::MonitorInfo>, local: bool) -> Value {
    let (cfg, lang) = {
        let cfg = lock(&state.config);
        (cfg.osd.clone(), Lang::of_screen(&cfg))
    };
    let overlay = lock(&state.osd.overlay)
        .as_ref()
        .map(Overlay::status)
        .unwrap_or_default();
    let key = crate::hotkeys::display_key(state);
    let hotkey_error = Hotkey::parse(&cfg.hotkey).err().or(key.error);
    let preview = state.osd.previewing();
    let measuring = state.osd.frame_helper.is_running();
    let reading = lock(&state.osd.frames).clone().unwrap_or_default();
    let mut frame_rate = json!(reading);
    frame_rate["measuring"] = json!(measuring);
    if !candela_osd::SUPPORTED {
        frame_rate["problem"] = json!(candela_osd::NOT_SUPPORTED);
    }
    if !local {
        // Which program is measured is this PC's business, like the window in front.
        frame_rate["pid"] = Value::Null;
        frame_rate["process"] = Value::Null;
    }
    let metrics: Vec<Value> = DEFS
        .iter()
        .map(|d| {
            let mut m = json!({ "id": d.id, "group": d.group, "name": d.name, "description": d.description, "unit": d.unit });
            // The label of the row it starts; the frame-time graph has none.
            m["row"] = (d.metric != Metric::FrameGraph).then(|| row_of(d, lang)).into();
            m
        })
        .collect();
    // Only for this PC's page (it offers the program in front for the lists).
    let front = local
        .then(|| foreground(state, true))
        .flatten()
        .map(|f| json!({ "process": f.process, "fullscreen": f.fullscreen }));
    json!({
        "supported": candela_osd::SUPPORTED,
        "note": (!candela_osd::SUPPORTED).then_some(candela_osd::NOT_SUPPORTED),
        "settings": cfg,
        "status": {
            "running": overlay.running,
            "shown": overlay.shown,
            "layers": overlay.layers,
            "hidden_by_hotkey": overlay.running && overlay.hidden,
            "waiting": overlay.running && cfg.enabled && state.osd.waiting.load(Ordering::Relaxed),
            "preview_s": preview.map(|d| (d.as_secs_f64() * 10.0).round() / 10.0),
            "hotkey": key.registered,
            "hotkey_sign": key.sign,
            "hotkey_error": hotkey_error,
            "error": overlay.error,
        },
        "foreground": front,
        "frame_rate": frame_rate,
        "metrics": metrics,
        "signals": signal_catalog(),
        "monitors": monitors,
        "known_programs": if local { known_programs(state) } else { Vec::new() },
        "volume_supported": candela_audio::volume_supported(),
        "media_supported": candela_audio::media_supported(),
        "windows_notifications": state.osd.notifications.view(&cfg),
        "limits": {
            "layers": MAX_LAYERS, "groups": MAX_GROUPS, "metrics": MAX_METRICS, "offset": MAX_OFFSET,
            "gap": MAX_GAP, "refresh_ms": [MIN_REFRESH_MS, MAX_REFRESH_MS],
        },
    })
}

/// `GET /api/osd`: the settings, what the OSD is doing, the window in front, the
/// frame rate, the built-in metrics and the monitors.
pub async fn get_osd(State(s): St, peer: Option<Peer>) -> ApiResult {
    let local = from_this_pc(peer).is_ok();
    Ok(Json(blocking(move || view(&s, candela_osd::monitors(), local)).await?))
}

/// `PUT /api/osd`: changes the settings given (others keep their values; `null`
/// restores a default) and applies them. From this PC only: it puts windows on
/// this PC's screen and takes a key from every program.
pub async fn put_osd(
    State(s): St,
    peer: Option<Peer>,
    ApiJson(body): ApiJson<Map<String, Value>>,
) -> ApiResult {
    from_this_pc(peer)?;
    // Read, checked and written under one lock: two changes at the same moment both stay.
    let (new_key, changed) = {
        let mut cfg = lock(&s.config);
        let current = cfg.osd.clone();
        let next = patched(&current, body).map_err(ApiError::bad)?;
        let new_key = next.hotkey != current.hotkey;
        if new_key {
            crate::hotkeys::free_for_display(&cfg, &next.hotkey).map_err(ApiError::bad)?;
        }
        // One a layer had before stays, also when it is gone (another is played instead).
        let had = |sound: &str| current.layers.iter().any(|l| l.sound == sound);
        if let Some(l) = next.layers.iter().find(|l| !had(&l.sound) && !s.sounds.exists(&l.sound)) {
            return Err(ApiError::bad(format!("{}: there is no sound {:?}", l.name, l.sound)));
        }
        let changed = next != current;
        cfg.osd = next;
        (new_key, changed)
    };
    if changed {
        s.save_config();
    }
    let now = blocking(move || {
        apply(&s);
        if new_key {
            // Hidden with the key before, it would stay out of reach.
            if let Some(overlay) = lock(&s.osd.overlay).as_ref() {
                overlay.unhide();
            }
        }
        crate::hotkeys::settle(&s);
        view(&s, candela_osd::monitors(), true)
    });
    Ok(Json(now.await?))
}

#[derive(Debug, Default, Deserialize)]
struct PreviewRequest {
    #[serde(default)]
    seconds: Option<u64>,
    /// Show it as over this program (its groups and layers only).
    #[serde(default)]
    program: Option<String>,
}

/// `POST /api/osd/preview` (optionally `{"seconds": 6}`): shows every layer that
/// is on for a few seconds, even while the OSD is off, hidden or waiting. From
/// this PC only.
pub async fn preview_osd(State(s): St, peer: Option<Peer>, body: Bytes) -> ApiResult {
    from_this_pc(peer)?;
    let req: PreviewRequest = if body.iter().all(u8::is_ascii_whitespace) {
        PreviewRequest::default()
    } else {
        serde_json::from_slice(&body)
            .map_err(|e| ApiError::bad(format!("not a preview request: {e}")))?
    };
    if !candela_osd::SUPPORTED {
        return Err(ApiError::bad(candela_osd::NOT_SUPPORTED));
    }
    let seconds = req.seconds.unwrap_or(PREVIEW_S).clamp(1, PREVIEW_MAX_S);
    let program = req.program.map(|p| p.trim().to_string()).filter(|p| !p.is_empty());
    if program.as_ref().is_some_and(|p| p.chars().count() > 64 || p.contains(['/', '\\'])) {
        return Err(ApiError::bad("program: a program's file name, such as \"cs2.exe\""));
    }
    let st = Arc::clone(&s);
    let answer = json!({ "ok": true, "seconds": seconds, "program": program });
    blocking(move || preview(&st, seconds, program)).await?;
    Ok(Json(answer))
}

#[derive(Debug, Default, Deserialize)]
pub struct PictureQuery {
    /// On top of the layer's own size (the page's zoom times the screen's pixel
    /// ratio).
    #[serde(default)]
    scale: Option<f32>,
    /// A group: only the layers that show over this program.
    #[serde(default)]
    program: Option<String>,
}

/// A picture for the page: the PNG, its size at 100 % and where each layer is
/// in it (at 100 %).
pub(crate) struct Picture {
    pub png: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub parts: Vec<candela_osd::Part>,
}

/// Draws `scene` at `natural` (the layer's or group's size) times `scale` (the
/// page's).
fn draw_picture(scene: &Scene, natural: f32, scale: f32) -> Option<Picture> {
    let mut font = candela_lcd::render::text::Font::embedded();
    let at_100 = candela_osd::scene::lay_out_scene(scene, &font, natural);
    let (_, pm) = candela_osd::scene::draw_scene(scene, &mut font, natural * scale)?;
    let frame = candela_lcd::Frame::from_rgba(pm.width(), pm.height(), candela_osd::render::straight_rgba(&pm))?;
    Some(Picture {
        png: candela_lcd::encode::encode_png_rgba(&frame, 1),
        width: at_100.width,
        height: at_100.height,
        parts: at_100.parts,
    })
}

/// A layer drawn on its own as the overlay draws it. `local`: asked from this PC.
pub(crate) fn picture(state: &Arc<AppState>, id: &str, scale: f32, local: bool) -> Option<Picture> {
    let cfg = lock(&state.config).osd.clone();
    let layer = cfg.layers.iter().find(|l| l.id == id)?;
    let scene = layer_scene(state, &cfg, layer, Want::Picture { local })?;
    draw_picture(&scene, layer.scale, scale)
}

/// A group drawn as the overlay draws it: its layers and sub-groups that are on
/// (and show over `program`, when given). Without any, a note says so. A
/// sub-group is drawn as it looks in its main group.
pub(crate) fn group_picture(
    state: &Arc<AppState>,
    id: &str,
    scale: f32,
    local: bool,
    program: Option<&str>,
) -> Option<Picture> {
    let cfg = lock(&state.config).osd.clone();
    let g = cfg.group(id)?;
    let as_if = program.map(as_over);
    let game = in_game(state, &cfg, as_if.as_ref());
    let mut scene = group_scene(&cfg, g, &mut |l| {
        if !l.enabled || (as_if.is_some() && !layer_shows_over(&cfg, l, as_if.as_ref(), game)) {
            return None;
        }
        member(state, &cfg, l, Want::Picture { local })
    });
    if scene.members.is_empty() {
        let text = if program.is_some() { &words::NONE_SHOWS_HERE } else { &words::NO_LAYER_YET };
        let text = Lang::of_screen(&lock(&state.config)).of_text(text);
        let block = Block { rows: vec![Row::new("", Content::Note(text.into()))], ..Block::default() };
        let backdrop = if scene.stack.backdrop.is_some() { candela_osd::Backdrop::bare() } else { candela_osd::Backdrop::plate() };
        scene.members.push(Member { opacity: 0.8, ..Member::layer(String::new(), block, 1.0, 1.0, backdrop) });
    }
    draw_picture(&scene, g.scale, scale)
}

/// The answer with a picture: the PNG, its size at 100 % in `X-Candela-Size`
/// (`240x88`) and, for a group, each layer's place in `X-Candela-Parts`
/// (`id x y width height`, `;` between them).
fn picture_response(p: Picture) -> Response {
    let parts = p
        .parts
        .iter()
        .filter(|x| !x.key.is_empty())
        .map(|x| format!("{} {} {} {} {}", x.key, x.x, x.y, x.width, x.height))
        .collect::<Vec<_>>()
        .join(";");
    (
        [
            (header::CONTENT_TYPE, "image/png".to_string()),
            (header::CACHE_CONTROL, "no-store".to_string()),
            (header::HeaderName::from_static("x-candela-size"), format!("{}x{}", p.width, p.height)),
            (header::HeaderName::from_static("x-candela-parts"), parts),
        ],
        p.png,
    )
        .into_response()
}

fn picture_scale(q: &PictureQuery) -> f32 {
    q.scale
        .filter(|v| v.is_finite())
        .unwrap_or(1.0)
        .clamp(PICTURE_SCALE.0, PICTURE_SCALE.1)
}

/// `GET /api/osd/layers/{id}/picture?scale=2`: the layer as the overlay would
/// draw it now (a layer that shows on change: as it would look; nothing playing:
/// a sample), as a PNG with its size at 100 % in `X-Candela-Size` (`240x88`).
/// Opacity isn't applied: the page does that. Also where there is no overlay.
/// Only asked from this PC does a frame-rate item start measuring it.
pub async fn layer_picture(
    State(s): St,
    peer: Option<Peer>,
    Path(id): Path<String>,
    Query(q): Query<PictureQuery>,
) -> Result<Response, ApiError> {
    let scale = picture_scale(&q);
    let local = from_this_pc(peer).is_ok();
    let st = Arc::clone(&s);
    let lookup = id.clone();
    let Some(p) = blocking(move || picture(&st, &lookup, scale, local)).await? else {
        return Err(ApiError::not_found(format!("no OSD layer {id:?}")));
    };
    Ok(picture_response(p))
}

/// `GET /api/osd/groups/{id}/picture?scale=2&program=cs2.exe`: the group as the
/// overlay would draw it now, its layers that are on (with `program`: those that
/// show over it), with each layer's place in `X-Candela-Parts`.
pub async fn group_picture_get(
    State(s): St,
    peer: Option<Peer>,
    Path(id): Path<String>,
    Query(q): Query<PictureQuery>,
) -> Result<Response, ApiError> {
    let scale = picture_scale(&q);
    let local = from_this_pc(peer).is_ok();
    let program = q.program.map(|p| p.trim().to_string()).filter(|p| !p.is_empty());
    let st = Arc::clone(&s);
    let lookup = id.clone();
    let Some(p) = blocking(move || group_picture(&st, &lookup, scale, local, program.as_deref())).await? else {
        return Err(ApiError::not_found(format!("no OSD group {id:?}")));
    };
    Ok(picture_response(p))
}

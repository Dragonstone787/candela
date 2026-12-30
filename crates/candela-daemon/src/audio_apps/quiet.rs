//! Quieter music while someone talks in voice chat: programs tagged Music fade
//! down to a share of their own level while a program tagged Chat plays a voice,
//! and back up when it is quiet again.
//!
//! - **Who talks** is told by how loud the Chat programs play (Windows' meter of
//!   their sound; nothing is recorded, and the user's own voice isn't in it):
//!   louder than [`LOUD`] twice within [`GAP`] is talk, so a single click isn't,
//!   and [`HOLD`] without a sound ends it, so the music stays down between words.
//! - **When:** only while a Chat program and a Music program both play. Nothing
//!   is read otherwise. ChatMix itself may be off.
//! - **The level** goes through ChatMix's journal ([`super::chatmix`]): put back
//!   when this is turned off, the call ends, the service stops or after a crash.
//!   Music programs in an audio mix's channel are left alone, as under ChatMix.
//!
//! Windows and the demo; PulseAudio's `pactl` can't tell how loud a program
//! plays.

use super::chatmix::{self, Want};
use super::{Inner, Tag, run_steps};
use crate::state::{AppState, lock};
use candela_audio::apps::{AppAudio, AppsSnapshot, HeldApps};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// How loud a voice at least is, of full scale (−40 dB): over a room's noise in
/// an open microphone, under quiet speech.
const LOUD: f32 = 0.01;
/// Two loud moments this close belong together.
const GAP: Duration = Duration::from_millis(350);
/// Silence this long ends the talk.
const HOLD: Duration = Duration::from_millis(1300);
/// How often the Chat programs are listened to.
const LISTEN: Duration = Duration::from_millis(100);
/// How often the level moves during a fade.
const STEP: Duration = Duration::from_millis(40);
/// A fade from full to silence, and from silence to full.
const DOWN: Duration = Duration::from_millis(400);
const UP: Duration = Duration::from_millis(1500);
/// The programs are held again at least this often (a program may open more
/// sound without the list showing it).
const HOLD_AGAIN: Duration = Duration::from_secs(10);
/// A Chat program this quiet isn't heard, so nobody needs the music down for it.
const HEARD: f32 = 0.02;

/// The settings (`audio_apps.chatmix.quiet_music`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct QuietMusic {
    pub enabled: bool,
    /// How loud the music plays meanwhile, 0..=100 % of its own level.
    pub level: u8,
}

impl Default for QuietMusic {
    fn default() -> Self {
        QuietMusic { enabled: false, level: 30 }
    }
}

impl QuietMusic {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    fn share(&self) -> f32 {
        f32::from(self.level.min(100)) / 100.0
    }
}

/// The music now, as the routes show it and ChatMix's levels are worked out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Now {
    /// The Music programs are held at their levels: a call and music play.
    pub on: bool,
    /// Someone talks.
    pub talking: bool,
    /// How loud the music plays, 0..1 of its own level.
    pub share: f32,
}

impl Default for Now {
    fn default() -> Self {
        Now { on: false, talking: false, share: 1.0 }
    }
}

impl Now {
    /// What a Music program is to play at (`None`: nothing asks for a level).
    pub fn want(&self, cfg: QuietMusic) -> Option<Want> {
        self.on.then(|| Want { share: self.share, low: Some(cfg.share().min(self.share)) })
    }
}

/// Whether someone talks, from how loud it is.
#[derive(Debug, Default)]
struct Voice {
    /// The last loud moment, and whether the one before it was close.
    loud: Option<Instant>,
    talking: bool,
}

impl Voice {
    fn hears(&mut self, now: Instant, peak: f32) -> bool {
        if peak >= LOUD {
            if self.loud.is_some_and(|t| now.duration_since(t) <= GAP) {
                self.talking = true;
            }
            self.loud = Some(now);
        } else if self.loud.is_none_or(|t| now.duration_since(t) >= HOLD) {
            self.talking = false;
        }
        self.talking
    }
}

/// `share` moved towards `to` by what `passed` allows.
fn faded(share: f32, to: f32, passed: Duration) -> f32 {
    let part = |whole: Duration| passed.as_secs_f32() / whole.as_secs_f32();
    if to < share { (share - part(DOWN)).max(to) } else { (share + part(UP)).min(to) }
}

/// The programs watched: which, and what tells that they have to be held again.
#[derive(Clone, Debug, Default, PartialEq)]
struct Programs {
    chat: Vec<String>,
    music: Vec<String>,
    sound: Vec<(Vec<u32>, Vec<String>)>,
}

struct Held {
    programs: Programs,
    at: Instant,
    apps: Box<dyn HeldApps>,
}

/// The thread's part: the programs held and what is heard of them.
#[derive(Default)]
pub struct Watch {
    held: Option<Held>,
    voice: Voice,
    stepped: Option<Instant>,
    /// The call or the music ended, or this was turned off: back up, then done.
    ending: bool,
}

/// The Chat programs that can be heard and the Music programs playing now.
fn programs(cfg: &super::AudioAppsConfig, snap: &AppsSnapshot, mixed: &[String]) -> Programs {
    let mut out = Programs::default();
    for a in snap.apps.iter().filter(|a| a.playing && !a.muted) {
        match cfg.programs.get(&a.exe).and_then(|p| p.tag) {
            Some(Tag::Chat) if a.volume >= HEARD => out.chat.push(a.exe.clone()),
            Some(Tag::Music) if !mixed.contains(&a.exe) => out.music.push(a.exe.clone()),
            _ => continue,
        }
        out.sound.push((a.handles.clone(), a.plays_on.clone()));
    }
    out
}

impl Watch {
    /// The Music programs whose level follows the talk now.
    pub(super) fn music(&self) -> &[String] {
        self.held.as_ref().map_or(&[], |h| &h.programs.music)
    }

    /// After the programs were listed: starts watching, holds them again where
    /// they changed, or ends.
    pub(super) fn look(&mut self, cfg: &super::AudioAppsConfig, snap: &AppsSnapshot, mixed: &[String], backend: &mut dyn AppAudio, inner: &mut Inner) {
        let quiet = cfg.chatmix.quiet_music;
        let now = programs(cfg, snap, mixed);
        if !quiet.enabled || !backend.can_hold() || now.chat.is_empty() || now.music.is_empty() {
            self.ending = self.held.is_some();
            return;
        }
        self.ending = false;
        if self.held.as_ref().is_some_and(|h| h.programs == now && h.at.elapsed() < HOLD_AGAIN) {
            return;
        }
        let exes: Vec<String> = now.chat.iter().chain(&now.music).cloned().collect();
        match backend.hold(&exes) {
            Ok(apps) => {
                self.held = Some(Held { programs: now, at: Instant::now(), apps });
                inner.quiet.on = true;
            }
            Err(e) => {
                inner.problem(format!("listening for talk: {e}"));
                self.ending = self.held.is_some();
            }
        }
    }

    /// Listens once and moves the music's level where it has to; how long until
    /// the next time (`None`: nothing is watched).
    pub(super) fn step(&mut self, state: &AppState) -> Option<Duration> {
        let held = self.held.as_mut()?;
        let now = Instant::now();
        // Woken early (a setting changed): not yet.
        let passed = self.stepped.map_or(STEP, |t| now.duration_since(t));
        if passed < STEP {
            return Some(STEP - passed);
        }
        self.stepped = Some(now);
        let cfg = lock(&state.config).audio_apps.chatmix.quiet_music;
        let ending = self.ending || !cfg.enabled;
        let peak = if ending { 0.0 } else { held.programs.chat.iter().map(|exe| held.apps.peak(exe)).fold(0.0, f32::max) };
        let talking = self.voice.hears(now, peak) && !ending;
        let to = if talking { cfg.share() } else { 1.0 };

        let mut inner = lock(&state.audio_apps.inner);
        if inner.stopped {
            return None;
        }
        inner.quiet.talking = talking;
        let share = faded(inner.quiet.share, to, passed.min(LISTEN));
        if share != inner.quiet.share {
            inner.quiet.share = share;
            let want = inner.quiet.want(cfg)?;
            let music = &held.programs.music;
            let levels: Vec<_> = music.iter().filter_map(|exe| Some((exe.as_str(), held.apps.volume(exe)?))).collect();
            let wanted: BTreeMap<String, Want> = music.iter().map(|exe| (exe.clone(), want)).collect();
            let steps = chatmix::plan(&inner.journal, levels, &wanted);
            run_steps(&mut |exe, to| held.apps.set_volume(exe, to), &mut inner, steps);
            inner.look = None;
        }
        if inner.quiet.share != to {
            return Some(STEP);
        }
        if ending {
            // Back at their own level: the next look forgets them.
            inner.quiet = Now::default();
            drop(inner);
            *self = Watch::default();
            return None;
        }
        Some(LISTEN)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn talk_starts_with_the_second_sound_and_ends_after_a_pause() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut v = Voice::default();
        assert!(!v.hears(at(0), 0.0));
        assert!(!v.hears(at(100), 0.3), "one sound may be a click");
        assert!(!v.hears(at(700), 0.3), "too long ago to belong together");
        assert!(!v.hears(at(800), 0.005), "noise");
        assert!(v.hears(at(900), 0.05));
        assert!(v.hears(at(1500), 0.0), "between words");
        assert!(v.hears(at(2100), 0.0));
        assert!(!v.hears(at(2200), 0.0), "over");
        assert!(!v.hears(at(2300), 0.1));
        assert!(v.hears(at(2400), 0.1), "and again");
    }

    #[test]
    fn fades_down_faster_than_up_and_stops_where_it_should() {
        assert_eq!(faded(1.0, 0.3, DOWN), 0.3);
        assert_eq!(faded(1.0, 0.0, DOWN / 2), 0.5);
        assert_eq!(faded(0.0, 1.0, UP / 2), 0.5);
        assert_eq!(faded(0.3, 1.0, UP), 1.0);
        assert_eq!(faded(0.3, 0.3, STEP), 0.3);
        assert_eq!(faded(0.2, 0.5, UP), 0.5, "the level set higher meanwhile");
    }

    #[test]
    fn only_chat_that_is_heard_and_music_that_plays_count() {
        let mut demo = candela_audio::apps::open(candela_audio::DeviceSource::Demo);
        let mut cfg = super::super::AudioAppsConfig::default();
        let mut tag = |exe: &str, tag| cfg.programs.insert(exe.into(), super::super::ProgramPrefs { tag: Some(tag), ..Default::default() });
        tag("aces.exe", Tag::Chat);
        tag("spotify.exe", Tag::Music);
        tag("firefox.exe", Tag::Music);
        let snap = demo.snapshot().unwrap();
        let p = programs(&cfg, &snap, &[]);
        assert_eq!((p.chat.as_slice(), p.music.as_slice()), (&["aces.exe".to_string()][..], &["spotify.exe".to_string()][..]), "Firefox plays nothing");
        assert!(programs(&cfg, &snap, &["spotify.exe".into()]).music.is_empty(), "in an audio mix");
        demo.set_volume("aces.exe", candela_audio::mixes::Volume { level: 0.0, muted: false }).unwrap();
        assert!(programs(&cfg, &demo.snapshot().unwrap(), &[]).chat.is_empty(), "turned down to nothing");
    }

    #[test]
    fn the_settings_have_their_defaults() {
        let q: QuietMusic = serde_json::from_str("{}").unwrap();
        assert!(q.is_default() && q.level == 30);
        assert_eq!(QuietMusic { enabled: true, level: 200 }.share(), 1.0);
        assert_eq!(Now::default().want(q), None);
        let now = Now { on: true, talking: false, share: 1.0 };
        assert_eq!(now.want(q), Some(Want { share: 1.0, low: Some(0.3) }));
    }
}

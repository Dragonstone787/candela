//! Sounds for alerts and for messages on the on-screen display: Candela's own
//! ([`built_in`]), the user's, kept in `sounds/` beside the settings, and the one
//! Windows has for notifications.
//!
//! Windows lets a program like Candela, which comes without an app package, choose
//! only among its own notification sounds, and keeps quiet in games and in Do Not
//! Disturb. So the service plays these itself, on the default output, and the
//! notification that goes with one stays silent. Windows' own sound comes with that
//! notification; for a message Windows holds back, the service plays it too.
//!
//! The page turns whatever the user picks (an MP3, say) into a WAV file; what comes
//! in is read, made as loud as the other sounds and written again ([`wav`]). Each is
//! one file, `<id>.wav`, with its name inside. Ids are 16 random hex digits, so a
//! rule names a sound by its id; a rule whose sound is gone plays the first of
//! Candela's own instead: an alert is never silent by mistake.

mod api;
mod built_in;
mod play;
mod wav;
#[cfg(windows)]
mod win;

pub use api::routes;

use crate::state::lock;
use built_in::BUILT_IN;
use candela_games::files;
use play::{Output, Player};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use wav::{Clip, Head};

/// What a setting says for the sound Windows has for notifications, and for none.
pub const WINDOWS: &str = "windows";
pub const NONE: &str = "none";
/// The volume of a new rule's sound, in percent.
pub const VOLUME: u8 = 80;
/// The longest sound, in seconds.
pub const MAX_SECONDS: u32 = 15;
/// Most sounds of the user's, and most bytes they take on disk together: a backup of
/// the setup holds them all.
pub const MAX_SOUNDS: usize = 50;
pub const MAX_STORED: u64 = 24 << 20;
/// The largest file: [`MAX_SECONDS`] of two channels at 48 kHz.
pub const MAX_FILE: u64 = 3 << 20;
/// The longest name kept, and the longest a setting may hold, in characters.
const MAX_NAME: usize = 60;
pub const MAX_ID: usize = 32;

/// Whether `id` is shaped like the id of a sound of the user's (16 lowercase hex
/// digits). Anything else is never looked up on disk.
pub fn valid_id(id: &str) -> bool {
    id.len() == 16 && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Reads the sound a setting names.
pub fn setting<'de, D: Deserializer<'de>>(from: D) -> Result<String, D::Error> {
    String::deserialize(from).map(built_in::now)
}

/// Whether `bytes`, a setup file's, is a sound that can be kept as `id`.
pub fn check_file(id: &str, bytes: &[u8]) -> Result<(), String> {
    if !valid_id(id) {
        return Err("the name is not a sound's id".into());
    }
    Head::read(bytes, bytes.len() as u64).map(drop)
}

/// A sound of the user's.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SoundInfo {
    pub id: String,
    pub name: String,
    pub seconds: f32,
    /// The size of its file.
    pub bytes: u64,
}

/// Why a sound was not kept.
#[derive(Clone, Debug, PartialEq)]
pub enum AddError {
    /// Not a file Candela reads, too long, or silent.
    Sound(String),
    /// Too many sounds or bytes kept already.
    Full(String),
    /// Writing failed.
    Io(String),
}

impl std::fmt::Display for AddError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (Self::Sound(why) | Self::Full(why) | Self::Io(why)) = self;
        f.write_str(why)
    }
}

/// The user's sounds, and what plays now.
pub struct Sounds {
    dir: PathBuf,
    /// One change at a time: the limits count what is there.
    writing: Mutex<()>,
    player: Player,
    /// Sounds a setting names that aren't there, so that is logged once.
    missed: Mutex<HashSet<String>>,
    /// What was played, by sound and volume.
    #[cfg(test)]
    pub played: Mutex<Vec<(String, u8)>>,
}

impl Sounds {
    /// Keeps them beside the settings at `config_path`. `demo`: where Candela can't
    /// play sounds, it pretends to.
    pub fn new(config_path: &Path, demo: bool) -> Self {
        Self {
            dir: config_path.parent().unwrap_or(Path::new(".")).join("sounds"),
            writing: Mutex::new(()),
            player: Player::new(Output::new(demo)),
            missed: Mutex::default(),
            #[cfg(test)]
            played: Mutex::default(),
        }
    }

    /// Whether Candela can play sounds here.
    pub fn supported(&self) -> bool {
        self.player.supported()
    }

    fn path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.wav"))
    }

    /// The user's sounds, by name.
    pub fn list(&self) -> Vec<SoundInfo> {
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut out: Vec<SoundInfo> = entries
            .flatten()
            .filter_map(|e| self.get(e.file_name().to_str()?.strip_suffix(".wav")?))
            .collect();
        out.sort_by_cached_key(|s| (s.name.to_lowercase(), s.id.clone()));
        out
    }

    /// Sound `id` of the user's, if it is there and can be read.
    pub fn get(&self, id: &str) -> Option<SoundInfo> {
        use std::io::Read;
        if !valid_id(id) {
            return None;
        }
        let file = files::open(&self.path(id)).ok()?;
        let bytes = file.metadata().ok()?.len();
        let mut start = Vec::with_capacity(wav::HEAD);
        file.take(wav::HEAD as u64).read_to_end(&mut start).ok()?;
        let head = Head::read(&start, bytes).ok()?;
        Some(SoundInfo { id: id.into(), name: clean_name(&head.name), seconds: head.seconds(), bytes })
    }

    /// Whether a setting may name `sound`: one of Candela's or a kept one, Windows'
    /// own, or none.
    pub fn exists(&self, sound: &str) -> bool {
        [WINDOWS, NONE].contains(&sound) || built_in::find(sound).is_some() || self.get(sound).is_some()
    }

    /// Reads the WAV file `bytes` and keeps its sound as `name` (its file name, say).
    pub fn add(&self, name: &str, bytes: &[u8]) -> Result<SoundInfo, AddError> {
        let (clip, _) = Clip::read(bytes).map_err(AddError::Sound)?;
        self.keep(None, name, clip)
    }

    /// Keeps the sound of a setup file as `id`, in place of one of that id.
    pub fn put(&self, id: &str, bytes: &[u8]) -> Result<SoundInfo, AddError> {
        if !valid_id(id) {
            return Err(AddError::Sound(format!("{id:?} is not a sound's id")));
        }
        let (clip, name) = Clip::read(bytes).map_err(AddError::Sound)?;
        self.keep(Some(id), &name, clip)
    }

    fn keep(&self, id: Option<&str>, name: &str, clip: Clip) -> Result<SoundInfo, AddError> {
        let clip = clip.evened().ok_or_else(|| AddError::Sound("there is nothing to hear in it".into()))?;
        let name = clean_name(name);
        let file = clip.file(&name);
        let _one = lock(&self.writing);
        // One of the same id is replaced: it doesn't count.
        let kept: Vec<SoundInfo> = self.list().into_iter().filter(|s| Some(s.id.as_str()) != id).collect();
        if kept.len() >= MAX_SOUNDS {
            return Err(AddError::Full(format!("Candela keeps at most {MAX_SOUNDS} sounds: delete some first")));
        }
        if kept.iter().map(|s| s.bytes).sum::<u64>() + file.len() as u64 > MAX_STORED {
            let most = MAX_STORED >> 20;
            return Err(AddError::Full(format!("Candela keeps at most {most} MB of sounds: delete some first")));
        }
        let id = match id {
            Some(id) => id.to_string(),
            None => self.new_id().map_err(AddError::Io)?,
        };
        let io = |e: std::io::Error| AddError::Io(format!("saving the sound: {e}"));
        files::check_dir(&self.dir).map_err(io)?;
        files::write(&self.path(&id), &file).map_err(io)?;
        lock(&self.missed).remove(&id);
        Ok(SoundInfo { id, name, seconds: clip.seconds(), bytes: file.len() as u64 })
    }

    /// Deletes sound `id`; `false` when there is none.
    pub fn remove(&self, id: &str) -> std::io::Result<bool> {
        let _one = lock(&self.writing);
        if !valid_id(id) || !self.path(id).is_file() {
            return Ok(false);
        }
        files::remove(&self.path(id))?;
        Ok(true)
    }

    /// A new id no sound has.
    fn new_id(&self) -> Result<String, String> {
        for _ in 0..8 {
            let mut bytes = [0u8; 8];
            getrandom::fill(&mut bytes).map_err(|e| format!("no random numbers for a sound's id: {e}"))?;
            let id: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
            if !self.path(&id).exists() {
                return Ok(id);
            }
        }
        Err("no free id for the sound".into())
    }

    /// Plays `sound` at `volume` percent, without waiting for it.
    pub fn play(self: &Arc<Self>, sound: &str, volume: u8) {
        if sound == NONE || !self.supported() {
            return;
        }
        #[cfg(test)]
        lock(&self.played).push((sound.to_string(), volume));
        let Some(turn) = self.player.turn(sound, false) else {
            return;
        };
        let (sounds, name) = (Arc::clone(self), sound.to_string());
        let started = std::thread::Builder::new().name("sound".into()).spawn(move || {
            let played = sounds.with_clip(&name, true, |clip| turn.play(clip, volume.clamp(1, 100)));
            if let Err(e) = played {
                tracing::warn!("a sound couldn't be played: {e}");
            }
        });
        if let Err(e) = started {
            tracing::warn!("a sound couldn't be played: {e}");
        }
    }

    /// Plays `sound` for the page, until it is over or another is tried: whether it
    /// was played to its end.
    pub fn try_out(&self, sound: &str, volume: u8) -> Result<bool, String> {
        let turn = self.player.turn(sound, true).ok_or("Candela is stopping")?;
        self.with_clip(sound, false, |clip| turn.play(clip, volume.clamp(1, 100)))?;
        Ok(!turn.stopped())
    }

    /// Stops the sound the page tries out.
    pub fn stop_trying(&self) {
        self.player.stop_trial();
    }

    /// Candela is stopping: so do the sounds.
    pub fn shutdown(&self) {
        self.player.close();
    }

    /// Hands `play` the sound; one that isn't there is an error, or (`stand_in`)
    /// another is played in its place.
    fn with_clip(&self, sound: &str, stand_in: bool, play: impl FnOnce(&Clip) -> Result<(), String>) -> Result<(), String> {
        if let Some(b) = built_in::find(sound) {
            return play(&b.clip()?);
        }
        match self.read(sound) {
            Ok(Some(clip)) => play(&clip),
            // Windows' own is turned off: it would be silent too.
            Ok(None) if stand_in => Ok(()),
            Ok(None) => Err("Windows’ sound settings have no sound for notifications".into()),
            Err(e) if stand_in => {
                let instead = &BUILT_IN[0];
                if lock(&self.missed).insert(sound.to_string()) {
                    tracing::warn!("the sound {sound:?} can't be played ({e}): {} instead", instead.name);
                }
                play(&instead.clip()?)
            }
            Err(e) => Err(e),
        }
    }

    /// Reads one of the user's sounds, or Windows' own (`None`: it has none).
    fn read(&self, sound: &str) -> Result<Option<Clip>, String> {
        #[cfg(windows)]
        if sound == WINDOWS {
            return win::notification();
        }
        // Where Candela only pretends to play, so is this one.
        #[cfg(not(windows))]
        if sound == WINDOWS {
            return BUILT_IN[0].clip().map(Some);
        }
        if !valid_id(sound) {
            return Err("there is no such sound".into());
        }
        let bytes = files::read(&self.path(sound), MAX_FILE).map_err(|e| e.to_string())?;
        Clip::read(&bytes).map(|(clip, _)| Some(clip))
    }
}

/// A sound's name as kept: the file name without its folder and extension, no
/// control characters, at most [`MAX_NAME`] characters; "Sound" when nothing is left.
fn clean_name(name: &str) -> String {
    const KINDS: [&str; 10] = ["wav", "mp3", "m4a", "aac", "ogg", "oga", "opus", "flac", "weba", "webm"];
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let stem = match base.rsplit_once('.') {
        Some((stem, ext)) if KINDS.contains(&ext.to_lowercase().as_str()) => stem,
        _ => base,
    };
    let clean: String = stem.chars().filter(|c| !c.is_control()).take(MAX_NAME).collect();
    let clean = clean.trim();
    if clean.is_empty() { "Sound".into() } else { clean.into() }
}

#[cfg(test)]
mod tests;

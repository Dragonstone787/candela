//! The journal of the Windows session levels Candela changed (section 7.6 of
//! docs/protocols/windows-audio-mixes.md). A program's session level is its
//! monitor level in the default mode (option A), and Windows keeps it for the
//! program's next run, so every change is written here first: which program,
//! which session, on which output, what was there before and what Candela set.
//!
//! Putting back: when a program's channel goes, when Candela stops, at the next
//! start after a crash and when Candela is uninstalled, each journaled session
//! gets its old level and mute back, but only while it still has what Candela
//! set; if the user changed it since, the user's level stays. A program that
//! isn't running can't be reached (a session exists only while it runs): its
//! entry stays until it runs again.
//!
//! The file lives in Candela's own settings folder. Nothing here touches
//! Windows: [`restore`] works through [`Sessions`], which the Windows backend
//! implements and the tests fake.

use super::levels::SAME_LEVEL;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The journal's file name, in Candela's settings folder.
pub const FILE_NAME: &str = "audio-mixes-journal.json";
/// The file layout's version.
const VERSION: u32 = 1;
/// The most entries kept (a program per channel, a few outputs each).
const MAX_ENTRIES: usize = 512;

/// A session's level and mute.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Volume {
    pub level: f32,
    pub muted: bool,
}

impl Volume {
    pub fn new(level: f32, muted: bool) -> Volume {
        Volume { level, muted }
    }

    /// The same level and mute, give or take [`SAME_LEVEL`].
    pub fn same(self, other: Volume) -> bool {
        self.muted == other.muted && (self.level - other.level).abs() <= SAME_LEVEL
    }
}

/// One session Candela changed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// The program file, lower case (`spotify.exe`).
    pub exe: String,
    /// Windows' session identifier: the same for the program across runs.
    pub session: String,
    /// The output (render endpoint) the session is on.
    pub endpoint: String,
    /// Its level and mute before Candela's first change.
    pub before: Volume,
    /// What Candela set last.
    pub set: Volume,
}

impl Entry {
    fn is(&self, endpoint: &str, session: &str) -> bool {
        self.endpoint == endpoint && self.session == session
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Stored {
    version: u32,
    entries: Vec<Entry>,
}

/// The journal: in a file, or (demo mode, tests) only in memory.
#[derive(Debug, Default)]
pub struct Journal {
    path: Option<PathBuf>,
    entries: Vec<Entry>,
}

impl Journal {
    /// The journal in `path`: empty when the file isn't there. A file that can't
    /// be read is set aside (`.bad`) rather than overwritten, and logged.
    pub fn open(path: PathBuf) -> Journal {
        let entries = match std::fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice::<Stored>(&bytes) {
                Ok(stored) => stored.entries,
                Err(e) => {
                    tracing::warn!("audio mixes: the journal {} can't be read ({e}); set aside", path.display());
                    let _ = candela_core::files::rename(&path, &path.with_extension("json.bad"));
                    Vec::new()
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => {
                tracing::warn!("audio mixes: reading the journal {}: {e}", path.display());
                Vec::new()
            }
        };
        Journal { path: Some(path), entries }
    }

    /// A journal kept in memory only.
    pub fn in_memory() -> Journal {
        Journal::default()
    }

    /// The file it lives in.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn find(&self, endpoint: &str, session: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.is(endpoint, session))
    }

    /// Notes, before Candela changes it, that session `session` of program `exe`
    /// on `endpoint` has `now` and is about to get `set`. The first note keeps
    /// `now` as what to put back; later ones only update `set`. The file is
    /// written before this returns: an error means the session must not be
    /// changed (it could not be undone after a crash).
    pub fn record(&mut self, exe: &str, endpoint: &str, session: &str, now: Volume, set: Volume) -> Result<(), String> {
        match self.entries.iter_mut().find(|e| e.is(endpoint, session)) {
            Some(entry) => entry.set = set,
            None => {
                if self.entries.len() >= MAX_ENTRIES {
                    return Err("the journal of changed program levels is full".into());
                }
                self.entries.push(Entry {
                    exe: exe.to_lowercase(),
                    session: session.to_string(),
                    endpoint: endpoint.to_string(),
                    before: now,
                    set,
                });
            }
        }
        self.save()
    }

    /// Forgets a session (put back, or the user's level kept).
    pub fn forget(&mut self, endpoint: &str, session: &str) -> Result<(), String> {
        let before = self.entries.len();
        self.entries.retain(|e| !e.is(endpoint, session));
        if self.entries.len() == before { Ok(()) } else { self.save() }
    }

    /// Writes the file whole; an empty journal deletes it.
    fn save(&self) -> Result<(), String> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        if self.entries.is_empty() {
            return match candela_core::files::remove(path) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(format!("deleting {}: {e}", path.display())),
            };
        }
        let text = serde_json::to_vec_pretty(&Stored { version: VERSION, entries: self.entries.clone() })
            .map_err(|e| e.to_string())?;
        candela_core::files::write(path, &text).map_err(|e| format!("writing {}: {e}", path.display()))
    }
}

/// What a journaled session's state now calls for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Decision {
    /// It still has what Candela set: put this back.
    PutBack(Volume),
    /// The user changed it since: theirs stays, the entry goes.
    UsersOwn,
    /// The program isn't running: nothing can be done now; the entry stays.
    NotRunning,
}

/// What to do with `entry`, whose session has `now` (`None`: not there).
pub fn decide(entry: &Entry, now: Option<Volume>) -> Decision {
    match now {
        None => Decision::NotRunning,
        Some(v) if v.same(entry.set) => Decision::PutBack(entry.before),
        Some(_) => Decision::UsersOwn,
    }
}

/// Windows' sessions, as [`restore`] needs them.
pub trait Sessions {
    /// The level and mute of program session `session` on `endpoint` now, if
    /// Windows lists it.
    fn volume(&mut self, endpoint: &str, session: &str) -> Option<Volume>;
    /// Sets them (with Candela's event context).
    fn set_volume(&mut self, endpoint: &str, session: &str, volume: Volume) -> Result<(), String>;
}

/// What [`restore`] did, by program file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Restored {
    pub put_back: Vec<String>,
    pub users_own: Vec<String>,
    pub not_running: Vec<String>,
    pub failed: Vec<(String, String)>,
}

/// Puts back every journaled session `which` picks (see [`decide`]); entries
/// put back, or left to the user, are forgotten.
pub fn restore(journal: &mut Journal, sessions: &mut dyn Sessions, which: &dyn Fn(&Entry) -> bool) -> Restored {
    let mut done = Restored::default();
    let picked: Vec<Entry> = journal.entries().iter().filter(|e| which(e)).cloned().collect();
    for entry in picked {
        match decide(&entry, sessions.volume(&entry.endpoint, &entry.session)) {
            Decision::PutBack(volume) => match sessions.set_volume(&entry.endpoint, &entry.session, volume) {
                Ok(()) => {
                    tracing::info!(
                        "audio mixes: put {:?}'s level back to {:.3}{}",
                        entry.exe,
                        volume.level,
                        if volume.muted { ", muted" } else { "" }
                    );
                    done.put_back.push(entry.exe.clone());
                    forget(journal, &entry);
                }
                Err(e) => {
                    tracing::warn!("audio mixes: putting {:?}'s level back: {e}", entry.exe);
                    done.failed.push((entry.exe.clone(), e));
                }
            },
            Decision::UsersOwn => {
                tracing::info!("audio mixes: {:?}'s level was changed by the user since; kept", entry.exe);
                done.users_own.push(entry.exe.clone());
                forget(journal, &entry);
            }
            Decision::NotRunning => done.not_running.push(entry.exe.clone()),
        }
    }
    done
}

fn forget(journal: &mut Journal, entry: &Entry) {
    if let Err(e) = journal.forget(&entry.endpoint, &entry.session) {
        tracing::warn!("audio mixes: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// Sessions by (endpoint, session), as Windows would list them.
    #[derive(Default)]
    struct Fake {
        now: BTreeMap<(String, String), Volume>,
        refuse: bool,
    }

    impl Sessions for Fake {
        fn volume(&mut self, endpoint: &str, session: &str) -> Option<Volume> {
            self.now.get(&(endpoint.to_string(), session.to_string())).copied()
        }
        fn set_volume(&mut self, endpoint: &str, session: &str, volume: Volume) -> Result<(), String> {
            if self.refuse {
                return Err("AUDCLNT_E_DEVICE_INVALIDATED".into());
            }
            self.now.insert((endpoint.to_string(), session.to_string()), volume);
            Ok(())
        }
    }

    fn key(e: &str, s: &str) -> (String, String) {
        (e.to_string(), s.to_string())
    }

    #[test]
    fn levels_candela_set_are_put_back_and_the_users_are_kept() {
        let mut j = Journal::in_memory();
        let mut fake = Fake::default();
        // Spotify was at 0.8; Candela set the monitor level 0.3, then 0.4.
        fake.now.insert(key("out", "spotify"), Volume::new(0.4, false));
        j.record("Spotify.exe", "out", "spotify", Volume::new(0.8, false), Volume::new(0.3, false)).unwrap();
        j.record("spotify.exe", "out", "spotify", Volume::new(0.3, false), Volume::new(0.4, false)).unwrap();
        assert_eq!(j.entries().len(), 1);
        assert_eq!(j.entries()[0].before, Volume::new(0.8, false), "the first level stays what to put back");
        assert_eq!(j.entries()[0].exe, "spotify.exe");
        // The game: muted by the user in Windows after Candela set its level.
        fake.now.insert(key("out", "game"), Volume::new(0.001, true));
        j.record("game.exe", "out", "game", Volume::new(1.0, false), Volume::new(0.001, false)).unwrap();
        // The browser isn't running.
        j.record("firefox.exe", "out", "firefox", Volume::new(0.5, true), Volume::new(0.7, false)).unwrap();

        let done = restore(&mut j, &mut fake, &|_| true);
        assert_eq!(done.put_back, ["spotify.exe"]);
        assert_eq!(done.users_own, ["game.exe"]);
        assert_eq!(done.not_running, ["firefox.exe"]);
        assert_eq!(fake.now[&key("out", "spotify")], Volume::new(0.8, false));
        assert_eq!(fake.now[&key("out", "game")], Volume::new(0.001, true), "the user's mute stays");
        // Only the program that wasn't running stays journaled; it is put back
        // once it runs again with Candela's level.
        assert_eq!(j.entries().iter().map(|e| e.exe.as_str()).collect::<Vec<_>>(), ["firefox.exe"]);
        fake.now.insert(key("out", "firefox"), Volume::new(0.7, false));
        let done = restore(&mut j, &mut fake, &|_| true);
        assert_eq!(done.put_back, ["firefox.exe"]);
        assert_eq!(fake.now[&key("out", "firefox")], Volume::new(0.5, true));
        assert!(j.entries().is_empty());
    }

    #[test]
    fn only_the_sessions_picked_are_put_back_and_failures_are_kept() {
        let mut j = Journal::in_memory();
        let mut fake = Fake::default();
        for s in ["a", "b"] {
            fake.now.insert(key("out", s), Volume::new(0.2, false));
            j.record(&format!("{s}.exe"), "out", s, Volume::new(1.0, false), Volume::new(0.2, false)).unwrap();
        }
        let done = restore(&mut j, &mut fake, &|e| e.exe == "a.exe");
        assert_eq!(done.put_back, ["a.exe"]);
        assert_eq!(fake.now[&key("out", "b")], Volume::new(0.2, false));
        fake.refuse = true;
        let done = restore(&mut j, &mut fake, &|_| true);
        assert_eq!(done.failed.len(), 1);
        assert_eq!(j.entries().len(), 1, "a failed restore stays journaled");
    }

    #[test]
    fn the_journal_is_written_before_and_read_after_a_crash() {
        let dir = std::env::temp_dir().join(format!("candela-journal-test-{}", std::process::id()));
        let path = dir.join(FILE_NAME);
        let _ = std::fs::remove_dir_all(&dir);
        {
            let mut j = Journal::open(path.clone());
            assert!(j.entries().is_empty());
            j.record("game.exe", "out", "game", Volume::new(0.9, false), Volume::new(0.001, false)).unwrap();
            assert!(path.exists(), "written before the change is made");
            // A crash: the journal is dropped without anything put back.
        }
        let mut j = Journal::open(path.clone());
        assert_eq!(j.entries().len(), 1);
        assert_eq!(j.entries()[0].before, Volume::new(0.9, false));
        j.forget("out", "game").unwrap();
        assert!(!path.exists(), "an empty journal leaves no file");
        // A damaged file is set aside, not lost.
        std::fs::write(&path, b"{ not json").unwrap();
        let j = Journal::open(path.clone());
        assert!(j.entries().is_empty());
        assert!(path.with_extension("json.bad").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn decisions() {
        let e = Entry {
            exe: "x.exe".into(),
            session: "s".into(),
            endpoint: "o".into(),
            before: Volume::new(0.6, true),
            set: Volume::new(0.25, false),
        };
        assert_eq!(decide(&e, Some(Volume::new(0.2502, false))), Decision::PutBack(Volume::new(0.6, true)));
        assert_eq!(decide(&e, Some(Volume::new(0.25, true))), Decision::UsersOwn);
        assert_eq!(decide(&e, Some(Volume::new(0.5, false))), Decision::UsersOwn);
        assert_eq!(decide(&e, None), Decision::NotRunning);
    }
}

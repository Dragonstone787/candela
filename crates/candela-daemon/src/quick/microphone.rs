//! Muting the microphone with a hotkey, and holding it open with one: Windows' own mute
//! switch of the default microphones (`candela_audio::microphone`).
//!
//! - **Hold to talk mutes only once its key was used.** Setting the hotkey, or Candela
//!   starting, mutes nothing: a microphone that is silent for no reason anyone can see
//!   costs an evening. The first press opens the microphone, and from then on it is muted
//!   while the key is up.
//! - **What it muted it puts back**: when Candela stops, the session ends, or the last
//!   hold-to-talk hotkey goes. Not a microphone the user switched in the meantime.
//! - **Also after a crash**: the microphones it is about to mute are written to a journal
//!   next to the settings ([`MicrophoneService::JOURNAL_FILE`]) first, and turned on again
//!   at the next start ([`MicrophoneService::recover`]). One the user had muted themselves
//!   isn't in it.

use super::Refused;
use crate::state::lock;
use candela_audio::Microphone;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// When a microphone the last run left muted is tried again, each after the one before: a
/// good minute in all.
const RECOVER_AFTER: [Duration; 5] =
    [Duration::ZERO, Duration::from_secs(2), Duration::from_secs(5), Duration::from_secs(15), Duration::from_secs(40)];

/// How often a microphone that couldn't be put back (unplugged, switched off) is tried again
/// while Candela runs, until it is there.
const RETRY_EVERY: Duration = if cfg!(test) { Duration::from_millis(1) } else { Duration::from_secs(10) };

/// What a PC without a microphone gets.
pub const NO_MICROPHONE: &str = "This PC has no microphone";

/// The microphones this turns: the PC's, or pretend ones in tests.
trait Switches: Send + Sync {
    fn defaults(&self) -> Vec<Microphone>;
    fn mute(&self, id: &str, muted: bool) -> Result<(), String>;
}

#[cfg(not(test))]
struct Pc;

#[cfg(not(test))]
impl Switches for Pc {
    fn defaults(&self) -> Vec<Microphone> {
        candela_audio::default_microphones()
    }
    fn mute(&self, id: &str, muted: bool) -> Result<(), String> {
        candela_audio::mute_microphone(id, muted)
    }
}

pub struct MicrophoneService {
    switches: Arc<dyn Switches>,
    held: Arc<Mutex<Held>>,
    /// The journal's file; none in tests that don't ask for one.
    journal: Option<PathBuf>,
}

/// What hold to talk did. Locked for as long as a microphone is turned, so nothing comes
/// in between.
#[derive(Default)]
struct Held {
    /// The microphones as they were before it first turned them.
    before: Vec<Microphone>,
    /// The keys that are down: two hotkeys may be for it.
    keys: usize,
    /// Muted by the run before this one, and not on again yet.
    left: Vec<String>,
    /// The microphones in the journal's file.
    noted: Vec<String>,
    /// Whether a thread tries `left` again.
    retrying: bool,
}

/// The journal's file.
#[derive(Default, Serialize, Deserialize)]
struct Stored {
    version: u32,
    /// The microphones to turn on again.
    microphones: Vec<String>,
}

impl Default for MicrophoneService {
    fn default() -> Self {
        Self::new(None)
    }
}

impl MicrophoneService {
    /// The journal's file name, in Candela's settings folder.
    pub const JOURNAL_FILE: &str = "hold-to-talk-journal.json";

    /// With its journal in `journal`.
    pub fn new(journal: Option<PathBuf>) -> Self {
        // Tests leave the PC's own microphones alone.
        #[cfg(test)]
        let switches: Arc<dyn Switches> = Arc::<tests::Fake>::default();
        #[cfg(not(test))]
        let switches: Arc<dyn Switches> = Arc::new(Pc);
        Self { switches, held: Arc::default(), journal }
    }

    fn defaults(&self) -> Result<Vec<Microphone>, Refused> {
        let found = self.switches.defaults();
        if found.is_empty() { Err(Refused::Unavailable(NO_MICROPHONE.into())) } else { Ok(found) }
    }

    /// Turns every one of `microphones`, also after one failed: the first can be a headset
    /// that is gone, and the one in use must not stay open for it. Of the errors only one of
    /// a microphone in `present` is told.
    fn mute(&self, microphones: &[Microphone], muted: bool, present: &[Microphone]) -> Result<(), Refused> {
        let mut first = None;
        for m in microphones.iter().filter(|m| m.muted != muted) {
            match self.switches.mute(&m.id, muted) {
                Ok(()) => {}
                Err(e) if present.iter().any(|p| p.id == m.id) => {
                    first.get_or_insert(Refused::Unavailable(format!("The microphone: {e}")));
                }
                Err(e) => tracing::debug!("hold to talk: a microphone that isn't the default isn't turned: {e}"),
            }
        }
        first.map_or(Ok(()), Err)
    }

    /// Mutes the microphone, or turns it on once it is muted. Returns whether it is on now.
    pub fn toggle(&self) -> Result<bool, Refused> {
        let mut held = lock(&self.held);
        let now = self.defaults()?;
        let muted = now.iter().any(|m| !m.muted);
        self.mute(&now, muted, &now)?;
        // The user's own choice: nothing to put back any more.
        held.before.clear();
        held.left.clear();
        note(&mut held, self.journal.as_deref());
        Ok(!muted)
    }

    /// The hold-to-talk key went down: the microphone is on.
    pub fn open(&self) -> Result<(), Refused> {
        let mut held = lock(&self.held);
        let now = self.defaults()?;
        for m in &now {
            // The mute the last run left isn't the user's.
            let ours = held.left.iter().position(|id| *id == m.id).map(|i| held.left.remove(i)).is_some();
            if !held.before.iter().any(|b| b.id == m.id) {
                held.before.push(Microphone { muted: m.muted && !ours, ..m.clone() });
            }
        }
        if let Err(e) = self.mute(&now, false, &now) {
            // No key is counted, so nothing would mute them again: those it turned on go
            // back off.
            for m in now.iter().filter(|m| m.muted) {
                if let Err(e) = self.switches.mute(&m.id, true) {
                    tracing::warn!("hold to talk: a microphone it turned on isn't muted again: {e}");
                }
            }
            return Err(e);
        }
        held.keys += 1;
        Ok(())
    }

    /// The hold-to-talk key was let go: every microphone it opened is muted, one that is no
    /// longer Windows' default too. One that isn't there stays on the list, and is muted
    /// again or put back when it is.
    pub fn close(&self) -> Result<(), Refused> {
        let mut held = lock(&self.held);
        held.keys = held.keys.saturating_sub(1);
        if held.keys > 0 {
            return Ok(());
        }
        let opened: Vec<Microphone> = held.before.iter().map(|m| Microphone { muted: false, ..m.clone() }).collect();
        note(&mut held, self.journal.as_deref());
        self.mute(&opened, true, &self.switches.defaults())
    }

    /// Whether hold to talk mutes the microphone while its key is up.
    pub fn holding(&self) -> bool {
        !lock(&self.held).before.is_empty()
    }

    /// Whether hold to talk has the microphone muted now: its key was used, and is up.
    pub fn muted_by_hold(&self) -> bool {
        let held = lock(&self.held);
        !held.before.is_empty() && held.keys == 0
    }

    /// The microphones it mutes while its key is up, by endpoint id: their mute is no fault.
    pub fn holds(&self) -> Vec<String> {
        lock(&self.held).before.iter().map(|m| m.id.clone()).collect()
    }

    /// Turns the microphones hold to talk left muted on again, if they were.
    pub fn put_back(&self) {
        if put_back(&*self.switches, &self.held, self.journal.as_deref()) {
            self.retry();
        }
    }

    /// Tries the microphones that couldn't be put back again, until they are there, on a
    /// thread of its own. Their mute is Candela's, so they are turned on when they return;
    /// the journal keeps them for the next start too.
    fn retry(&self) {
        {
            let mut held = lock(&self.held);
            if held.retrying || held.left.is_empty() {
                return;
            }
            held.retrying = true;
        }
        let (switches, held, journal) = (Arc::clone(&self.switches), Arc::clone(&self.held), self.journal.clone());
        let spawned = std::thread::Builder::new().name("microphone back".into()).spawn(move || loop {
            std::thread::sleep(RETRY_EVERY);
            if turn_on_left(&*switches, &held, journal.as_deref()) {
                lock(&held).retrying = false;
                return;
            }
        });
        if let Err(e) = spawned {
            tracing::warn!("hold to talk: a microphone that isn't there is on again at the next start ({e})");
            lock(&self.held).retrying = false;
        }
    }

    /// [`Self::put_back`], waiting for it at most `wait` (the session ends: Windows may
    /// end Candela any moment, and a key held down or a hanging sound device must not
    /// keep the rest waiting). What isn't done by then the journal puts back at the next
    /// start.
    pub fn put_back_within(&self, wait: Duration) {
        let (switches, held, journal) = (Arc::clone(&self.switches), Arc::clone(&self.held), self.journal.clone());
        let (done, finished) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new().name("microphone back".into()).spawn(move || {
            put_back(&*switches, &held, journal.as_deref());
            let _ = done.send(());
        });
        match spawned {
            Ok(_) if finished.recv_timeout(wait).is_ok() => {}
            Ok(_) => tracing::warn!("hold to talk: the microphone isn't on again yet; it is at the next start"),
            Err(e) => tracing::warn!("hold to talk: the microphone is on again at the next start ({e})"),
        }
    }

    /// At the start: turns on the microphones hold to talk muted before the service ended
    /// without putting them back (a crash, the PC switched off), and empties the journal.
    /// On a thread of its own, as a sound device may hang, and for a while
    /// ([`RECOVER_AFTER`]), as Windows' sound may start after Candela.
    pub fn recover(&self) {
        self.recover_after(&RECOVER_AFTER);
    }

    fn recover_after(&self, waits: &'static [Duration]) -> Option<std::thread::JoinHandle<()>> {
        let path = self.journal.clone()?;
        let stored = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice::<Stored>(&bytes).unwrap_or_else(|e| {
                tracing::warn!("hold to talk: the journal {} can't be read ({e})", path.display());
                Stored::default()
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
            Err(e) => {
                tracing::warn!("hold to talk: reading the journal {}: {e}", path.display());
                return None;
            }
        };
        if stored.microphones.is_empty() {
            remove(&path);
            return None;
        }
        {
            let mut held = lock(&self.held);
            held.noted.clone_from(&stored.microphones);
            held.left = stored.microphones;
        }
        let (switches, held) = (Arc::clone(&self.switches), Arc::clone(&self.held));
        let spawned = std::thread::Builder::new().name("microphone back".into()).spawn(move || {
            for wait in waits {
                std::thread::sleep(*wait);
                if turn_on_left(&*switches, &held, Some(&path)) {
                    return;
                }
            }
            // Not kept for a later start: by then its mute may be the user's.
            let mut held = lock(&held);
            tracing::warn!("hold to talk: {} microphone(s) it left muted can't be reached and stay muted", held.left.len());
            held.left.clear();
            note(&mut held, Some(&path));
        });
        spawned.inspect_err(|e| tracing::warn!("hold to talk: a microphone it left muted stays muted: {e}")).ok()
    }
}

/// Turns on the microphones the last run left muted, as far as they are there. Whether none
/// is left.
fn turn_on_left(switches: &dyn Switches, held: &Mutex<Held>, journal: Option<&Path>) -> bool {
    let mut held = lock(held);
    if !held.before.is_empty() {
        // Hold to talk is in use: they are put back with the rest when it ends.
        for id in std::mem::take(&mut held.left) {
            if !held.before.iter().any(|b| b.id == id) {
                held.before.push(Microphone { id, muted: false });
            }
        }
        note(&mut held, journal);
        return true;
    }
    held.left.retain(|id| match switches.mute(id, false) {
        Ok(()) => {
            tracing::info!("hold to talk: a microphone it left muted is on again");
            false
        }
        Err(e) => {
            tracing::debug!("hold to talk: a microphone it left muted isn't on yet: {e}");
            true
        }
    });
    note(&mut held, journal);
    held.left.is_empty()
}

/// Turns on what hold to talk muted, and takes it out of the journal. One that can't be
/// reached (unplugged, switched off) stays in it, with those the last run left. Whether
/// there is such a one.
fn put_back(switches: &dyn Switches, held: &Mutex<Held>, journal: Option<&Path>) -> bool {
    let mut held = lock(held);
    let before = std::mem::take(&mut held.before);
    for m in before.iter().filter(|m| !m.muted) {
        match switches.mute(&m.id, false) {
            Ok(()) => tracing::info!("hold to talk: the microphone is on again"),
            Err(e) => {
                tracing::warn!("hold to talk: a microphone isn't there; it is on again when it is: {e}");
                if !held.left.contains(&m.id) {
                    held.left.push(m.id.clone());
                }
            }
        }
    }
    note(&mut held, journal);
    !held.left.is_empty()
}

/// Brings the journal in line with what hold to talk mutes: the microphones that were on,
/// and those the last run left. No file when there are none. A journal that can't be
/// written is logged, and they are muted all the same: an open microphone nobody knows of
/// is worse.
fn note(held: &mut Held, journal: Option<&Path>) {
    let ids: Vec<String> = held.before.iter().filter(|m| !m.muted).map(|m| &m.id).chain(&held.left).cloned().collect();
    if ids == held.noted {
        return;
    }
    let Some(path) = journal.filter(|_| !ids.is_empty()) else {
        if let Some(path) = journal {
            remove(path);
        }
        held.noted = ids;
        return;
    };
    let text = serde_json::to_vec_pretty(&Stored { version: 1, microphones: ids.clone() }).unwrap_or_default();
    match candela_games::files::write(path, &text) {
        Ok(()) => held.noted = ids,
        Err(e) => tracing::warn!("hold to talk: writing {}: {e}", path.display()),
    }
}

fn remove(path: &Path) {
    match candela_games::files::remove(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            tracing::warn!("hold to talk: deleting {}: {e}", path.display())
        }
        _ => {}
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A microphone for calls and another one, both on; and the ones unplugged.
    pub struct Fake(Mutex<Vec<Microphone>>, Mutex<Vec<String>>);

    impl Default for Fake {
        fn default() -> Self {
            Self(Mutex::new(["calls", "desk"].map(|id| Microphone { id: id.into(), muted: false }).into()), Mutex::default())
        }
    }

    impl Fake {
        fn plugged(&self, id: &str, there: bool) {
            let mut gone = lock(&self.1);
            gone.retain(|g| g != id);
            if !there {
                gone.push(id.into());
            }
        }
    }

    impl Switches for Fake {
        fn defaults(&self) -> Vec<Microphone> {
            let gone = lock(&self.1);
            lock(&self.0).iter().filter(|m| !gone.contains(&m.id)).cloned().collect()
        }
        fn mute(&self, id: &str, muted: bool) -> Result<(), String> {
            if lock(&self.1).iter().any(|g| g == id) {
                return Err("the microphone isn't connected".into());
            }
            lock(&self.0).iter_mut().filter(|m| m.id == id).for_each(|m| m.muted = muted);
            Ok(())
        }
    }

    /// Mutes of all microphones, those unplugged too.
    fn all_muted(fake: &Fake) -> Vec<bool> {
        lock(&fake.0).iter().map(|m| m.muted).collect()
    }

    #[test]
    fn an_unplugged_microphone_leaves_the_one_in_use_muted_and_is_put_back_when_it_returns() {
        let fake = Arc::new(Fake::default());
        let (mic, path) = journaled("unplugged", &fake);
        mic.open().unwrap();
        mic.close().unwrap();
        // The headset for calls goes; Windows takes the desk microphone.
        fake.plugged("calls", false);
        mic.open().unwrap();
        assert_eq!(all_muted(&fake), [true, false]);
        assert_eq!(mic.close(), Ok(()), "no error for a microphone that isn't there");
        assert_eq!(all_muted(&fake), [true, true]);
        mic.put_back();
        assert_eq!(all_muted(&fake), [true, false]);
        assert!(path.exists(), "kept in the journal");
        fake.plugged("calls", true);
        let start = std::time::Instant::now();
        let back = || all_muted(&fake) == [false, false] && !lock(&mic.held).retrying;
        while !back() && start.elapsed() < Duration::from_secs(30) {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(all_muted(&fake), [false, false], "on again when it is back");
        assert!(!lock(&mic.held).retrying);
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn an_error_is_told_for_the_present_microphone_only() {
        let fake = Arc::new(Fake::default());
        let (mic, path) = journaled("told", &fake);
        mic.open().unwrap();
        // Still Windows' default, but it can't be turned.
        struct Stuck(Arc<Fake>);
        impl Switches for Stuck {
            fn defaults(&self) -> Vec<Microphone> {
                lock(&self.0.0).clone()
            }
            fn mute(&self, id: &str, muted: bool) -> Result<(), String> {
                if id == "calls" { Err("refused".into()) } else { self.0.mute(id, muted) }
            }
        }
        let stuck = MicrophoneService { switches: Arc::new(Stuck(fake.clone())), held: Arc::clone(&mic.held), journal: None };
        assert!(stuck.close().is_err());
        assert_eq!(all_muted(&fake), [false, true], "the next one is muted all the same");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_key_that_cant_open_every_microphone_leaves_none_open() {
        let fake = Arc::new(Fake::default());
        let (mic, path) = journaled("half", &fake);
        mic.open().unwrap();
        mic.close().unwrap();
        struct Stuck(Arc<Fake>);
        impl Switches for Stuck {
            fn defaults(&self) -> Vec<Microphone> {
                self.0.defaults()
            }
            fn mute(&self, id: &str, muted: bool) -> Result<(), String> {
                if id == "desk" && !muted { Err("refused".into()) } else { self.0.mute(id, muted) }
            }
        }
        let stuck = MicrophoneService { switches: Arc::new(Stuck(fake.clone())), held: Arc::clone(&mic.held), journal: None };
        assert!(stuck.open().is_err());
        assert_eq!(all_muted(&fake), [true, true], "the one it turned on is muted again");
        assert_eq!(lock(&mic.held).keys, 0);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_microphone_back_while_the_key_is_down_stays_muted_until_it_ends() {
        let fake = Arc::new(Fake::default());
        let (mic, path) = journaled("back-held", &fake);
        mic.open().unwrap();
        mic.close().unwrap();
        fake.plugged("calls", false);
        mic.open().unwrap();
        mic.close().unwrap();
        mic.put_back();
        assert_eq!(all_muted(&fake), [true, false]);
        // Hold to talk again, with the desk microphone; the headset comes back meanwhile.
        mic.open().unwrap();
        mic.close().unwrap();
        fake.plugged("calls", true);
        let start = std::time::Instant::now();
        while lock(&mic.held).retrying && start.elapsed() < Duration::from_secs(30) {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!lock(&mic.held).retrying);
        assert_eq!(all_muted(&fake), [true, true], "not turned on in between");
        mic.put_back();
        assert_eq!(all_muted(&fake), [false, false]);
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    fn muted(mic: &MicrophoneService) -> Vec<bool> {
        mic.switches.defaults().iter().map(|m| m.muted).collect()
    }

    /// A service with its journal in a new folder, on `fake`'s microphones.
    fn journaled(name: &str, fake: &Arc<Fake>) -> (MicrophoneService, PathBuf) {
        let dir = std::env::temp_dir().join(format!("candela-microphone-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join(MicrophoneService::JOURNAL_FILE);
        let mic = MicrophoneService { switches: fake.clone(), held: Arc::default(), journal: Some(path.clone()) };
        (mic, path)
    }

    #[test]
    fn after_a_crash_the_next_start_turns_on_what_hold_to_talk_muted() {
        let fake = Arc::new(Fake::default());
        let (mic, path) = journaled("crash", &fake);
        fake.mute("desk", true).unwrap();
        mic.open().unwrap();
        mic.close().unwrap();
        assert_eq!(muted(&mic), [true, true]);
        assert!(path.exists(), "written before the first mute");
        // The service ends without putting anything back; the next one starts.
        drop(mic);
        let mic = MicrophoneService { switches: fake.clone(), held: Arc::default(), journal: Some(path.clone()) };
        mic.recover_after(&RECOVER_AFTER).unwrap().join().unwrap();
        assert_eq!(muted(&mic), [false, true], "the user's own mute stays");
        assert!(!path.exists());
        // From then on as if nothing happened: the first press finds it on.
        mic.open().unwrap();
        mic.close().unwrap();
        mic.put_back();
        assert_eq!(muted(&mic), [false, true]);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// Windows' sound that starts after Candela: the first tries find no microphone.
    struct Late(Arc<Fake>, std::sync::atomic::AtomicUsize);

    impl Switches for Late {
        fn defaults(&self) -> Vec<Microphone> {
            self.0.defaults()
        }
        fn mute(&self, id: &str, muted: bool) -> Result<(), String> {
            use std::sync::atomic::Ordering::SeqCst;
            match self.1.fetch_update(SeqCst, SeqCst, |tries| tries.checked_sub(1)) {
                Ok(_) => Err("the microphone isn't connected".into()),
                Err(_) => self.0.mute(id, muted),
            }
        }
    }

    #[test]
    fn a_microphone_that_is_there_only_after_the_start_is_on_again_too() {
        const WAITS: [Duration; 3] = [Duration::ZERO, Duration::from_millis(1), Duration::from_millis(1)];
        // Both there at the third try; never there.
        for (missing, on) in [(4, true), (usize::MAX, false)] {
            let fake = Arc::new(Fake::default());
            let (mic, path) = journaled("late", &fake);
            mic.open().unwrap();
            mic.close().unwrap();
            let mic = MicrophoneService {
                switches: Arc::new(Late(fake.clone(), missing.into())),
                held: Arc::default(),
                journal: Some(path.clone()),
            };
            mic.recover_after(&WAITS).unwrap().join().unwrap();
            assert_eq!(muted(&mic), [!on, !on]);
            assert!(!path.exists(), "not for a later start: its mute may be the user's by then");
            let _ = std::fs::remove_dir_all(path.parent().unwrap());
        }
    }

    #[test]
    fn a_mute_the_last_run_left_is_not_taken_for_the_users() {
        let fake = Arc::new(Fake::default());
        let (mic, path) = journaled("left", &fake);
        // Muted by the last run, and the key is pressed before it is on again.
        fake.mute("calls", true).unwrap();
        lock(&mic.held).left = vec!["calls".into()];
        mic.open().unwrap();
        mic.close().unwrap();
        assert_eq!((muted(&mic), path.exists()), (vec![true, true], true));
        mic.put_back();
        assert_eq!((muted(&mic), path.exists()), (vec![false, false], false));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn the_journal_goes_when_nothing_is_left_to_put_back() {
        let fake = Arc::new(Fake::default());
        let (mic, path) = journaled("goes", &fake);
        mic.open().unwrap();
        mic.close().unwrap();
        assert!(path.exists());
        mic.put_back();
        assert!(!path.exists());
        mic.open().unwrap();
        mic.close().unwrap();
        assert!(path.exists());
        // The user's own key: what it set stays, also after a crash.
        mic.toggle().unwrap();
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn at_the_sessions_end_it_puts_back_without_waiting_for_a_held_key() {
        let fake = Arc::new(Fake::default());
        let (mic, path) = journaled("end", &fake);
        mic.open().unwrap();
        mic.close().unwrap();
        mic.put_back_within(Duration::from_secs(30));
        assert_eq!((mic.holding(), muted(&mic)), (false, vec![false, false]));
        assert!(!path.exists());
        // Something holds the microphones (a sound device that hangs): no long wait.
        mic.open().unwrap();
        mic.close().unwrap();
        let busy = lock(&mic.held);
        let start = std::time::Instant::now();
        mic.put_back_within(Duration::from_millis(50));
        assert!(start.elapsed() < Duration::from_secs(2));
        drop(busy);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_press_mutes_both_and_the_next_one_turns_them_on() {
        let mic = MicrophoneService::default();
        assert_eq!((mic.toggle(), muted(&mic)), (Ok(false), vec![true, true]));
        assert_eq!((mic.toggle(), muted(&mic)), (Ok(true), vec![false, false]));
        // One muted already: the press mutes the other.
        mic.switches.mute("desk", true).unwrap();
        assert_eq!((mic.toggle(), muted(&mic)), (Ok(false), vec![true, true]));
        let none = MicrophoneService { switches: Arc::new(Fake(Mutex::default(), Mutex::default())), held: Arc::default(), journal: None };
        assert_eq!(none.toggle(), Err(Refused::Unavailable(NO_MICROPHONE.into())));
    }

    #[test]
    fn hold_to_talk_mutes_after_the_first_press_and_puts_back_what_it_found() {
        let mic = MicrophoneService::default();
        mic.switches.mute("desk", true).unwrap();
        assert!(!mic.holding());
        mic.open().unwrap();
        assert_eq!((mic.holding(), muted(&mic)), (true, vec![false, false]));
        mic.close().unwrap();
        assert_eq!((mic.holds(), muted(&mic)), (vec!["calls".to_string(), "desk".into()], vec![true, true]));
        mic.open().unwrap();
        mic.close().unwrap();
        mic.put_back();
        assert_eq!((mic.holding(), muted(&mic)), (false, vec![false, true]), "as they were before the first press");
        assert!(mic.holds().is_empty());
        // Nothing left to put back.
        mic.switches.mute("calls", true).unwrap();
        mic.put_back();
        assert_eq!(muted(&mic), [true, true]);
    }

    #[test]
    fn two_keys_hold_it_open_until_both_are_up() {
        let mic = MicrophoneService::default();
        mic.open().unwrap();
        mic.open().unwrap();
        mic.close().unwrap();
        assert_eq!(muted(&mic), [false, false]);
        mic.close().unwrap();
        assert_eq!(muted(&mic), [true, true]);
    }

    #[test]
    fn what_the_user_switched_since_stays() {
        let mic = MicrophoneService::default();
        mic.open().unwrap();
        mic.close().unwrap();
        assert_eq!(mic.toggle(), Ok(true));
        mic.toggle().unwrap();
        mic.put_back();
        assert_eq!(muted(&mic), [true, true]);
    }
}

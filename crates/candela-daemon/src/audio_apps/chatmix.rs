//! ChatMix: one value from −100 (all game) to +100 (all chat) turns the other
//! group's programs down; programs tagged Music, or not tagged, stay as they are
//! (music may play quieter while someone talks: [`super::quiet`], whose levels go
//! through the journal here too).
//!
//! At 0 both groups play at their own level. Towards −100 the Chat programs go
//! down to silence (at −50 they play at half their level); towards +100 the Game
//! programs do. A program's own level is what it had before ChatMix turned it
//! down; a level the user sets meanwhile (in Windows' mixer, or on the Audio
//! page) becomes its own level at the share ChatMix has it at, so nothing jumps.
//!
//! Every level ChatMix changes is first written to a journal next to the
//! settings ([`JOURNAL_FILE`]), which puts it back when ChatMix is turned off, a
//! program's tag goes, the service stops, or at the next start after a crash. A
//! level the user has changed since stays. A program that isn't running keeps its
//! entry until it runs again.
//!
//! A headset's own ChatMix dial can drive the value ([`dial`]): SteelSeries
//! Arctis (`chatmix_game` and `chatmix_chat`, each 0..100), HyperX Cloud Alpha S
//! (`chat_mix`, −8 game .. +8 chat) and Astro (`balance`, % game).

use super::Tag;
use candela_audio::mixes::Volume;
use candela_core::SensorReading;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// The journal's file name, in Candela's settings folder.
pub const JOURNAL_FILE: &str = "audio-chatmix-journal.json";
/// The most programs journaled.
const MAX_ENTRIES: usize = 256;
/// Levels this close count as the same (Windows rounds a session's level).
const SAME: f32 = 0.005;

/// How loud the Game and the Chat programs play at `value` (−100..=100): each
/// 0..1 of its own level.
pub fn shares(value: i32) -> (f32, f32) {
    let v = value.clamp(-100, 100) as f32;
    let game = if v <= 0.0 { 1.0 } else { (100.0 - v) / 100.0 };
    let chat = if v >= 0.0 { 1.0 } else { (100.0 + v) / 100.0 };
    (game, chat)
}

/// How loud a program with `tag` plays at `value`.
pub fn share(tag: Option<Tag>, value: i32) -> f32 {
    let (game, chat) = shares(value);
    match tag {
        Some(Tag::Game) => game,
        Some(Tag::Chat) => chat,
        Some(Tag::Music) | None => 1.0,
    }
}

fn same(a: Volume, b: Volume) -> bool {
    a.muted == b.muted && (a.level - b.level).abs() <= SAME
}

/// What a program is to play at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Want {
    /// Now, 0..1 of its own level.
    pub share: f32,
    /// The least it is going to be turned down to, where that moves often: the
    /// journal is written once for all of it.
    pub low: Option<f32>,
}

impl Want {
    /// `share`, until something else is wanted.
    pub fn at(share: f32) -> Want {
        Want { share, low: None }
    }
}

/// One program ChatMix turned down.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// Its own level: what it had before, or what the user set since.
    pub own: Volume,
    /// What ChatMix set last.
    pub set: Volume,
    /// Its level moves between this one and its own while the file stays as it is
    /// (fades: [`super::quiet`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub low: Option<f32>,
    /// Read from the file: with a `low`, `set` may not be the last level set.
    #[serde(skip)]
    pub read: bool,
}

impl Entry {
    pub fn new(own: Volume, set: Volume) -> Entry {
        Entry { own, set, low: None, read: false }
    }

    /// It plays quieter than its own level.
    pub fn turned_down(&self) -> bool {
        self.low.is_none() || self.set.level < self.own.level - SAME
    }

    /// Whether level `now` is one Candela set, not the user.
    fn is_ours(&self, now: Volume) -> bool {
        same(now, self.set)
            || self.read
                && now.muted == self.set.muted
                && self.low.is_some_and(|low| (low - SAME..=self.own.level + SAME).contains(&now.level))
    }

    /// Whether the file with `self` in it does for `next` too: only the level
    /// within a fade moved.
    fn covers(&self, next: &Entry) -> bool {
        !self.read
            && self.own == next.own
            && self.set.muted == next.set.muted
            && self.low == next.low
            && next.low.is_some_and(|low| (low..=next.own.level).contains(&next.set.level))
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Stored {
    version: u32,
    programs: BTreeMap<String, Entry>,
    /// The default output a game profile set, and the one before it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    output: Option<OutputSet>,
}

/// The default output a game profile set (`set`) and the one before it (`was`), to
/// put back after a crash.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutputSet {
    pub was: String,
    pub set: String,
}

/// The programs ChatMix turned down: in a file, or (demo mode, tests) only in
/// memory.
#[derive(Debug, Default)]
pub struct Journal {
    path: Option<PathBuf>,
    pub entries: BTreeMap<String, Entry>,
    /// The default output a game profile set ([`Journal::set_output`]).
    pub output: Option<OutputSet>,
}

impl Journal {
    /// The journal in `path`: empty when the file isn't there; a file that can't
    /// be read is set aside (`.bad`) and logged.
    pub fn open(path: PathBuf) -> Journal {
        let (entries, output) = match std::fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice::<Stored>(&bytes) {
                Ok(mut s) => {
                    s.programs.values_mut().for_each(|e| e.read = true);
                    (s.programs, s.output)
                }
                Err(e) => {
                    tracing::warn!("ChatMix: the journal {} can't be read ({e}); set aside", path.display());
                    let _ = candela_core::files::rename(&path, &path.with_extension("json.bad"));
                    Default::default()
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Default::default(),
            Err(e) => {
                tracing::warn!("ChatMix: reading the journal {}: {e}", path.display());
                Default::default()
            }
        };
        Journal { path: Some(path), entries, output }
    }

    pub fn in_memory() -> Journal {
        Journal::default()
    }

    /// Writes the file whole; an empty journal deletes it.
    fn save(&self) -> Result<(), String> {
        let Some(path) = &self.path else { return Ok(()) };
        if self.entries.is_empty() && self.output.is_none() {
            return match candela_games::files::remove(path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("deleting {}: {e}", path.display())),
                _ => Ok(()),
            };
        }
        let stored = Stored { version: 1, programs: self.entries.clone(), output: self.output.clone() };
        let text = serde_json::to_vec_pretty(&stored).map_err(|e| e.to_string())?;
        candela_games::files::write(path, &text).map_err(|e| format!("writing {}: {e}", path.display()))
    }

    /// Notes `entry` for `exe` before its level is set; an error means it must
    /// not be set (it couldn't be put back after a crash).
    pub fn record(&mut self, exe: &str, entry: Entry) -> Result<(), String> {
        if !self.entries.contains_key(exe) && self.entries.len() >= MAX_ENTRIES {
            return Err("the journal of programs ChatMix turned down is full".into());
        }
        let before = self.entries.insert(exe.to_string(), entry);
        if before.is_some_and(|b| b == entry || b.covers(&entry)) {
            return Ok(());
        }
        self.save()
    }

    pub fn forget(&mut self, exe: &str) -> Result<(), String> {
        if self.entries.remove(exe).is_some() { self.save() } else { Ok(()) }
    }

    /// Notes the default output a game profile set and the one before it (`None`:
    /// none is set, or it was put back).
    pub fn set_output(&mut self, output: Option<OutputSet>) -> Result<(), String> {
        if self.output == output {
            return Ok(());
        }
        self.output = output;
        self.save()
    }
}

/// What to do with one program.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Journal `entry`, then set the program to `entry.set`.
    Turn { exe: String, entry: Entry },
    /// Put its own level back and forget it.
    PutBack { exe: String, to: Volume },
    /// The user changed it since: theirs stays; forget it.
    Forget { exe: String },
}

/// The steps that bring the running programs, `apps` with their levels now, to
/// what is `wanted` (by program; those missing are to be at their own level),
/// given the journal. Programs that aren't running keep their entries.
pub fn plan<'a>(journal: &Journal, apps: impl IntoIterator<Item = (&'a str, Volume)>, wanted: &BTreeMap<String, Want>) -> Vec<Step> {
    let mut out = Vec::new();
    for (exe, now) in apps {
        let entry = journal.entries.get(exe).copied();
        let want = wanted.get(exe).copied().filter(|w| w.share.min(w.low.unwrap_or(1.0)) < 1.0 - 1e-3);
        match (want, entry) {
            (None, None) => {}
            (None, Some(e)) => out.push(if e.is_ours(now) {
                Step::PutBack { exe: exe.to_string(), to: e.own }
            } else {
                Step::Forget { exe: exe.to_string() }
            }),
            (Some(want), entry) => {
                let own = match entry {
                    // Unchanged since ChatMix set it: its own level stays.
                    Some(e) if e.is_ours(now) => e.own,
                    // Changed by the user: theirs, at the share it had then.
                    Some(e) => {
                        let level = if e.own.level > 0.0 && e.set.level > 0.0 {
                            (now.level * e.own.level / e.set.level).min(1.0)
                        } else {
                            now.level
                        };
                        Volume { level, muted: now.muted }
                    }
                    None => now,
                };
                let set = Volume { level: own.level * want.share, muted: own.muted };
                let next = Entry { own, set, low: want.low.map(|low| own.level * low), read: false };
                if entry != Some(next) || !same(now, set) {
                    out.push(Step::Turn { exe: exe.to_string(), entry: next });
                }
            }
        }
    }
    out
}

/// Every running program ChatMix turned down back at its own level (ChatMix
/// off, or the service stopping).
pub fn put_back_all<'a>(journal: &Journal, apps: impl IntoIterator<Item = (&'a str, Volume)>) -> Vec<Step> {
    plan(journal, apps, &BTreeMap::new())
}

/// A headset's ChatMix dial as last read.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Dial {
    /// The Candela device it is on.
    pub device: String,
    /// The device's name.
    pub name: String,
    /// The dial as a ChatMix value, −100 (all game) .. +100 (all chat).
    pub value: i32,
}

/// The first headset dial among the devices' sensor readings (their ids are
/// `<device id>/<suffix>`), or `None`.
pub fn dial(readings: &[SensorReading]) -> Option<Dial> {
    let find = |device: &str, suffix: &str| {
        readings
            .iter()
            .find(|r| r.id.strip_suffix(suffix).and_then(|d| d.strip_suffix('/')) == Some(device))
            .map(|r| r.value)
    };
    for r in readings.iter().filter(|r| r.value.is_finite()) {
        let Some((device, suffix)) = r.id.rsplit_once('/') else { continue };
        let value = match suffix {
            // Each side's level 0..100: the side turned down is the other's.
            "chatmix_game" => {
                let Some(chat) = find(device, "chatmix_chat") else { continue };
                chat - r.value
            }
            // −8 (game) .. +8 (chat): the Cloud Alpha S.
            "chat_mix" => r.value * 100.0 / 8.0,
            // −5 (game) .. +5 (chat): the Cloud Alpha 2's dial.
            "chat_dial" => r.value * 100.0 / 5.0,
            // % game: 100 all game, 50 the middle, 0 all voice.
            "balance" if r.unit == "% game" => (50.0 - r.value) * 2.0,
            _ => continue,
        };
        if !value.is_finite() {
            continue;
        }
        return Some(Dial {
            device: device.to_string(),
            name: r.hardware.clone(),
            value: (value.round() as i32).clamp(-100, 100),
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use candela_core::SensorKind;

    /// The running programs, each with its level.
    type Apps = Vec<(&'static str, f32)>;

    fn v(level: f32) -> Volume {
        Volume { level, muted: false }
    }

    fn levels(apps: &Apps) -> Vec<(&str, Volume)> {
        apps.iter().map(|(exe, level)| (*exe, v(*level))).collect()
    }

    /// Applies `steps` to the journal and the programs, as the service does.
    fn apply(journal: &mut Journal, apps: &mut Apps, steps: Vec<Step>) {
        let mut set = |exe: &str, level| apps.iter_mut().find(|a| a.0 == exe).unwrap().1 = level;
        for s in steps {
            match s {
                Step::Turn { exe, entry } => {
                    journal.record(&exe, entry).unwrap();
                    set(&exe, entry.set.level);
                }
                Step::PutBack { exe, to } => {
                    journal.forget(&exe).unwrap();
                    set(&exe, to.level);
                }
                Step::Forget { exe } => journal.forget(&exe).unwrap(),
            }
        }
    }

    #[test]
    fn the_value_turns_the_other_group_down() {
        assert_eq!(shares(0), (1.0, 1.0));
        assert_eq!(shares(-100), (1.0, 0.0));
        assert_eq!(shares(100), (0.0, 1.0));
        assert_eq!(shares(-50), (1.0, 0.5));
        assert_eq!(shares(24), (0.76, 1.0), "the mockup's Game 76 %");
        assert_eq!(shares(500), (0.0, 1.0), "clamped");
        assert_eq!(share(Some(Tag::Music), -100), 1.0);
        assert_eq!(share(None, 100), 1.0);
        assert_eq!(share(Some(Tag::Chat), -100), 0.0);
    }

    #[test]
    fn programs_go_down_and_come_back() {
        let mut j = Journal::in_memory();
        let mut apps: Apps = vec![("aces.exe", 0.8), ("discord.exe", 0.6), ("spotify.exe", 0.5)];
        let wanted = BTreeMap::from([("aces.exe".to_string(), Want::at(share(Some(Tag::Game), 50))), ("discord.exe".to_string(), Want::at(1.0))]);
        let steps = plan(&j, levels(&apps), &wanted);
        assert_eq!(steps, [Step::Turn { exe: "aces.exe".into(), entry: Entry::new(v(0.8), v(0.4)) }]);
        apply(&mut j, &mut apps, steps);
        assert!(plan(&j, levels(&apps), &wanted).is_empty(), "settled");

        // The user turns the game up to 0.5 while it plays at half: its own
        // level becomes 1.0, and it stays where the user put it.
        apps[0].1 = 0.5;
        let steps = plan(&j, levels(&apps), &wanted);
        assert_eq!(steps, [Step::Turn { exe: "aces.exe".into(), entry: Entry::new(v(1.0), v(0.5)) }]);
        apply(&mut j, &mut apps, steps);
        assert_eq!(apps[0].1, 0.5);

        // ChatMix off: back to its own level.
        let steps = put_back_all(&j, levels(&apps));
        assert_eq!(steps, [Step::PutBack { exe: "aces.exe".into(), to: v(1.0) }]);
        apply(&mut j, &mut apps, steps);
        assert!(j.entries.is_empty());
    }

    #[test]
    fn a_level_the_user_changed_stays_when_chatmix_ends() {
        let mut j = Journal::in_memory();
        let mut apps: Apps = vec![("discord.exe", 1.0)];
        let wanted = BTreeMap::from([("discord.exe".to_string(), Want::at(0.2))]);
        let steps = plan(&j, levels(&apps), &wanted);
        apply(&mut j, &mut apps, steps);
        assert!((apps[0].1 - 0.2).abs() < 1e-6);
        apps[0].1 = 0.7;
        assert_eq!(put_back_all(&j, levels(&apps)), [Step::Forget { exe: "discord.exe".into() }]);
        // A program that isn't running keeps its entry.
        assert!(put_back_all(&j, []).is_empty());
    }

    #[test]
    fn the_journal_outlives_a_crash() {
        let dir = std::env::temp_dir().join(format!("candela-chatmix-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join(JOURNAL_FILE);
        let mut j = Journal::open(path.clone());
        assert!(j.entries.is_empty());
        j.record("aces.exe", Entry::new(v(0.8), v(0.4))).unwrap();
        let again = Journal::open(path.clone());
        assert_eq!(again.entries["aces.exe"].own, v(0.8));
        j.forget("aces.exe").unwrap();
        assert!(!path.exists(), "an empty journal is no file");
        std::fs::write(&path, "not json").unwrap();
        assert!(Journal::open(path.clone()).entries.is_empty());
        assert!(path.with_extension("json.bad").exists(), "set aside");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_game_profiles_output_is_in_the_journal_too() {
        let dir = std::env::temp_dir().join(format!("candela-chatmix-output-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join(JOURNAL_FILE);
        let mut j = Journal::open(path.clone());
        let set = OutputSet { was: "speakers".into(), set: "headset".into() };
        j.set_output(Some(set.clone())).unwrap();
        assert_eq!(Journal::open(path.clone()).output, Some(set));
        j.set_output(None).unwrap();
        assert!(!path.exists(), "nothing left: no file");
        // A journal of an older Candela still reads.
        std::fs::write(&path, r#"{"version":1,"programs":{}}"#).unwrap();
        assert_eq!(Journal::open(path.clone()).output, None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_fade_writes_the_journal_once_and_comes_back_after_a_crash() {
        let dir = std::env::temp_dir().join(format!("candela-chatmix-fade-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join(JOURNAL_FILE);
        let mut j = Journal::open(path.clone());
        let mut apps: Apps = vec![("spotify.exe", 0.5)];
        let want = |share| BTreeMap::from([("spotify.exe".to_string(), Want { share, low: Some(0.4) })]);
        // Held at its own level while nobody talks: journaled already.
        let steps = plan(&j, levels(&apps), &want(1.0));
        apply(&mut j, &mut apps, steps);
        assert_eq!((apps[0].1, j.entries["spotify.exe"].low), (0.5, Some(0.2)));
        assert!(!j.entries["spotify.exe"].turned_down());
        let first = std::fs::read(&path).unwrap();
        for share in [0.8, 0.6, 0.4] {
            let steps = plan(&j, levels(&apps), &want(share));
            apply(&mut j, &mut apps, steps);
            assert!((apps[0].1 - 0.5 * share).abs() < 1e-6);
            assert!(j.entries["spotify.exe"].turned_down());
            assert_eq!(std::fs::read(&path).unwrap(), first, "not written again at {share}");
        }
        // A crash in the middle: the level is one of the fade's, so its own
        // comes back; one outside it is the user's.
        let again = Journal::open(path.clone());
        assert_eq!(put_back_all(&again, [("spotify.exe", v(0.3))]), [Step::PutBack { exe: "spotify.exe".into(), to: v(0.5) }]);
        assert_eq!(put_back_all(&again, [("spotify.exe", v(0.9))]), [Step::Forget { exe: "spotify.exe".into() }]);
        // Without the crash the user's level is told apart within the fade too.
        assert_eq!(put_back_all(&j, [("spotify.exe", v(0.3))]), [Step::Forget { exe: "spotify.exe".into() }]);
        // Turned up by the user meanwhile: the file learns the new own level.
        apps[0].1 = 0.3;
        let steps = plan(&j, levels(&apps), &want(0.4));
        apply(&mut j, &mut apps, steps);
        assert!((Journal::open(path.clone()).entries["spotify.exe"].own.level - 0.75).abs() < 1e-6);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn reading(id: &str, value: f64, unit: &str) -> SensorReading {
        SensorReading::new(id, "Headset", SensorKind::Other, "x", value).with_unit(unit)
    }

    #[test]
    fn headset_dials_read_as_a_value() {
        assert_eq!(dial(&[]), None);
        let arctis = [reading("arctis:1/battery", 80.0, "%"), reading("arctis:1/chatmix_game", 100.0, ""), reading("arctis:1/chatmix_chat", 80.0, "")];
        assert_eq!(dial(&arctis), Some(Dial { device: "arctis:1".into(), name: "Headset".into(), value: -20 }));
        assert_eq!(dial(&[reading("arctis:1/chatmix_game", 100.0, "")]), None, "both sides are needed");
        assert_eq!(dial(&[reading("alpha:2/chat_mix", 4.0, "")]).unwrap().value, 50);
        // Each headset's dial at both ends is all game and all chat.
        for (sensor, end) in [("alphas:1/chat_mix", 8.0), ("alpha2:1/chat_dial", 5.0)] {
            assert_eq!(dial(&[reading(sensor, -end, "")]).unwrap().value, -100, "{sensor}");
            assert_eq!(dial(&[reading(sensor, end, "")]).unwrap().value, 100, "{sensor}");
        }
        assert_eq!(dial(&[reading("alpha2:1/chat_dial", -2.0, "")]).unwrap().value, -40);
        assert_eq!(dial(&[reading("arctis:1/chatmix_game", 100.0, ""), reading("arctis:1/chatmix_chat", 0.0, "")]).unwrap().value, -100);
        assert_eq!(dial(&[reading("astro:3/balance", 0.0, "% game")]).unwrap().value, 100);
        assert_eq!(dial(&[reading("astro:3/balance", 100.0, "% game")]).unwrap().value, -100);
        assert_eq!(dial(&[reading("astro:3/balance", 50.0, "% game")]).unwrap().value, 0);
        assert_eq!(dial(&[reading("psu:4/balance", 50.0, "A")]), None, "another kind of balance");
    }
}

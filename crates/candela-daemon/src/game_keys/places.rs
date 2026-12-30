//! `game-folders.json` in the account's local Candela folder (`%LOCALAPPDATA%\candela`
//! on Windows, beside `instance.json`): where the games whose folder may be anywhere
//! were found last time, so that Star Citizen on another drive is found again when it
//! doesn't run. It holds a game's id and its folder, nothing else:
//!
//! ```json
//! { "star_citizen": "D:\\Games\\StarCitizen" }
//! ```
//!
//! Only the account's own service keeps it (a run with another settings file has no
//! place for it). It is written only when a place changes, read again just before (two
//! requests at once each keep their game), through the one writer of
//! Candela's files (whole or not at all, never through a link while Candela has
//! administrator rights), readable by the account only. A broken or missing file means
//! nothing is known. A folder in it goes through the same checks as any other: on a
//! network share it is refused. It is never part of an answer, of a problem report or
//! of an exported setup, and the log names it at debug level only.

use candela_games::files;
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The file's name in the account's Candela folder.
pub(crate) const FILE: &str = "game-folders.json";
/// The largest file read.
const MAX_FILE: u64 = 64 << 10;

/// Held while the file is read again and written, by every request's [`Remembered`]: what
/// one keeps, another that looked at the file before doesn't write over.
static WRITING: Mutex<()> = Mutex::new(());

/// The places kept, and the file they are kept in.
pub(crate) struct Remembered {
    file: Option<PathBuf>,
    known: Mutex<Map<String, Value>>,
}

impl Remembered {
    /// The places in `file` (none: kept nowhere).
    pub(crate) fn at(file: Option<PathBuf>) -> Remembered {
        let known = file.as_deref().map(read).unwrap_or_default();
        Remembered { file, known: Mutex::new(known) }
    }

    /// Where game `id` was found last time, if that is a folder on this PC.
    pub(crate) fn get(&self, id: &str) -> Option<PathBuf> {
        let known = crate::state::lock(&self.known);
        let p = PathBuf::from(known.get(id)?.as_str()?);
        (p.is_absolute() && super::find::on_this_pc(&p)).then_some(p)
    }

    /// Keeps `dir` as game `id`'s folder; the file is written only when it changes.
    pub(crate) fn set(&self, id: &str, dir: &Path) {
        let Some(file) = &self.file else { return };
        let Some(text) = dir.to_str() else { return };
        let mut known = crate::state::lock(&self.known);
        if known.get(id).and_then(Value::as_str) == Some(text) {
            return;
        }
        let _writing = crate::state::lock(&WRITING);
        // The file as it is now: another request may have kept a game since this one read it.
        *known = read(file);
        if known.get(id).and_then(Value::as_str) == Some(text) {
            return;
        }
        known.insert(id.to_string(), Value::String(text.to_string()));
        let body = serde_json::to_string_pretty(&*known).unwrap_or_default() + "\n";
        match files::write_private(file, body.as_bytes()) {
            Ok(()) => tracing::debug!("game keys: {id} is kept as found in {}", dir.display()),
            Err(e) => tracing::debug!("game keys: cannot keep where {id} is: {e}"),
        }
    }
}

/// The file's places: game ids with a folder each; anything else is left out.
fn read(file: &Path) -> Map<String, Value> {
    let Ok(text) = files::read_text(file, MAX_FILE) else { return Map::new() };
    match serde_json::from_str::<Value>(&text) {
        Ok(Value::Object(m)) => m.into_iter().filter(|(_, v)| v.is_string()).collect(),
        _ => Map::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_are_kept_and_read_back() {
        let dir = std::env::temp_dir().join(format!("candela-game-folders-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("candela").join(FILE);
        let kept = Remembered::at(Some(file.clone()));
        assert_eq!(kept.get("star_citizen"), None);
        let game = dir.join("Games").join("StarCitizen");
        kept.set("star_citizen", &game);
        assert_eq!(Remembered::at(Some(file.clone())).get("star_citizen"), Some(game.clone()));
        let written = std::fs::metadata(&file).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        kept.set("star_citizen", &game);
        assert_eq!(std::fs::metadata(&file).unwrap().modified().unwrap(), written, "not written again for the same place");
        // Nothing but ids and folders.
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(v.as_object().unwrap().len(), 1);
        // Kept nowhere: nothing written, nothing known.
        let nowhere = Remembered::at(None);
        nowhere.set("star_citizen", &game);
        assert_eq!(nowhere.get("star_citizen"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn two_requests_at_once_each_keep_their_game() {
        let dir = std::env::temp_dir().join(format!("candela-game-folders-two-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("candela").join(FILE);
        let (sc, wt) = (dir.join("Games").join("StarCitizen"), dir.join("Games").join("War Thunder"));
        // Both looked at the file before either kept a place.
        let (first, second) = (Remembered::at(Some(file.clone())), Remembered::at(Some(file.clone())));
        first.set("star_citizen", &sc);
        second.set("war_thunder", &wt);
        let now = Remembered::at(Some(file.clone()));
        assert_eq!((now.get("star_citizen"), now.get("war_thunder")), (Some(sc.clone()), Some(wt.clone())));
        // And from threads, many times over.
        let games: Vec<(String, PathBuf)> = (0..8).map(|i| (format!("game_{i}"), dir.join("Games").join(i.to_string()))).collect();
        let kept: Vec<Remembered> = games.iter().map(|_| Remembered::at(Some(file.clone()))).collect();
        std::thread::scope(|s| {
            for ((id, game), k) in games.iter().zip(&kept) {
                s.spawn(move || k.set(id, game));
            }
        });
        let now = Remembered::at(Some(file.clone()));
        for (id, game) in &games {
            assert_eq!(now.get(id).as_ref(), Some(game), "{id}");
        }
        assert_eq!(now.get("star_citizen"), Some(sc));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

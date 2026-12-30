//! The themes there are: the built-in ones (Candela Dark, Light and High contrast),
//! the bundled ones (T3 Code's twelve, `t3.rs`, and fourteen VS Code themes,
//! `bundled.rs`, all MIT) and the user's own, one file each in `themes/` beside
//! the settings. Ported in part from T3 Code's
//! `readPublishedThemes` and `readThemeFileGuarded` (`apps/server/src/
//! environmentTheme.ts` at 8d1497d4, MIT, © 2026 T3 Tools Inc.; see
//! THIRD-PARTY-NOTICES.md).
//!
//! The folder can be changed by any program of the user, so every file is read as
//! untrusted input, every time:
//!
//! - regular files only, never through a link and never a FIFO or a device
//!   ([`files::read_regular`]), each at most [`MAX_FILE`] bytes;
//! - at most [`MAX_USER_THEMES`] files looked at (sorted by name) and
//!   [`MAX_TOTAL`] bytes in all;
//! - only names that are theme ids and not reserved ([`super::reserved`]);
//! - each checked against the schema ([`Theme::checked`]).
//!
//! A file that fails is listed as a problem with the reason, not served. Writes are
//! atomic: a new temporary file, then a rename ([`files::write`]).

use super::import::Imported;
use super::{MAX_CSS, Theme, ThemeFile, bundled, reserved, t3, valid_id};
use crate::state::lock;
use candela_games::files;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The most theme files of the user's looked at.
pub const MAX_USER_THEMES: usize = 32;
/// The most bytes the user's theme files take together.
pub const MAX_TOTAL: u64 = 2 << 20;
/// The largest theme file: the longest custom CSS in any JSON encoding (up to 6
/// bytes a character for a `\uXXXX` escape), plus the colours and the palette.
pub const MAX_FILE: u64 = 6 * MAX_CSS as u64 + (64 << 10);
/// How long an import waits for the user to pick its themes.
const STAGED_FOR: Duration = Duration::from_secs(15 * 60);

/// Where a theme comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    Builtin,
    Bundled,
    User,
}

/// A theme and its id.
#[derive(Clone, Debug)]
pub struct Entry {
    pub id: String,
    pub origin: Origin,
    pub theme: Theme,
    /// Its file's size (the user's themes).
    pub bytes: u64,
}

/// The themes there are, and the user's files that couldn't be used.
#[derive(Clone, Debug, Default)]
pub struct Listing {
    pub themes: Vec<Entry>,
    /// File name, and why it isn't used.
    pub problems: Vec<(String, String)>,
}

/// Why a change was refused.
#[derive(Debug, PartialEq)]
pub enum StoreError {
    /// Not a theme (the reason).
    Bad(String),
    /// A built-in or bundled theme, or a reserved word.
    Reserved(String),
    NotFound(String),
    /// The limits are reached.
    Full(String),
    Io(String),
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Bad(s) | Self::Reserved(s) | Self::NotFound(s) | Self::Full(s) | Self::Io(s) => f.write_str(s),
        }
    }
}

/// The built-in themes: VS Code theme files of Candela's own.
const BUILTIN: [(&str, &str); 3] = [
    ("candela-dark", include_str!("builtin/candela-dark.json")),
    ("candela-light", include_str!("builtin/candela-light.json")),
    ("candela-hc", include_str!("builtin/candela-hc.json")),
];

/// The built-in and bundled themes, read once, in the order the gallery shows
/// them: Candela's own, T3 Code's, then the VS Code themes.
fn shipped() -> &'static [Entry] {
    static SHIPPED: OnceLock<Vec<Entry>> = OnceLock::new();
    SHIPPED.get_or_init(|| {
        let read = |id: &str, text: &str, origin: Origin| {
            let theme: Theme = serde_json::from_str(text).unwrap_or_else(|e| panic!("theme {id}: {e}"));
            let theme = theme.checked().unwrap_or_else(|e| panic!("theme {id}: {e}"));
            Entry { id: id.to_string(), origin, theme, bytes: 0 }
        };
        BUILTIN
            .iter()
            .map(|(id, text)| read(id, text, Origin::Builtin))
            .chain(t3::FILES.iter().chain(bundled::FILES.iter()).map(|(id, text)| read(id, text, Origin::Bundled)))
            .collect()
    })
}

/// The built-in or bundled theme `id`.
pub fn builtin(id: &str) -> Option<&'static Entry> {
    shipped().iter().find(|e| e.id == id)
}

/// An import waiting for the user to pick its themes.
struct Staged {
    token: String,
    at: Instant,
    found: Imported,
}

/// The theme store.
pub struct Store {
    dir: PathBuf,
    /// Counts changes, so pages know to read the list again.
    generation: AtomicU64,
    /// One change at a time: the limits count what is there.
    writing: Mutex<()>,
    staged: Mutex<Option<Staged>>,
    /// The accent the themes give, as it is followed.
    pub accent: super::accent::Follow,
}

impl Store {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir, generation: AtomicU64::new(0), writing: Mutex::new(()), staged: Mutex::new(None), accent: Default::default() }
    }

    /// The folder for `config_path`'s themes: `themes` beside it.
    pub fn dir_for(config_path: &Path) -> PathBuf {
        config_path.parent().unwrap_or(Path::new(".")).join("themes")
    }

    /// Counts changes made through the store.
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Relaxed)
    }

    fn changed(&self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
    }

    /// Counts a change made to the folder from outside the store (a setup
    /// restored), so pages read the list again.
    pub fn touched(&self) {
        self.changed();
    }

    fn path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.json"))
    }

    /// The user's themes, read and checked, and the files that failed.
    fn user(&self) -> Listing {
        let mut out = Listing::default();
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return out;
        };
        let mut names: Vec<String> = entries
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| n.ends_with(".json"))
            .collect();
        names.sort();
        let mut total = 0u64;
        let mut looked_at = 0;
        for name in names {
            let id = &name[..name.len() - ".json".len()];
            if !valid_id(id) || reserved(id) {
                out.problems.push((name.clone(), "the name is not a theme id Candela can use".into()));
                continue;
            }
            looked_at += 1;
            if looked_at > MAX_USER_THEMES {
                out.problems.push((name.clone(), format!("Candela reads at most {MAX_USER_THEMES} theme files")));
                continue;
            }
            match self.read(id) {
                Ok(e) => {
                    total += e.bytes;
                    if total > MAX_TOTAL {
                        out.problems.push((name, format!("the theme files take more than {} MB", MAX_TOTAL >> 20)));
                        continue;
                    }
                    out.themes.push(e);
                }
                Err(why) => out.problems.push((name, why)),
            }
        }
        out
    }

    /// The user's theme `id` (a valid id that isn't reserved), read and checked.
    fn read(&self, id: &str) -> Result<Entry, String> {
        let bytes = files::read_regular(&self.path(id), MAX_FILE).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => "there is no such theme".to_string(),
            _ => format!("the file can't be read: {e}"),
        })?;
        let theme: Theme = serde_json::from_slice(&bytes).map_err(|e| format!("the file is not a theme: {e}"))?;
        let theme = theme.checked()?;
        Ok(Entry { id: id.to_string(), origin: Origin::User, theme, bytes: bytes.len() as u64 })
    }

    /// Every theme: built-in, bundled, then the user's by id.
    pub fn list(&self) -> Listing {
        let mut out = self.user();
        let mut themes = shipped().to_vec();
        themes.append(&mut out.themes);
        out.themes = themes;
        out
    }

    /// Theme `id`, if there is one.
    pub fn get(&self, id: &str) -> Option<Entry> {
        if let Some(e) = builtin(id) {
            return Some(e.clone());
        }
        if !valid_id(id) || reserved(id) {
            return None;
        }
        // Through the listing, so the caps on the folder hold for one theme too.
        self.user().themes.into_iter().find(|e| e.id == id)
    }

    /// Saves the user's theme `id` (new or replacing one). Returns whether it is new.
    pub fn put(&self, id: &str, theme: Theme) -> Result<bool, StoreError> {
        if !valid_id(id) {
            return Err(StoreError::Bad(format!(
                "{id:?} is not a theme id: lowercase letters, digits and -, at most {} characters",
                super::MAX_ID
            )));
        }
        if reserved(id) {
            return Err(StoreError::Reserved(format!("{id:?} belongs to Candela: pick another id")));
        }
        let theme = theme.checked().map_err(StoreError::Bad)?;
        let _one = lock(&self.writing);
        self.write(id, &theme, &self.user())
    }

    /// Writes a checked theme, with the caps on the folder (`user` is its listing).
    /// Only with `writing` held.
    fn write(&self, id: &str, theme: &Theme, user: &Listing) -> Result<bool, StoreError> {
        let bytes = serde_json::to_vec_pretty(&ThemeFile::new(theme)).map_err(|e| StoreError::Io(e.to_string()))?;
        let existing = Self::room(id, bytes.len() as u64, user)?;
        let io = |e: std::io::Error| StoreError::Io(format!("saving the theme: {e}"));
        files::check_dir(&self.dir).map_err(io)?;
        files::write(&self.path(id), &bytes).map_err(io)?;
        self.changed();
        Ok(existing.is_none())
    }

    /// Whether a file of `len` bytes for theme `id` fits the caps on the folder
    /// (`user` is its listing); `Some` with the size of the file it replaces.
    fn room(id: &str, len: u64, user: &Listing) -> Result<Option<u64>, StoreError> {
        if len > MAX_FILE {
            return Err(StoreError::Bad(format!("the theme is larger than {} KB", MAX_FILE >> 10)));
        }
        let existing = user.themes.iter().find(|e| e.id == id).map(|e| e.bytes);
        if existing.is_none() && user.themes.len() >= MAX_USER_THEMES {
            return Err(StoreError::Full(format!("Candela keeps at most {MAX_USER_THEMES} themes of yours: delete one first")));
        }
        let others: u64 = user.themes.iter().filter(|e| e.id != id).map(|e| e.bytes).sum();
        if others + len > MAX_TOTAL {
            return Err(StoreError::Full(format!(
                "your themes would take more than {} MB: delete one first",
                MAX_TOTAL >> 20
            )));
        }
        Ok(existing)
    }

    /// Deletes the user's theme `id`.
    pub fn delete(&self, id: &str) -> Result<(), StoreError> {
        if builtin(id).is_some() {
            return Err(StoreError::Reserved("Candela's own themes can't be deleted".into()));
        }
        if !valid_id(id) || reserved(id) {
            return Err(StoreError::NotFound("there is no such theme".into()));
        }
        let _one = lock(&self.writing);
        let path = self.path(id);
        match std::fs::symlink_metadata(&path) {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(StoreError::NotFound("there is no such theme".into()));
            }
            Err(e) => return Err(StoreError::Io(e.to_string())),
        }
        files::remove(&path).map_err(|e| StoreError::Io(format!("deleting the theme: {e}")))?;
        self.changed();
        Ok(())
    }

    /// Keeps an import until the user picks from it; returns its token. A newer
    /// import replaces one still waiting.
    pub fn stage(&self, found: Imported) -> Result<String, String> {
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).map_err(|e| format!("no random numbers: {e}"))?;
        let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        *lock(&self.staged) = Some(Staged { token: token.clone(), at: Instant::now(), found });
        Ok(token)
    }

    /// Saves the themes picked (by their place) from the import `token`, under new
    /// ids made from their names; returns the ids. The import is used up once the
    /// picks are right; a theme picked twice is saved once. A light and a dark
    /// theme the import paired, both picked, are saved as a pair: each names the
    /// other's id and both keep the family the import gave them.
    pub fn commit(&self, token: &str, picks: &[usize]) -> Result<Vec<String>, StoreError> {
        let over = || StoreError::NotFound("that import is over: open the file again".into());
        let staged = {
            let mut slot = lock(&self.staged);
            if slot.as_ref().is_some_and(|s| s.at.elapsed() >= STAGED_FOR) {
                *slot = None;
            }
            let s = slot.as_ref().filter(|s| s.token == token).ok_or_else(over)?;
            if picks.is_empty() {
                return Err(StoreError::Bad("pick at least one theme".into()));
            }
            if let Some(i) = picks.iter().find(|&&i| i >= s.found.themes.len()) {
                return Err(StoreError::Bad(format!("the import has no theme {i}")));
            }
            slot.take().ok_or_else(over)?
        };
        let mut picked: Vec<usize> = Vec::new();
        for &i in picks {
            if !picked.contains(&i) {
                picked.push(i);
            }
        }
        let mut checked: Vec<Theme> =
            picked.iter().map(|&i| staged.found.themes[i].theme.clone().checked()).collect::<Result<_, _>>().map_err(StoreError::Bad)?;
        // One lock for finding free ids and writing, so no other change takes an id
        // between the two.
        let _one = lock(&self.writing);
        let user = self.user();
        if user.themes.len() + checked.len() > MAX_USER_THEMES {
            return Err(StoreError::Full(format!(
                "Candela keeps at most {MAX_USER_THEMES} themes of yours: {} more fit",
                MAX_USER_THEMES.saturating_sub(user.themes.len())
            )));
        }
        // The ids first, so each half of a pair can name the other's.
        let mut ids: Vec<String> = Vec::new();
        for theme in &checked {
            let id = self.free_id(&super::slug(&theme.name), &ids, &user);
            ids.push(id);
        }
        for (k, theme) in checked.iter_mut().enumerate() {
            let other = staged.found.themes[picked[k]].pair.and_then(|j| picked.iter().position(|&p| p == j));
            theme.pair = other.map(|m| ids[m].clone());
            if theme.pair.is_none() {
                theme.family = None;
            }
        }
        for (id, theme) in ids.iter().zip(&checked) {
            self.write(id, theme, &self.user())?;
        }
        Ok(ids)
    }

    /// `base`, or `base-2`, `base-3`, … : an id no theme has (nor one of `taken`).
    fn free_id(&self, base: &str, taken: &[String], user: &Listing) -> String {
        let used = |id: &str| reserved(id) || taken.iter().any(|t| t == id) || user.themes.iter().any(|e| e.id == id) || self.path(id).exists();
        if !used(base) && valid_id(base) {
            return base.to_string();
        }
        for n in 2.. {
            let suffix = format!("-{n}");
            let stem = &base[..base.len().min(super::MAX_ID - suffix.len())];
            let id = format!("{}{suffix}", stem.trim_end_matches('-'));
            if !used(&id) && valid_id(&id) {
                return id;
            }
        }
        unreachable!("an id is always free")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::themes::{Colors, Kind};

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("candela-themes-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn theme(name: &str) -> Theme {
        Theme {
            name: name.into(),
            kind: Kind::Dark,
            family: None,
            pair: None,
            source: None,
            licence: None,
            copyright: None,
            colors: Colors(vec![("editor.background".into(), "#101014".into()), ("button.background".into(), "#7aa2f7".into())]),
            palette: Vec::new(),
            candela: None,
        }
    }

    #[test]
    fn the_shipped_themes_read_and_are_reserved() {
        let ids: Vec<&str> = shipped().iter().map(|e| e.id.as_str()).collect();
        assert_eq!(&ids[..3], ["candela-dark", "candela-light", "candela-hc"]);
        assert_eq!(ids.len(), 3 + t3::FILES.len() + bundled::FILES.len());
        assert!(ids[3..15].iter().all(|id| id.starts_with("t3-")), "T3 Code's themes come after Candela's: {ids:?}");
        for e in shipped() {
            assert!(reserved(&e.id), "{}", e.id);
            assert!(valid_id(&e.id), "{}", e.id);
            if e.origin == Origin::Bundled {
                assert_eq!(e.theme.licence.as_deref(), Some("MIT"), "{}", e.id);
                assert!(e.theme.copyright.is_some() && !e.theme.palette.is_empty(), "{}", e.id);
                let src = e.theme.source.as_ref().unwrap();
                assert!(src.url.is_some() && src.sha256.is_some() && src.version.is_some(), "{}", e.id);
            }
        }
        assert_eq!(builtin("candela-hc").unwrap().theme.kind, Kind::Hc);
    }

    #[test]
    fn themes_are_saved_listed_and_deleted() {
        let dir = temp_dir("crud");
        let store = Store::new(dir.clone());
        assert_eq!(store.put("my-desk", theme("My desk")), Ok(true));
        assert_eq!(store.put("my-desk", theme("My desk 2")), Ok(false));
        let e = store.get("my-desk").unwrap();
        assert_eq!((e.origin, e.theme.name.as_str()), (Origin::User, "My desk 2"));
        assert_eq!(e.theme.colors.get("editor.background"), Some("#101014ff"));
        let text = std::fs::read_to_string(dir.join("my-desk.json")).unwrap();
        assert!(text.starts_with("{\n  \"$schema\": \"vscode://schemas/color-theme\",\n  \"name\": \"My desk 2\""), "{text}");
        let list = store.list();
        assert_eq!(list.themes.last().unwrap().id, "my-desk");
        assert!(list.problems.is_empty());
        assert_eq!(store.generation(), 2);
        store.delete("my-desk").unwrap();
        assert!(store.get("my-desk").is_none());
        assert!(matches!(store.delete("my-desk"), Err(StoreError::NotFound(_))));
        assert!(matches!(store.delete("dracula"), Err(StoreError::Reserved(_))));
        for id in ["dracula", "candela-dark", "system", "con", "import"] {
            assert!(matches!(store.put(id, theme("x")), Err(StoreError::Reserved(_))), "{id}");
        }
        for id in ["", "My-Desk", "../x", "a/b", "a.json", &"a".repeat(49)] {
            assert!(matches!(store.put(id, theme("x")), Err(StoreError::Bad(_))), "{id:?}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_caps_hold() {
        let dir = temp_dir("caps");
        let store = Store::new(dir.clone());
        for i in 0..MAX_USER_THEMES {
            store.put(&format!("t{i:02}"), theme("T")).unwrap();
        }
        assert!(matches!(store.put("one-more", theme("T")), Err(StoreError::Full(_))));
        // Replacing one is still fine.
        store.put("t00", theme("T again")).unwrap();
        // Files dropped in by hand past the cap are left out, with the reason.
        std::fs::write(dir.join("zz.json"), std::fs::read(dir.join("t00.json")).unwrap()).unwrap();
        let list = store.list();
        assert_eq!(list.themes.iter().filter(|e| e.origin == Origin::User).count(), MAX_USER_THEMES);
        assert!(list.problems.iter().any(|(f, why)| f == "zz.json" && why.contains("at most 32")), "{:?}", list.problems);
        let _ = std::fs::remove_dir_all(&dir);

        // The total: a few themes with long custom CSS.
        let dir = temp_dir("total");
        let store = Store::new(dir.clone());
        let mut big = theme("Big");
        big.candela = Some(crate::themes::Extra { css: Some("a{}".repeat(30_000)) });
        let mut saved = 0;
        let full = loop {
            match store.put(&format!("big-{saved}"), big.clone()) {
                Ok(_) => saved += 1,
                Err(e) => break e,
            }
        };
        assert!(matches!(full, StoreError::Full(ref s) if s.contains("2 MB")), "{full:?}");
        assert!(saved >= 2);
        // CSS over the limit is refused before anything is written.
        big.candela = Some(crate::themes::Extra { css: Some("a".repeat(MAX_CSS + 1)) });
        assert!(matches!(store.put("too-long", big), Err(StoreError::Bad(_))));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn broken_and_hostile_files_are_listed_as_problems_never_served() {
        let dir = temp_dir("hostile");
        let store = Store::new(dir.clone());
        store.put("good", theme("Good")).unwrap();
        let w = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
        w("not-json.json", "{");
        w("bad-colour.json", r#"{"name": "X", "type": "dark", "colors": {"editor.background": "url(evil)"}}"#);
        w("bad-type.json", r##"{"name": "X", "type": "sepia", "colors": {"editor.background": "#000"}}"##);
        w("Upper.json", r##"{"name": "X", "type": "dark", "colors": {"editor.background": "#000"}}"##);
        w("dracula.json", r##"{"name": "X", "type": "dark", "colors": {"editor.background": "#000"}}"##);
        w("unknown.json", r##"{"name": "Kept", "type": "dark", "colors": {"editor.background": "#000", "future.key": "#fff"}, "later": 1}"##);
        std::fs::write(dir.join("huge.json"), vec![b' '; MAX_FILE as usize + 1]).unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.join("good.json"), dir.join("link.json")).unwrap();
            let made = std::process::Command::new("mkfifo").arg(dir.join("fifo.json")).status().unwrap();
            assert!(made.success());
        }
        let list = store.list();
        let users: Vec<&str> = list.themes.iter().filter(|e| e.origin == Origin::User).map(|e| e.id.as_str()).collect();
        assert_eq!(users, ["good", "unknown"]);
        let kept = store.get("unknown").unwrap();
        assert_eq!(kept.theme.colors.get("future.key"), None, "unknown keys are never served");
        let mut problems: Vec<&str> = list.problems.iter().map(|(f, _)| f.as_str()).collect();
        problems.sort();
        let mut expected = vec!["Upper.json", "bad-colour.json", "bad-type.json", "dracula.json", "huge.json", "not-json.json"];
        #[cfg(unix)]
        expected.extend(["fifo.json", "link.json"]);
        expected.sort();
        assert_eq!(problems, expected);
        for (f, why) in &list.problems {
            match f.as_str() {
                "huge.json" => assert!(why.contains("larger than"), "{why}"),
                "bad-colour.json" => assert!(why.contains("not a colour"), "{why}"),
                _ => {}
            }
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn imports_are_staged_then_saved_under_free_ids() {
        let dir = temp_dir("stage");
        let store = Store::new(dir.clone());
        store.put("dracula-2", theme("Taken")).unwrap();
        let found = |name: &str| crate::themes::import::Found { theme: theme(name), file: "x.json".into(), pair: None };
        let token = store.stage(Imported { themes: vec![found("Dracula"), found("Dracula"), found("Mine")], ..Imported::default() }).unwrap();
        assert!(matches!(store.commit("nope", &[0]), Err(StoreError::NotFound(_))));
        // Wrong picks leave the import waiting.
        assert!(matches!(store.commit(&token, &[5]), Err(StoreError::Bad(_))));
        assert!(matches!(store.commit(&token, &[]), Err(StoreError::Bad(_))));
        // A theme picked twice is saved once.
        assert_eq!(store.commit(&token, &[0, 1, 2, 2]).unwrap(), ["dracula-3", "dracula-4", "mine"]);
        assert!(matches!(store.commit(&token, &[0]), Err(StoreError::NotFound(_))));
        // A newer import replaces one still waiting.
        let first = store.stage(Imported { themes: vec![found("One")], ..Imported::default() }).unwrap();
        let second = store.stage(Imported { themes: vec![found("Two")], ..Imported::default() }).unwrap();
        assert!(matches!(store.commit(&first, &[0]), Err(StoreError::NotFound(_))));
        assert_eq!(store.commit(&second, &[0]).unwrap(), ["two"]);
        // Picks that don't all fit save none.
        for i in 0..(MAX_USER_THEMES - 6) {
            store.put(&format!("t{i}"), theme("T")).unwrap();
        }
        assert_eq!(store.user().themes.len(), MAX_USER_THEMES - 1);
        let token = store.stage(Imported { themes: vec![found("A"), found("B")], ..Imported::default() }).unwrap();
        assert!(matches!(store.commit(&token, &[0, 1]), Err(StoreError::Full(m)) if m.contains("1 more fit")));
        assert_eq!(store.user().themes.len(), MAX_USER_THEMES - 1);
        let _ = std::fs::remove_dir_all(dir);
    }
}

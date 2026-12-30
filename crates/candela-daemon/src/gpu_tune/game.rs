//! The real-game step: Quake II RTX, a path-traced game the stability test's
//! description names as one tool's game load (docs/protocols/gpu-stability-testing.md,
//! 3.1 and 9.2), found in the user's Steam libraries by the name its Steam
//! manifest gives it. Nothing is downloaded.
//!
//! **Or an installed benchmark** (`gpu_bench/installed.rs`), or the game, chosen by its
//! id (`end_with`): Candela has Explorer open it as the signed-in user ([`End`]).
//! FurMark runs its test for the whole step by itself; in the others the user starts
//! theirs.
//!
//! **Without `end_with` Candela doesn't start the game.** The description gives neither the game's
//! command line for its demo playback (timedemo) nor how the tool it describes
//! starts it (open question in the description), and Candela's service runs
//! with rights a game shouldn't get (root on Linux, the service account on
//! Windows). So the step asks the user to start the game and play (or run its
//! demo themselves) while the readings, the coverage and the crash watcher
//! record; the test's own load rests meanwhile.

use crate::gpu_bench::installed::{self, Mode};
use crate::state::AppState;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The game's name, as its Steam manifest has it.
pub const NAME: &str = "Quake II RTX";

/// The game, found.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub name: String,
    pub folder: PathBuf,
}

/// The game's id among the programs a search can end with.
const ID: &str = "q2rtx";

/// What a search ends with.
#[derive(Clone, Debug, PartialEq)]
pub struct End {
    pub name: String,
    pub minutes: u32,
    /// The program Candela opens; `None`: the user starts it.
    open: Option<installed::Found>,
    /// The card's number among Vulkan's devices, where there are several.
    index: Option<u32>,
}

impl End {
    /// Program `id`, or without one the game, which the user starts.
    pub fn new(s: &AppState, demo: bool, id: Option<&str>, minutes: u32) -> Result<Self, String> {
        let game = || find(demo).ok_or_else(|| format!("{NAME} isn't installed"));
        let Some(id) = id else { return Ok(Self { name: game()?.name, minutes, open: None, index: None }) };
        let program = installed::program(id).ok_or_else(|| format!("no benchmark {id}"))?;
        let open = crate::gpu_bench::programs(s).into_iter().find(|f| f.program.id == id);
        if open.is_none() {
            if id != ID {
                return Err(format!("{} isn't installed", program.name));
            }
            game()?;
        }
        Ok(Self { name: program.name.into(), minutes, open, index: None })
    }

    /// On the card at `index` among Vulkan's devices, where there are several.
    pub fn on_device(self, index: Option<u32>) -> Self {
        Self { index, ..self }
    }

    /// The arguments of the program Candela opens: the step's minutes and the card.
    fn args(&self) -> Option<String> {
        self.open.as_ref().map(|f| format!("{}{}", f.args_for(self.minutes), f.device_arg(self.index)))
    }

    /// Opens it (in the demo nothing is opened); what the user does then.
    pub fn begin(&self, s: &AppState, demo: bool) -> String {
        let (name, minutes) = (&self.name, self.minutes);
        let by_hand = format!("Start {name} now and play: Candela records the card for {minutes} minutes");
        let (Some(found), Some(args)) = (&self.open, self.args()) else { return by_hand };
        if !demo && let Err(e) = found.start(s, &args) {
            tracing::warn!("GPU tuning: {name:?} couldn't be opened: {e:?}");
            return by_hand;
        }
        match found.program.mode {
            Mode::Itself => format!("{name} runs: Candela records the card for {minutes} minutes"),
            Mode::You => format!("Start the test in {name}, or play: Candela records the card for {minutes} minutes"),
        }
    }

    /// Asks the test Candela started itself to close: it would go on at stock.
    /// One started a moment ago is looked for a while ([`installed::CLOSE_LOOK`]).
    pub fn over(&self, s: &Arc<AppState>, demo: bool) {
        if let Some(found) = self.open.as_ref().filter(|f| !demo && f.program.mode == Mode::Itself) {
            found.close(s);
        }
    }
}

/// For the page: what a search can end with; the game first, found or not.
pub fn choices(s: &AppState, demo: bool) -> Value {
    let found = crate::gpu_bench::programs(s);
    let game = find(demo).is_some() || found.iter().any(|f| f.program.id == ID);
    let mut out = vec![json!({ "id": ID, "name": NAME, "found": game })];
    out.extend(found.iter().filter(|f| f.program.id != ID).map(|f| json!({ "id": f.program.id, "name": f.program.name, "found": true })));
    Value::Array(out)
}

/// The value of `"key"  "value"` on one line of a Steam manifest.
fn value(line: &str, key: &str) -> Option<String> {
    let rest = line.trim().strip_prefix('"')?.strip_prefix(key)?.strip_prefix('"')?.trim();
    Some(rest.strip_prefix('"')?.strip_suffix('"')?.replace("\\\\", "\\"))
}

/// The game's folder in one Steam library, from its manifest.
fn in_library(lib: &Path) -> Option<PathBuf> {
    let apps = lib.join("steamapps");
    for e in fs::read_dir(&apps).ok()?.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if !(name.starts_with("appmanifest_") && name.ends_with(".acf")) {
            continue;
        }
        let Ok(text) = fs::read_to_string(e.path()) else { continue };
        if text.lines().filter_map(|l| value(l, "name")).any(|n| n == NAME) {
            let dir = text.lines().find_map(|l| value(l, "installdir"))?;
            // A folder name, never a way out of the library.
            if dir.is_empty() || dir.contains(['/', '\\']) || dir == ".." {
                return None;
            }
            let folder = apps.join("common").join(dir);
            return folder.is_dir().then_some(folder);
        }
    }
    None
}

/// The game in the Steam libraries under `roots`.
pub fn find_in(roots: &[PathBuf]) -> Option<Found> {
    roots
        .iter()
        .flat_map(|r| candela_games::installed::steam_libraries(r))
        .find_map(|lib| in_library(&lib))
        .map(|folder| Found { name: NAME.into(), folder })
}

/// The game on this PC; the demo has it (a made-up folder).
pub fn find(demo: bool) -> Option<Found> {
    if demo {
        return Some(Found { name: NAME.into(), folder: PathBuf::from("Steam/steamapps/common/Quake II RTX") });
    }
    #[cfg(test)]
    {
        None
    }
    #[cfg(not(test))]
    {
        find_in(&candela_games::installed::steam_roots())
    }
}

/// For the page: whether the step can be offered.
pub fn view(demo: bool) -> Value {
    match find(demo) {
        Some(f) => json!({
            "found": true,
            "name": f.name,
            "folder": f.folder.display().to_string(),
            "starts_game": false,
        }),
        None => json!({ "found": false, "name": NAME }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn furmark_is_given_the_card_where_there_are_several() {
        let s = crate::state::AppState::new(crate::config::Config::default(), std::env::temp_dir().join("candela-gputune-game-index/config.json"), crate::config::Overrides { demo: true, no_hid: true, ..Default::default() });
        let end = End::new(&s, true, Some("furmark2"), 5).unwrap();
        assert!(!end.args().unwrap().contains("--gpu-index"));
        let args = end.on_device(Some(1)).args().unwrap();
        assert!(args.ends_with("--max-time 300 --gpu-index 1"), "{args}");
        // Programs the user starts the test in have no such option.
        assert!(!End::new(&s, true, Some("3dmark"), 5).unwrap().on_device(Some(1)).args().unwrap().contains("--gpu-index"));
    }

    #[test]
    fn found_by_its_manifest_name() {
        let root = std::env::temp_dir().join(format!("candela-gputune-game-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let lib = root.join("lib2");
        fs::create_dir_all(root.join("steamapps")).unwrap();
        // (Steam doubles the backslashes.)
        fs::write(
            root.join("steamapps/libraryfolders.vdf"),
            format!("\"libraryfolders\"\n{{\n\"1\"\n{{\n\"path\"\t\t\"{}\"\n}}\n}}\n", lib.display().to_string().replace('\\', r"\\")),
        )
        .unwrap();
        fs::create_dir_all(lib.join("steamapps/common/Q2RTX")).unwrap();
        fs::write(lib.join("steamapps/appmanifest_1.acf"), "\"AppState\"\n{\n\t\"name\"\t\t\"Some Other Game\"\n\t\"installdir\"\t\t\"Other\"\n}\n").unwrap();
        assert_eq!(find_in(std::slice::from_ref(&root)), None);
        fs::write(lib.join("steamapps/appmanifest_2.acf"), "\"AppState\"\n{\n\t\"name\"\t\t\"Quake II RTX\"\n\t\"installdir\"\t\t\"Q2RTX\"\n}\n").unwrap();
        let f = find_in(std::slice::from_ref(&root)).unwrap();
        assert_eq!(f.folder, lib.join("steamapps/common/Q2RTX"));
        // A folder that leads out of the library is ignored.
        fs::write(lib.join("steamapps/appmanifest_2.acf"), "\"name\" \"Quake II RTX\"\n\"installdir\" \"..\"\n").unwrap();
        assert_eq!(find_in(std::slice::from_ref(&root)), None);
        let _ = fs::remove_dir_all(&root);
        assert!(find(true).is_some() && find(false).is_none());
    }
}

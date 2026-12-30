//! The benchmark programs Candela knows, where they are on this PC, and their
//! start.
//!
//! - **Found** in three places only, never by searching the disk: Steam's library
//!   folders, Windows' list of installed apps for all users, and the folder the
//!   program's own setup suggests. The program file must be there under its own
//!   name. Nothing is downloaded or installed, and no other path is ever started.
//! - **Started** by Explorer (`elevation::start_unelevated`), so as the signed-in
//!   user and without administrator rights, whatever rights Candela has.
//! - **Which**: those whose terms don't keep another program from starting them
//!   (GravityMark's do, so it isn't here). FurMark 2's say "free for any use".
//!
//! Which test runs is the program's business: FurMark's documented command line
//! starts its one-minute test, which ends by itself ([`Mode::Itself`]); the others'
//! free editions have none for a graphics test alone, so the user starts it there
//! ([`Mode::You`]).

use crate::state::AppState;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

/// Who starts the program's test.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Candela, and it ends by itself.
    Itself,
    /// The user, in the program that Candela opened.
    You,
}

/// One of the programs.
#[derive(Debug, PartialEq)]
pub struct Program {
    pub id: &'static str,
    pub name: &'static str,
    pub mode: Mode,
    /// Its maker's page.
    pub website: &'static str,
    pub steam: Option<u32>,
    /// How its name in Windows' list of installed apps begins (one of these).
    listed: &'static [&'static str],
    /// Folders its setup suggests, below Program Files.
    folders: &'static [&'static str],
    /// The file that is started, below its folder (the first that is there).
    file: &'static [&'static str],
    args: &'static str,
    /// Its smaller tests, for a screen too small for the one above, where the program
    /// ends at once; and what the result says then.
    pub smaller: &'static [(&'static str, &'static str)],
    /// Its own list of results, below its folder.
    scores: Option<&'static str>,
    /// The same for a test of this many seconds (put after it), where that is known.
    lasting: Option<&'static str>,
    /// The processes that draw its test, lowercase without `.exe`; a `*` at the end
    /// stands for anything.
    draws: &'static [&'static str],
    /// Its menu's processes. (Others' menus are called "launcher" too: they count by
    /// their folder.)
    menus: &'static [&'static str],
    /// Its test draws no frames on the screen: the card's load tells when it runs.
    pub blind: bool,
    /// Its test comes in several processes with pauses between them, seconds.
    pub gap_s: u32,
}

pub const PROGRAMS: &[Program] = &[
    Program {
        id: "furmark2",
        name: "FurMark 2",
        mode: Mode::Itself,
        website: "https://www.geeks3d.com/furmark/",
        steam: None,
        listed: &["Geeks3D FurMark 2"],
        folders: &[r"Geeks3D\FurMark2_x64"],
        file: &["furmark.exe"],
        // The options are documented: https://geeks3d.com/furmark/command-line/
        args: "--demo furmark-vk --benchmark --max-time 60 --p1440 --no-score-box",
        smaller: &[
            ("--demo furmark-vk --benchmark --max-time 60 --p1080 --no-score-box", "measured at 1920 × 1080: the screen is too small for 2560 × 1440"),
            ("--demo furmark-vk --benchmark --max-time 60 --p720 --no-score-box", "measured at 1280 × 720: the screen is too small for 1920 × 1080"),
        ],
        scores: Some("_scores.csv"),
        lasting: Some("--demo furmark-vk --width 2560 --height 1440 --max-time"),
        draws: &["furmark"],
        menus: &[],
        blind: false,
        gap_s: 2,
    },
    Program {
        id: "3dmark",
        name: "3DMark",
        mode: Mode::You,
        website: "https://www.3dmark.com/",
        steam: Some(223_850),
        listed: &["3DMark"],
        folders: &[r"UL\3DMark", r"Futuremark\3DMark"],
        file: &[r"bin\x64\3DMark.exe", "3DMark.exe", r"bin\x64\3DMarkLauncher.exe", "3DMarkLauncher.exe"],
        args: "",
        smaller: &[],
        scores: None,
        lasting: None,
        draws: &["3dmark*"],
        menus: &["3dmark", "3dmarklauncher"],
        blind: false,
        gap_s: 30,
    },
    Program {
        id: "superposition",
        name: "Unigine Superposition",
        mode: Mode::You,
        website: "https://benchmark.unigine.com/superposition",
        steam: None,
        listed: &["Unigine Superposition Benchmark", "Superposition Benchmark"],
        folders: &[r"Unigine\Superposition Benchmark"],
        file: &["Superposition.exe", r"bin\launcher.exe"],
        args: "",
        smaller: &[],
        scores: None,
        lasting: None,
        draws: &["superposition"],
        menus: &["launcher"],
        blind: false,
        gap_s: 5,
    },
    Program {
        id: "heaven",
        name: "Unigine Heaven",
        mode: Mode::You,
        website: "https://benchmark.unigine.com/heaven",
        steam: None,
        listed: &["Heaven Benchmark", "Unigine Heaven"],
        folders: &[r"Unigine\Heaven Benchmark 4.0"],
        file: &["heaven.bat"],
        args: "",
        smaller: &[],
        scores: None,
        lasting: None,
        draws: &["heaven"],
        menus: &["browser_x86"],
        blind: false,
        gap_s: 5,
    },
    Program {
        id: "valley",
        name: "Unigine Valley",
        mode: Mode::You,
        website: "https://benchmark.unigine.com/valley",
        steam: None,
        listed: &["Valley Benchmark", "Unigine Valley"],
        folders: &[r"Unigine\Valley Benchmark 1.0"],
        file: &["valley.bat"],
        args: "",
        smaller: &[],
        scores: None,
        lasting: None,
        draws: &["valley"],
        menus: &["browser_x86"],
        blind: false,
        gap_s: 5,
    },
    Program {
        id: "cinebench",
        name: "Cinebench",
        mode: Mode::You,
        website: "https://www.maxon.net/cinebench",
        steam: None,
        listed: &["Cinebench"],
        folders: &[],
        file: &["Cinebench.exe"],
        args: "",
        smaller: &[],
        scores: None,
        lasting: None,
        draws: &["cinebench"],
        menus: &[],
        blind: true,
        gap_s: 5,
    },
    Program {
        id: "q2rtx",
        name: "Quake II RTX",
        mode: Mode::You,
        website: "https://store.steampowered.com/app/1089130/",
        steam: Some(1_089_130),
        listed: &[],
        folders: &[],
        file: &["q2rtx.exe"],
        args: "",
        smaller: &[],
        scores: None,
        lasting: None,
        draws: &["q2rtx"],
        menus: &[],
        blind: false,
        gap_s: 5,
    },
];

pub fn program(id: &str) -> Option<&'static Program> {
    PROGRAMS.iter().find(|p| p.id == id)
}

/// A process name as the lists here have it.
fn bare(process: &str) -> String {
    let name = process.trim().to_lowercase();
    name.strip_suffix(".exe").unwrap_or(&name).to_string()
}

impl Program {
    /// Whether process `name` draws its test.
    pub fn draws(&self, name: &str) -> bool {
        let name = bare(name);
        !self.menus.contains(&name.as_str())
            && self.draws.iter().any(|d| match d.strip_suffix('*') {
                Some(start) => name.starts_with(start),
                None => name == *d,
            })
    }

}

/// A program of the list, found on this PC.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub program: &'static Program,
    pub folder: PathBuf,
    /// What is started, and with which arguments.
    pub path: PathBuf,
    pub args: String,
    pub version: Option<String>,
}

/// An entry of Windows' list of installed apps: its folder and version.
pub type Listed = (PathBuf, Option<String>);

/// `relative` (written with `\`) below `folder`, if that file is there and leads
/// nowhere else.
fn file_in(folder: &Path, relative: &str) -> Option<PathBuf> {
    let path = relative.split('\\').fold(folder.to_path_buf(), |p, part| p.join(part));
    let inside = || std::fs::canonicalize(&path).ok()?.starts_with(std::fs::canonicalize(folder).ok()?).then_some(());
    (path.is_file() && inside().is_some()).then_some(path)
}

/// Looks for `p` in the three places.
fn find_in(p: &'static Program, steam_roots: &[PathBuf], listed: &dyn Fn(&str) -> Option<Listed>, program_files: &[PathBuf]) -> Option<Found> {
    let file = |folder: &Path| p.file.iter().find_map(|f| file_in(folder, f));
    if let Some(app) = p.steam
        && let Some(folder) = candela_games::installed::steam_app_folder(app, steam_roots)
        && file(&folder).is_some()
        // Steam starts its programs itself: some don't run without it.
        && let Some(steam) = steam_roots.iter().find_map(|r| file_in(r, "steam.exe"))
    {
        return Some(Found { program: p, folder, path: steam, args: format!("-applaunch {app}"), version: None });
    }
    let entry = p.listed.iter().find_map(|begins| listed(begins));
    let version = entry.as_ref().and_then(|e| e.1.clone());
    let places = entry.into_iter().map(|e| e.0).chain(
        program_files.iter().flat_map(|root| p.folders.iter().map(move |f| f.split('\\').fold(root.clone(), |p, part| p.join(part)))),
    );
    let (path, folder) = places.into_iter().find_map(|folder| Some((file(&folder)?, folder)))?;
    Some(Found { program: p, folder, path, args: p.args.into(), version })
}

/// How long a program Candela started is looked for to close it.
pub const CLOSE_LOOK: Duration = Duration::from_secs(15);
/// A look for it this often.
const CLOSE_EVERY: Duration = Duration::from_millis(500);

/// Asks every process `running` lists to close (`ask`: whether a window was
/// asked) until one was asked and none is left, or `look` has passed.
fn close_until(look: Duration, every: Duration, mut running: impl FnMut() -> Vec<String>, mut ask: impl FnMut(&str) -> bool) {
    let t0 = Instant::now();
    let mut asked = false;
    loop {
        let now = running();
        if asked && now.is_empty() {
            return;
        }
        for name in &now {
            asked |= ask(name);
        }
        if t0.elapsed() >= look {
            return;
        }
        std::thread::sleep(every);
    }
}

/// Whether `file` (as Windows names a process's: `\Device\HarddiskVolume3\…`) is below
/// `folder`, on whichever drive.
fn below(folder: &Path, file: &str) -> bool {
    let folder = folder.to_string_lossy().replace('/', r"\").to_lowercase();
    let folder = folder.trim_end_matches('\\');
    let folder = folder.split_once(':').map_or(folder, |(_, rest)| rest);
    !folder.is_empty() && file.to_lowercase().contains(&format!(r"{folder}\"))
}

/// The average frame rate in the last line of FurMark's list of results: a line of
/// names, then one per result, with commas between.
fn last_fps(csv: &str) -> Option<f64> {
    let mut lines = csv.lines().filter(|l| !l.trim().is_empty());
    let at = lines.next()?.split(',').position(|name| name.trim() == "avg_fps")?;
    lines.next_back()?.split(',').nth(at)?.trim().parse().ok().filter(|v: &f64| v.is_finite() && *v > 0.0)
}

/// Every program of the list that is on this PC.
#[cfg(all(windows, not(test)))]
pub fn find() -> Vec<Found> {
    let steam = candela_games::installed::steam_roots();
    let program_files: Vec<PathBuf> = ["ProgramFiles", "ProgramFiles(x86)"].iter().filter_map(|v| std::env::var_os(v).map(PathBuf::from)).collect();
    let listed = |begins: &str| crate::system::win::app_folder(begins);
    PROGRAMS.iter().filter_map(|p| find_in(p, &steam, &listed, &program_files)).collect()
}

/// Elsewhere there is no way to count a program's frames, nor a desktop shell that
/// starts it for the user; tests don't look at this PC.
#[cfg(any(not(windows), test))]
pub fn find() -> Vec<Found> {
    let _ = find_in;
    Vec::new()
}

impl Found {
    /// Whether any of its processes runs, its menu included.
    pub fn runs(&self, s: &AppState) -> bool {
        let processes = &s.game_ctx.processes;
        processes.running().iter().any(|n| self.program.draws(n))
            || processes
                .named(&self.program.menus.iter().map(ToString::to_string).collect())
                .iter()
                .any(|p| p.path.as_deref().is_some_and(|file| below(&self.folder, file)))
    }

    /// The frame rate the program wrote down itself since `since`.
    pub fn own_fps(&self, since: SystemTime) -> Option<f64> {
        let file = self.folder.join(self.program.scores?);
        if std::fs::metadata(&file).ok()?.modified().ok()? < since {
            return None;
        }
        last_fps(&String::from_utf8_lossy(&candela_games::files::read(&file, 1 << 20).ok()?))
    }

    /// Its arguments for a test of `minutes`.
    pub fn args_for(&self, minutes: u32) -> String {
        self.program.lasting.map_or_else(|| self.args.clone(), |l| format!("{l} {}", minutes * 60))
    }

    /// What its arguments get for the card at `index` among Vulkan's devices,
    /// where there are several (FurMark takes another one otherwise).
    pub fn device_arg(&self, index: Option<u32>) -> String {
        index.filter(|_| self.program.id == "furmark2").map(|i| format!(" --gpu-index {i}")).unwrap_or_default()
    }

    /// Asks the processes that draw its test to close, and goes on looking for
    /// them for [`CLOSE_LOOK`] on a thread of its own: one started a moment ago
    /// isn't in the list of processes yet (it is read every 2 s), or has no
    /// window to ask yet.
    pub fn close(&self, s: &Arc<AppState>) {
        let (s, program) = (Arc::clone(s), self.program);
        let running = {
            let s = Arc::clone(&s);
            move || s.game_ctx.processes.running().into_iter().filter(|n| program.draws(n)).collect()
        };
        let ask = move |name: &str| crate::companions::ask_to_close(&s, name);
        let spawned = std::thread::Builder::new().name("gpu-bench-close".into()).spawn(move || close_until(CLOSE_LOOK, CLOSE_EVERY, running, ask));
        if let Err(e) = spawned {
            tracing::warn!("{:?} can't be asked to close (no thread): {e}", program.name);
        }
    }

    /// Has Explorer start it.
    pub fn start(&self, s: &AppState, args: &str) -> Result<(), String> {
        crate::companions::start_as_user(s, &self.path, args)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_program_is_known_by_its_processes() {
        let p = program("3dmark").unwrap();
        assert!(p.draws("3DMarkSteelNomad.exe") && !p.draws("3DMark.exe") && !p.draws("furmark"));
        assert!(program("nothing").is_none());
        // A menu by its folder.
        let folder = Path::new(r"C:\Program Files\Unigine\Superposition Benchmark\");
        assert!(below(folder, r"\Device\HarddiskVolume3\Program Files\Unigine\Superposition Benchmark\bin\launcher.exe"));
        assert!(!below(folder, r"\Device\HarddiskVolume3\Program Files\Some Game\launcher.exe"));
        assert!(!below(Path::new(r"C:\"), r"\Device\HarddiskVolume3\Program Files\Some Game\launcher.exe"));
    }

    #[test]
    fn a_program_started_a_moment_ago_is_still_asked_to_close() {
        // Not in the list on the first two looks, then there until it was asked.
        let (mut looks, mut asked) = (0, Vec::new());
        let running = || {
            looks += 1;
            if (3..5).contains(&looks) { vec!["furmark.exe".to_string()] } else { Vec::new() }
        };
        close_until(Duration::from_secs(5), Duration::from_millis(1), running, |n| {
            asked.push(n.to_string());
            true
        });
        assert_eq!(asked, ["furmark.exe", "furmark.exe"]);
        // Nothing comes: it stops looking after its time.
        let t0 = Instant::now();
        close_until(Duration::from_millis(30), Duration::from_millis(5), Vec::new, |_| true);
        assert!(t0.elapsed() >= Duration::from_millis(30));
    }

    #[test]
    fn furmarks_own_frame_rate_is_that_of_its_last_line() {
        let names = "date,demo,width,height,duration,score,avg_fps,min_fps,max_fps\n";
        assert_eq!(last_fps(&format!("{names}a,furmark-vk,1280,720,12164,109,9,9,11\nb,furmark-vk,2560,1440,60012,8160,136,121,140\n")), Some(136.0));
        assert_eq!(last_fps(names), None);
        assert_eq!(last_fps("date,score\na,109\n"), None);
    }

    #[test]
    fn a_program_is_found_in_its_three_places_only() {
        let root = std::env::temp_dir().join(format!("candela-gpubench-find-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let put = |p: &str| {
            let path = root.join(p);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, "x").unwrap();
            path
        };
        let nowhere = |_: &str| None;
        let furmark = program("furmark2").unwrap();
        assert_eq!(find_in(furmark, &[], &nowhere, &[root.join("pf")]), None);

        // The folder its setup suggests.
        let usual = put("pf/Geeks3D/FurMark2_x64/furmark.exe");
        let found = find_in(furmark, &[], &nowhere, &[root.join("pf")]).unwrap();
        assert_eq!((found.path, found.args.as_str()), (usual, furmark.args));

        // Another one, by the list of installed apps, which comes first.
        let listed = put("games/fm/furmark.exe");
        let entry = |begins: &str| (begins == furmark.listed[0]).then(|| (root.join("games/fm"), Some("2.12.0".to_string())));
        let found = find_in(furmark, &[], &entry, &[root.join("pf")]).unwrap();
        assert_eq!((found.path, found.version.as_deref()), (listed, Some("2.12.0")));

        // Steam starts what it installed.
        let steam = put("steam/steam.exe");
        fs::create_dir_all(root.join("steam/steamapps/common/3DMark")).unwrap();
        fs::write(root.join("steam/steamapps/appmanifest_223850.acf"), "\"installdir\"\t\"3DMark\"\n").unwrap();
        let mark = program("3dmark").unwrap();
        assert_eq!(find_in(mark, &[root.join("steam")], &nowhere, &[]), None, "an empty folder");
        put("steam/steamapps/common/3DMark/bin/x64/3DMark.exe");
        let found = find_in(mark, &[root.join("steam")], &nowhere, &[]).unwrap();
        assert_eq!((found.path, found.args.as_str()), (steam, "-applaunch 223850"));
        let _ = fs::remove_dir_all(&root);
    }
}

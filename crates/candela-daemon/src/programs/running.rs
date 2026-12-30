//! Which games run now, by their programs: the games Candela knows (built-in
//! integrations, adapters, templates), the installed ones of Steam and the Epic Games
//! Launcher, and the programs of the automatic profiles that count as games
//! ([`candela_games::AutoProfileRule::is_game`]) and aren't known to be none. The
//! history's marks and the games' records (`sessions.rs`) go by it.

use super::{Named, Runs, SCAN, bare, in_a_game, installed_of, is_no_game, known, looked_at, merge, no_games};
use crate::state::AppState;
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

/// The list of games is put together again this often, and at once when the installed
/// games were looked for again.
const KEEP_LIST: Duration = Duration::from_secs(30);

/// A game that runs now.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RunningGame {
    /// Its program's name as compared (lowercase, without `.exe`): the same game
    /// tomorrow has the same.
    pub id: String,
    pub name: String,
    /// Its program's file name (`aces.exe`), where it is known.
    pub process: Option<String>,
    /// Those of its programs that run now, as compared.
    pub programs: BTreeSet<String>,
}

impl RunningGame {
    /// Whether nothing but its program's name is known of it.
    pub(crate) fn only_program(&self) -> bool {
        named_by_program(&self.name, self.process.as_deref())
    }
}

/// Whether `name` is only the file name of `program`. Which programs run is private to
/// this PC: such a name isn't told to other computers.
pub(crate) fn named_by_program(name: &str, program: Option<&str>) -> bool {
    program.is_some_and(|p| p.eq_ignore_ascii_case(name))
}

/// One game of the list and how to tell that it runs.
#[derive(Clone, Debug)]
struct Listed {
    id: String,
    name: String,
    process: String,
    runs: Runs,
    /// Where the name comes from: 0 Candela, 1 a store, 2 the program alone.
    name_from: u8,
}

/// The games that could run, kept between two looks.
#[derive(Default)]
pub(crate) struct Library {
    /// When it was put together, and the look at the installed games it is by.
    made: Option<(Instant, Option<Instant>)>,
    games: Vec<Listed>,
    /// The programs to ask for.
    names: BTreeSet<String>,
}

impl Library {
    /// The games whose programs run now. No process is opened, no file is read.
    pub(crate) fn running(&mut self, s: &AppState, now: Instant) -> Vec<RunningGame> {
        let look = looked_at();
        if self.made.is_none_or(|(at, by)| by != look || now.saturating_duration_since(at) >= KEEP_LIST) {
            let rules = crate::state::lock(&s.config).games.auto_profiles.iter().filter(|r| r.is_game()).map(|r| bare(&r.process)).collect();
            self.take(merge(known(s, installed_of(&SCAN), false), &[], None), &no_games(), &rules);
            self.made = Some((now, look));
        }
        running_of(&self.games, &s.game_ctx.processes.named(&self.names))
    }

    /// `rules`: the programs of the rules that count as games (see [`bare`]).
    fn take(&mut self, list: Vec<super::Program>, no_games: &BTreeSet<String>, rules: &BTreeSet<String>) {
        self.games = list
            .into_iter()
            .filter(|p| match p.kind {
                Some(kind) => kind == "game",
                // Named by an automatic profile only.
                None => rules.contains(&bare(&p.process)) && !is_no_game(no_games, &p.process),
            })
            .map(|p| Listed { id: bare(&p.process), name: p.name, process: p.process, runs: p.runs, name_from: p.name_from })
            .collect();
        self.names = self.games.iter().flat_map(|g| g.runs.names().cloned()).collect();
    }
}

/// The games of `games` that `running` programs are. One that Candela and a store both
/// know under different programs is there once, by the name Candela has for it.
fn running_of(games: &[Listed], running: &[Named]) -> Vec<RunningGame> {
    let mut found: Vec<(&Listed, BTreeSet<String>)> = games
        .iter()
        .map(|g| (g, running.iter().filter(|r| g.runs.is(r)).map(|r| r.name.clone()).collect::<BTreeSet<_>>()))
        .filter(|(_, programs)| !programs.is_empty())
        .collect();
    // The entry whose own program runs says more than one that only follows it.
    found.sort_by_key(|(g, programs)| (g.name_from, !programs.contains(&g.id)));
    let mut out: Vec<RunningGame> = Vec::new();
    for (g, programs) in found {
        if !out.iter().any(|o| !o.programs.is_disjoint(&programs)) {
            out.push(RunningGame { id: g.id.clone(), name: g.name.clone(), process: Some(g.process.clone()), programs });
        }
    }
    out
}

/// The installed game in whose folder `process` runs, whatever the program is called:
/// for a program that isn't among those that usually mean the game runs.
pub(crate) fn installed_game_of(processes: &candela_games::ProcessWatcher, process: &str) -> Option<RunningGame> {
    let running = processes.named(&BTreeSet::from([bare(process)]));
    let installed = installed_of(&SCAN);
    let s = installed.iter().find(|s| in_a_game(std::slice::from_ref(*s), &running))?;
    let main = s.game.programs.first()?;
    Some(RunningGame {
        id: bare(main),
        name: s.game.name.clone(),
        process: Some(main.clone()),
        programs: BTreeSet::from([bare(process)]),
    })
}

/// Where the icon of each game is served, by [`RunningGame::id`]. May read files, the
/// first time; not for other computers, which may not fetch the stores' icons
/// (`everywhere`: only those they may).
pub(crate) fn icons(s: &AppState, everywhere: bool) -> BTreeMap<String, String> {
    merge(known(s, installed_of(&SCAN), true), &[], None)
        .into_iter()
        .filter_map(|p| Some((bare(&p.process), p.icon?)))
        .filter(|(_, icon)| !everywhere || icon.starts_with("/api/games/icons/"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::Known;
    use super::super::testing::{from_store, installed};
    use super::*;

    /// `rules`: the programs of the rules that count as games.
    fn library_with(known: Vec<Known>, rules: &[&str]) -> Library {
        let mut l = Library::default();
        let rules: BTreeSet<String> = rules.iter().map(|r| r.to_string()).collect();
        l.take(merge(known, &[], None), &BTreeSet::from(["wallpaper".to_string()]), &rules);
        l
    }

    fn library(known: Vec<Known>) -> Library {
        library_with(known, &["foo", "chrome", "wallpaper"])
    }

    fn at(name: &str, path: &str) -> Named {
        Named { name: name.into(), path: Some(path.into()) }
    }

    fn known(process: &str, name: Option<&str>, source: &'static str) -> Known {
        Known { process: process.into(), name: name.map(str::to_string), source, ..Known::default() }
    }

    #[test]
    fn a_game_two_sources_know_runs_once_by_candela_s_name() {
        let steam = Known {
            follows: Some("aces.exe".into()),
            ..from_store(installed("War Thunder (Steam)", 236_390, r"D:\Steam\steamapps\common\War Thunder", &["launcher.exe", "aces.exe"], true))
        };
        let l = library(vec![known("aces.exe", Some("War Thunder"), "candela"), steam]);
        let runs = running_of(&l.games, &[at("aces", r"\Device\HarddiskVolume3\Steam\steamapps\common\War Thunder\win64\aces.exe")]);
        assert_eq!(runs.len(), 1, "{runs:?}");
        assert_eq!((runs[0].id.as_str(), runs[0].name.as_str()), ("aces", "War Thunder"));
        assert_eq!(runs[0].process.as_deref(), Some("aces.exe"));
    }

    #[test]
    fn installed_games_and_the_profiles_programs_count_and_apps_don_t() {
        let l = library(vec![
            from_store(installed("Hades", 1_145_360, r"C:\Steam\steamapps\common\Hades", &["Hades.exe"], true)),
            from_store(installed("Blender", 365_670, r"C:\Steam\steamapps\common\Blender", &["blender.exe"], false)),
            known("Foo.exe", None, "profiles"),
            known("chrome.exe", None, "profiles"),
            known("wallpaper.exe", None, "profiles"),
        ]);
        let all = [
            at("hades", r"\Device\HarddiskVolume3\Steam\steamapps\common\Hades\x64\Hades.exe"),
            at("blender", r"C:\Steam\steamapps\common\Blender\blender.exe"),
            at("foo", r"C:\foo.exe"),
            at("chrome", r"C:\chrome.exe"),
            at("wallpaper", r"C:\wallpaper.exe"),
        ];
        let runs = running_of(&l.games, &all);
        let names: Vec<(&str, bool)> = runs.iter().map(|g| (g.name.as_str(), g.only_program())).collect();
        assert_eq!(names, [("Hades", false), ("Foo.exe", true)], "a store's name isn't the program's");
        // The same program from another folder is another one.
        assert!(running_of(&l.games, &[at("hades", r"C:\Other\Hades.exe")]).is_empty());
    }

    #[test]
    fn a_program_whose_rule_is_off_only_pauses_or_is_no_game_is_not_recorded() {
        let l = library_with(vec![known("scphoto.exe", None, "profiles"), known("eldenring.exe", None, "profiles")], &["eldenring"]);
        let runs = running_of(&l.games, &[at("scphoto", r"C:\scphoto.exe"), at("eldenring", r"C:\Games\eldenring.exe")]);
        assert_eq!(runs.iter().map(|g| g.id.as_str()).collect::<Vec<_>>(), ["eldenring"]);
    }
}

//! The rules against a pretend PC: what starts, once, and what closes.

use super::*;

const TRACKIR: &str = r"C:\Program Files (x86)\TrackIR5\TrackIR5.exe";

fn rule(program: &str, when: &[&str], close: bool) -> CompanionRule {
    CompanionRule {
        enabled: true,
        name: String::new(),
        games: Vec::new(),
        when: when.iter().map(|s| s.to_string()).collect(),
        program: program.into(),
        args: String::new(),
        close,
    }
}

/// Rules of programs alone, at one look.
fn plain(rules: &[CompanionRule]) -> Vec<Watched> {
    rules.iter().map(|r| Watched::new(r.clone(), &Library::default(), &[])).collect()
}

/// A pretend Windows: what runs, whether Explorer is there, and what was asked.
#[derive(Default)]
struct Fake {
    on: Mutex<BTreeSet<String>>,
    no_explorer: Mutex<bool>,
    missing: Mutex<bool>,
    /// Asked to close, it stays open (it hides in the tray).
    stubborn: Mutex<bool>,
    started: Mutex<Vec<String>>,
    closed: Mutex<Vec<String>>,
}

impl Fake {
    fn runs(&self, name: &str, on: bool) {
        let mut set = lock(&self.on);
        if on {
            set.insert(program_key(name));
        } else {
            set.remove(&program_key(name));
        }
    }
}

impl Os for Fake {
    fn target(&self, program: &str) -> Option<String> {
        target_of(program, |p| {
            let p = p.to_string_lossy();
            p.contains("TrackIR").then(|| TRACKIR.to_string())
        })
    }
    fn running(&self, name: &str) -> bool {
        lock(&self.on).contains(&program_key(name))
    }
    fn start(&self, program: &str, args: &str) -> Result<(), (String, bool)> {
        if *lock(&self.missing) {
            return Err(("gone".into(), false));
        }
        if *lock(&self.no_explorer) {
            return Err(("no Explorer".into(), true));
        }
        lock(&self.started).push(format!("{} {args}", file_name(program)).trim().to_string());
        if let Some(t) = self.target(program) {
            self.runs(&t, true);
        }
        Ok(())
    }
    fn close(&self, name: &str) -> bool {
        lock(&self.closed).push(name.to_string());
        if *lock(&self.stubborn) {
            return false;
        }
        self.runs(name, false);
        true
    }
}

/// The engine, the pretend PC and a clock: one look every two seconds.
struct Pc {
    engine: Engine,
    os: Fake,
    rules: Vec<CompanionRule>,
    /// The games the rules name, and the running programs with their paths.
    library: Library,
    paths: Vec<Named>,
    start: Instant,
    secs: u64,
}

impl Pc {
    fn new(rules: Vec<CompanionRule>) -> Self {
        let mut pc = Pc::unseen(rules);
        pc.look();
        pc
    }

    /// Before the first look.
    fn unseen(rules: Vec<CompanionRule>) -> Self {
        let (library, paths) = (Library::default(), Vec::new());
        Pc { engine: Engine::default(), os: Fake::default(), rules, library, paths, start: Instant::now(), secs: 0 }
    }

    /// A program runs from `path`; its name counts for the plain programs too.
    fn runs_at(&mut self, path: &str) {
        self.os.runs(file_name(path), true);
        self.paths.push(Named { name: program_key(file_name(path)), path: Some(path.into()) });
    }

    fn ends(&mut self, path: &str) {
        self.os.runs(file_name(path), false);
        self.paths.retain(|p| p.path.as_deref() != Some(path));
    }

    fn now(&self) -> Instant {
        self.start + Duration::from_secs(self.secs)
    }

    fn look(&mut self) {
        let os = &self.os;
        let rules: Vec<Watched> = self.rules.iter().map(|r| Watched::new(r.clone(), &self.library, &self.paths)).collect();
        let todo = self.engine.step(self.now(), self.secs, &rules, &|n| os.running(n));
        for x in todo {
            match x {
                Do::Start { key, program, args } => {
                    let outcome = attempt(&self.os, &program, &args);
                    self.engine.started(&key, self.now(), self.secs, &program, outcome);
                }
                Do::Close { key, name } => {
                    let asked = self.os.close(&name);
                    self.engine.asked(&key, asked);
                }
            }
        }
        self.secs += 2;
    }

    /// Looks for `secs` seconds.
    fn wait(&mut self, secs: u64) {
        for _ in 0..secs / 2 {
            self.look();
        }
    }

    fn phase(&self, i: usize) -> Phase {
        self.engine.phase(&self.rules[i])
    }

    fn started(&self) -> usize {
        lock(&self.os.started).len()
    }

    fn closed(&self) -> usize {
        lock(&self.os.closed).len()
    }
}

#[test]
fn it_starts_once_with_the_game_and_closes_after_the_last_one() {
    let mut pc = Pc::new(vec![rule(TRACKIR, &["aces.exe", "StarCitizen.exe"], true)]);
    assert_eq!(pc.phase(0), Phase::Waiting);
    pc.os.runs("Aces.exe", true);
    pc.wait(4);
    assert_eq!(*lock(&pc.os.started), ["TrackIR5.exe"]);
    assert!(matches!(pc.phase(0), Phase::Started { .. }));
    // A second game of the rule: still one start; the first one's end is no end.
    pc.os.runs("StarCitizen.exe", true);
    pc.wait(30);
    pc.os.runs("aces.exe", false);
    pc.wait(60);
    assert_eq!((pc.started(), pc.closed()), (1, 0));
    pc.os.runs("StarCitizen.exe", false);
    pc.wait(8);
    assert_eq!(pc.closed(), 0, "a few seconds' patience");
    pc.wait(8);
    assert_eq!(*lock(&pc.os.closed), ["TrackIR5.exe"]);
    assert!(matches!(pc.phase(0), Phase::Closed { .. }), "{:?}", pc.phase(0));
    // The next game starts it again.
    pc.os.runs("aces", true);
    pc.wait(4);
    assert_eq!(pc.started(), 2);
}

#[test]
fn a_launcher_handing_over_is_one_start() {
    let mut pc = Pc::new(vec![rule(TRACKIR, &["launcher.exe", "aces.exe"], true)]);
    pc.os.runs("launcher.exe", true);
    pc.wait(20);
    pc.os.runs("launcher.exe", false);
    pc.wait(8);
    pc.os.runs("aces.exe", true);
    pc.wait(60);
    assert_eq!((pc.started(), pc.closed()), (1, 0));
}

#[test]
fn what_already_runs_is_no_start() {
    let mut pc = Pc::unseen(vec![rule(TRACKIR, &["aces.exe"], true)]);
    pc.os.runs("aces.exe", true);
    pc.wait(20);
    assert_eq!((pc.started(), pc.phase(0)), (0, Phase::Waiting), "it ran before the first look");
    // A game added to a rule while it runs.
    let mut pc = Pc::new(vec![rule(TRACKIR, &["aces.exe"], true)]);
    pc.os.runs("cs2.exe", true);
    pc.look();
    pc.rules[0].when.push("cs2.exe".into());
    pc.wait(10);
    assert_eq!(pc.started(), 0);
    pc.os.runs("cs2.exe", false);
    pc.wait(14);
    pc.os.runs("cs2.exe", true);
    pc.wait(4);
    assert_eq!(pc.started(), 1);
}

#[test]
fn a_program_the_user_had_open_is_neither_started_nor_closed() {
    let mut pc = Pc::new(vec![rule(TRACKIR, &["aces.exe"], true)]);
    pc.os.runs("trackir5", true);
    pc.os.runs("aces.exe", true);
    pc.wait(4);
    assert_eq!((pc.started(), pc.phase(0)), (0, Phase::AlreadyRunning));
    pc.os.runs("aces.exe", false);
    pc.wait(40);
    assert_eq!(pc.closed(), 0);
    // Started by the rule, closed by the user, opened again by the user: theirs now.
    pc.os.runs("trackir5", false);
    pc.os.runs("aces.exe", true);
    pc.wait(10);
    assert_eq!(pc.started(), 1);
    pc.os.runs("trackir5", false);
    pc.wait(14);
    assert!(matches!(pc.phase(0), Phase::Closed { .. }));
    pc.os.runs("trackir5", true);
    pc.os.runs("aces.exe", false);
    pc.wait(40);
    assert_eq!((pc.started(), pc.closed()), (1, 0));
}

#[test]
fn it_stays_open_unless_the_rule_closes_it() {
    let mut pc = Pc::new(vec![rule(TRACKIR, &["aces.exe"], false)]);
    pc.os.runs("aces.exe", true);
    pc.wait(4);
    pc.os.runs("aces.exe", false);
    pc.wait(40);
    assert_eq!((pc.started(), pc.closed()), (1, 0));
    assert!(matches!(pc.phase(0), Phase::Started { .. }));
}

#[test]
fn without_explorer_it_tries_for_a_while_then_gives_up_for_that_start() {
    let mut pc = Pc::new(vec![rule(TRACKIR, &["aces.exe"], false)]);
    *lock(&pc.os.no_explorer) = true;
    pc.os.runs("aces.exe", true);
    pc.wait(20);
    assert_eq!(pc.phase(0), Phase::Starting);
    *lock(&pc.os.no_explorer) = false;
    pc.wait(6);
    assert_eq!(pc.started(), 1, "Explorer came");

    let mut pc = Pc::new(vec![rule(TRACKIR, &["aces.exe"], false)]);
    *lock(&pc.os.no_explorer) = true;
    pc.os.runs("aces.exe", true);
    pc.wait(80);
    assert_eq!(pc.phase(0), Phase::Failed { error: "no Explorer".into() });
    *lock(&pc.os.no_explorer) = false;
    pc.wait(40);
    assert_eq!(pc.started(), 0, "not until the next start of the game");
    pc.os.runs("aces.exe", false);
    pc.wait(14);
    pc.os.runs("aces.exe", true);
    pc.wait(4);
    assert_eq!(pc.started(), 1);
}

#[test]
fn a_missing_program_fails_at_once_and_a_game_ended_meanwhile_stops_the_tries() {
    let mut pc = Pc::new(vec![rule(TRACKIR, &["aces.exe"], false)]);
    *lock(&pc.os.missing) = true;
    pc.os.runs("aces.exe", true);
    pc.look();
    assert_eq!(pc.phase(0), Phase::Failed { error: "gone".into() });

    let mut pc = Pc::new(vec![rule(TRACKIR, &["aces.exe"], false)]);
    *lock(&pc.os.no_explorer) = true;
    pc.os.runs("aces.exe", true);
    pc.wait(6);
    pc.os.runs("aces.exe", false);
    pc.wait(14);
    assert_eq!(pc.phase(0), Phase::Waiting);
    *lock(&pc.os.no_explorer) = false;
    pc.wait(20);
    assert_eq!(pc.started(), 0);
}

#[test]
fn a_shortcut_goes_by_its_target_or_starts_once_when_it_has_none() {
    let mut pc = Pc::new(vec![rule(r"C:\Menu\TrackIR 5.lnk", &["aces.exe"], true)]);
    pc.os.runs("aces.exe", true);
    pc.wait(10);
    assert_eq!(*lock(&pc.os.started), ["TrackIR 5.lnk"]);
    pc.os.runs("aces.exe", false);
    pc.wait(20);
    assert_eq!(*lock(&pc.os.closed), ["TrackIR5.exe"]);

    let mut pc = Pc::new(vec![rule(r"C:\Menu\Store app.lnk", &["aces.exe"], true)]);
    pc.os.runs("aces.exe", true);
    pc.wait(30);
    assert_eq!(pc.started(), 1);
    pc.os.runs("aces.exe", false);
    pc.wait(20);
    assert_eq!((pc.closed(), pc.phase(0)), (0, Phase::StillOpen));
    assert_eq!(target_of(r"C:\a\x.LNK", |_| Some(r"C:\a\readme.txt".into())), None);
}

#[test]
fn a_program_that_does_not_close_is_said_to_be_open() {
    let mut pc = Pc::new(vec![rule(TRACKIR, &["aces.exe"], true)]);
    *lock(&pc.os.stubborn) = true;
    pc.os.runs("aces.exe", true);
    pc.wait(4);
    pc.os.runs("aces.exe", false);
    pc.wait(14);
    assert_eq!(pc.phase(0), Phase::Closing);
    pc.wait(20);
    assert_eq!(pc.phase(0), Phase::StillOpen);
    let asked = pc.closed();
    pc.wait(40);
    assert_eq!(pc.closed(), asked, "not asked for ever");
}

#[test]
fn one_that_was_asked_is_not_asked_again() {
    let mut e = Engine::default();
    let rules = [rule(TRACKIR, &["aces.exe"], true)];
    let key = rules[0].key();
    let t0 = Instant::now();
    let at = |s: u64| t0 + Duration::from_secs(s);
    e.step(at(0), 0, &plain(&rules), &|_| false);
    assert_eq!(e.step(at(2), 2, &plain(&rules), &|n| n == "aces.exe").len(), 1);
    e.started(&key, at(2), 2, TRACKIR, Outcome::Started(Some("TrackIR5.exe".into())));
    // It shows a "Save changes?" and stays.
    let open = |n: &str| n == "TrackIR5.exe";
    assert!(e.step(at(4), 4, &plain(&rules), &open).is_empty());
    let todo = e.step(at(14), 14, &plain(&rules), &open);
    assert_eq!(todo, [Do::Close { key: key.clone(), name: "TrackIR5.exe".into() }]);
    e.asked(&key, true);
    assert!(e.step(at(16), 16, &plain(&rules), &open).is_empty());
    assert!(matches!(e.step(at(18), 18, &plain(&rules), &|_| false).as_slice(), []));
    assert_eq!(e.phase(&rules[0]), Phase::Closed { at: 18 });
}

#[test]
fn a_start_that_never_answers_gives_up_and_a_late_one_is_still_the_rule_s() {
    let mut e = Engine::default();
    let rules = [rule(TRACKIR, &["aces.exe"], true)];
    let key = rules[0].key();
    let t0 = Instant::now();
    let at = |s: u64| t0 + Duration::from_secs(s);
    let game = |n: &str| n == "aces.exe";
    e.step(at(0), 0, &plain(&rules), &|_| false);
    assert_eq!(e.step(at(2), 2, &plain(&rules), &game).len(), 1);
    for s in (4..=80).step_by(2) {
        assert!(e.step(at(s), s, &plain(&rules), &game).is_empty(), "one at a time");
    }
    assert_eq!(e.phase(&rules[0]), Phase::Failed { error: "Windows did not answer".into() });
    // The game ends, then Explorer answers after all: closed at the next look.
    e.step(at(100), 100, &plain(&rules), &|_| false);
    e.started(&key, at(101), 101, TRACKIR, Outcome::Started(Some("TrackIR5.exe".into())));
    let todo = e.step(at(102), 102, &plain(&rules), &|n| n == "TrackIR5.exe");
    assert_eq!(todo, [Do::Close { key, name: "TrackIR5.exe".into() }]);
}

#[test]
fn a_program_two_rules_want_closes_after_both() {
    let with_args = CompanionRule { args: "-fast".into(), ..rule(TRACKIR, &["cs2.exe"], true) };
    let mut pc = Pc::new(vec![rule(TRACKIR, &["aces.exe"], true), with_args]);
    pc.os.runs("aces.exe", true);
    pc.wait(4);
    pc.os.runs("cs2.exe", true);
    pc.wait(4);
    assert_eq!((pc.started(), pc.phase(1)), (1, Phase::AlreadyRunning));
    pc.os.runs("aces.exe", false);
    pc.wait(40);
    assert_eq!(pc.closed(), 0, "the other rule's game still runs");
    pc.os.runs("cs2.exe", false);
    pc.wait(20);
    assert_eq!(pc.closed(), 1);
}

#[test]
fn a_game_back_while_the_program_closes_starts_it_again() {
    let mut pc = Pc::new(vec![rule(TRACKIR, &["aces.exe"], true)]);
    *lock(&pc.os.stubborn) = true;
    pc.os.runs("aces.exe", true);
    pc.wait(4);
    pc.os.runs("aces.exe", false);
    pc.wait(12);
    assert_eq!(pc.phase(0), Phase::Closing);
    pc.os.runs("aces.exe", true);
    pc.wait(4);
    assert_eq!(pc.started(), 1, "it still closes");
    pc.os.runs("TrackIR5.exe", false);
    pc.wait(4);
    assert_eq!(pc.started(), 2);
}

#[test]
fn a_rule_switched_off_forgets_and_does_nothing() {
    let mut pc = Pc::new(vec![rule(TRACKIR, &["aces.exe"], true)]);
    pc.os.runs("aces.exe", true);
    pc.wait(4);
    pc.rules[0].enabled = false;
    pc.os.runs("aces.exe", false);
    pc.wait(40);
    assert_eq!((pc.closed(), pc.phase(0)), (0, Phase::Off));
}

#[test]
fn the_state_reads_as_one_flat_object() {
    assert_eq!(json!(Phase::Started { at: 5 }), json!({ "state": "started", "at": 5 }));
    assert_eq!(json!(Phase::AlreadyRunning), json!({ "state": "already_running" }));
    assert_eq!(json!(Phase::Failed { error: "x".into() }), json!({ "state": "failed", "error": "x" }));
}

const SE2: &str = r"\Device\HarddiskVolume4\Steam\steamapps\common\SpaceEngineers2\Game2\SpaceEngineers2.exe";
const NODE: &str = r"\Device\HarddiskVolume3\Program Files\nodejs\node.exe";

/// A rule of games of the library.
fn of_games(games: &[&str]) -> CompanionRule {
    CompanionRule { games: games.iter().map(|s| s.to_string()).collect(), ..rule(TRACKIR, &[], true) }
}

/// A look at the library: Steam's games, each with its folder and programs.
fn library(games: &[(&str, &str, &[&str])]) -> Library {
    let ids: BTreeSet<String> = games.iter().map(|(_, _, p)| p[0].to_string()).collect();
    let found = programs::testing::steam_runs(games, &ids);
    let mut l = Library::default();
    l.take(ids, found);
    l
}

fn space_engineers() -> Library {
    library(&[("Space Engineers 2", r"D:\Steam\steamapps\common\SpaceEngineers2", &["SpaceEngineers2.exe", "svgo-win.exe", "node.exe"])])
}

#[test]
fn a_game_starts_it_only_from_its_own_folder() {
    let mut pc = Pc::unseen(vec![of_games(&["SpaceEngineers2.exe"])]);
    pc.library = space_engineers();
    pc.look();
    // A helper the game ships, run by others and by the game, and the game's name elsewhere.
    for other in [NODE, &SE2.replace("SpaceEngineers2.exe", "node.exe"), r"\Device\HarddiskVolume3\Backup\SpaceEngineers2.exe"] {
        pc.runs_at(other);
        pc.wait(20);
        assert_eq!((pc.started(), pc.phase(0)), (0, Phase::Waiting), "{other}");
    }
    pc.runs_at(SE2);
    pc.wait(4);
    assert_eq!(pc.started(), 1);
    pc.ends(SE2);
    pc.wait(8);
    assert_eq!(pc.closed(), 0, "the same patience");
    pc.wait(8);
    assert_eq!(pc.closed(), 1, "though node.exe still runs");
}

#[test]
fn without_a_path_only_the_game_s_most_likely_program_counts() {
    let mut pc = Pc::unseen(vec![of_games(&["SpaceEngineers2.exe"])]);
    pc.library = space_engineers();
    pc.look();
    let no_path = |name: &str| Named { name: name.into(), path: None };
    pc.paths.push(no_path("node"));
    pc.wait(10);
    assert_eq!(pc.started(), 0);
    pc.paths.push(no_path("spaceengineers2"));
    pc.wait(4);
    assert_eq!(pc.started(), 1);
}

#[test]
fn a_rule_from_before_games_goes_by_the_file_names_alone() {
    let mut pc = Pc::new(vec![rule(TRACKIR, &["SpaceEngineers2.exe", "node.exe"], true)]);
    pc.runs_at(NODE);
    pc.wait(4);
    assert_eq!(pc.started(), 1);
}

#[test]
fn a_game_s_launcher_is_not_the_game_and_a_rule_mixes_games_and_programs() {
    let dir = r"\Device\HarddiskVolume3\S\steamapps\common\Marvel";
    let mut pc = Pc::unseen(vec![CompanionRule { when: vec!["my-tool.exe".into()], ..of_games(&["Rivals_Launcher.exe"]) }]);
    pc.library = library(&[("Marvel Rivals", r"C:\S\steamapps\common\Marvel", &["Rivals_Launcher.exe", "Marvel-Win64-Shipping.exe"])]);
    pc.look();
    pc.runs_at(&format!(r"{dir}\Rivals_Launcher.exe"));
    pc.wait(10);
    assert_eq!(pc.started(), 0);
    pc.os.runs("my-tool.exe", true);
    pc.wait(4);
    assert_eq!(pc.started(), 1);
    pc.runs_at(&format!(r"{dir}\M\Marvel-Win64-Shipping.exe"));
    pc.os.runs("my-tool.exe", false);
    pc.wait(40);
    assert_eq!((pc.started(), pc.closed()), (1, 0));
}

#[test]
fn a_game_found_while_it_runs_is_no_start_and_one_lost_for_a_moment_no_end() {
    let mut pc = Pc::new(vec![of_games(&["SpaceEngineers2.exe"])]);
    pc.runs_at(SE2);
    pc.wait(10);
    assert_eq!(pc.started(), 0, "not on this PC");
    pc.library = space_engineers();
    pc.wait(10);
    assert_eq!(pc.started(), 0, "it ran before it was found");
    pc.ends(SE2);
    pc.wait(14);
    pc.runs_at(SE2);
    pc.wait(4);
    assert_eq!(pc.started(), 1);
    // A look at the installed games that misses it.
    let ids = pc.library.ids.clone();
    pc.library.take(ids, BTreeMap::new());
    pc.wait(40);
    assert_eq!(pc.closed(), 0);
    pc.library.take(BTreeSet::new(), BTreeMap::new());
    assert!(pc.library.runs.is_empty(), "no rule names it any more");
}

#[test]
fn a_tool_in_the_game_s_folder_does_not_stand_for_the_game_that_starts_it() {
    let dir = r"D:\Steam\steamapps\common\Baldurs Gate 3";
    let tool = CompanionRule { program: format!(r"{dir}\mods.exe"), ..of_games(&["bg3.exe"]) };
    let mut pc = Pc::unseen(vec![tool]);
    pc.library = library(&[("Baldur's Gate 3", dir, &["bg3.exe", "mods.exe"])]);
    pc.look();
    pc.runs_at(&format!(r"{dir}\bg3.exe"));
    pc.wait(4);
    assert_eq!(pc.started(), 1);
    pc.paths.push(Named { name: "mods".into(), path: Some(format!(r"{dir}\mods.exe")) });
    pc.ends(&format!(r"{dir}\bg3.exe"));
    pc.wait(20);
    assert_eq!(pc.closed(), 1, "it doesn't keep itself open");
}

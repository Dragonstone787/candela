//! Which games run, for the records: those whose programs run (`programs::Library`),
//! one whose integration says so, and a program that fills the screen and may be a
//! game. The last by the rule of `triggers.rs`: a known game that filled the screen
//! counts until it exits, any other program while it fills the screen.

use crate::programs::{RunningGame, bare, installed_game_of};
use crate::state::{AppState, lock};
use std::collections::BTreeSet;

/// Looks for games; the history's thread keeps it.
#[derive(Default)]
pub struct Lookout {
    /// The known game that filled the screen last and isn't found by its program,
    /// while it runs.
    filled: Option<RunningGame>,
}

impl Lookout {
    /// The games that run now. `games`: those whose programs run.
    pub fn look(&mut self, state: &AppState, mut games: Vec<RunningGame>) -> Vec<RunningGame> {
        for g in integrations(state) {
            add(&mut games, g);
        }
        let processes = &state.game_ctx.processes;
        match crate::game_hold::filling_the_screen(state) {
            Some(program) => {
                let known = installed_game_of(processes, &program);
                if known.is_none() {
                    // It may be installed since the last look (which is taken again
                    // when it is old, in the background).
                    crate::programs::look_again();
                }
                let game = known.clone().unwrap_or_else(|| unknown(&program));
                add(&mut games, game);
                self.filled = known;
            }
            None => {
                self.filled = self.filled.take().filter(|g| g.programs.iter().any(|p| processes.is_running(p)));
                if let Some(g) = &self.filled {
                    add(&mut games, g.clone());
                }
            }
        }
        games
    }
}

/// A program nothing is known of: it goes by its own name.
fn unknown(program: &str) -> RunningGame {
    RunningGame {
        id: bare(program),
        name: program.to_string(),
        process: Some(program.to_string()),
        programs: BTreeSet::from([bare(program)]),
    }
}

/// The games whose integration says that they run.
fn integrations(state: &AppState) -> Vec<RunningGame> {
    let running: Vec<(String, String)> =
        lock(&state.games).values().filter(|g| g.status.running).map(|g| (g.id.clone(), g.name.clone())).collect();
    if running.is_empty() {
        return Vec::new();
    }
    let adapters = lock(&state.adapters);
    running
        .into_iter()
        .map(|(id, name)| {
            let process = adapters.iter().find(|a| a.id == id).and_then(|a| a.process.clone()).filter(|p| !p.trim().is_empty());
            RunningGame {
                id: process.as_deref().map_or(id, bare),
                name,
                programs: process.iter().map(|p| bare(p)).collect(),
                process,
            }
        })
        .collect()
}

/// Adds `game` unless it is there already: the same game, another of its programs (then
/// that counts as one of them too) or the same name.
fn add(games: &mut Vec<RunningGame>, game: RunningGame) {
    let same = |g: &&mut RunningGame| {
        g.id == game.id || !g.programs.is_disjoint(&game.programs) || g.name.eq_ignore_ascii_case(&game.name)
    };
    match games.iter_mut().find(same) {
        Some(g) => g.programs.extend(game.programs),
        None => games.push(game),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(id: &str, name: &str, programs: &[&str]) -> RunningGame {
        RunningGame {
            id: id.into(),
            name: name.into(),
            process: Some(format!("{id}.exe")),
            programs: programs.iter().map(|p| p.to_string()).collect(),
        }
    }

    #[test]
    fn a_game_seen_in_two_ways_is_one() {
        let mut games = vec![game("aces", "War Thunder", &["aces"])];
        // Its integration, by its name; the window that fills the screen, by its program.
        add(&mut games, game("war_thunder", "War Thunder", &[]));
        add(&mut games, unknown("ACES.exe"));
        assert_eq!(games.len(), 1);
        // A program of an installed game that isn't its usual one.
        games.push(game("eldenring", "ELDEN RING", &["eldenring"]));
        add(&mut games, game("eldenring", "ELDEN RING", &["start_protected_game"]));
        assert_eq!(games.len(), 2);
        assert_eq!(games[1].programs.len(), 2);
        add(&mut games, unknown("Other.exe"));
        assert_eq!(games[2], RunningGame { id: "other".into(), name: "Other.exe".into(), process: Some("Other.exe".into()), programs: ["other".to_string()].into() });
    }
}

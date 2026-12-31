//! The names of makers' games that the running profile shows its own way: a reaction or
//! a game effect on one of them takes the place of Candela's look for it. The stages of
//! those games leave them out ([`Skip`]); a switched-off rule leaves the name dark.

use super::{Maker, full_name, id_of};
use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};

#[derive(Default)]
struct Names {
    taken: HashSet<String>,
    /// Those whose rule draws beneath what the game lights itself.
    under: HashSet<String>,
    /// Patterns of rules drawn beneath (`"*"`, `"icue_farcry6.*"`).
    patterns: Vec<String>,
}

/// The full names taken over, shared by the register, the hub and the sources.
#[derive(Default)]
pub struct Taken {
    names: RwLock<Names>,
    /// Counts the changes, so a frame drawn before one isn't taken again.
    changes: AtomicU64,
}

impl Taken {
    /// Takes the profile's names; returns whether that changed anything.
    pub fn set(&self, taken: HashSet<String>, under: HashSet<String>, patterns: Vec<String>) -> bool {
        let mut names = self.names.write().unwrap_or_else(|e| e.into_inner());
        if names.taken == taken && names.under == under && names.patterns == patterns {
            return false;
        }
        *names = Names { taken, under, patterns };
        self.changes.fetch_add(1, Ordering::SeqCst);
        true
    }

    pub fn takes(&self, full: &str) -> bool {
        self.names.read().unwrap_or_else(|e| e.into_inner()).taken.contains(full)
    }

    /// Whether a rule on this game's names draws beneath the game's lighting, or one of
    /// them is a surrounding the profile took over.
    pub fn under(&self, game: &str) -> bool {
        let names = self.names.read().unwrap_or_else(|e| e.into_inner());
        let any_name = format!("{game}.");
        names.under.iter().any(|n| n.starts_with(&any_name))
            || names.patterns.iter().any(|p| candela_core::signals::event_matches(p, &any_name))
    }

    pub fn changes(&self) -> u64 {
        self.changes.load(Ordering::SeqCst)
    }
}

/// What one game's stage leaves out. The default leaves out nothing.
#[derive(Clone, Default)]
pub struct Skip(Option<(String, Arc<Taken>)>);

impl Skip {
    /// For the game of this id.
    pub fn new(game: String, taken: Arc<Taken>) -> Self {
        Self(Some((game, taken)))
    }

    /// For the game of this maker that calls itself so.
    pub fn of(maker: Maker, calls_itself: &str, taken: &Arc<Taken>) -> Self {
        let checked = super::words::checked(calls_itself, super::words::LONGEST_GAME);
        match checked.and_then(|c| id_of(maker, &c)) {
            Some(id) => Self::new(id, Arc::clone(taken)),
            None => Self::default(),
        }
    }

    /// Whether the profile shows this name of the game its own way.
    pub fn skips(&self, name: &str) -> bool {
        let Some((game, taken)) = &self.0 else { return false };
        full_name(game, name).is_some_and(|full| taken.takes(&full))
    }

    /// Whether the rest is drawn so that what lies beneath shows where it covers
    /// nothing: a rule of the profile draws there.
    pub fn see_through(&self) -> bool {
        self.0.as_ref().is_some_and(|(game, taken)| taken.under(game))
    }

    /// How often the names taken over changed, for frames kept from before.
    pub fn changes(&self) -> u64 {
        self.0.as_ref().map_or(0, |(_, taken)| taken.changes())
    }
}

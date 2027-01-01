//! What Candela shows for an event that a game only announces, without colours: a bar on
//! the keys for what there is more or less of (health, ammunition), and a look for what
//! happens (a kill, a death). By the event's name, or by the picture the game chose for
//! it from SteelSeries' list.

use super::zones::keys;
use crate::chroma::canvas::{Spot, Surface};
use crate::corsair::{Look, Stage, blend, rgb, scaled};
use crate::signs;
use candela_core::animation::{Animation, AreaPart, Motion, Track};
use candela_core::{ChromaDevice, Rgb};
use std::time::Instant;

/// The rows of keys the bars take, one after the other.
const ROWS: &[&[&str]] = &[
    &["f1", "f2", "f3", "f4", "f5", "f6", "f7", "f8", "f9", "f10", "f11", "f12"],
    &["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"],
    &["q", "w", "e", "r", "t", "y", "u", "i", "o", "p"],
    &["a", "s", "d", "f", "g", "h", "j", "k", "l", ";"],
    &["z", "x", "c", "v", "b", "n", "m", ",", ".", "/"],
];
/// How bright the keys are that a bar doesn't reach.
const EMPTY: f32 = 0.04;

const HEALTH: (Rgb, Rgb) = (rgb(255, 0, 0), rgb(0, 255, 0));
const ARMOUR: (Rgb, Rgb) = (rgb(0, 60, 160), rgb(0, 140, 255));
const AMMO: (Rgb, Rgb) = (rgb(255, 30, 0), rgb(255, 160, 0));
const MANA: (Rgb, Rgb) = (rgb(60, 0, 200), rgb(110, 40, 255));
const AIR: (Rgb, Rgb) = (rgb(0, 60, 120), rgb(0, 220, 255));
const FOOD: (Rgb, Rgb) = (rgb(200, 40, 0), rgb(220, 130, 40));
const EFFORT: (Rgb, Rgb) = (rgb(200, 90, 0), rgb(255, 220, 0));

/// Words for what there is more or less of, with the colours of little and of all of it.
const LEVELS: &[(&[&str], (Rgb, Rgb))] = &[
    (&["health", "life", "hp", "hull", "integrity", "vitality"], HEALTH),
    (&["armor", "armour", "shield", "shields"], ARMOUR),
    (&["ammo", "ammunition", "magazine", "mag", "clip", "bullets"], AMMO),
    (&["mana", "magic", "magicka", "energy"], MANA),
    (&["air", "oxygen", "breath"], AIR),
    (&["hunger", "food", "thirst"], FOOD),
    (&["stamina", "boost", "nitro", "fuel", "charge", "ultimate", "xp", "experience", "progress"], EFFORT),
];

/// The same by SteelSeries' numbers for its pictures.
fn level_of_icon(icon: i64) -> Option<(Rgb, Rgb)> {
    Some(match icon {
        1 | 38 => HEALTH,
        2 | 8 => ARMOUR,
        3 => AMMO,
        14 | 40 => MANA,
        11 => AIR,
        10 => FOOD,
        _ => return None,
    })
}

/// A word for what the picture of something that happens shows.
fn word_of_icon(icon: i64) -> Option<&'static str> {
    Some(match icon {
        5 => "flash",
        6 | 39 => "kill",
        7 => "hit",
        16 => "lightning",
        30 => "notification",
        32 => "death",
        36 => "win",
        4 | 37 => "coin",
        _ => return None,
    })
}

/// Pictures of a PC's own parts and of chat and music: tools use those, not games.
fn is_tool(icon: i64) -> bool {
    matches!(icon, 15 | 18..=25 | 27..=29 | 43)
}

/// A bar for what there is more or less of.
#[derive(Clone, Debug, PartialEq)]
pub struct Bar {
    min: f64,
    max: f64,
    colors: (Rgb, Rgb),
}

impl Bar {
    pub fn is_health(&self) -> bool {
        self.colors == HEALTH
    }

    /// The nearest animation to it: a fill along its row of keys, health on the first
    /// row and the others on the next, as most games have them.
    pub fn animation(&self) -> Animation {
        let row = ROWS[if self.is_health() { 0 } else { 1 }];
        let keys = row.iter().filter_map(|k| candela_core::keys::place_of(k)).map(str::to_string).collect();
        let track = Track {
            colors: vec![self.colors.0, self.colors.1],
            area: Some(vec![AreaPart { keys: Some(keys), ..AreaPart::default() }]),
            ..Track::new(Motion::Wipe)
        };
        Animation::of(2000, track)
    }

    /// The bar at `value` in the row of keys number `row`; `None` when the rows are all
    /// taken. Health also colours everything that isn't a keyboard.
    pub fn light(&self, value: f64, row: usize) -> Option<Vec<(Spot, Rgb)>> {
        let spots = keys(ROWS.get(row)?);
        let share = ((value - self.min) / (self.max - self.min)).clamp(0.0, 1.0) as f32;
        let color = blend(self.colors.0, self.colors.1, share);
        let lit = share * spots.len() as f32;
        let mut cells: Vec<(Spot, Rgb)> =
            spots.into_iter().enumerate().map(|(i, s)| (s, scaled(color, (lit - i as f32).clamp(EMPTY, 1.0)))).collect();
        if self.is_health() {
            cells.extend(Surface::Device(ChromaDevice::ChromaLink).cells().map(|s| (s, color)));
        }
        Some(cells)
    }
}

/// How an event shows.
#[derive(Clone, Debug, PartialEq)]
pub enum Sign {
    Bar(Bar),
    /// Something happens each time the value changes.
    Moment(Look),
    /// Something is so while the value isn't zero.
    While(Look),
}

impl Sign {
    /// By an event's name, its picture and its range of values; `None` for one that says
    /// nothing Candela could show.
    pub fn of(name: &str, icon: i64, min: f64, max: f64) -> Option<Sign> {
        if is_tool(icon) {
            return None;
        }
        let words = signs::words(name);
        let has = |w: &&str| words.iter().any(|x| x == w);
        let level = LEVELS.iter().find(|(w, _)| w.iter().any(has)).map(|(_, c)| *c).or_else(|| level_of_icon(icon));
        // On or off is no bar.
        let steps = max - min > 1.0;
        if let Some(colors) = level.filter(|_| steps) {
            return Some(Sign::Bar(Bar { min, max, colors }));
        }
        let by_icon = || Look::from_words(&[word_of_icon(icon)?.to_string()], true);
        let look = Look::from_words(&words, false).or_else(by_icon);
        match look {
            Some(look) if steps => Some(Sign::Moment(look)),
            Some(look) => Some(Sign::While(look)),
            // Nothing known: a soft pulse when it happens, but not for every number that
            // counts up and down.
            None if steps => None,
            None => signs::look(name, true).map(Sign::Moment),
        }
    }

    pub fn bar(&self) -> Option<&Bar> {
        match self {
            Sign::Bar(bar) => Some(bar),
            _ => None,
        }
    }

    /// Puts what a new value means on the stage.
    pub fn play(&self, stage: &mut Stage, name: &str, value: Option<f64>, now: Instant) {
        let on = value.unwrap_or(1.0) != 0.0;
        match self {
            Sign::Bar(_) => {}
            Sign::Moment(look) if on => stage.play(name, *look, true, now),
            // A counter that starts over.
            Sign::Moment(_) => {}
            Sign::While(look) if on && value.is_some() => stage.play(name, *look, false, now),
            Sign::While(look) if on => stage.play(name, *look, true, now),
            Sign::While(_) => stage.finish(name, now),
        }
    }
}

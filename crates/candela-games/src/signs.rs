//! Looks for what games call things in their own words, where no maker has a list of
//! names: Razer's newer SDK, whose games may send any name, and SteelSeries' GameSense.
//! The words are [`crate::corsair`]'s; here are the other forms games use for them.

use crate::corsair::{Look, Stage, split_words};
use std::time::Instant;

/// What games say, and the word Candela has a look for.
const SAME: &[(&str, &str)] = &[
    ("kills", "kill"),
    ("killed", "kill"),
    ("killstreak", "kill"),
    ("frag", "kill"),
    ("frags", "kill"),
    ("elimination", "kill"),
    ("takedowns", "takedown"),
    ("headshot", "hit"),
    ("headshots", "hit"),
    ("hits", "hit"),
    ("deaths", "death"),
    ("dead", "death"),
    ("die", "death"),
    ("died", "death"),
    ("dying", "death"),
    ("hurt", "damage"),
    ("damaged", "damage"),
    ("wounded", "damage"),
    ("attacked", "damage"),
    ("injury", "injured"),
    ("flashed", "flash"),
    ("flashbang", "flash"),
    ("burn", "fire"),
    ("burned", "fire"),
    ("burning", "fire"),
    ("burnt", "fire"),
    ("bomb", "explosion"),
    ("boom", "explosion"),
    ("explode", "explosion"),
    ("exploded", "explosion"),
    ("explosions", "explosion"),
    ("grenade", "explosion"),
    ("nuke", "explosion"),
    ("heals", "heal"),
    ("healed", "heal"),
    ("cure", "heal"),
    ("cured", "heal"),
    ("medkit", "heal"),
    ("respawn", "revive"),
    ("respawned", "revive"),
    ("revived", "revive"),
    ("spawn", "revive"),
    ("wins", "win"),
    ("winner", "win"),
    ("defeat", "lost"),
    ("defeated", "lost"),
    ("lose", "lost"),
    ("shooting", "shoot"),
    ("shot", "shoot"),
    ("shots", "shoot"),
    ("fired", "shoot"),
    ("gunfire", "shoot"),
    ("coins", "coin"),
    ("looted", "loot"),
    ("poisoned", "poison"),
    ("freeze", "ice"),
    ("freezing", "ice"),
    ("frozen", "ice"),
    ("stun", "shock"),
    ("stunned", "shock"),
    ("electrocuted", "shock"),
    ("jumped", "jump"),
    ("jumping", "jump"),
    ("smoked", "smoke"),
    ("levelup", "level"),
    ("pause", "menu"),
    ("paused", "menu"),
    ("raining", "rain"),
    ("snowing", "snow"),
];

/// The words of a name, all of them, as Candela's looks know them.
pub(crate) fn words(name: &str) -> Vec<String> {
    let mut words = split_words(name);
    for word in &mut words {
        if let Some((_, known)) = SAME.iter().find(|(said, _)| said == word) {
            *word = (*known).to_string();
        }
    }
    words
}

/// The look of a name. As with [`Look::of`], a state that says nothing has none, an event
/// at least a soft pulse.
pub(crate) fn look(name: &str, event: bool) -> Option<Look> {
    Look::from_words(&words(name), event)
}

/// Takes a name that a game with Razer's newer SDK gives to what happens in it. A name
/// that ends in `_ON` holds until the same one with `_OFF`; any other is over by itself.
pub(crate) fn hear(stage: &mut Stage, name: &str, now: Instant) {
    // What follows a semicolon is for Razer's software.
    let name = name.split(';').next().unwrap_or_default().trim().trim_start_matches('@');
    let ending = |end: &str| {
        let at = name.len().checked_sub(end.len())?;
        name.get(at..).filter(|e| e.eq_ignore_ascii_case(end)).and(name.get(..at))
    };
    if let Some(name) = ending("_off") {
        stage.finish(name, now);
    } else if let Some(name) = ending("_on") {
        if let Some(look) = look(name, false) {
            stage.play(name, look, false, now);
        }
    } else if !name.is_empty()
        && let Some(look) = look(name, true)
    {
        stage.play(name, look, true, now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::corsair::Motion;
    use std::time::Duration;

    #[test]
    fn games_own_words_have_looks() {
        for (name, motion) in [
            ("KILLS", Motion::Ring),
            ("PLAYER_DEAD", Motion::Dead),
            ("PlayerDied", Motion::Dead),
            ("HEADSHOT", Motion::Flash),
            ("Take_Damage", Motion::Flash),
            ("BURNING", Motion::Flames),
            ("@Heal", Motion::Aid),
        ] {
            assert_eq!(look(name, true).unwrap().motion, motion, "{name}");
        }
        assert_eq!(look("XQ_ZZ", false), None);
        assert_eq!(look("XQ_ZZ", true).unwrap().motion, Motion::Pulse);
    }

    #[test]
    fn every_other_form_leads_to_a_word_with_a_look() {
        for (said, known) in SAME {
            assert_ne!(said, known);
            assert!(Look::from_words(&[(*known).to_string()], false).is_some(), "{known}");
            assert!(SAME.iter().filter(|(s, _)| s == said).count() == 1, "{said}");
        }
    }

    #[test]
    fn razers_names_come_and_go() {
        let t = Instant::now();
        let later = |ms| t + Duration::from_millis(ms);
        let mut stage = Stage::default();
        hear(&mut stage, "Rain_ON;fallback=Weather", t);
        assert!(!stage.over(later(60_000)), "until the game says so");
        hear(&mut stage, "Rain_OFF", later(1000));
        assert!(!stage.over(later(1100)) && stage.over(later(2000)));
        hear(&mut stage, "Explosion", later(2000));
        assert!(stage.lit_at(later(2500)) && stage.over(later(10_000)));
        // Nothing to go by.
        let mut stage = Stage::default();
        for name in ["", "_ON", "_OFF", "Xyzzy_ON", "é_on"] {
            hear(&mut stage, name, t);
        }
        assert!(stage.is_empty());
    }
}

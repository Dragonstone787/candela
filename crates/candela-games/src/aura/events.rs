//! The events ASUS has finished lighting for, and what Candela shows for each: looks of
//! its own, by what the names say.

use crate::corsair::{Look, Motion, Rank, four, rgb};
use candela_core::Rgb;

/// How an event goes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Course {
    /// Until another of its kind takes its place.
    Loop,
    /// Once, over the loop.
    Once,
}

const WHITE: Rgb = rgb(255, 255, 255);
const RED: Rgb = rgb(255, 0, 0);
const GOLD: Rgb = rgb(255, 150, 10);

type Preset = (&'static str, Course, Motion, &'static [Rgb], f32);

/// Name, course, motion, colours and pace.
const PRESETS: &[Preset] = &[
    ("Menu_Idle", Course::Loop, Motion::Grain, &[rgb(0, 30, 60), rgb(0, 60, 105), rgb(25, 60, 130), rgb(60, 45, 150)], 0.6),
    // The border only: it comes as often as the pointer passes over something.
    ("Menu_Hover", Course::Once, Motion::Border, &[WHITE], 3.0),
    ("Menu_Submenu", Course::Once, Motion::Right, &[rgb(60, 140, 255)], 1.3),
    ("Gamestart", Course::Once, Motion::Stars, &[GOLD], 1.0),
    ("Gamestart_Countdown", Course::Once, Motion::Rise, &[rgb(255, 90, 0)], 1.0),
    ("Scene_snow", Course::Loop, Motion::Fall, &[rgb(10, 12, 14), rgb(75, 86, 98), rgb(150, 162, 170), rgb(235, 240, 248)], 1.0),
    ("Scene_elevator", Course::Loop, Motion::Drift, &[rgb(25, 28, 34), rgb(70, 76, 88), rgb(170, 180, 195), rgb(70, 76, 88)], 1.0),
    ("Game_Idle", Course::Loop, Motion::Land, &[rgb(20, 70, 120), rgb(15, 80, 90), rgb(20, 90, 60), rgb(15, 60, 35)], 0.8),
    ("Shooting", Course::Once, Motion::Recoil, &[rgb(255, 120, 20)], 1.0),
    ("Fighting", Course::Once, Motion::Slash, &[rgb(255, 60, 0), rgb(110, 15, 0)], 1.4),
    ("Attacked", Course::Once, Motion::Flash, &[RED], 1.0),
    ("Skill_activate", Course::Once, Motion::Ring, &[rgb(120, 40, 255), rgb(0, 220, 255)], 1.0),
    ("Cure", Course::Once, Motion::Aid, &[rgb(0, 255, 0)], 1.0),
    ("Enemy_dead", Course::Once, Motion::Ring, &[WHITE, RED], 1.0),
    ("Player_dead", Course::Loop, Motion::Dead, &[WHITE, rgb(155, 24, 24)], 1.0),
    ("Win", Course::Loop, Motion::Fill, &[GOLD, WHITE], 1.0),
    ("Full_black", Course::Loop, Motion::Still, &[Rgb::BLACK], 1.0),
];

/// The two events that light single keys.
pub const HEALTH: &str = "Health";
pub const HOTKEY: &str = "Hotkey";

/// Whether ASUS has lighting of its own for an event of this name.
pub fn is_preset(name: &str) -> bool {
    [HEALTH, HOTKEY].iter().any(|n| n.eq_ignore_ascii_case(name)) || preset(name).is_some()
}

/// One of ASUS' events: its name as ASUS writes it, its course and its look.
pub fn preset(name: &str) -> Option<(&'static str, Course, Look)> {
    let &(name, course, motion, colors, pace) = PRESETS.iter().find(|p| p.0.eq_ignore_ascii_case(name))?;
    // What happens lies over what is so, whatever it is.
    let rank = if course == Course::Loop { Rank::Place } else { Rank::Cue };
    Some((name, course, Look { motion, colors: four(colors), rank, cover: 1.0, pace }))
}

/// How much of the health bar each level lights, and in which colour.
pub fn health(level: &str) -> Option<(usize, Rgb)> {
    Some(match level.trim().to_ascii_lowercase().as_str() {
        "high" => (12, rgb(0, 255, 0)),
        "medium" => (7, rgb(255, 170, 0)),
        "low" => (3, RED),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_name_in_asus_guide_is_there() {
        let guide = [
            "Menu_Idle", "Menu_Hover", "Menu_Submenu", "Gamestart", "Gamestart_Countdown", "Scene_snow", "Scene_elevator", "Hotkey",
            "Game_Idle", "Shooting", "Fighting", "Attacked", "Skill_activate", "Health", "Cure", "Enemy_dead", "Player_dead", "Win", "Full_black",
        ];
        assert!(guide.iter().all(|n| is_preset(n)));
        assert_eq!(PRESETS.len() + 2, guide.len());
        assert_eq!(preset("scene_SNOW").unwrap().0, "Scene_snow");
        assert!(!is_preset("circle") && !is_preset(""));
    }
}

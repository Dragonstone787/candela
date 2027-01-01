//! The program's own animations, offered in the editor's library: `presets.json`, read
//! once. The website's demo has them too, in its recording of the service's answers
//! (`web/demo/data/api.json`, `GET /api/lighting/animations`).

use super::Animation;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

/// The groups presets come in, in the library's order.
pub const GROUPS: &[&str] = &["hits", "alerts", "wins", "status", "racing", "nature", "motion", "calm"];

/// A preset: an animation under a name, in a group.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    pub id: String,
    pub group: String,
    pub name: String,
    pub animation: Animation,
}

/// The file as it is in the program.
pub const JSON: &str = include_str!("presets.json");

/// Every preset, in the file's order.
pub fn presets() -> &'static [Preset] {
    static PRESETS: OnceLock<Vec<Preset>> = OnceLock::new();
    // The file is checked by the tests: it always reads.
    PRESETS.get_or_init(|| serde_json::from_str(JSON).unwrap_or_default())
}

/// The preset `id`.
pub fn preset(id: &str) -> Option<&'static Preset> {
    presets().iter().find(|p| p.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_reads_is_within_bounds_and_has_its_own_id_and_name() {
        let list: Vec<Preset> = serde_json::from_str(JSON).expect("presets.json reads");
        assert_eq!(list.len(), presets().len());
        let mut ids = std::collections::HashSet::new();
        let mut names = std::collections::HashSet::new();
        for p in &list {
            p.animation.validate().unwrap_or_else(|e| panic!("{}: {e}", p.id));
            assert!(GROUPS.contains(&p.group.as_str()), "{}: group {}", p.id, p.group);
            assert!(ids.insert(p.id.as_str()), "{} twice", p.id);
            assert!(names.insert(p.name.as_str()), "{} twice", p.name);
            assert!(!p.name.trim().is_empty() && p.name.chars().count() <= 40, "{}: {:?}", p.id, p.name);
        }
    }

    #[test]
    fn there_are_at_least_sixty_and_every_group_has_some() {
        assert!(presets().len() >= 60, "{} presets", presets().len());
        for group in GROUPS {
            let n = presets().iter().filter(|p| p.group == *group).count();
            assert!(n >= 5, "{group}: {n}");
        }
    }

    #[test]
    fn the_demo_offers_the_same_presets_as_the_program() {
        // The demo's recorder keeps a long answer in a file of its own, a short one in api.json.
        let data = concat!(env!("CARGO_MANIFEST_DIR"), "/../../web/demo/data/");
        let read = |file: &str| -> serde_json::Value {
            let text = std::fs::read_to_string(format!("{data}{file}")).unwrap_or_else(|e| panic!("{file}: {e}"));
            serde_json::from_str(&text).unwrap_or_else(|e| panic!("{file}: {e}"))
        };
        let recorded = read("api.json")["/api/lighting/animations"].clone();
        let answer = match recorded["file"].as_str() {
            Some(file) => read(file),
            None => recorded["is"].clone(),
        };
        let demo: Vec<Preset> = serde_json::from_value(answer["presets"].clone()).expect("the demo has the presets");
        assert!(demo == presets(), "the demo's presets differ from presets.json: record the demo again (scripts/record-demo.sh)");
    }

    /// Light as the eye takes it, 0 to 1, of an sRGB colour covering black by `cover`.
    fn luminance(c: crate::Rgb, cover: f32) -> f32 {
        let lin = |v: u8| {
            let v = f32::from(v) / 255.0;
            if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        (0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)) * cover.clamp(0.0, 1.0)
    }

    /// When the light of at least a quarter of `cells` went up, or down, by a tenth or more
    /// within a tenth of a second: the flashes' edges as guidelines for screens count
    /// them, over a large part of what one sees. A comet running round a fan lights each
    /// light in turn but flashes nowhere.
    fn changes(animation: &Animation, cells: &[crate::animation::Cell], until_ms: u32) -> Vec<u32> {
        let light = |ms: u32| -> Vec<f32> {
            animation.draw_cells(cells, f64::from(ms), true).iter().map(|(c, cover)| luminance(*c, *cover)).collect()
        };
        // Each light's own turns, with how far it must go back before it turns again.
        let first = light(0);
        let (mut lo, mut hi, mut rising) = (first.clone(), first, vec![None; cells.len()]);
        let mut turned: Vec<Vec<(u32, bool)>> = vec![Vec::new(); cells.len()];
        for ms in (10..until_ms).step_by(10) {
            for (i, l) in light(ms).into_iter().enumerate() {
                if rising[i] != Some(true) {
                    lo[i] = lo[i].min(l);
                }
                if rising[i] != Some(false) {
                    hi[i] = hi[i].max(l);
                }
                if rising[i] != Some(true) && l - lo[i] >= 0.1 {
                    (rising[i], hi[i]) = (Some(true), l);
                    turned[i].push((ms, true));
                } else if rising[i] != Some(false) && hi[i] - l >= 0.1 {
                    (rising[i], lo[i]) = (Some(false), l);
                    turned[i].push((ms, false));
                }
            }
        }
        // Lights going up while as many others go down (rain, a checkerboard turning) leave
        // the whole as bright as it was.
        let (mut out, mut last) = (Vec::new(), None);
        for ms in (10..until_ms).step_by(10) {
            let ways = |up: bool| turned.iter().filter(|t| t.iter().any(|&(at, u)| u == up && at <= ms && ms < at + 100)).count();
            let (up, down) = (ways(true), ways(false));
            let way = if up >= down + cells.len().div_ceil(4) {
                Some(true)
            } else if down >= up + cells.len().div_ceil(4) {
                Some(false)
            } else {
                None
            };
            if way.is_some() && way != last {
                last = way;
                out.push(ms);
            }
        }
        out
    }

    /// The most changes within any one second.
    fn most_in_a_second(at: &[u32]) -> usize {
        (0..at.len()).map(|i| at[i..].iter().take_while(|ms| **ms < at[i] + 1000).count()).max().unwrap_or(0)
    }

    fn keyboard_and_fan() -> (Vec<crate::animation::Cell>, Vec<crate::animation::Cell>) {
        use crate::animation::{canvas_cell, Cell, Place};
        let keys = (0..6 * 16)
            .map(|i| canvas_cell((i % 16) as f32 / 15.0, (i / 16) as f32 / 5.0, (i as u32).wrapping_mul(2654435761)))
            .collect();
        let fan = (0..16)
            .map(|i| {
                let a = i as f32 / 16.0 * std::f32::consts::TAU;
                Cell { x: 0.5 + a.cos() / 2.0, y: 0.5 + a.sin() / 2.0, edge: true, place: Place::Few, seed: i }
            })
            .collect();
        (keys, fan)
    }

    #[test]
    fn the_flash_count_sees_five_stills_a_second_but_not_a_comet_or_rain() {
        let (keys, fan) = keyboard_and_fan();
        let stills = (0..5).map(|k| format!(r##"{{"motion": "still", "colors": ["#ffffff"], "start_ms": {}, "length_ms": 100}}"##, k * 200));
        let stills = format!(r#"{{"duration_ms": 1000, "tracks": [{}]}}"#, stills.collect::<Vec<_>>().join(","));
        let stills: Animation = serde_json::from_str(&stills).unwrap();
        assert!(most_in_a_second(&changes(&stills, &keys, 3000)) > 6);
        let comet: Animation = serde_json::from_str(r#"{"duration_ms": 1500, "tracks": [{"motion": "chase"}]}"#).unwrap();
        let rain: Animation = serde_json::from_str(r#"{"duration_ms": 3000, "tracks": [{"motion": "fall"}]}"#).unwrap();
        for quiet in [&comet, &rain] {
            assert!(most_in_a_second(&changes(quiet, &fan, 3000)) <= 6, "{quiet:?}");
        }
    }

    #[test]
    fn no_preset_flashes_more_than_three_times_a_second_on_a_keyboard_or_a_fan() {
        let (keys, fan) = keyboard_and_fan();
        let mut wrong = Vec::new();
        for p in presets() {
            let until = (p.animation.period_ms() * 3.0).max(3000.0) as u32;
            for (what, cells) in [("keyboard", &keys), ("fan", &fan)] {
                // A flash goes up and down: at most six changes within any second.
                let most = most_in_a_second(&changes(&p.animation, cells, until));
                if most > 6 {
                    wrong.push(format!("{} on a {what}: {most} changes within a second", p.id));
                }
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }
}

//! The program's own animations, offered in the editor's library: `presets.json`, read
//! once. The website's demo has the same file (`web/demo/data/animations.json`).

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
}

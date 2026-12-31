//! An effect shown as a bar: each light stands for a value along the bar's way, and those
//! up to the value now show. The light where the value is fills as the value crosses it.

use super::Bar;
use crate::animation::{Fit, Lights, turned};
use std::collections::HashMap;

/// Where each light lies along a bar, worked out with the lights.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Laid {
    /// By light: its place along the bar, 0 to 1, and the share of the bar it takes.
    at: HashMap<u32, (f32, f32)>,
}

impl Laid {
    /// The lights `takes` lets through (by their number in `lights`), laid along `bar`.
    pub fn new(bar: &Bar, lights: &Lights, takes: impl Fn(u32) -> bool) -> Self {
        let placed = lights.place_where(bar.fit, takes);
        let angle = if bar.angle.is_finite() { bar.angle } else { 0.0 };
        // Each device is a bar of its own, unless one picture covers the whole desk.
        let mut groups: HashMap<&str, Vec<(u32, f32)>> = HashMap::new();
        for (i, cell) in placed {
            let group = if bar.fit == Fit::Canvas { "" } else { lights.light(i).device };
            groups.entry(group).or_default().push((i, turned(cell, angle).x.clamp(0.0, 1.0)));
        }
        let mut at = HashMap::new();
        for members in groups.values() {
            let mut places: Vec<f32> = members.iter().map(|(_, p)| *p).collect();
            places.sort_by(f32::total_cmp);
            places.dedup_by(|a, b| (*a - *b).abs() < 1e-3);
            let share = 1.0 / places.len().max(1) as f32;
            at.extend(members.iter().map(|(i, p)| (*i, (*p, share))));
        }
        Laid { at }
    }

    /// How much of light `i` shows with the bar filled to `filled` (0 to 1), and the
    /// share of the way it stands for; `None` for a light not on the bar.
    pub fn at(&self, i: u32, filled: f32) -> Option<(f32, f32)> {
        let (place, share) = *self.at.get(&i)?;
        Some((lit(place, share, filled), place))
    }
}

/// How much of a light at `place` taking `share` of the bar shows when it is `filled`:
/// none before the value reaches its part of the bar, all once the value is past it.
pub(super) fn lit(place: f32, share: f32, filled: f32) -> f32 {
    ((filled - (place - share / 2.0)) / share.max(1e-6)).clamp(0.0, 1.0)
}

/// How full `bar` is at value `v`, 0 to 1.
pub(super) fn filled(bar: &Bar, v: f32) -> f32 {
    ((v - bar.from) / (bar.to - bar.from)).clamp(0.0, 1.0)
}

/// The value a light at `place` along `bar` stands for.
pub(super) fn value_at(bar: &Bar, place: f32) -> f32 {
    bar.from + place * (bar.to - bar.from)
}

//! Built-in curves: Quiet, Balanced, Performance and Full speed, one set for fans
//! and one for pumps (same ids, so "Quiet" can be applied to every channel at once).
//!
//! All are curves on the **CPU temperature** (`cpu.temp`), like L-Connect's, and all
//! reach full speed by 88 °C, before a Ryzen X3D throttles (89 °C); used with
//! another sensor (a coolant at 30-40 °C) they stay at their low end.
//!
//! **Fans.** Lian Li's own presets, measured on SL-INF 120 fans at desktop load
//! (LanOC review): Quiet ≈ 590 rpm, Standard ≈ 730, High-Speed ≈ 1100, Full Speed
//! ≈ 2100. An SL-INF 120 runs about 210 rpm at the hub's 10 % and 2100 at 100 %,
//! close to linearly, so `rpm ≈ 210 + 21 · (duty − 10)`: those speeds are about 28,
//! 35, 52 and 100 %. Each preset starts at its L-Connect speed at idle (≤ 40 °C)
//! and rises to 100 %: Quiet holds back until about 60 °C, Balanced ramps from
//! 60 °C, Performance from 55 °C and is at 100 % by 80 °C.
//!
//! **Pumps** (never below the 50 % floor). The Galahad II's pump speed at a
//! duty isn't known for sure; Lian Li's FAQ says it "operates efficiently at 2200 to
//! 2500 RPM", so idle sits at the floor for Quiet, a little above for Balanced (60 %)
//! and higher for
//! Performance; past that a pump adds little cooling and some noise, so they rise
//! late, but all reach 100 % by 88 °C.

use candela_core::FanKind;

/// A built-in curve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Preset {
    pub id: &'static str,
    pub name: &'static str,
    pub kind: FanKind,
    pub description: &'static str,
    /// `[°C, duty %]` on the CPU temperature.
    pub points: &'static [[f64; 2]],
}

const fn preset(
    id: &'static str,
    name: &'static str,
    kind: FanKind,
    description: &'static str,
    points: &'static [[f64; 2]],
) -> Preset {
    Preset {
        id,
        name,
        kind,
        description,
        points,
    }
}

/// Every built-in curve, fans first.
pub const PRESETS: &[Preset] = &[
    preset(
        "quiet",
        "Quiet",
        FanKind::Fan,
        "Barely audible at idle (about 590 rpm on SL-INF 120); ramps up late.",
        &[[40.0, 28.0], [60.0, 35.0], [75.0, 60.0], [88.0, 100.0]],
    ),
    preset(
        "balanced",
        "Balanced",
        FanKind::Fan,
        "Quiet at idle (about 730 rpm), steady under load.",
        &[[40.0, 35.0], [60.0, 45.0], [75.0, 70.0], [85.0, 100.0]],
    ),
    preset(
        "performance",
        "Performance",
        FanKind::Fan,
        "Cooling first: about 1100 rpm at idle, full speed by 80 °C.",
        &[[40.0, 52.0], [55.0, 60.0], [70.0, 85.0], [80.0, 100.0]],
    ),
    preset(
        "full_speed",
        "Full speed",
        FanKind::Fan,
        "Always 100 %.",
        &[[20.0, 100.0], [100.0, 100.0]],
    ),
    preset(
        "quiet",
        "Quiet",
        FanKind::Pump,
        "The pump's minimum (50 %) until the CPU gets warm.",
        &[[50.0, 50.0], [70.0, 60.0], [80.0, 75.0], [88.0, 100.0]],
    ),
    preset(
        "balanced",
        "Balanced",
        FanKind::Pump,
        "60 % at idle, rising with load.",
        &[[40.0, 60.0], [60.0, 65.0], [75.0, 80.0], [85.0, 100.0]],
    ),
    preset(
        "performance",
        "Performance",
        FanKind::Pump,
        "75 % at idle, full speed from 75 °C.",
        &[[40.0, 75.0], [60.0, 85.0], [75.0, 100.0]],
    ),
    preset(
        "full_speed",
        "Full speed",
        FanKind::Pump,
        "Always 100 %.",
        &[[20.0, 100.0], [100.0, 100.0]],
    ),
];

/// The preset `id` for channels of `kind`.
pub fn find(id: &str, kind: FanKind) -> Option<&'static Preset> {
    PRESETS.iter().find(|p| p.id == id && p.kind == kind)
}

/// The preset curves use when none is chosen.
pub const DEFAULT: &str = "balanced";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fans::curve::{self, MAX_POINTS, MIN_POINTS};

    #[test]
    fn every_preset_is_safe_and_exists_for_both_kinds() {
        for p in PRESETS {
            assert!(
                (MIN_POINTS..=MAX_POINTS).contains(&p.points.len()),
                "{}",
                p.id
            );
            assert!(
                p.points
                    .windows(2)
                    .all(|w| w[0][0] < w[1][0] && w[0][1] <= w[1][1]),
                "{} rises",
                p.id
            );
            // Full speed before the CPU throttles, whatever the curve type.
            for smooth in [false, true] {
                assert_eq!(
                    curve::duty_at(p.points, 88.0, smooth),
                    100.0,
                    "{} at 88 °C",
                    p.id
                );
            }
            if p.kind == FanKind::Pump {
                assert!(
                    p.points.iter().all(|pt| pt[1] >= 50.0),
                    "{} keeps the pump floor",
                    p.id
                );
            } else {
                assert!(
                    p.points.iter().all(|pt| pt[1] >= 10.0),
                    "{} above the hub minimum",
                    p.id
                );
            }
            let other = if p.kind == FanKind::Fan {
                FanKind::Pump
            } else {
                FanKind::Fan
            };
            assert!(find(p.id, other).is_some(), "{} for both kinds", p.id);
        }
        assert_eq!(PRESETS.len(), 8);
        assert!(find(DEFAULT, FanKind::Fan).is_some());
        assert!(find("turbo", FanKind::Fan).is_none());
    }

    #[test]
    fn fan_presets_idle_at_l_connects_speeds() {
        // rpm ≈ 210 + 21 · (duty − 10) on SL-INF 120: Quiet ≈ 590, Balanced ≈ 730,
        // Performance ≈ 1100 at idle.
        let rpm = |id: &str| {
            let d = curve::duty_at(find(id, FanKind::Fan).unwrap().points, 40.0, true);
            210.0 + 21.0 * (d - 10.0)
        };
        assert!((rpm("quiet") - 590.0).abs() < 20.0, "{}", rpm("quiet"));
        assert!(
            (rpm("balanced") - 730.0).abs() < 20.0,
            "{}",
            rpm("balanced")
        );
        assert!(
            (rpm("performance") - 1100.0).abs() < 20.0,
            "{}",
            rpm("performance")
        );
        assert_eq!(rpm("full_speed"), 2100.0);
    }
}

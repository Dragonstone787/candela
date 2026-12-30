//! GPU presets: named sets of values for one card that the user saves and applies
//! again later, like the User mode of a card maker's tuning tool. They are saved by
//! GPU id (`"gpu": {"presets": {...}}` in the configuration) and belong to that
//! card. The built-in [`DEFAULT_ID`] ("Default") is the card's own defaults, which
//! "Reset" writes; it isn't saved.
//!
//! Applying one is a change like any other (see [`crate::Service::change`]): the
//! same checks against the card's limits and the same rights. Saving one only
//! checks that the card offers every value and that each fits its limits.

use crate::model::{Context, Control, GpuReading, Setting, Unit, Values};
use crate::tuning::{self, Blocked};
use serde::{Deserialize, Serialize};

/// The id of the built-in preset: the card's defaults.
pub const DEFAULT_ID: &str = "default";
/// Its name.
pub const DEFAULT_NAME: &str = "Default";
/// The most presets one card keeps.
pub const MAX_PRESETS: usize = 20;
/// The longest name, in characters.
pub const MAX_NAME: usize = 40;

/// One saved preset.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GpuPreset {
    /// Stable: profiles refer to it, and a new name keeps it.
    pub id: String,
    pub name: String,
    pub values: Values,
    /// The driver and card the values were made with (saved, or last applied
    /// by hand and kept; [`crate::made`]): a profile doesn't put them on another.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub made: Option<crate::MadeWith>,
    /// These very values were applied to the card and kept. What applies a preset
    /// without anybody to say "keep" or "undo" (a hotkey, a profile) goes by it: a
    /// preset that was only saved, imported or changed since has `false`. `None`:
    /// from before this was noted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept: Option<bool>,
}

/// Whether `a` and `b` are the same value of a setting that goes in steps of `step`:
/// less than one step apart (one MHz, watt or degree at least), no limit only as no
/// limit.
pub fn same_value(a: f64, b: f64, step: f64) -> bool {
    if crate::is_no_limit(a) || crate::is_no_limit(b) {
        return crate::is_no_limit(a) == crate::is_no_limit(b);
    }
    (a - b).abs() < step.max(1.0)
}

/// Whether `gpu` has every one of `values` now, and each is one the user kept:
/// in `saved` (what the user applied and kept), or the card's default, which isn't
/// saved. (One whose default the driver doesn't state is taken as the card has it.)
pub fn kept_on(gpu: &GpuReading, values: &Values, saved: &Values) -> bool {
    let mut of_card = Values::default();
    let held = Setting::ALL.into_iter().all(|setting| {
        let field = gpu.field(setting);
        let Some(want) = values.get(field) else {
            return true;
        };
        let Some(range) = gpu.control(setting).and_then(Control::range) else {
            return false;
        };
        of_card.set(field, Some(want));
        let same = |v: f64| same_value(want, v, range.step);
        same(range.current)
            && match saved.get(field) {
                Some(v) => same(v),
                None => crate::is_no_limit(want) || range.default.is_none_or(same),
            }
    });
    // (Nothing in it that the card doesn't have.)
    held && !values.is_empty() && of_card == *values
}

/// The values of every setting Candela can change on `gpu`, as the card has them
/// now. Settings the card doesn't offer or has fixed are left out, and so is a
/// value outside the card's own limits (another program may have set one).
pub fn current_values(gpu: &GpuReading) -> Values {
    let mut out = Values::default();
    for setting in Setting::ALL {
        let Some(Control::Supported { range, .. }) = gpu.control(setting) else {
            continue;
        };
        if range.max <= range.min {
            continue;
        }
        let mut one = Values::default();
        one.set(gpu.field(setting), Some(range.current));
        if check(gpu, &one).is_ok() {
            out.set(gpu.field(setting), Some(range.current));
        }
    }
    out
}

/// Moves an older preset of `gpu` to the explicit "no limit": before Candela
/// stored it as [`crate::NO_LIMIT`], a preset taken from the card held "no
/// limit" as the top of the clock limit's span at the offset on the card then
/// (the driver moves the top with the offset), and the backend took any number
/// at or above the top for no limit, so no limit was never a number below
/// it. A preset's limit at or above the stock top moved by the preset's own
/// core offset (0 without one) is that: it becomes no limit. Any other number
/// was a limit and stays one. Saved values ("Apply at start") need no move:
/// no limit, the default, was never saved. Returns whether `values` changed.
pub fn migrate_no_limit(gpu: &GpuReading, values: &mut Values) -> bool {
    let field = crate::model::field(Setting::CoreClockMax, Unit::Mhz);
    let Some(limit) = values.get(field).filter(|v| v.is_finite()) else {
        return false;
    };
    if !gpu.takes_no_limit(Setting::CoreClockMax) {
        return false;
    }
    let Some(stock) = crate::guard::Limit::of(gpu, Setting::CoreClockMax) else {
        return false;
    };
    // How far the preset's own offset moves the top (not at all on some cards).
    let offset = if gpu.bases.top_stays {
        0.0
    } else {
        values.get(crate::model::field(Setting::CoreOffset, Unit::Mhz)).unwrap_or(0.0)
    };
    if limit < stock.max + offset - 0.5 {
        return false;
    }
    values.set(field, Some(crate::NO_LIMIT));
    true
}

/// Checks `values` against `gpu` as a change would, but without the rights: the
/// card must offer every value, none may be fixed, and each must fit the card's
/// limits. The answer says what doesn't fit.
pub fn check(gpu: &GpuReading, values: &Values) -> Result<(), String> {
    if values.is_empty() {
        return Err("a preset needs at least one value".into());
    }
    // Rights and the driver's refusals this session decide when it's applied.
    let ctx = Context {
        elevated: None,
        experimental: true,
        demo: false,
    };
    tuning::plan_change(gpu, values, ctx, &Blocked::new())
        .map(|_| ())
        .map_err(|r| r.message().to_string())
}

/// A name as saved: trimmed, 1 to [`MAX_NAME`] characters, not "Default" and not
/// another preset's name on the same card (`except` is the preset being renamed).
pub fn check_name(
    name: &str,
    presets: &[GpuPreset],
    except: Option<&str>,
) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME {
        return Err(format!("preset names must be 1 to {MAX_NAME} characters"));
    }
    if name.eq_ignore_ascii_case(DEFAULT_NAME) {
        return Err(format!(
            "\"{DEFAULT_NAME}\" is the card's own defaults: choose another name"
        ));
    }
    if presets
        .iter()
        .any(|p| Some(p.id.as_str()) != except && p.name.trim().eq_ignore_ascii_case(name))
    {
        return Err(format!("this card has a preset named \"{name}\" already"));
    }
    Ok(name.to_string())
}

/// A new id for a preset named `name`: the name in lowercase letters and digits,
/// with a number added when the card has that id already.
pub fn new_id(name: &str, presets: &[GpuPreset]) -> String {
    let mut base = String::new();
    for c in name.trim().chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            base.push(c);
        } else if !base.is_empty() && !base.ends_with('-') {
            base.push('-');
        }
        if base.len() >= 24 {
            break;
        }
    }
    let base = base.trim_end_matches('-');
    let base = if base.is_empty() { "preset" } else { base };
    let taken = |id: &str| id == DEFAULT_ID || presets.iter().any(|p| p.id == id);
    if !taken(base) {
        return base.to_string();
    }
    (2..)
        .map(|n| format!("{base}-{n}"))
        .find(|id| !taken(id))
        .expect("some number is free")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::FakeGpu;

    fn preset(id: &str, name: &str) -> GpuPreset {
        GpuPreset {
            id: id.into(),
            name: name.into(),
            values: Values::default(),
            made: None,
            kept: None,
        }
    }

    #[test]
    fn values_are_kept_when_the_card_has_them_as_the_user_applied_them() {
        let mut g = FakeGpu::nvidia("nvml:GPU-1", "NVIDIA GeForce RTX 5090");
        let values = Values { power_limit_w: Some(500.0), core_offset_mhz: Some(0.0), ..Default::default() };
        let saved = Values { power_limit_w: Some(500.0), ..Default::default() };
        assert!(!kept_on(&g.reading(), &values, &saved), "saved, not on the card");
        g.power.current = 500.0;
        assert!(kept_on(&g.reading(), &values, &saved));
        // Another program's, or a profile's: on the card, never kept by the user.
        assert!(!kept_on(&g.reading(), &values, &Values::default()));
        g.core.current = 90.0;
        assert!(!kept_on(&g.reading(), &values, &saved));
        assert!(!kept_on(&g.reading(), &Values::default(), &saved));
        // A value of another kind of card.
        let amd = Values { voltage_mv: Some(1000.0), ..Default::default() };
        assert!(!kept_on(&g.reading(), &amd, &amd));
        assert!(same_value(500.0, 500.9, 1.0) && !same_value(500.0, 501.0, 1.0) && same_value(100.0, 114.0, 15.0));
        assert!(same_value(crate::NO_LIMIT, crate::NO_LIMIT, 15.0) && !same_value(crate::NO_LIMIT, 3090.0, 15.0));
    }

    #[test]
    fn current_values_are_what_the_card_lets_candela_change() {
        let mut g = FakeGpu::nvidia("nvml:GPU-1", "NVIDIA GeForce RTX 5090");
        g.power.current = 500.0;
        g.core.current = 120.0;
        let reading = g.reading();
        let v = current_values(&reading);
        assert_eq!(v.power_limit_w, Some(500.0));
        assert_eq!(v.core_offset_mhz, Some(120.0));
        assert_eq!(v.mem_offset_mhz, Some(0.0));
        assert_eq!(v.power_limit_pct, None, "NVIDIA states it in watts");
        assert_eq!(v.voltage_mv, None, "not offered");
        assert_eq!(check(&reading, &v), Ok(()));
    }

    #[test]
    fn values_the_card_doesnt_offer_or_that_dont_fit_are_refused() {
        let reading = FakeGpu::nvidia("nvml:GPU-1", "NVIDIA GeForce RTX 5090").reading();
        let empty = check(&reading, &Values::default()).unwrap_err();
        assert!(empty.contains("at least one value"), "{empty}");
        let amd_only = Values {
            voltage_mv: Some(1000.0),
            ..Default::default()
        };
        assert!(check(&reading, &amd_only).is_err());
        let too_much = Values {
            core_offset_mhz: Some(5000.0),
            ..Default::default()
        };
        let why = check(&reading, &too_much).unwrap_err();
        assert!(why.contains("above this card's maximum"), "{why}");
        let in_percent = Values {
            power_limit_pct: Some(10.0),
            ..Default::default()
        };
        assert!(
            check(&reading, &in_percent)
                .unwrap_err()
                .contains("in watts")
        );
    }

    #[test]
    fn names_are_checked_and_ids_stay_unique() {
        let list = vec![preset("quiet", "Quiet"), preset("oc", "OC")];
        assert_eq!(check_name("  Night  ", &list, None), Ok("Night".into()));
        assert!(
            check_name("quiet", &list, None).is_err(),
            "names ignore case"
        );
        assert_eq!(
            check_name("Quiet", &list, Some("quiet")),
            Ok("Quiet".into())
        );
        assert!(check_name("default", &list, None).is_err());
        assert!(check_name(" ", &list, None).is_err());
        assert!(check_name(&"x".repeat(MAX_NAME + 1), &list, None).is_err());
        assert_eq!(new_id("Quiet", &list), "quiet-2");
        assert_eq!(new_id("Gaming (OC) +100", &list), "gaming-oc-100");
        assert_eq!(new_id("Défaut", &list), "d-faut");
        assert_eq!(new_id("Default", &list), "default-2");
        assert_eq!(new_id("☺", &list), "preset");
    }

    /// Older presets held "no limit" as the top of the span at their own
    /// offset: that, and anything above, becomes no limit; a number below
    /// stays a limit, and other settings and cards are left alone.
    #[test]
    fn old_presets_move_to_no_limit_only_at_the_top_of_their_offsets_span() {
        let reading = FakeGpu::nvidia_3090("nvml:GPU-1", "NVIDIA GeForce RTX 3090").reading();
        let moved = |offset: Option<f64>, limit: f64| {
            let mut v = Values {
                core_offset_mhz: offset,
                core_clock_max_mhz: Some(limit),
                ..Values::default()
            };
            (migrate_no_limit(&reading, &mut v), v.core_clock_max_mhz)
        };
        assert_eq!(moved(None, 2130.0), (true, Some(crate::NO_LIMIT)));
        assert_eq!(moved(Some(15.0), 2145.0), (true, Some(crate::NO_LIMIT)));
        assert_eq!(moved(Some(15.0), 2130.0), (false, Some(2130.0)), "a limit under +15");
        assert_eq!(moved(None, 1800.0), (false, Some(1800.0)));
        let mut done = Values {
            core_clock_max_mhz: Some(crate::NO_LIMIT),
            ..Values::default()
        };
        assert!(!migrate_no_limit(&reading, &mut done));
        let mut offset_only = Values {
            core_offset_mhz: Some(100.0),
            ..Values::default()
        };
        assert!(!migrate_no_limit(&reading, &mut offset_only));
        assert_eq!(offset_only.core_offset_mhz, Some(100.0));
        let radeon = FakeGpu::amd("adlx:1", "AMD Radeon RX 7900 XTX").reading();
        let mut top = Values {
            core_clock_max_mhz: Some(5000.0),
            ..Values::default()
        };
        assert!(!migrate_no_limit(&radeon, &mut top), "AMD has no \"no limit\"");
        assert_eq!(top.core_clock_max_mhz, Some(5000.0));
    }
}

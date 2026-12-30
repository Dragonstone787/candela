//! Values that failed on a card, kept across searches: a hang, a lost card, a
//! driver fault or wrong results with them on the card. A search never tries
//! them (or anything further from stock in the same direction) again on that
//! card with that driver version, a confirmation of them isn't started, and a
//! result or proposal that holds them isn't offered. The search's details list
//! them; the user can clear a card's list (`DELETE
//! /api/gpu-tune/failed/{card}`).
//!
//! An entry is the values that failed (`values`) and what else was on the
//! card then (`with`). What failed is always a value that asks more of the
//! card than stock does: a lowered voltage, a raised clock offset, a raised
//! highest clock, a raised memory clock. A lowered clock or clock limit never
//! is: it gives the card relief, so it is part of `with`. One failed value (a
//! walk's step) is recorded with every other value on the card; a failed set
//! (a confirmation, a game, a "Balanced" step) with the relief it ran under.
//!
//! Values are blocked by an entry when they ask at least as much of the card
//! ([`Failed::covers`]):
//!
//! 1. every failed value is, in them, at least as far from stock in the same
//!    direction, and
//! 2. nothing else gives them relief the entry didn't have: every other
//!    value of the same part of the card (the core: voltage, clock offset,
//!    clock limit; the memory: its offset) asks at least as much as it did in
//!    the entry, where it was at stock unless `with` names it. So a core
//!    offset that failed under a clock limit of 1,950 MHz blocks that offset
//!    and beyond with a limit of 1,950 or higher, or with none, and not under
//!    a lower limit, where the card never reaches the clocks that failed. An
//!    offset that failed without a limit ("Faster") doesn't block the same
//!    offset under a limit ("Efficient"): there it runs lower clocks at lower
//!    voltages, another part of the curve, which the entry says nothing about.
//!    A failed memory offset blocks whatever the core's values are, and the
//!    other way round: the two fail apart.
//!
//! **After a hang or a driver reset** ([`Failed::hung`]) values near the entry
//! count too, because what hung the card may sit past the edge by luck only:
//!
//! - a failed value blocks from a tenth of its distance from stock below it on,
//!   at least [`NEAR_STEPS`] of the search's fine steps: +970 MHz blocks +873 MHz
//!   and beyond, +150 MHz blocks +105 MHz and beyond;
//! - relief counts only when it is clear: a clock limit less than
//!   [`NEAR_STEPS`] of "Balanced"'s steps lower (180 MHz on NVIDIA cards) is
//!   none. The limit of the next search differs by a bin or two by itself.
//!
//! An entry from before `with` was kept (`with` absent) has only rule 1, over
//! all the values that were on the card. One from before `hung` was kept says it
//! in its reason: anything but wrong results counts as a hang.
//!
//! Kept in `failed-values.json` in the stability test's folder (the demo keeps
//! them in memory). A new driver version starts a new list for the card: the
//! old entries stay in the file and count again when the driver comes back.

use super::search::{balance_step, fine_step};
use super::{TuneService, TuneStore};
use crate::state::lock;
use candela_gpu::guard::{State, Stock};
use candela_gpu::Setting;
use serde::{Deserialize, Serialize};

pub const FILE: &str = "failed-values.json";
/// After a hang: this share of the distance from stock is near the value, and
/// at least this many of the search's steps.
pub const NEAR_SHARE: f64 = 0.10;
pub const NEAR_STEPS: f64 = 3.0;

/// One value of a failed set, and where stock was.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FailedValue {
    pub setting: Setting,
    pub value: f64,
    pub stock: f64,
}

/// Values that failed once.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Failed {
    pub card_id: String,
    /// The driver version then; `None`: it wasn't read.
    #[serde(default)]
    pub driver: Option<String>,
    pub values: Vec<FailedValue>,
    /// What else was on the card then: the other values that weren't at
    /// stock. `None`: an entry from before they were kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub with: Option<Vec<FailedValue>>,
    /// The values that failed, in words, and what they ran with.
    pub text: String,
    pub why: String,
    /// The card hung, was lost or its driver reset, rather than wrong results
    /// alone. `None`: an entry from before this was kept ([`Failed::hung`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hung: Option<bool>,
    pub at_ms: i64,
    /// The search it happened in.
    pub record_id: String,
}

/// How much value `v` of `s` asks of the card: higher is more. Less voltage
/// asks more; a higher clock, offset or clock limit asks more.
fn demand(s: Setting, v: f64) -> f64 {
    if s == Setting::Voltage { -v } else { v }
}

/// Whether `s` is the memory's value (the others are the core's).
fn memory(s: Setting) -> bool {
    s == Setting::MemOffset
}

impl Failed {
    /// Whether these values took the card down, rather than giving wrong
    /// results. An older entry's reason says it.
    pub fn hung(&self) -> bool {
        const WRONG: [&str; 4] = ["wrong result", "memory word", "wrong word", "the reference didn't repeat"];
        self.hung.unwrap_or_else(|| !WRONG.iter().any(|w| self.why.contains(w)))
    }

    /// How much closer to stock than failed value `f` still counts as it.
    fn near(&self, stock: &Stock, f: &FailedValue) -> f64 {
        if !self.hung() {
            return 0.0;
        }
        ((f.value - f.stock).abs() * NEAR_SHARE).max(fine_step(stock, f.setting) * NEAR_STEPS)
    }

    /// How much relief of setting `k` counts as none.
    fn no_relief(&self, stock: &Stock, k: Setting) -> f64 {
        if self.hung() { balance_step(stock, k) * NEAR_STEPS } else { 0.0 }
    }

    /// Whether `state` (on a card whose stock is `stock`) asks at least as
    /// much of the card as these values did (the module's two rules).
    pub fn covers(&self, stock: &Stock, state: &State) -> bool {
        let beyond = !self.values.is_empty()
            && self.values.iter().all(|f| {
                let Some(v) = state.get(&f.setting) else { return false };
                let Some(l) = stock.limits.get(&f.setting) else { return false };
                let was = f.value - f.stock;
                let now = v - l.stock;
                was.abs() > 1e-9 && now * was > 0.0 && now.abs() >= was.abs() - self.near(stock, f) - 1e-9
            });
        let Some(with) = &self.with else { return beyond };
        beyond
            && stock.limits.iter().all(|(k, l)| {
                let failed = |f: &FailedValue| f.setting == *k;
                // Its own rule above; and the memory and the core fail apart.
                if self.values.iter().any(failed) || !self.values.iter().any(|f| memory(f.setting) == memory(*k)) {
                    return true;
                }
                let then = with.iter().find(|f| failed(f)).map_or(0.0, |f| f.value - f.stock);
                let now = state.get(k).copied().unwrap_or(l.stock) - l.stock;
                demand(*k, now) >= demand(*k, then) - self.no_relief(stock, *k) - 1e-9
            })
    }
}

/// What an entry holds for values `state` that failed: the failed values, and
/// what they ran with. `only`: the one value that failed (a walk's step, the
/// value a confirmation backs off), with every other changed value as what it
/// ran with. `None`: the whole set failed: every changed value that asks more
/// of the card than stock, with the relief (a lowered clock or clock limit)
/// as what it ran with.
pub fn entry(stock: &Stock, state: &State, only: Option<Setting>) -> (Vec<FailedValue>, Vec<FailedValue>) {
    changed(stock, state).into_iter().partition(|f| match only {
        Some(s) => f.setting == s,
        None => demand(f.setting, f.value) > demand(f.setting, f.stock),
    })
}

/// An entry's values in words: "core clock offset +120 MHz (with core clock
/// limit 1950 MHz)".
pub fn entry_text(values: &[FailedValue], with: &[FailedValue]) -> String {
    let words = |v: &[FailedValue]| v.iter().map(|f| super::search::value_text(f.setting, f.value)).collect::<Vec<_>>().join(", ");
    if with.is_empty() { words(values) } else { format!("{} (with {})", words(values), words(with)) }
}

/// The settings of `state` that differ from stock, as an entry's values.
pub fn changed(stock: &Stock, state: &State) -> Vec<FailedValue> {
    state
        .iter()
        .filter_map(|(k, v)| {
            let l = stock.limits.get(k)?;
            ((v - l.stock).abs() > 1e-9).then_some(FailedValue { setting: *k, value: *v, stock: l.stock })
        })
        .collect()
}

fn path(d: &std::path::Path) -> std::path::PathBuf {
    d.join(FILE)
}

/// Every entry, oldest first.
pub fn all(store: &TuneStore, svc: &TuneService) -> Vec<Failed> {
    match store {
        TuneStore::Disk(d) => std::fs::read(path(d)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default(),
        TuneStore::Demo => lock(&svc.demo_failed).clone(),
    }
}

fn put(store: &TuneStore, svc: &TuneService, list: &[Failed]) -> Result<(), String> {
    match store {
        TuneStore::Disk(d) => super::write_json(&path(d), &list),
        TuneStore::Demo => {
            *lock(&svc.demo_failed) = list.to_vec();
            Ok(())
        }
    }
}

/// Notes values that failed; an entry already covered by one with the same
/// values isn't added twice.
pub fn add(store: &TuneStore, svc: &TuneService, entry: Failed) {
    if entry.values.is_empty() {
        return;
    }
    let mut list = all(store, svc);
    let same = |f: &Failed| f.card_id == entry.card_id && f.driver == entry.driver && f.values == entry.values && f.with == entry.with;
    if list.iter().any(same) {
        return;
    }
    tracing::info!("GPU tuning: {} failed on {} ({}): never tried again", entry.text, entry.card_id, entry.why);
    list.push(entry);
    if let Err(e) = put(store, svc, &list) {
        tracing::warn!("GPU tuning: the failed values couldn't be written: {e}");
    }
}

/// The entries of a card with a driver version.
pub fn of_card(list: &[Failed], card: &str, driver: Option<&str>) -> Vec<Failed> {
    list.iter().filter(|f| f.card_id == card && f.driver.as_deref() == driver).cloned().collect()
}

/// The entry that blocks `state` on the card, if one does.
pub fn blocking<'a>(list: &'a [Failed], card: &str, driver: Option<&str>, stock: &Stock, state: &State) -> Option<&'a Failed> {
    list.iter().find(|f| f.card_id == card && f.driver.as_deref() == driver && f.covers(stock, state))
}

/// Forgets a card's entries (every driver version); how many went.
pub fn clear(store: &TuneStore, svc: &TuneService, card: &str) -> Result<usize, String> {
    let mut list = all(store, svc);
    let n = list.len();
    list.retain(|f| f.card_id != card);
    put(store, svc, &list)?;
    Ok(n - list.len())
}

/// Why `state` isn't offered, in words.
pub fn words(f: &Failed) -> String {
    format!("{} failed on this card before ({}), so Candela doesn't try it or anything beyond it again", f.text, f.why)
}

#[cfg(test)]
mod tests {
    use super::*;
    use candela_gpu::Vendor;
    use candela_gpu::guard::Limit;
    use std::collections::BTreeMap;

    fn stock() -> Stock {
        let mut limits = BTreeMap::new();
        limits.insert(Setting::CoreOffset, Limit { stock: 0.0, min: -500.0, max: 500.0, step: 15.0, unreported: false });
        limits.insert(Setting::MemOffset, Limit { stock: 0.0, min: -500.0, max: 1500.0, step: 50.0, unreported: false });
        Stock { card: "c".into(), vendor: Vendor::Nvidia, limits }
    }

    fn state(core: f64, mem: f64) -> State {
        [(Setting::CoreOffset, core), (Setting::MemOffset, mem)].into_iter().collect()
    }

    #[test]
    fn a_failed_value_blocks_itself_and_beyond_in_its_direction_only() {
        let st = stock();
        let f = Failed {
            card_id: "c".into(),
            driver: Some("1".into()),
            values: changed(&st, &state(150.0, 0.0)),
            with: None,
            text: "core offset +150 MHz".into(),
            why: "1 wrong result".into(),
            hung: None,
            at_ms: 0,
            record_id: "r".into(),
        };
        assert!(f.covers(&st, &state(150.0, 0.0)));
        assert!(f.covers(&st, &state(165.0, 500.0)));
        assert!(!f.covers(&st, &state(135.0, 0.0)));
        assert!(!f.covers(&st, &state(-150.0, 0.0)));
        let list = vec![f];
        assert!(blocking(&list, "c", Some("1"), &st, &state(150.0, 0.0)).is_some());
        // Another driver version or another card: not this list.
        assert!(blocking(&list, "c", Some("2"), &st, &state(150.0, 0.0)).is_none());
        assert!(blocking(&list, "d", Some("1"), &st, &state(150.0, 0.0)).is_none());
        // A failed set blocks the set and beyond, not each value alone.
        let set = Failed { values: changed(&st, &state(100.0, 500.0)), ..list[0].clone() };
        assert!(set.covers(&st, &state(100.0, 500.0)));
        assert!(!set.covers(&st, &state(100.0, 0.0)));
        assert!(!set.covers(&st, &state(0.0, 600.0)));
    }

    /// A card with a clock limit (stock 2100: none), a core offset, a voltage
    /// and a memory offset.
    fn full() -> Stock {
        let mut st = stock();
        st.limits.insert(Setting::CoreClockMax, Limit { stock: 2100.0, min: 210.0, max: 2100.0, step: 1.0, unreported: true });
        st.limits.insert(Setting::Voltage, Limit { stock: 1150.0, min: 700.0, max: 1150.0, step: 5.0, unreported: false });
        st
    }

    fn of(st: &Stock, v: &[(Setting, f64)]) -> State {
        st.complete(&v.iter().copied().collect())
    }

    fn failed_at(st: &Stock, v: &[(Setting, f64)], only: Option<Setting>) -> Failed {
        let (values, with) = entry(st, &of(st, v), only);
        Failed { card_id: "c".into(), driver: None, text: entry_text(&values, &with), values, with: Some(with), why: "1 wrong result".into(), hung: Some(false), at_ms: 0, record_id: "r".into() }
    }

    #[test]
    fn an_offset_that_failed_without_a_limit_does_not_block_it_under_one() {
        use Setting::*;
        let st = full();
        // "Faster": +150 failed with no clock limit.
        let f = failed_at(&st, &[(CoreOffset, 150.0)], Some(CoreOffset));
        assert_eq!(f.text, "core clock offset +150 MHz");
        assert!(f.covers(&st, &of(&st, &[(CoreOffset, 150.0)])));
        assert!(f.covers(&st, &of(&st, &[(CoreOffset, 165.0), (MemOffset, 500.0)])), "the memory doesn't matter to the core");
        assert!(!f.covers(&st, &of(&st, &[(CoreOffset, 150.0), (CoreClockMax, 1950.0)])), "under a limit: another part of the curve");
        // "Efficient": +120 failed under a limit of 1950.
        let f = failed_at(&st, &[(CoreOffset, 120.0), (CoreClockMax, 1950.0)], Some(CoreOffset));
        assert_eq!(f.text, "core clock offset +120 MHz (with core clock limit 1950 MHz)");
        assert_eq!(f.values.len(), 1);
        assert!(f.covers(&st, &of(&st, &[(CoreOffset, 120.0), (CoreClockMax, 1950.0)])));
        assert!(f.covers(&st, &of(&st, &[(CoreOffset, 135.0), (CoreClockMax, 2000.0)])), "a higher limit asks more");
        assert!(f.covers(&st, &of(&st, &[(CoreOffset, 120.0)])), "no limit asks most");
        assert!(!f.covers(&st, &of(&st, &[(CoreOffset, 120.0), (CoreClockMax, 1890.0)])), "a lower limit is relief");
        assert!(!f.covers(&st, &of(&st, &[(CoreOffset, 105.0), (CoreClockMax, 1950.0)])));
        // An entry from before the limit was kept: today's meaning, the offset alone.
        let old = Failed { with: None, ..f.clone() };
        assert!(old.covers(&st, &of(&st, &[(CoreOffset, 120.0), (CoreClockMax, 1890.0)])));
        let read: Failed = serde_json::from_str(r#"{"card_id":"c","values":[],"text":"","why":"","at_ms":0,"record_id":"r"}"#).unwrap();
        assert_eq!(read.with, None);
    }

    #[test]
    fn a_failed_set_is_the_values_that_ask_more_with_their_relief() {
        use Setting::*;
        let st = full();
        // "Balanced": +90 under a limit lowered to 1890 failed. The lowered
        // limit isn't what failed: lower limits stay open.
        let f = failed_at(&st, &[(CoreOffset, 90.0), (CoreClockMax, 1890.0)], None);
        assert_eq!(f.values.iter().map(|v| v.setting).collect::<Vec<_>>(), [CoreOffset]);
        assert_eq!(f.with.as_ref().unwrap().iter().map(|v| (v.setting, v.value)).collect::<Vec<_>>(), [(CoreClockMax, 1890.0)]);
        assert!(!f.covers(&st, &of(&st, &[(CoreOffset, 90.0), (CoreClockMax, 1830.0)])));
        assert!(!f.covers(&st, &of(&st, &[(CoreOffset, 75.0), (CoreClockMax, 1890.0)])));
        assert!(f.covers(&st, &of(&st, &[(CoreOffset, 90.0), (CoreClockMax, 1950.0)])));
        // The limit alone is nothing that failed.
        assert!(entry(&st, &of(&st, &[(CoreClockMax, 1890.0)]), None).0.is_empty());
        // AMD on Windows, "Balanced": a lowered voltage with a lowered clock.
        let f = failed_at(&st, &[(Voltage, 1100.0), (CoreOffset, -100.0)], None);
        assert_eq!(f.values.iter().map(|v| v.setting).collect::<Vec<_>>(), [Voltage]);
        assert!(f.covers(&st, &of(&st, &[(Voltage, 1090.0), (CoreOffset, -50.0)])), "less voltage at a higher clock");
        assert!(f.covers(&st, &of(&st, &[(Voltage, 1100.0)])));
        assert!(!f.covers(&st, &of(&st, &[(Voltage, 1100.0), (CoreOffset, -150.0)])), "a lower clock is relief");
        assert!(!f.covers(&st, &of(&st, &[(Voltage, 1110.0), (CoreOffset, -100.0)])));
        // A memory walk's step with the core raised: the core's values don't matter.
        let f = failed_at(&st, &[(MemOffset, 700.0), (CoreOffset, 90.0)], Some(MemOffset));
        assert!(f.covers(&st, &of(&st, &[(MemOffset, 700.0), (CoreOffset, 60.0)])));
        assert!(!f.covers(&st, &of(&st, &[(MemOffset, 650.0), (CoreOffset, 90.0)])));
    }

    /// After a hang the values near it count too, and a limit a few bins lower
    /// is no way around it.
    #[test]
    fn a_hang_blocks_the_values_near_it() {
        use Setting::*;
        let st = full();
        let at = |offset: f64, limit: f64| of(&st, &[(CoreOffset, offset), (CoreClockMax, limit)]);
        let f = Failed { hung: Some(true), ..failed_at(&st, &[(CoreOffset, 150.0), (CoreClockMax, 1950.0)], Some(CoreOffset)) };
        assert!(f.covers(&st, &at(105.0, 1950.0)), "three fine steps below it");
        assert!(!f.covers(&st, &at(90.0, 1950.0)));
        assert!(f.covers(&st, &at(150.0, 1890.0)), "a little less clock is no relief");
        assert!(!f.covers(&st, &at(150.0, 1755.0)), "much less is");
        // The same values with wrong results only: themselves and beyond.
        let wrong = Failed { hung: Some(false), ..f.clone() };
        assert!(!wrong.covers(&st, &at(135.0, 1950.0)) && !wrong.covers(&st, &at(150.0, 1935.0)));
        // A lowered voltage: 10 mV steps.
        let amd = Stock { vendor: Vendor::Amd, ..full() };
        let v = Failed { hung: Some(true), ..failed_at(&amd, &[(Voltage, 1050.0)], None) };
        assert!(v.covers(&amd, &of(&amd, &[(Voltage, 1080.0)])) && !v.covers(&amd, &of(&amd, &[(Voltage, 1090.0)])));
    }

    /// The entry an RTX 5090 has from 2026-12-25, as that version wrote it:
    /// read under this rule.
    #[test]
    fn an_older_entry_of_a_hang_blocks_a_tenth_below_it() {
        use Setting::*;
        let old = r#"{"card_id":"c","driver":"1","values":[{"setting":"core_offset","value":970.0,"stock":0.0}],
            "with":[{"setting":"core_clock_max","value":2955.0,"stock":3090.0}],
            "text":"core clock offset +970 MHz (with core clock limit 2955 MHz)",
            "why":"Candela or the PC stopped with them on the card","at_ms":0,"record_id":"r"}"#;
        let f: Failed = serde_json::from_str(old).unwrap();
        assert!(f.hung());
        let mut st = full();
        for (k, stock, max) in [(CoreOffset, 0.0, 1000.0), (CoreClockMax, 3090.0, 3090.0)] {
            let l = st.limits.get_mut(&k).unwrap();
            (l.stock, l.max) = (stock, max);
        }
        let at = |offset: f64, limit: f64| of(&st, &[(CoreOffset, offset), (CoreClockMax, limit)]);
        assert!(f.covers(&st, &at(873.0, 2955.0)) && f.covers(&st, &at(900.0, 2940.0)));
        assert!(!f.covers(&st, &at(870.0, 2955.0)));
        for why in ["the device was lost: vkQueueSubmit", "the card stopped answering: 8 s", "the driver logged a fault: NVIDIA Xid 79"] {
            assert!(Failed { why: why.into(), ..f.clone() }.hung(), "{why}");
        }
        for why in ["3 wrong results", "1 wrong word in a picture"] {
            assert!(!Failed { why: why.into(), ..f.clone() }.hung(), "{why}");
        }
    }
}

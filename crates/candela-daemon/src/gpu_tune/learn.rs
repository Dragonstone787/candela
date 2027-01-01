//! What a crash in normal use teaches: when the card crashed while a result of
//! the tuning was applied (its values are the ones saved for the card), the
//! crash's last reading says where on the curve it was, and Candela proposes to
//! lower only the value that covers that part: near the top clock the core
//! value, at low clocks with a memory offset applied the memory offset. The
//! core value is the one that asks more of the card than stock
//! ([`search::culprit`]): a lowered voltage first, then a raised clock; never
//! a lowered clock or clock limit, which "lowering" would raise. Two of
//! the search's fine steps each time, towards stock and never past it. The page
//! shows the proposal; it goes on the card only through the GPU page's change on
//! trial, never by itself. Once the proposed values are the ones saved (the user
//! kept them), they become the result's ([`kept`]), so the next crash is judged
//! against them.

use super::search;
use super::{TuneRecord, TuneState, apply_fields};
use candela_gpu::guard::{Guard, State};
use candela_gpu::{Setting, Values};
use candela_gputest::journal::CrashRecord;
use serde::Serialize;
use std::collections::BTreeMap;

/// A crash this far below the result's top clock (MHz) or lower is "low on the
/// curve": the memory's part rather than the core's top.
const NEAR_TOP_MHZ: f64 = 90.0;
/// Each proposal lowers by this many of the search's fine steps.
const STEPS_BACK: f64 = 2.0;

/// A proposal after a crash.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Proposal {
    pub record_id: String,
    pub crash_id: String,
    pub at_ms: i64,
    pub setting: Setting,
    pub from: f64,
    pub to: f64,
    /// The values with the change (all tunable values).
    #[serde(skip)]
    pub values: State,
    /// The fields of `PUT /api/gpu/{id}` that apply them.
    pub apply: BTreeMap<String, f64>,
    /// In words, for the page.
    pub text: String,
}

/// Whether field `f` saved for the card is `v`. NVIDIA's no limit
/// (candela_gpu::NO_LIMIT) is the clock limit's default, which isn't saved.
fn saved_as(saved: &Values, f: &str, v: f64) -> bool {
    if candela_gpu::is_no_limit(v) {
        return saved.get(f).is_none_or(candela_gpu::is_no_limit);
    }
    saved.get(f).is_some_and(|s| (s - v).abs() < 0.5)
}

/// Whether the values saved for the card are the result's.
fn applied(rec: &TuneRecord, saved: Option<&Values>) -> bool {
    let Some(saved) = saved else { return false };
    let want = rec.apply();
    !want.is_empty() && want.iter().all(|(f, v)| saved_as(saved, f, *v))
}

/// The confirmed results of `card`, newest first.
fn confirmed<'a>(records: &'a [TuneRecord], card: &'a str) -> impl Iterator<Item = &'a TuneRecord> {
    records
        .iter()
        .filter(move |r| r.card_id == card && r.confirmed && matches!(r.state, TuneState::Found | TuneState::Nothing))
}

/// The newest crash of the card in normal use after `rec`, not answered yet.
fn open_crash<'a>(rec: &TuneRecord, crashes: &'a [CrashRecord]) -> Option<&'a CrashRecord> {
    let since = rec.ended_ms.unwrap_or(rec.started_ms);
    crashes
        .iter()
        .filter(|c| c.card_id.as_deref() == Some(rec.card_id.as_str()) && c.at_ms > since && c.test.is_none())
        .find(|c| !rec.handled_crashes.contains(&c.id))
}

/// The proposal for `card`, if a crash calls for one: its newest result applied
/// now, and a crash since.
pub fn propose(records: &[TuneRecord], card: &str, saved: Option<&Values>, crashes: &[CrashRecord]) -> Option<Proposal> {
    let rec = confirmed(records, card).find(|r| applied(r, saved))?;
    proposal_for(rec, open_crash(rec, crashes)?)
}

/// The proposal whose values are saved for the card now: the user applied it
/// and kept it.
pub fn kept(records: &[TuneRecord], card: &str, saved: Option<&Values>, crashes: &[CrashRecord]) -> Option<Proposal> {
    let rec = confirmed(records, card).next()?;
    let p = proposal_for(rec, open_crash(rec, crashes)?)?;
    let saved = saved?;
    p.apply.iter().all(|(f, v)| saved_as(saved, f, *v)).then_some(p)
}

/// What to lower after `crash` while `rec`'s values were applied.
fn proposal_for(rec: &TuneRecord, crash: &CrashRecord) -> Option<Proposal> {
    let values = rec.result.clone()?;
    let stock = &rec.stock;
    let top = rec.tuned.and_then(|m| m.top_mhz()).or(rec.baseline.and_then(|m| m.top_mhz()));
    let clock = crash.last.and_then(|s| s.clock_mhz);
    let low = matches!((clock, top), (Some(c), Some(t)) if c < t - NEAR_TOP_MHZ);
    // The value that asks too much of the card, never a lowered clock.
    let setting = search::culprit(stock, &values, low)?;
    let fine = search::fine_step(stock, setting);
    let l = stock.limits.get(&setting)?;
    let from = values[&setting];
    let dir = if from > l.stock { 1.0 } else { -1.0 };
    let mut to = search::snap(l, from - dir * fine * STEPS_BACK);
    if (to - l.stock) * dir < 0.0 {
        to = l.stock;
    }
    let mut next = values.clone();
    next.insert(setting, to);
    // Towards stock is always within the rules; checked all the same.
    Guard::new(rec.goal, stock.clone()).check_state(&next).ok()?;
    let at = match (clock, crash.last.and_then(|s| s.voltage_mv)) {
        (Some(c), Some(v)) => format!(" at {c:.0} MHz, {v:.0} mV"),
        (Some(c), None) => format!(" at {c:.0} MHz"),
        _ => String::new(),
    };
    let text = format!(
        "The card crashed{at} while the \"{}\" values were applied ({}). Lower the {} from {} to {}?",
        rec.goal.name(),
        crash.summary,
        setting.label(),
        search::value_text(setting, from).trim_start_matches(setting.label()).trim(),
        search::value_text(setting, to).trim_start_matches(setting.label()).trim(),
    );
    Some(Proposal {
        record_id: rec.id.clone(),
        crash_id: crash.id.clone(),
        at_ms: crash.at_ms,
        setting,
        from,
        to,
        apply: apply_fields(stock, &next),
        values: next,
        text,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gpu_tune::search::Measure;
    use candela_gpu::Vendor;
    use candela_gpu::guard::{Goal, Limit, Stock};
    use candela_gputest::coverage::Sample;
    use candela_gputest::logs::{LogEvent, PciAddr};

    fn record() -> TuneRecord {
        let mut limits = BTreeMap::new();
        limits.insert(Setting::CoreClockMax, Limit { stock: 2100.0, min: 210.0, max: 2100.0, step: 1.0, unreported: true });
        limits.insert(Setting::CoreOffset, Limit { stock: 0.0, min: -1000.0, max: 1000.0, step: 1.0, unreported: false });
        limits.insert(Setting::MemOffset, Limit { stock: 0.0, min: -2000.0, max: 1500.0, step: 1.0, unreported: false });
        let stock = Stock { card: "nvml:GPU-1".into(), vendor: Vendor::Nvidia, limits };
        let mut result = stock.state();
        result.insert(Setting::CoreOffset, 90.0);
        result.insert(Setting::MemOffset, 500.0);
        TuneRecord {
            id: "20261217-100000-000".into(),
            card_id: "nvml:GPU-1".into(),
            card_name: "RTX 3090".into(),
            goal: Goal::Faster,
            started_ms: 1000,
            ended_ms: Some(2000),
            state: TuneState::Found,
            reason: None,
            why: None,
            stock,
            baseline: None,
            tuned: Some(Measure { clock_mhz: Some(2040.0), ..Measure::default() }),
            gain: None,
            result: Some(result),
            confirmed: true,
            tried: Vec::new(),
            game_minutes: None,
            handled_crashes: Vec::new(),
            crashed_at: None,
            ceiling: None,
            volt_stop: None,
            voltage_note: None,
            heat_note: None,
            made: None,
            length: Default::default(),
            baseline_after: None,
            notes: Vec::new(),
            saved_at_start: None,
            tested_s: None,
        }
    }

    fn crash(id: &str, at_ms: i64, clock: f64) -> CrashRecord {
        let last = Sample { clock_mhz: Some(clock), voltage_mv: Some(1050.0), ..Sample::default() };
        CrashRecord {
            id: id.into(),
            at_ms,
            source: "kernel log".into(),
            event: LogEvent::NvidiaXid { pci: PciAddr::parse("0000:01:00"), xid: 79, pid: None, process: None },
            summary: "Xid 79".into(),
            card_id: Some("nvml:GPU-1".into()),
            card_name: None,
            readings: Vec::new(),
            last: Some(last),
            game: None,
            test: None,
            text: String::new(),
            repeats: 0,
            last_ms: None,
        }
    }

    fn saved(rec: &TuneRecord) -> Values {
        let mut v = Values::default();
        for (f, x) in rec.apply() {
            v.set(&f, Some(x));
        }
        v
    }

    #[test]
    fn a_crash_near_the_top_lowers_the_core_and_low_down_the_memory() {
        let rec = record();
        let v = saved(&rec);
        let p = propose(std::slice::from_ref(&rec), "nvml:GPU-1", Some(&v), &[crash("c1", 3000, 2025.0)]).unwrap();
        assert_eq!((p.setting, p.from, p.to), (Setting::CoreOffset, 90.0, 60.0));
        assert_eq!(p.apply["core_offset_mhz"], 60.0);
        assert_eq!(p.apply["mem_offset_mhz"], 500.0, "the memory stays");
        assert!(p.text.contains("Lower the core clock offset from +90 MHz to +60 MHz?"), "{}", p.text);
        let p = propose(std::slice::from_ref(&rec), "nvml:GPU-1", Some(&v), &[crash("c2", 3000, 1400.0)]).unwrap();
        assert_eq!((p.setting, p.from, p.to), (Setting::MemOffset, 500.0, 400.0));
    }

    #[test]
    fn no_proposal_without_an_applied_result_or_a_new_crash() {
        let mut rec = record();
        let v = saved(&rec);
        // Before the result: not its crash.
        assert!(propose(std::slice::from_ref(&rec), "nvml:GPU-1", Some(&v), &[crash("c1", 1500, 2025.0)]).is_none());
        // Other values saved: the result isn't applied.
        assert!(propose(std::slice::from_ref(&rec), "nvml:GPU-1", Some(&Values::default()), &[crash("c1", 3000, 2025.0)]).is_none());
        // During a stability test: the test's own.
        let mut c = crash("c1", 3000, 2025.0);
        c.test = Some("GPU test".into());
        assert!(propose(std::slice::from_ref(&rec), "nvml:GPU-1", Some(&v), &[c]).is_none());
        // Answered already.
        rec.handled_crashes.push("c1".into());
        assert!(propose(std::slice::from_ref(&rec), "nvml:GPU-1", Some(&v), &[crash("c1", 3000, 2025.0)]).is_none());
        // Never past stock.
        let mut rec = record();
        rec.result.as_mut().unwrap().insert(Setting::CoreOffset, 15.0);
        let v = saved(&rec);
        let p = propose(std::slice::from_ref(&rec), "nvml:GPU-1", Some(&v), &[crash("c1", 3000, 2025.0)]).unwrap();
        assert_eq!(p.to, 0.0);
    }

    #[test]
    fn kept_values_are_seen_as_the_proposal() {
        let rec = record();
        let crashes = [crash("c1", 3000, 2025.0)];
        let p = propose(std::slice::from_ref(&rec), "nvml:GPU-1", Some(&saved(&rec)), &crashes).unwrap();
        // Not kept yet: the result's values are saved.
        assert!(kept(std::slice::from_ref(&rec), "nvml:GPU-1", Some(&saved(&rec)), &crashes).is_none());
        let mut lowered = Values::default();
        for (f, x) in &p.apply {
            lowered.set(f, Some(*x));
        }
        let k = kept(std::slice::from_ref(&rec), "nvml:GPU-1", Some(&lowered), &crashes).unwrap();
        assert_eq!((k.crash_id.as_str(), k.to), ("c1", 60.0));
    }

    /// AMD on Windows, "Balanced": the voltage lowered and the clock lowered
    /// (a negative offset). A crash raises the voltage, never the clock.
    #[test]
    fn a_crash_with_a_lowered_clock_raises_the_voltage_not_the_clock() {
        let mut limits = BTreeMap::new();
        limits.insert(Setting::Voltage, Limit { stock: 1150.0, min: 700.0, max: 1150.0, step: 5.0, unreported: false });
        limits.insert(Setting::CoreOffset, Limit { stock: 0.0, min: -500.0, max: 500.0, step: 2.0, unreported: false });
        let stock = Stock { card: "adlx:1".into(), vendor: Vendor::Amd, limits };
        let mut result = stock.state();
        result.insert(Setting::Voltage, 1100.0);
        result.insert(Setting::CoreOffset, -100.0);
        let rec = TuneRecord { card_id: "adlx:1".into(), goal: Goal::Balanced, stock, result: Some(result), ..record() };
        let mut c = crash("c1", 3000, 2025.0);
        c.card_id = Some("adlx:1".into());
        let p = propose(std::slice::from_ref(&rec), "adlx:1", Some(&saved(&rec)), &[c]).unwrap();
        assert_eq!((p.setting, p.from, p.to), (Setting::Voltage, 1100.0, 1120.0));
        assert_eq!(p.values[&Setting::CoreOffset], -100.0, "the lowered clock stays");
    }
}

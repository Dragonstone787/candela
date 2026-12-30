//! The voltage watch while values the automatic tuning found are on a card:
//! "never more voltage than stock" as measured, after the search too.
//!
//! - **Which cards**: AMD cards with tuned values on them now (from the GPU
//!   page, saved or on trial, or a profile's preset: [`super::stock_back::applied_now`])
//!   that a search's result covers: each value at stock or between stock and
//!   the result's, so a proposal lowered from it too ([`crate::gpu_tune::covering`]).
//!   The search measured the card's stock ceiling ([`candela_gpu::guard::VoltCeiling`])
//!   and kept it with the result. Values typed by hand beyond a result aren't
//!   the tuning's and aren't watched.
//! - **Not NVIDIA**: the clock offset moves clocks along the card's own curve
//!   and the clock limit only caps them (gpu-undervolt-interfaces 7.1), so the
//!   voltage can't go above the curve's own top; NVML reads no voltage (4.1),
//!   and reading NVAPI every second during games stalls them (8.1).
//! - **How**: while there is such a card, its readings are taken every
//!   [`EVERY`] (the GPU drivers stay open meanwhile; with no such card nothing
//!   is read and no driver is opened). A voltage above the ceiling plus its
//!   tolerance for more than [`OVER_FOR`] puts stock back through the
//!   stock-back flow ([`super::stock_back`]): the tuned values only, the
//!   offsets first, read back, a change on trial dropped, and the note "Stock
//!   clocks are back: the voltage went above what this card uses at stock" on
//!   the GPU page. Once per card: nothing is applied again by itself, and
//!   "Apply at start" and profiles leave the card alone until the user answers.
//! - **A card whose voltage isn't read** (an ADLX card without the metric):
//!   nothing changes; the Performance page says so.

use super::stock_back::{self, Event};
use crate::gpu_test::control::Watch;
use crate::gpu_tune::{self, TuneRecord, TuneStore};
use crate::state::AppState;
use candela_gpu::{Values, Vendor};
use candela_gpu::guard::{VoltCeiling, VoltWatch};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How often the watched cards are read.
pub const EVERY: Duration = Duration::from_millis(500);
/// How often, with no card to watch, the watch looks whether there is one
/// (reads no driver).
pub const IDLE_EVERY: Duration = Duration::from_secs(2);
/// A voltage above the ceiling this long puts stock back.
pub const OVER_FOR: Duration = Duration::from_secs(2);

/// The search records are read again after this long while cards are
/// watched (a new result, a lowered proposal kept).
const RECORDS_FOR: Duration = Duration::from_secs(10);

/// The watch's memory between looks.
#[derive(Default)]
pub struct Watching {
    /// Since when each card reads above its ceiling.
    over_since: BTreeMap<String, Instant>,
    /// Cards stock went back on, while their values are still counted as on
    /// (the stock-back runs on a thread of its own).
    fired: BTreeSet<String>,
    /// The searches' records, as read last.
    records: Option<(Instant, Vec<TuneRecord>)>,
    /// A card was watched at the last look.
    pub watching: bool,
}

/// The AMD cards among `applied` (the tuned values on each card) that a
/// search's result covers, with the ceiling that search measured.
pub fn watched(records: &[TuneRecord], applied: &BTreeMap<String, Values>) -> Vec<(String, VoltCeiling)> {
    applied
        .iter()
        .filter_map(|(id, values)| {
            let rec = gpu_tune::covering(records, id, values)?;
            (rec.stock.vendor == Vendor::Amd).then_some(())?;
            Some((id.clone(), rec.ceiling.clone()?))
        })
        .collect()
}

/// One look at `now`: reads the watched cards (only when there are any) and
/// puts stock back on one whose voltage stayed above its ceiling for more than
/// [`OVER_FOR`]. The cards stock went back on.
pub fn look(st: &Arc<AppState>, w: &mut Watching, now: Instant) -> Vec<String> {
    let applied = stock_back::applied_now(st);
    if applied.is_empty() {
        *w = Watching::default();
        return Vec::new();
    }
    if w.records.as_ref().is_none_or(|(at, _)| now.saturating_duration_since(*at) > RECORDS_FOR) {
        w.records = Some((now, TuneStore::of(st).all(&st.gpu_tune)));
    }
    let cards = watched(w.records.as_ref().map(|r| r.1.as_slice()).unwrap_or_default(), &applied);
    w.watching = !cards.is_empty();
    w.over_since.retain(|id, _| cards.iter().any(|c| &c.0 == id));
    w.fired.retain(|id| cards.iter().any(|c| &c.0 == id));
    let cards: Vec<_> = cards.into_iter().filter(|c| !w.fired.contains(&c.0)).collect();
    if cards.is_empty() {
        return Vec::new();
    }
    let listing = st.gpu.list(super::context(st));
    let mut out = Vec::new();
    for (id, ceiling) in cards {
        let over = listing
            .gpus
            .iter()
            .find(|g| g.id == id)
            .and_then(|g| Some((g.live.core_clock_mhz, g.live.core_voltage_mv?)))
            .and_then(|(clock, mv)| ceiling.above_ceiling(clock, mv));
        let Some(over) = over else {
            w.over_since.remove(&id);
            continue;
        };
        let since = *w.over_since.entry(id.clone()).or_insert(now);
        if now.duration_since(since) <= OVER_FOR {
            continue;
        }
        tracing::warn!("GPU {id}: {} for more than {} s: putting stock back", over.text, OVER_FOR.as_secs());
        w.over_since.remove(&id);
        w.fired.insert(id.clone());
        stock_back::seen(st, Some(&id), Event::VoltageAbove(over.text));
        out.push(id);
    }
    out
}

/// The watch's thread, for as long as the service runs.
pub fn spawn(st: &Arc<AppState>) {
    let weak = Arc::downgrade(st);
    let spawned = std::thread::Builder::new().name("gpu-volt-watch".into()).spawn(move || {
        let mut w = Watching::default();
        loop {
            let Some(st) = weak.upgrade() else { return };
            if st.shutdown.load(std::sync::atomic::Ordering::SeqCst) {
                return;
            }
            look(&st, &mut w, Instant::now());
            drop(st);
            std::thread::sleep(if w.watching { EVERY } else { IDLE_EVERY });
        }
    });
    if let Err(e) = spawned {
        tracing::error!("GPU: the voltage watch couldn't start: {e}");
    }
}

/// The watch of a stability test's readings on `card` while values the
/// tuning found are on it: the same rules as during the search (above the
/// ceiling at once; for "Efficient" and "Balanced" also above the stock
/// curve), and stock goes back through the stock-back flow. `None` when no
/// such values are on the card.
pub fn for_test(st: &Arc<AppState>, card: &str) -> Option<Watch> {
    let applied = stock_back::applied_now(st);
    let values = applied.get(card)?;
    let records = TuneStore::of(st).all(&st.gpu_tune);
    let rec = gpu_tune::covering(&records, card, values)?;
    let mut watch = VoltWatch::new(rec.ceiling.clone()?, rec.goal);
    let weak = Arc::downgrade(st);
    let id = card.to_string();
    let mut fired = false;
    Some(Box::new(move |_kind, r| {
        if fired {
            return None;
        }
        let over = watch.reading(r.clock_mhz, r.voltage_mv)?;
        fired = true;
        tracing::warn!("GPU {id}: {} during a stability test: putting stock back", over.text);
        if let Some(st) = weak.upgrade() {
            stock_back::seen(&st, Some(&id), Event::VoltageAbove(over.text.clone()));
        }
        Some(format!("the voltage went above what this card uses at stock ({}): stock clocks are back", over.text))
    }))
}

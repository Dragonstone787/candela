//! The automatic tuning's writes: the one place they go through, with the
//! [`crate::guard`] rules checked before every write, whatever the search
//! computed.
//!
//! - A card is **held** while a search runs on it ([`Service::hold`]): the
//!   page's changes, resets, presets and "Apply at start" leave it alone until
//!   the hold ends, so nothing but the search's guarded writes changes it.
//! - [`Service::guarded_set`] reads the card fresh, checks the reading makes
//!   sense and that it still has what the search last wrote (another program may
//!   have changed it), checks the values and the order of the writes, writes,
//!   reads back and compares. Any problem stops it and puts stock back.
//! - [`Service::guarded_restore`] puts the stock values back, voltage first and
//!   the NVIDIA clock limit last, and reads them back. The limit goes only once
//!   the core offset reads back at stock (with the offset still raised it is
//!   what keeps the card from an overclock), and goes as no limit: a reset of
//!   the locked clocks, never the stock number, which with an offset on is a
//!   limit below the card's top (the driver moves the span with the offset:
//!   [`crate::guard::span_shift`]). When the voltage can't be written back
//!   (AMD), no clock is raised after it: the lowered clock or limit stays, the
//!   safer state for a voltage that is still low, and the answer says so.
//! - A hold keeps the demo and experimental settings it was taken under: the
//!   held card is read and written through those drivers whatever the page
//!   switches to meanwhile, so a switch of demo mode (or of experimental
//!   drivers, which opens and closes ADLX) during a search can't leave the
//!   search's values on a card whose drivers were closed, and stock still goes
//!   back on it.
//! - A clock limit the driver can't report (NVIDIA's) is written again first
//!   on every guarded change that keeps it: after a driver reset or a wake the
//!   limit may be gone while the offset stays, and the reading can't show it,
//!   so no raised offset is ever written relying on a limit set earlier.

use super::{Error, Inner, Service, find};
use crate::guard::{self, Guard, State};
use crate::model::{Context, GpuReading, Setting};
use crate::tuning::{self, Refusal};
use std::sync::Arc;

/// A card held by the automatic tuning; let go when dropped.
pub struct Hold {
    svc: Arc<Service>,
    id: String,
    /// Demo mode as the hold was taken: the card's drivers.
    demo: bool,
    /// Experimental drivers as the hold was taken (ADLX's drivers are open
    /// only with them on).
    experimental: bool,
}

impl Hold {
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Demo mode as the hold was taken.
    pub fn demo(&self) -> bool {
        self.demo
    }

    /// Experimental drivers as the hold was taken.
    pub fn experimental(&self) -> bool {
        self.experimental
    }

    /// `ctx` with the hold's demo and experimental settings: the held card's
    /// drivers, and what it was allowed when held (so stock can go back on it).
    fn ctx(&self, ctx: Context) -> Context {
        Context {
            demo: self.demo,
            experimental: self.experimental,
            ..ctx
        }
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        let mut inner = self.svc.lock();
        inner.held.remove(&self.id);
        // The other setting's drivers were kept for held cards only.
        if inner.held.is_empty() {
            inner.kept = None;
        }
    }
}

impl std::fmt::Debug for Hold {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Hold({})", self.id)
    }
}

/// Why a guarded change stopped, and whether stock is back.
#[derive(Clone, Debug, PartialEq)]
pub struct GuardStop {
    pub why: String,
    /// `Ok`: the card has its stock values again (or never left them); `Err`:
    /// why they couldn't be put back.
    pub restored: Result<(), String>,
}

/// The change refused for a card the tuning holds.
pub(super) fn not_held(inner: &Inner, id: &str) -> Result<(), Error> {
    if inner.held.contains_key(id) {
        return Err(Error::Refused(Refusal::Unavailable(
            "The automatic tuning runs on this card: stop it first".into(),
        )));
    }
    Ok(())
}

/// A value the tuning writes, for the log: "+30 MHz", "1980 MHz", "no limit".
fn show(guard: &Guard, s: crate::model::Setting, v: f64) -> String {
    if guard.no_limit(s, v) {
        return "no limit".into();
    }
    let unit = if s == crate::model::Setting::Voltage { "mV" } else { "MHz" };
    let sign = if matches!(s, crate::model::Setting::CoreOffset | crate::model::Setting::MemOffset) && v > 0.0 {
        "+"
    } else {
        ""
    };
    format!("{sign}{v} {unit}")
}

impl Service {
    /// Holds GPU `id` for the automatic tuning. Refused when the card isn't
    /// there or is held already.
    pub fn hold(self: &Arc<Self>, id: &str, ctx: Context) -> Result<Hold, Error> {
        let mut inner = self.lock();
        find(self.read_now(&mut inner, self.key(ctx)), id)?;
        if inner.held.contains_key(id) {
            return Err(Error::Refused(Refusal::Unavailable(
                "The automatic tuning runs on this card already".into(),
            )));
        }
        inner.held.insert(id.to_string(), ctx.demo);
        Ok(Hold {
            svc: Arc::clone(self),
            id: id.to_string(),
            demo: ctx.demo,
            experimental: ctx.experimental,
        })
    }

    /// Whether the automatic tuning holds GPU `id` now.
    pub fn is_held(&self, id: &str) -> bool {
        self.lock().held.contains_key(id)
    }

    /// The held card, read now (through the drivers of the hold's demo
    /// setting, whatever `ctx` says).
    pub fn held_reading(self: &Arc<Self>, hold: &Hold, ctx: Context) -> Option<GpuReading> {
        let ctx = hold.ctx(ctx);
        let mut inner = self.lock();
        find(self.read_now(&mut inner, self.key(ctx)), &hold.id)
            .ok()
            .map(|(_, g)| g)
    }

    /// Puts `target` on the held card, which should have `expected` (what the
    /// search last wrote): every rule of [`crate::guard`] is checked first, and
    /// the card is read back after. On any problem, stock goes back and the
    /// answer says why.
    pub fn guarded_set(
        self: &Arc<Self>,
        hold: &Hold,
        ctx: Context,
        guard: &Guard,
        expected: &State,
        target: &State,
    ) -> Result<GpuReading, GuardStop> {
        let ctx = hold.ctx(ctx);
        let mut inner = self.lock();
        if guard.stock.card != hold.id {
            // Nothing is written, and no other card is put back.
            return Err(GuardStop {
                why: format!("the guard is for {}, the hold for {}", guard.stock.card, hold.id),
                restored: Err("not tried: the guard isn't for the held card".into()),
            });
        }
        let stop = |inner: &mut Inner, why: String| GuardStop {
            restored: self.restore_locked(inner, ctx, guard).map(|_| ()),
            why,
        };
        let (owner, gpu) = match find(self.read_now(&mut inner, self.key(ctx)), &hold.id) {
            Ok(x) => x,
            Err(e) => return Err(stop(&mut inner, e.to_string())),
        };
        // Nonsense readings: the step's value isn't written.
        if let Err(e) = guard::sane(&gpu, Some(&guard.stock)) {
            return Err(stop(&mut inner, format!("the card's readings make no sense: {e}")));
        }
        if let Err(e) = guard.read_back(expected, &gpu) {
            return Err(stop(
                &mut inner,
                format!("the card's values changed behind the tuning's back ({e}): another program may tune it"),
            ));
        }
        for k in target.keys() {
            if let Err(u) = tuning::availability(&gpu, *k, ctx, &inner.blocked) {
                return Err(stop(&mut inner, u.reason().to_string()));
            }
        }
        let believed = guard.state_of(&gpu);
        let writes = match guard.order(&believed, target) {
            Ok(w) => limit_first(guard, &believed, w),
            Err(e) => return Err(stop(&mut inner, format!("refused: {e}"))),
        };
        {
            let open = self.backends(&mut inner, self.key(ctx));
            let backend = open.backends[owner].as_mut();
            for (k, v) in &writes {
                // No clock limit goes as the top of the span read just now.
                if let Err(e) = backend.write(&gpu.id, *k, guard.driver_value(&gpu, *k, *v)) {
                    tracing::warn!(
                        "GPU {}: tuning: setting the {} to {} failed: {e}",
                        gpu.name,
                        k.label(),
                        show(guard, *k, *v)
                    );
                    return Err(stop(
                        &mut inner,
                        format!("the driver didn't take the {} ({e})", k.label()),
                    ));
                }
                tracing::info!(
                    "GPU {}: tuning ({}): {} set to {}",
                    gpu.name,
                    guard.goal.name(),
                    k.label(),
                    show(guard, *k, *v)
                );
            }
        }
        inner.cache = None;
        let after = match find(self.read_now(&mut inner, self.key(ctx)), &hold.id) {
            Ok((_, g)) => g,
            Err(e) => return Err(stop(&mut inner, e.to_string())),
        };
        if let Err(e) = guard::sane(&after, Some(&guard.stock)) {
            return Err(stop(&mut inner, format!("the card's readings make no sense: {e}")));
        }
        if let Err(e) = guard.read_back(target, &after) {
            tracing::warn!("GPU {}: tuning: read back: {e}", gpu.name);
            return Err(stop(&mut inner, format!("read back: {e}")));
        }
        Ok(after)
    }

    /// Puts the stock values back on the held card and reads them back.
    pub fn guarded_restore(
        self: &Arc<Self>,
        hold: &Hold,
        ctx: Context,
        guard: &Guard,
    ) -> Result<GpuReading, String> {
        if guard.stock.card != hold.id {
            return Err(format!("the guard is for {}, the hold for {}: nothing was written", guard.stock.card, hold.id));
        }
        let ctx = hold.ctx(ctx);
        let mut inner = self.lock();
        self.restore_locked(&mut inner, ctx, guard)
    }

    fn restore_locked(&self, inner: &mut Inner, ctx: Context, guard: &Guard) -> Result<GpuReading, String> {
        // The stock this restore puts back (the crash journal's after a
        // restart) is also what the AMD overdrive backend counts as stock.
        for b in &mut self.backends(inner, self.key(ctx)).backends {
            b.known_stock(&guard.stock);
        }
        let (owner, mut gpu) = find(self.read_now(inner, self.key(ctx)), &guard.stock.card).map_err(|e| e.to_string())?;
        let from = guard.state_of(&gpu);
        let writes = guard.restore(&from);
        let offset_stock: State = guard
            .stock
            .limits
            .get(&Setting::CoreOffset)
            .map(|l| (Setting::CoreOffset, l.stock))
            .into_iter()
            .collect();
        let mut failed: Vec<(Setting, String)> = Vec::new();
        let mut offset_written = false;
        for (k, v) in &writes {
            // The voltage didn't go back up: a clock lowered with it stays
            // lowered (a low voltage at the full clock is the less stable
            // state). Clocks that go down toward stock still go.
            let raises_clock = matches!(k, Setting::CoreOffset | Setting::CoreClockMax)
                && !guard.no_limit(*k, *v)
                && from.get(k).is_some_and(|f| *v > *f + 1e-6);
            if raises_clock && failed.iter().any(|(s, _)| *s == Setting::Voltage) {
                tracing::error!(
                    "GPU {}: tuning: the {} stays lowered: the core voltage couldn't go back to stock",
                    gpu.name,
                    k.label()
                );
                failed.push((*k, format!("{} left lowered (the core voltage didn't go back)", k.label())));
                continue;
            }
            if guard.no_limit(*k, *v) {
                // NVIDIA's limit goes last, once the core offset is back at
                // stock as read (description 7.1 step 5): while the offset is
                // still raised, the limit is what keeps it from overclocking
                // the card, so it stays.
                let offset_failed = failed.iter().any(|(s, _)| *s == Setting::CoreOffset);
                if offset_written && !offset_failed {
                    inner.cache = None;
                    match find(self.read_now(inner, self.key(ctx)), &guard.stock.card) {
                        Ok((_, g)) => gpu = g,
                        Err(e) => {
                            failed.push((*k, format!("{}: {e}", k.label())));
                            continue;
                        }
                    }
                }
                let back = if offset_failed {
                    Err("the core clock offset didn't go back".to_string())
                } else {
                    guard.read_back(&offset_stock, &gpu).map_err(|e| e.to_string())
                };
                if let Err(e) = back {
                    tracing::error!(
                        "GPU {}: tuning: the {} stays on the card ({e}): without it the offset would overclock the card",
                        gpu.name,
                        k.label()
                    );
                    failed.push((*k, format!("{} left in place ({e})", k.label())));
                    continue;
                }
            }
            // No clock limit goes as the top of the span read last (a reset of
            // the locked clocks), not as the stock number, which with an
            // offset on is a limit below the card's top.
            let backend = self.backends(inner, self.key(ctx)).backends[owner].as_mut();
            match backend.write(&gpu.id, *k, guard.driver_value(&gpu, *k, *v)) {
                Ok(()) => {
                    offset_written |= *k == Setting::CoreOffset;
                    tracing::info!(
                        "GPU {}: tuning: {} back to stock ({})",
                        gpu.name,
                        k.label(),
                        show(guard, *k, *v)
                    );
                }
                Err(e) => {
                    tracing::error!(
                        "GPU {}: tuning: the {} couldn't go back to stock: {e}",
                        gpu.name,
                        k.label()
                    );
                    failed.push((*k, format!("{}: {e}", k.label())));
                }
            }
        }
        inner.cache = None;
        if !failed.is_empty() {
            return Err(failed.into_iter().map(|(_, e)| e).collect::<Vec<_>>().join("; "));
        }
        let after = find(self.read_now(inner, self.key(ctx)), &guard.stock.card)
            .map_err(|e| e.to_string())?
            .1;
        guard
            .read_back(&guard.stock.state(), &after)
            .map_err(|e| e.to_string())?;
        Ok(after)
    }
}

/// `writes` with a clock limit the driver can't report and the change keeps
/// moved to the front: the reading shows the limit Candela set, but after a
/// driver reset or a wake the card may have none while its offset stays (an
/// overclock). Written again first, it is on the card before any offset is.
/// The order stays allowed: the value is the one believed on the card already.
fn limit_first(guard: &Guard, believed: &State, mut writes: Vec<(Setting, f64)>) -> Vec<(Setting, f64)> {
    let kept = writes.iter().position(|(k, v)| {
        guard.stock.limits.get(k).is_some_and(|l| l.unreported)
            && !guard.no_limit(*k, *v)
            && believed.get(k).is_some_and(|b| (b - v).abs() < 1e-9)
    });
    if let Some(i) = kept {
        let w = writes.remove(i);
        writes.insert(0, w);
    }
    writes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::{Opened, WriteError};
    use crate::fake::{FakeBackend, FakeGpu, WriteLog};
    use crate::guard::{Goal, Stock};
    use crate::model::{Setting, Values};
    use crate::service::Opener;
    use std::sync::Mutex;
    use std::time::Duration;

    fn ctx() -> Context {
        Context {
            elevated: Some(true),
            experimental: true,
            demo: false,
        }
    }

    fn service(gpu: FakeGpu) -> (Arc<Service>, WriteLog) {
        let backend = FakeBackend::new(vec![gpu]);
        let log = backend.log();
        let slot = Mutex::new(Some(backend));
        let opener: Opener = Box::new(move |_| Opened {
            backends: vec![Box::new(slot.lock().unwrap().take().unwrap_or_else(|| FakeBackend::new(Vec::new())))],
            notes: Vec::new(),
        });
        (Service::with_timings(opener, Duration::from_secs(60), Duration::from_millis(500)), log)
    }

    fn rtx() -> FakeGpu {
        FakeGpu::nvidia("nvml:GPU-1", "NVIDIA GeForce RTX 3090")
    }

    /// The RTX 3090 of Candela's hardware test: its clock limit span moves
    /// with the core offset.
    fn rtx3090() -> FakeGpu {
        FakeGpu::nvidia_3090("nvml:GPU-1", "NVIDIA GeForce RTX 3090")
    }

    /// The clock limit as the service reads it: (min, max, default, current).
    fn limit(svc: &Arc<Service>) -> (f64, f64, Option<f64>, f64) {
        let g = svc.list(ctx()).gpus.remove(0);
        let r = g.control(Setting::CoreClockMax).and_then(crate::model::Control::range).unwrap();
        (r.min, r.max, r.default, r.current)
    }

    fn id_w(s: Setting, v: f64) -> (String, Setting, f64) {
        ("nvml:GPU-1".to_string(), s, v)
    }

    #[test]
    fn the_real_cards_first_step_holds_and_stock_goes_back_without_a_limit() {
        let (svc, log, hold, guard) = setup(rtx3090(), Goal::Efficient);
        let stock = guard.stock.state();
        assert_eq!(limit(&svc), (240.0, 2130.0, Some(2130.0), crate::NO_LIMIT));
        // The first step of the search on the card: 1980 MHz, then +30.
        let first = st(&[(Setting::CoreClockMax, 1980.0), (Setting::CoreOffset, 30.0)]);
        let after = svc.guarded_set(&hold, ctx(), &guard, &stock, &first).unwrap();
        assert_eq!(log.writes(), [id_w(Setting::CoreClockMax, 1980.0), id_w(Setting::CoreOffset, 30.0)]);
        // The driver moved the span by the offset: the reading makes sense and
        // holds what was written.
        assert_eq!(limit(&svc), (270.0, 2160.0, Some(2160.0), 1980.0));
        assert_eq!(guard::sane(&after, Some(&guard.stock)), Ok(()));
        let now = guard.state_of(&after);
        assert_eq!(now, guard.stock.complete(&first));
        // The next step from there.
        let next = st(&[(Setting::CoreClockMax, 1980.0), (Setting::CoreOffset, 45.0)]);
        let after = svc.guarded_set(&hold, ctx(), &guard, &now, &next).unwrap();
        assert_eq!(guard.state_of(&after), guard.stock.complete(&next));
        assert_eq!(limit(&svc), (285.0, 2175.0, Some(2175.0), 1980.0));
        // Stock back: the offset to 0 first, read back, then no limit, written
        // as the explicit no limit (a reset of the locked clocks).
        let back = svc.guarded_restore(&hold, ctx(), &guard).unwrap();
        assert_eq!(log.writes()[4..], [id_w(Setting::CoreOffset, 0.0), id_w(Setting::CoreClockMax, crate::NO_LIMIT)]);
        assert_eq!(guard.state_of(&back), stock);
        assert_eq!(limit(&svc), (240.0, 2130.0, Some(2130.0), crate::NO_LIMIT));
        // No limit is left on the card: with an offset on again, its top is free.
        drop(hold);
        svc.change("nvml:GPU-1", &Values { core_offset_mhz: Some(60.0), ..Values::default() }, ctx()).unwrap();
        assert_eq!(limit(&svc), (300.0, 2190.0, Some(2190.0), crate::NO_LIMIT));
    }

    /// As on Windows, where the top stays under an offset (the owner's RTX
    /// 5090): the first step that stopped its search holds, and stock goes back.
    #[test]
    fn a_step_holds_on_a_card_whose_top_stays() {
        let (svc, log, hold, guard) = setup(FakeGpu::nvidia("nvml:GPU-1", "NVIDIA GeForce RTX 5090"), Goal::Efficient);
        let stock = guard.stock.state();
        let first = st(&[(Setting::CoreClockMax, 2700.0), (Setting::CoreOffset, 30.0)]);
        let after = svc.guarded_set(&hold, ctx(), &guard, &stock, &first).unwrap();
        assert_eq!(limit(&svc), (630.0, 3090.0, Some(3090.0), 2700.0));
        assert_eq!(guard.state_of(&after), guard.stock.complete(&first));
        let back = svc.guarded_restore(&hold, ctx(), &guard).unwrap();
        assert_eq!(log.writes()[2..], [id_w(Setting::CoreOffset, 0.0), id_w(Setting::CoreClockMax, crate::NO_LIMIT)]);
        assert_eq!(guard.state_of(&back), stock);
        assert_eq!(limit(&svc), (600.0, 3090.0, Some(3090.0), crate::NO_LIMIT));
    }

    #[test]
    fn the_limit_stays_while_the_offset_doesnt_go_back() {
        let (svc, log, hold, guard) = setup(rtx3090(), Goal::Efficient);
        let tuned = st(&[(Setting::CoreClockMax, 1980.0), (Setting::CoreOffset, 30.0)]);
        svc.guarded_set(&hold, ctx(), &guard, &guard.stock.state(), &tuned).unwrap();
        log.refuse_value(Some((Setting::CoreOffset, 0.0)));
        let e = svc.guarded_restore(&hold, ctx(), &guard).unwrap_err();
        assert!(e.contains("core clock limit left in place"), "{e}");
        // No reset of the locked clocks went out: +30 stays under its limit.
        assert_eq!(log.writes().len(), 2, "{:?}", log.writes());
        assert_eq!(limit(&svc), (270.0, 2160.0, Some(2160.0), 1980.0));
        // Once the driver takes it, stock goes back whole.
        log.refuse_value(None);
        svc.guarded_restore(&hold, ctx(), &guard).unwrap();
        assert_eq!(log.writes()[2..], [id_w(Setting::CoreOffset, 0.0), id_w(Setting::CoreClockMax, crate::NO_LIMIT)]);
        assert_eq!(limit(&svc), (240.0, 2130.0, Some(2130.0), crate::NO_LIMIT));
    }

    /// AMD "Balanced": a lowered voltage with a lowered clock. While the
    /// voltage can't be written back, the clock stays lowered.
    #[test]
    fn a_lowered_clock_stays_while_the_voltage_doesnt_go_back() {
        let amd = FakeGpu::amd("nvml:GPU-1", "AMD Radeon RX 7900 XTX");
        let (svc, log, hold, guard) = setup(amd, Goal::Balanced);
        let tuned = Values { core_offset_mhz: Some(-100.0), voltage_mv: Some(1050.0), ..Values::default() };
        drop(hold);
        assert!(svc.change("nvml:GPU-1", &tuned, ctx()).unwrap().ok());
        let hold = svc.hold("nvml:GPU-1", ctx()).unwrap();
        let n = log.writes().len();
        log.refuse_value(Some((Setting::Voltage, 1150.0)));
        let e = svc.guarded_restore(&hold, ctx(), &guard).unwrap_err();
        assert!(e.contains("core clock offset left lowered"), "{e}");
        assert_eq!(log.writes().len(), n, "{:?}", log.writes());
        assert_eq!(svc.held_reading(&hold, ctx()).unwrap().core_offset.range().unwrap().current, -100.0);
        // Once the driver takes the voltage, stock goes back whole, voltage first.
        log.refuse_value(None);
        svc.guarded_restore(&hold, ctx(), &guard).unwrap();
        assert_eq!(log.writes()[n..], [id_w(Setting::Voltage, 1150.0), id_w(Setting::CoreOffset, 0.0)]);
    }

    #[test]
    fn faster_with_an_offset_and_no_limit_reads_back() {
        let (svc, log, hold, guard) = setup(rtx3090(), Goal::Faster);
        let stock = guard.stock.state();
        let up = st(&[(Setting::CoreOffset, 60.0)]);
        let after = svc.guarded_set(&hold, ctx(), &guard, &stock, &up).unwrap();
        // No limit goes as the explicit no limit (a reset), whatever the
        // offset; the guard reads it as stock's no limit.
        assert_eq!(log.writes(), [id_w(Setting::CoreOffset, 60.0), id_w(Setting::CoreClockMax, crate::NO_LIMIT)]);
        assert_eq!(limit(&svc), (300.0, 2190.0, Some(2190.0), crate::NO_LIMIT));
        let now = guard.state_of(&after);
        assert_eq!(now, guard.stock.complete(&up));
        // The next step from there: no limit again.
        let after = svc.guarded_set(&hold, ctx(), &guard, &now, &st(&[(Setting::CoreOffset, 75.0)])).unwrap();
        assert_eq!(log.writes()[2..], [id_w(Setting::CoreOffset, 75.0), id_w(Setting::CoreClockMax, crate::NO_LIMIT)]);
        assert_eq!(limit(&svc), (315.0, 2205.0, Some(2205.0), crate::NO_LIMIT));
        assert_eq!(guard.state_of(&after)[&Setting::CoreClockMax], 2130.0);
        svc.guarded_restore(&hold, ctx(), &guard).unwrap();
        assert_eq!(limit(&svc), (240.0, 2130.0, Some(2130.0), crate::NO_LIMIT));
    }

    #[test]
    fn a_span_the_driver_moved_without_an_offset_still_stops() {
        // The guard's stock from the card as it was; the driver now states a
        // maximum 15 MHz higher at the same offset.
        let mut moved = rtx3090();
        if let Some(v) = moved.value_mut(Setting::CoreClockMax) {
            v.max += 15.0;
            v.default += 15.0;
        }
        let (svc, log) = service(moved);
        let hold = svc.hold("nvml:GPU-1", ctx()).unwrap();
        let guard = Guard::new(Goal::Efficient, Stock::of(&rtx3090().reading()).unwrap());
        let first = st(&[(Setting::CoreClockMax, 1980.0), (Setting::CoreOffset, 30.0)]);
        let stop = svc.guarded_set(&hold, ctx(), &guard, &guard.stock.state(), &first).unwrap_err();
        assert!(stop.why.contains("changed the range of the core clock limit"), "{}", stop.why);
        // Nothing tuned was written: only the restore's no limit.
        assert!(log.writes().iter().all(|w| w.1 == Setting::CoreClockMax && w.2 >= 2130.0), "{:?}", log.writes());
    }

    #[test]
    fn reset_and_undo_by_hand_write_no_limit_whatever_the_offset() {
        let (svc, log) = service(rtx3090());
        let id = "nvml:GPU-1";
        let change = |v: Values| svc.change(id, &v, ctx()).unwrap();
        // The sequence of the hardware test, through the Performance page.
        change(Values { core_offset_mhz: Some(15.0), ..Values::default() });
        assert_eq!(limit(&svc), (255.0, 2145.0, Some(2145.0), crate::NO_LIMIT));
        change(Values { core_clock_max_mhz: Some(2000.0), ..Values::default() });
        assert_eq!(limit(&svc), (255.0, 2145.0, Some(2145.0), 2000.0));
        let n = log.writes().len();
        svc.reset(id, false, ctx()).unwrap();
        // The offset to 0, then no limit (a reset), explicitly.
        assert_eq!(log.writes()[n..], [id_w(Setting::CoreOffset, 0.0), id_w(Setting::CoreClockMax, crate::NO_LIMIT)]);
        assert_eq!(limit(&svc), (240.0, 2130.0, Some(2130.0), crate::NO_LIMIT));
        change(Values { core_offset_mhz: Some(15.0), ..Values::default() });
        assert_eq!(limit(&svc).3, crate::NO_LIMIT, "no limit left");
        // A write-back of no limit with +60 while +30 and a limit are on: the
        // offset first, then no limit.
        change(Values { core_offset_mhz: Some(60.0), ..Values::default() });
        change(Values { core_clock_max_mhz: Some(1980.0), core_offset_mhz: Some(30.0), ..Values::default() });
        assert_eq!(limit(&svc), (270.0, 2160.0, Some(2160.0), 1980.0));
        let n = log.writes().len();
        let done = change(Values { core_clock_max_mhz: Some(crate::NO_LIMIT), core_offset_mhz: Some(60.0), ..Values::default() });
        assert!(done.ok(), "{done:?}");
        assert_eq!(log.writes()[n..], [id_w(Setting::CoreOffset, 60.0), id_w(Setting::CoreClockMax, crate::NO_LIMIT)]);
        assert_eq!(limit(&svc), (300.0, 2190.0, Some(2190.0), crate::NO_LIMIT));
        // A number is a limit at that clock, the stock top under an offset
        // included (an undervolt by hand: the top capped where it was at stock).
        change(Values { core_clock_max_mhz: Some(2130.0), ..Values::default() });
        assert_eq!(limit(&svc).3, 2130.0);
    }

    fn st(v: &[(Setting, f64)]) -> State {
        v.iter().copied().collect()
    }

    fn setup(gpu: FakeGpu, goal: Goal) -> (Arc<Service>, WriteLog, Hold, Guard) {
        let (svc, log) = service(gpu);
        let hold = svc.hold("nvml:GPU-1", ctx()).unwrap();
        let reading = svc.held_reading(&hold, ctx()).unwrap();
        let guard = Guard::new(goal, Stock::of(&reading).unwrap());
        (svc, log, hold, guard)
    }

    #[test]
    fn a_held_card_takes_only_guarded_writes() {
        let (svc, log, hold, guard) = setup(rtx(), Goal::Efficient);
        let v = Values { power_limit_w: Some(500.0), ..Values::default() };
        assert!(matches!(svc.change("nvml:GPU-1", &v, ctx()), Err(Error::Refused(Refusal::Unavailable(m))) if m.contains("automatic tuning")));
        assert!(svc.reset("nvml:GPU-1", false, ctx()).is_err());
        assert!(svc.hold("nvml:GPU-1", ctx()).is_err(), "one hold at a time");
        assert!(svc.is_held("nvml:GPU-1"));
        let stock = guard.stock.state();
        let tuned = st(&[(Setting::CoreClockMax, 1995.0), (Setting::CoreOffset, 15.0)]);
        let after = svc.guarded_set(&hold, ctx(), &guard, &stock, &tuned).unwrap();
        assert_eq!(after.core_offset.range().unwrap().current, 15.0);
        // The limit before the offset.
        assert_eq!(
            log.writes(),
            [
                ("nvml:GPU-1".to_string(), Setting::CoreClockMax, 1995.0),
                ("nvml:GPU-1".to_string(), Setting::CoreOffset, 15.0)
            ]
        );
        svc.guarded_restore(&hold, ctx(), &guard).unwrap();
        // No limit, explicitly, once the offset is back.
        assert_eq!(log.writes()[2..], [
            ("nvml:GPU-1".to_string(), Setting::CoreOffset, 0.0),
            ("nvml:GPU-1".to_string(), Setting::CoreClockMax, crate::NO_LIMIT)
        ]);
        drop(hold);
        assert!(!svc.is_held("nvml:GPU-1"));
        assert!(svc.change("nvml:GPU-1", &v, ctx()).is_ok());
    }

    #[test]
    fn a_refused_value_is_never_written() {
        let (svc, log, hold, guard) = setup(rtx(), Goal::Efficient);
        let stock = guard.stock.state();
        // A positive offset without a limit: an overclock, refused.
        let stop = svc.guarded_set(&hold, ctx(), &guard, &stock, &st(&[(Setting::CoreOffset, 15.0)])).unwrap_err();
        assert!(stop.why.contains("without a clock limit"), "{}", stop.why);
        assert_eq!(stop.restored, Ok(()));
        // The power limit, whatever asks.
        let stop = svc.guarded_set(&hold, ctx(), &guard, &stock, &st(&[(Setting::PowerLimit, 400.0)])).unwrap_err();
        assert!(stop.why.contains("never changes the power limit"), "{}", stop.why);
        // Nothing but the restore of the limit (which NVML can't read back) went out.
        assert!(log.writes().iter().all(|w| w.1 == Setting::CoreClockMax && crate::is_no_limit(w.2)), "{:?}", log.writes());
    }

    #[test]
    fn a_read_back_mismatch_puts_stock_back_and_stops() {
        // This card rounds offsets to 50 MHz bins: +15 reads back as 0.
        let mut gpu = rtx();
        gpu.core_bins = Some(50.0);
        let (svc, log, hold, guard) = setup(gpu, Goal::Faster);
        let stop = svc
            .guarded_set(&hold, ctx(), &guard, &guard.stock.state(), &st(&[(Setting::CoreOffset, 30.0)]))
            .unwrap_err();
        assert!(stop.why.starts_with("read back: the card reads 50 MHz"), "{}", stop.why);
        assert_eq!(stop.restored, Ok(()));
        let w = log.writes();
        assert_eq!(w[0], ("nvml:GPU-1".to_string(), Setting::CoreOffset, 30.0));
        assert!(w.contains(&("nvml:GPU-1".to_string(), Setting::CoreOffset, 0.0)), "{w:?}");
        assert_eq!(svc.held_reading(&hold, ctx()).unwrap().core_offset.range().unwrap().current, 0.0);
    }

    #[test]
    fn a_driver_refusal_or_another_programs_change_stops_too() {
        let (svc, log, hold, guard) = setup(rtx(), Goal::Faster);
        log.refuse_value(Some((Setting::MemOffset, 100.0)));
        let stop = svc
            .guarded_set(&hold, ctx(), &guard, &guard.stock.state(), &st(&[(Setting::MemOffset, 100.0)]))
            .unwrap_err();
        assert!(stop.why.contains("didn't take the memory clock offset"), "{}", stop.why);
        log.refuse_value(None);
        // The search thinks the card is at +15; it is at stock (another program reset it).
        let stop = svc
            .guarded_set(&hold, ctx(), &guard, &st(&[(Setting::CoreOffset, 15.0)]), &st(&[(Setting::CoreOffset, 30.0)]))
            .unwrap_err();
        assert!(stop.why.contains("changed behind the tuning's back"), "{}", stop.why);
        assert!(!log.writes().iter().any(|w| w.2 == 30.0), "{:?}", log.writes());
    }

    #[test]
    fn nonsense_readings_write_no_tuned_value() {
        let mut gpu = rtx();
        gpu.live.temp_c = Some(0.0);
        let (svc, log) = service(gpu);
        let hold = svc.hold("nvml:GPU-1", ctx()).unwrap();
        // The guard's stock from a good reading of the same card.
        let guard = Guard::new(Goal::Faster, Stock::of(&rtx().reading()).unwrap());
        let stop = svc
            .guarded_set(&hold, ctx(), &guard, &guard.stock.state(), &st(&[(Setting::CoreOffset, 15.0)]))
            .unwrap_err();
        assert!(stop.why.contains("make no sense"), "{}", stop.why);
        assert!(!log.writes().iter().any(|w| w.1 == Setting::CoreOffset), "{:?}", log.writes());
    }

    /// The driver reset or the PC woke during a search: the card lost its
    /// clock limit and kept its offset, and the reading still states the
    /// limit. The next step writes the limit before the offset, and stock goes
    /// back offset first.
    #[test]
    fn a_lost_lock_is_written_again_before_the_next_offset() {
        let (svc, log, hold, guard) = setup(rtx3090(), Goal::Efficient);
        let first = st(&[(Setting::CoreClockMax, 1980.0), (Setting::CoreOffset, 30.0)]);
        let now = guard.state_of(&svc.guarded_set(&hold, ctx(), &guard, &guard.stock.state(), &first).unwrap());
        log.lose_lock("nvml:GPU-1");
        // The reading can't tell: it still states 1980 MHz.
        let read = svc.held_reading(&hold, ctx()).unwrap();
        assert!(log.lock_lost("nvml:GPU-1"));
        assert_eq!(guard.state_of(&read), now);
        let n = log.writes().len();
        let next = st(&[(Setting::CoreClockMax, 1980.0), (Setting::CoreOffset, 45.0)]);
        let after = svc.guarded_set(&hold, ctx(), &guard, &now, &next).unwrap();
        assert_eq!(log.writes()[n..], [id_w(Setting::CoreClockMax, 1980.0), id_w(Setting::CoreOffset, 45.0)]);
        assert!(!log.lock_lost("nvml:GPU-1"));
        // Lost again: stock goes back offset first, then no limit.
        log.lose_lock("nvml:GPU-1");
        let n = log.writes().len();
        svc.guarded_restore(&hold, ctx(), &guard).unwrap();
        assert_eq!(log.writes()[n], id_w(Setting::CoreOffset, 0.0));
        assert_eq!(log.writes()[n + 1].1, Setting::CoreClockMax);
        assert_eq!(guard.state_of(&svc.held_reading(&hold, ctx()).unwrap()), guard.stock.state());
        drop(after);
    }

    /// Demo mode switched during a search: the held card's drivers stay open
    /// and stock goes back through them, whatever the context says now.
    #[test]
    fn a_demo_switch_keeps_the_held_cards_drivers() {
        let real = FakeBackend::new(vec![rtx3090()]);
        let log = real.log();
        let slot = Mutex::new(Some(real));
        let opener: Opener = Box::new(move |how| Opened {
            backends: vec![Box::new(if how.demo {
                FakeBackend::new(vec![FakeGpu::nvidia("demo:gpu0", "Demo")])
            } else {
                // A reopened driver would be another backend: stock lost from sight.
                slot.lock().unwrap().take().unwrap_or_else(|| FakeBackend::new(Vec::new()))
            })],
            notes: Vec::new(),
        });
        let svc = Service::with_timings(opener, Duration::from_secs(60), Duration::from_millis(500));
        let hold = svc.hold("nvml:GPU-1", ctx()).unwrap();
        let reading = svc.held_reading(&hold, ctx()).unwrap();
        let guard = Guard::new(Goal::Efficient, Stock::of(&reading).unwrap());
        let tuned = st(&[(Setting::CoreClockMax, 1980.0), (Setting::CoreOffset, 30.0)]);
        svc.guarded_set(&hold, ctx(), &guard, &guard.stock.state(), &tuned).unwrap();
        // The page switches demo mode on and lists the demo card.
        let demo = Context { demo: true, ..ctx() };
        assert_eq!(svc.list(demo).gpus[0].id, "demo:gpu0");
        // The search, reading the context fresh, puts stock back on its card.
        let back = svc.guarded_restore(&hold, demo, &guard).unwrap();
        assert_eq!(guard.state_of(&back), guard.stock.state());
        assert_eq!(log.writes()[2..], [id_w(Setting::CoreOffset, 0.0), id_w(Setting::CoreClockMax, crate::NO_LIMIT)]);
        // Both settings' drivers were opened once each: nothing was reopened.
        assert_eq!(svc.list(demo).gpus[0].id, "demo:gpu0");
        assert_eq!(svc.times_opened(), 2);
        drop(hold);
        assert!(svc.lock().kept.is_none(), "the other drivers go with the hold");
    }

    #[test]
    fn a_guard_for_another_card_writes_nothing() {
        let (svc, log, hold, _) = setup(rtx(), Goal::Efficient);
        let mut other = rtx().reading();
        other.id = "nvml:GPU-2".into();
        let guard = Guard::new(Goal::Efficient, Stock::of(&other).unwrap());
        assert!(svc.guarded_restore(&hold, ctx(), &guard).unwrap_err().contains("the guard is for nvml:GPU-2"));
        let stop = svc.guarded_set(&hold, ctx(), &guard, &guard.stock.state(), &st(&[(Setting::CoreOffset, 0.0)])).unwrap_err();
        assert!(stop.restored.is_err());
        assert!(log.writes().is_empty());
    }

    #[test]
    fn a_lost_card_stops_and_says_stock_isnt_back() {
        let mut gpu = rtx();
        gpu.refuse = Some((Setting::CoreClockMax, WriteError::NotFound("the GPU isn't there any more".into())));
        let (svc, _log, hold, guard) = setup(gpu, Goal::Efficient);
        let stop = svc
            .guarded_set(&hold, ctx(), &guard, &guard.stock.state(), &st(&[(Setting::CoreClockMax, 1995.0), (Setting::CoreOffset, 15.0)]))
            .unwrap_err();
        assert!(stop.why.contains("isn't there any more"), "{}", stop.why);
        assert!(matches!(&stop.restored, Err(e) if e.contains("isn't there any more")), "{:?}", stop.restored);
    }
}

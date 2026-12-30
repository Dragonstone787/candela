//! The GPU service the daemon keeps: drivers are opened on the first request and
//! closed again once nobody asked for a while (nothing runs while no page is
//! open), readings are cached briefly, and every change goes through the rules in
//! [`crate::tuning`].
//!
//! All methods block (driver calls); call them off async threads.

use crate::backend::{GpuBackend, Opened};
use crate::model::{Context, GpuReading, Values};
use crate::tuning::{self, Blocked, Refusal, WriteResult};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError, Weak};
use std::time::{Duration, Instant, SystemTime};

mod fan_control;
mod guarded;
pub use fan_control::FanError;
pub use guarded::{GuardStop, Hold};

/// Opens the backends for demo mode or not, with experimental backends or not.
pub type Opener = Box<dyn Fn(OpenFor) -> Opened + Send + Sync>;

/// What the backends are opened for: demo mode, and whether experimental
/// backends (AMD's ADLX) may be opened at all. Experimental drivers off, an
/// experimental backend isn't even loaded: its driver library is not called.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OpenFor {
    pub demo: bool,
    pub experimental: bool,
}

/// How long readings are reused (the page asks about once a second).
pub const CACHE_FOR: Duration = Duration::from_millis(900);
/// Drivers are closed after this long without a request.
pub const IDLE_AFTER: Duration = Duration::from_secs(120);

/// Why a change wasn't made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// No GPU with that id.
    NotFound(String),
    /// Refused before anything was written.
    Refused(Refusal),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::NotFound(m) => f.write_str(m),
            Error::Refused(r) => f.write_str(r.message()),
        }
    }
}

/// Every GPU, as read at most [`CACHE_FOR`] ago.
#[derive(Clone, Debug, Default)]
pub struct Listing {
    pub gpus: Vec<GpuReading>,
    /// Why a backend isn't there ("no NVIDIA driver").
    pub notes: Vec<String>,
    /// Settings a driver refused this session.
    pub blocked: Blocked,
    /// When the drivers were read for it: listings with the same moment hold
    /// the same reading.
    pub read_at: Option<SystemTime>,
}

/// What a change or reset did.
#[derive(Clone, Debug, PartialEq)]
pub struct Done {
    pub results: Vec<WriteResult>,
    /// Values left as they are, with the reason (a reset of a setting that can't
    /// be changed).
    pub skipped: Vec<String>,
    /// AMD's full reset, when asked for: `Err` holds what the driver said.
    pub factory: Option<Result<(), String>>,
    /// The GPU read again afterwards.
    pub after: Option<GpuReading>,
    /// The GPU as read just before, which the change was planned from: what to
    /// write back to undo it.
    pub before: Option<GpuReading>,
}

impl Done {
    pub fn ok(&self) -> bool {
        self.results.iter().all(|r| r.ok) && !matches!(self.factory, Some(Err(_)))
    }

    /// After a change that didn't take whole: what the card had before, for
    /// each value that was written and couldn't be put back
    /// ([`WriteResult::undone`]). Still to write back; empty when the card is
    /// as it was.
    pub fn not_put_back(&self) -> Values {
        let mut left = Values::default();
        let Some(before) = &self.before else {
            return left;
        };
        for r in self.results.iter().filter(|r| r.undone == Some(false)) {
            if let Some(range) = before.control(r.setting).and_then(crate::model::Control::range) {
                left.set(r.field, Some(range.current));
            }
        }
        left
    }
}

/// What "Apply at start" did, as lines for the log.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StartReport {
    pub lines: Vec<String>,
    /// Saved GPUs that weren't found (yet).
    pub missing: Vec<String>,
    /// A saved value is on a card now: written now, or already there.
    pub tuned: bool,
    /// The cards that have their saved values now (written now, or already
    /// there), by GPU id.
    pub on: Vec<String>,
    /// Cards whose saved values didn't take whole, by GPU id, with what is
    /// still to write back on each (values that were written and couldn't be
    /// put back; empty: the card is as it was).
    pub failed: BTreeMap<String, Values>,
}

struct OpenBackends {
    /// What they were opened for.
    key: OpenFor,
    backends: Vec<Box<dyn GpuBackend>>,
    notes: Vec<String>,
}

#[derive(Default)]
struct Inner {
    open: Option<OpenBackends>,
    /// Readings with the index of the backend each GPU belongs to.
    cache: Option<(Instant, Vec<(usize, GpuReading)>)>,
    /// When the cached readings were read, by the wall clock.
    cache_read_at: Option<SystemTime>,
    blocked: Blocked,
    last_used: Option<Instant>,
    /// The GPUs' fans as last read, with the index of the backend of each.
    fan_cards: Vec<(usize, crate::fans::GpuFans)>,
    /// GPUs whose driver refused a fan speed this session, with its answer.
    fans_blocked: BTreeMap<String, String>,
    /// What the drivers were last opened for.
    last: OpenFor,
    /// GPUs the automatic tuning holds: only its guarded writes change them
    /// (see [`guarded`]). With the demo setting each hold was taken under: its
    /// card is reached through those drivers until the hold ends.
    held: BTreeMap<String, bool>,
    /// The drivers of the other demo setting, kept open while the tuning holds
    /// a card: a switch of demo mode during a search must not close the
    /// drivers of the card it tuned before stock is back on it.
    kept: Option<OpenBackends>,
}

/// The service's state, locked. What a driver call noted for the boot
/// ([`crate::boot`]) is written to its file once the lock is let go, so nobody
/// waits for the disk meanwhile.
struct Locked<'a> {
    // Dropped first: the lock goes before the file is written.
    inner: MutexGuard<'a, Inner>,
    _later: crate::boot::Later,
}

impl std::ops::Deref for Locked<'_> {
    type Target = Inner;

    fn deref(&self) -> &Inner {
        &self.inner
    }
}

impl std::ops::DerefMut for Locked<'_> {
    fn deref_mut(&mut self) -> &mut Inner {
        &mut self.inner
    }
}

pub struct Service {
    opener: Opener,
    /// Whether the opener's backends depend on the experimental switch (the
    /// real ones do: ADLX opens only with it on): then a switch of it opens the
    /// drivers again, as a switch of demo mode does. Test openers don't.
    follows_experimental: bool,
    inner: Mutex<Inner>,
    /// Fans Candela gave a fixed speed and hasn't handed back: (GPU id, fan).
    /// A small lock of its own, taken after `inner` and only for a moment: fan
    /// control asks for it every second and never waits for a driver that way.
    held_fans: Mutex<BTreeSet<(String, u32)>>,
    idle_after: Duration,
    cache_for: Duration,
    /// A thread waits to close idle drivers.
    closer: AtomicBool,
    opened: AtomicUsize,
}

impl Service {
    pub fn new(opener: Opener) -> Arc<Self> {
        Self::with_timings(opener, IDLE_AFTER, CACHE_FOR)
    }

    pub fn with_timings(opener: Opener, idle_after: Duration, cache_for: Duration) -> Arc<Self> {
        Arc::new(Self {
            opener,
            follows_experimental: false,
            inner: Mutex::new(Inner::default()),
            held_fans: Mutex::new(BTreeSet::new()),
            idle_after,
            cache_for,
            closer: AtomicBool::new(false),
            opened: AtomicUsize::new(0),
        })
    }

    /// A service over the real backends: experimental ones (ADLX) are opened
    /// only while experimental drivers are on, and a switch of that setting
    /// opens the drivers again (see [`OpenFor`]).
    pub fn following_experimental(opener: Opener) -> Arc<Self> {
        let mut svc = Self::with_timings(opener, IDLE_AFTER, CACHE_FOR);
        if let Some(s) = Arc::get_mut(&mut svc) {
            s.follows_experimental = true;
        }
        svc
    }

    /// What the drivers are opened for under `ctx`.
    fn key(&self, ctx: Context) -> OpenFor {
        OpenFor {
            demo: ctx.demo,
            experimental: self.follows_experimental && ctx.experimental,
        }
    }

    fn lock(&self) -> Locked<'_> {
        Locked {
            inner: self.inner.lock().unwrap_or_else(|e| e.into_inner()),
            _later: crate::boot::later(),
        }
    }

    /// The lock, unless somebody holds it now.
    fn try_lock(&self) -> Option<Locked<'_>> {
        let inner = match self.inner.try_lock() {
            Ok(inner) => inner,
            Err(TryLockError::Poisoned(e)) => e.into_inner(),
            Err(TryLockError::WouldBlock) => return None,
        };
        Some(Locked {
            inner,
            _later: crate::boot::later(),
        })
    }

    /// Whether drivers are open now.
    pub fn is_open(&self) -> bool {
        self.lock().open.is_some()
    }

    /// How often the drivers were opened.
    pub fn times_opened(&self) -> usize {
        self.opened.load(Ordering::Relaxed)
    }

    /// Settings a driver refused this session.
    pub fn blocked(&self) -> Blocked {
        self.lock().blocked.clone()
    }

    /// Opens the drivers if they aren't (or were opened for the other demo or
    /// experimental setting) and marks the service as used now.
    fn backends<'a>(&self, inner: &'a mut Inner, key: OpenFor) -> &'a mut OpenBackends {
        inner.last_used = Some(Instant::now());
        if inner.open.as_ref().is_some_and(|o| o.key != key) {
            // No fan is left at a fixed speed by a driver Candela lets go of.
            self.release_held(inner);
            let old = inner.open.take();
            if inner.kept.as_ref().is_some_and(|k| k.key == key) {
                inner.open = inner.kept.take();
            }
            // While the tuning holds a card, both settings' drivers stay open:
            // the held card's are what its stock goes back through.
            if !inner.held.is_empty() {
                inner.kept = old;
            }
            inner.cache = None;
            inner.fan_cards.clear();
        }
        if inner.open.is_none() && inner.kept.as_ref().is_some_and(|k| k.key == key) {
            inner.open = inner.kept.take();
        }
        inner.last = key;
        inner.open.get_or_insert_with(|| {
            self.opened.fetch_add(1, Ordering::Relaxed);
            let Opened { backends, notes } = (self.opener)(key);
            let names: Vec<&str> = backends.iter().map(|b| b.name()).collect();
            tracing::debug!("GPU backends opened: {}", names.join(", "));
            OpenBackends {
                key,
                backends,
                notes,
            }
        })
    }

    /// Reads every GPU now and caches the result.
    fn read_now(&self, inner: &mut Inner, key: OpenFor) -> Vec<(usize, GpuReading)> {
        let open = self.backends(inner, key);
        let mut all = Vec::new();
        for (i, b) in open.backends.iter_mut().enumerate() {
            all.extend(b.read().into_iter().map(|g| (i, g)));
        }
        inner.cache = Some((Instant::now(), all.clone()));
        inner.cache_read_at = Some(SystemTime::now());
        all
    }

    /// The cached readings, if they are younger than `within` and of the drivers
    /// `ctx` asks for.
    fn fresh(&self, inner: &Inner, ctx: Context, within: Duration) -> Option<Vec<(usize, GpuReading)>> {
        inner
            .cache
            .as_ref()
            .filter(|(at, _)| at.elapsed() < within)
            .filter(|_| inner.open.as_ref().is_some_and(|o| o.key == self.key(ctx)))
            .map(|(_, all)| all.clone())
    }

    /// Every GPU, from a reading at most [`CACHE_FOR`] old.
    pub fn list(self: &Arc<Self>, ctx: Context) -> Listing {
        self.list_within(ctx, self.cache_for)
    }

    /// Every GPU, from a reading younger than `within` (at most [`CACHE_FOR`]):
    /// for a run that samples the card more often than the cache lasts, so each
    /// of its samples is a reading of its own.
    pub fn list_within(self: &Arc<Self>, ctx: Context, within: Duration) -> Listing {
        let listing = {
            let mut inner = self.lock();
            let fresh = self.fresh(&inner, ctx, within.min(self.cache_for));
            let all = match fresh {
                Some(all) => {
                    inner.last_used = Some(Instant::now());
                    all
                }
                None => self.read_now(&mut inner, self.key(ctx)),
            };
            Listing {
                gpus: all.into_iter().map(|(_, g)| g).collect(),
                notes: inner
                    .open
                    .as_ref()
                    .map(|o| o.notes.clone())
                    .unwrap_or_default(),
                blocked: inner.blocked.clone(),
                read_at: inner.cache_read_at,
            }
        };
        self.watch_idle();
        listing
    }

    /// Every GPU from a reading without the driver calls that cost most
    /// ([`GpuBackend::read_light`]; NVIDIA: no NVAPI, so no hot spot, base and
    /// boost clocks or voltage, and on Linux no card that sleeps): the full
    /// listing when one is fresh, else such a reading, which isn't kept for
    /// [`Service::list`].
    pub fn list_light(self: &Arc<Self>, ctx: Context) -> Listing {
        let listing = {
            let mut inner = self.lock();
            let (gpus, read_at) = match self.fresh(&inner, ctx, self.cache_for) {
                Some(all) => {
                    inner.last_used = Some(Instant::now());
                    (all.into_iter().map(|(_, g)| g).collect(), inner.cache_read_at)
                }
                None => {
                    let open = self.backends(&mut inner, self.key(ctx));
                    let gpus = open.backends.iter_mut().flat_map(|b| b.read_light()).collect();
                    (gpus, Some(SystemTime::now()))
                }
            };
            Listing {
                gpus,
                notes: inner.open.as_ref().map(|o| o.notes.clone()).unwrap_or_default(),
                blocked: inner.blocked.clone(),
                read_at,
            }
        };
        self.watch_idle();
        listing
    }

    /// The GPUs there now, by id, with their driver's version: as little as can
    /// be asked ([`GpuBackend::presence`]), or the full listing when one is fresh.
    pub fn presence(self: &Arc<Self>, ctx: Context) -> Vec<(String, Option<String>)> {
        let found = {
            let mut inner = self.lock();
            match self.fresh(&inner, ctx, self.cache_for) {
                Some(all) => {
                    inner.last_used = Some(Instant::now());
                    all.into_iter().map(|(_, g)| (g.id, g.driver_version)).collect()
                }
                None => {
                    let open = self.backends(&mut inner, self.key(ctx));
                    open.backends.iter_mut().flat_map(|b| b.presence()).collect()
                }
            }
        };
        self.watch_idle();
        found
    }

    /// The cards as last read, if that was at most `within` ago. From memory alone:
    /// no driver is asked or opened, one that is being read isn't waited for (`None`
    /// then too), and the drivers close as if nobody had looked.
    pub fn last_read(&self, within: Duration) -> Option<Vec<GpuReading>> {
        let inner = match self.inner.try_lock() {
            Ok(inner) => inner,
            Err(TryLockError::Poisoned(e)) => e.into_inner(),
            Err(TryLockError::WouldBlock) => return None,
        };
        let (at, all) = inner.cache.as_ref()?;
        (at.elapsed() <= within).then(|| all.iter().map(|(_, g)| g.clone()).collect())
    }

    /// Changes the values in `values` on GPU `id`, checked against a fresh reading.
    pub fn change(
        self: &Arc<Self>,
        id: &str,
        values: &Values,
        ctx: Context,
    ) -> Result<Done, Error> {
        let done = {
            let mut inner = self.lock();
            guarded::not_held(&inner, id)?;
            let (owner, gpu) = find(self.read_now(&mut inner, self.key(ctx)), id)?;
            let plan =
                tuning::plan_change(&gpu, values, ctx, &inner.blocked).map_err(Error::Refused)?;
            self.run(&mut inner, self.key(ctx), owner, &gpu, plan, true)
        };
        self.watch_idle();
        Ok(done)
    }

    /// "Reset": the driver defaults (default power limit, offsets 0) for the values
    /// that differ from them. With `factory`, the vendor's own reset of all its
    /// tuning instead (AMD only; it also resets fan and voltage tuning).
    pub fn reset(self: &Arc<Self>, id: &str, factory: bool, ctx: Context) -> Result<Done, Error> {
        let done = {
            let mut inner = self.lock();
            guarded::not_held(&inner, id)?;
            let (owner, gpu) = find(self.read_now(&mut inner, self.key(ctx)), id)?;
            if factory {
                self.factory_reset(&mut inner, ctx, owner, &gpu)?
            } else {
                let plan = tuning::plan_reset(&gpu, ctx, &inner.blocked).map_err(Error::Refused)?;
                self.run(&mut inner, self.key(ctx), owner, &gpu, plan, false)
            }
        };
        self.watch_idle();
        Ok(done)
    }

    fn factory_reset(
        &self,
        inner: &mut Inner,
        ctx: Context,
        owner: usize,
        gpu: &GpuReading,
    ) -> Result<Done, Error> {
        if !gpu.factory_reset {
            return Err(Error::Refused(Refusal::Invalid(format!(
                "{} has no reset of its own: reset without \"factory\" sets the driver defaults",
                gpu.name
            ))));
        }
        // The same rights as any change of this GPU.
        tuning::gpu_access(gpu, ctx).map_err(|u| Error::Refused(u.into()))?;
        let open = self.backends(inner, self.key(ctx));
        let backend = &mut open.backends[owner];
        let result = backend.factory_reset(&gpu.id).map_err(|e| e.to_string());
        match &result {
            Ok(()) => tracing::info!("GPU {}: AMD's own reset of all tuning", gpu.name),
            Err(e) => tracing::warn!("GPU {}: AMD's own reset failed: {e}", gpu.name),
        }
        let after = backend.read().into_iter().find(|g| g.id == gpu.id);
        inner.cache = None;
        Ok(Done {
            results: Vec::new(),
            skipped: Vec::new(),
            factory: Some(result),
            after,
            before: Some(gpu.clone()),
        })
    }

    /// Writes a plan through the GPU's backend and remembers what the driver
    /// refused. `unit`: the change is one unit, stopped and put back at the
    /// first write that fails ([`tuning::execute`]); a reset isn't
    /// ([`tuning::execute_reset`]).
    fn run(
        &self,
        inner: &mut Inner,
        key: OpenFor,
        owner: usize,
        gpu: &GpuReading,
        plan: tuning::Plan,
        unit: bool,
    ) -> Done {
        let open = self.backends(inner, key);
        let backend = open.backends[owner].as_mut();
        let out = if unit {
            tuning::execute(backend, &gpu.id, &plan.writes)
        } else {
            tuning::execute_reset(backend, &gpu.id, &plan.writes)
        };
        // Every write is logged: what was asked, and what the card took.
        for r in &out.results {
            let unit = gpu.unit(r.setting);
            let asked = shown(r.requested, unit);
            match (&r.failure, r.written) {
                (Some(e), _) => {
                    tracing::warn!(
                        "GPU {}: setting the {} to {asked} failed: {e}",
                        gpu.name,
                        r.setting.label()
                    );
                    if e.blocks() {
                        inner
                            .blocked
                            .insert((gpu.id.clone(), r.setting), e.to_string());
                    }
                }
                (None, true) if r.undone.is_some() => {
                    let from = gpu.control(r.setting).and_then(crate::model::Control::range).map(|x| x.current);
                    let from = from.map_or_else(|| "what it was".to_string(), |v| shown(v, unit));
                    if r.undone == Some(true) {
                        tracing::warn!(
                            "GPU {}: {} set to {asked}, then put back to {from}: the change didn't take whole",
                            gpu.name,
                            r.setting.label()
                        );
                    } else {
                        tracing::error!(
                            "GPU {}: {} set to {asked} and couldn't be put back to {from}: the change didn't take whole",
                            gpu.name,
                            r.setting.label()
                        );
                    }
                }
                (None, true) => match r.applied {
                    Some(v) if !crate::model::same(v, r.requested) => tracing::info!(
                        "GPU {}: {} set to {asked}; the card took {}",
                        gpu.name,
                        r.setting.label(),
                        tuning::amount(v, unit)
                    ),
                    _ => tracing::info!("GPU {}: {} set to {asked}", gpu.name, r.setting.label()),
                },
                (None, false) => {}
            }
        }
        inner.cache = None;
        Done {
            results: out.results,
            skipped: plan.skipped,
            factory: None,
            after: out.after,
            before: Some(gpu.clone()),
        }
    }

    /// "Apply at start": writes the saved values of each GPU that is there, as far
    /// as they still fit it. Never forces anything; see [`tuning::plan_start`].
    /// A card's values go on as one unit: when the driver refuses one, the
    /// ones written before it are put back and the report says so
    /// ([`StartReport::failed`]).
    pub fn apply_saved(
        self: &Arc<Self>,
        saved: &BTreeMap<String, Values>,
        ctx: Context,
    ) -> StartReport {
        let mut report = StartReport::default();
        {
            let mut inner = self.lock();
            let all = self.read_now(&mut inner, self.key(ctx));
            for (id, values) in saved {
                if inner.held.contains_key(id) {
                    report
                        .lines
                        .push(format!("{id}: not applied: the automatic tuning runs on it"));
                    continue;
                }
                let Ok((owner, gpu)) = find(all.clone(), id) else {
                    report.missing.push(id.clone());
                    continue;
                };
                let plan = tuning::plan_start(&gpu, values, ctx, &inner.blocked);
                for s in &plan.skipped {
                    report.lines.push(format!("{}: not applied: {s}", gpu.name));
                }
                if plan.writes.is_empty() {
                    if plan.skipped.is_empty() {
                        report.tuned = true;
                        report.on.push(id.clone());
                        report
                            .lines
                            .push(format!("{}: already has the saved values", gpu.name));
                    }
                    continue;
                }
                // Each write is logged by `run`; the report adds what didn't work.
                let done = self.run(&mut inner, self.key(ctx), owner, &gpu, plan, true);
                if !done.ok() {
                    // One unit: nothing of it stays on the card.
                    let why: Vec<String> = done
                        .results
                        .iter()
                        .filter(|r| r.failure.is_some() || r.undone == Some(false))
                        .map(|r| format!("{}: {}", r.setting.label(), r.error.as_deref().unwrap_or("failed")))
                        .collect();
                    let left = done.not_put_back();
                    report.lines.push(format!(
                        "{}: the saved values weren't applied ({}): {}",
                        gpu.name,
                        why.join("; "),
                        if left.is_empty() {
                            "the card is as it was"
                        } else {
                            "not every value could be put back"
                        }
                    ));
                    report.failed.insert(id.clone(), left);
                    continue;
                }
                let applied: Vec<&str> = done
                    .results
                    .iter()
                    .filter(|r| r.ok)
                    .map(|r| r.setting.label())
                    .collect();
                report.tuned |= !applied.is_empty();
                if !applied.is_empty() {
                    report.on.push(id.clone());
                    report.lines.push(format!(
                        "{}: applied the saved {}",
                        gpu.name,
                        applied.join(", ")
                    ));
                }
            }
        }
        self.watch_idle();
        report
    }

    /// Closes the drivers if nobody asked for [`IDLE_AFTER`]. True when nothing is
    /// open afterwards.
    pub fn close_if_idle(&self) -> bool {
        let mut inner = self.lock();
        if inner.open.is_none() {
            return true;
        }
        // The tuning's card stays open: its search reads it between steps.
        if !inner.held.is_empty() {
            return false;
        }
        if inner
            .last_used
            .is_some_and(|t| t.elapsed() < self.idle_after)
        {
            return false;
        }
        // No fan is left at a fixed speed by a driver Candela lets go of.
        self.release_held(&mut inner);
        inner.open = None;
        inner.kept = None;
        inner.cache = None;
        inner.fan_cards.clear();
        tracing::debug!("GPU backends closed (no requests for a while)");
        true
    }

    /// Closes the drivers now, so the next request opens them afresh: after a
    /// card went away (a driver install, a device restart) a driver opened
    /// before may not find it again. Not while the tuning holds a card (its
    /// stock goes back through those drivers). Whether they were closed.
    pub fn reopen(&self) -> bool {
        let mut inner = self.lock();
        if !inner.held.is_empty() {
            return false;
        }
        if inner.open.is_none() {
            return true;
        }
        // No fan is left at a fixed speed by a driver Candela lets go of.
        self.release_held(&mut inner);
        inner.open = None;
        inner.kept = None;
        inner.cache = None;
        inner.fan_cards.clear();
        tracing::info!("GPU backends closed, to be opened afresh: a card went away");
        true
    }

    /// Makes sure a thread closes the drivers once they go unused. The thread ends
    /// when it has closed them, so none runs while they are closed.
    fn watch_idle(self: &Arc<Self>) {
        if !self.is_open() || self.closer.swap(true, Ordering::SeqCst) {
            return;
        }
        let weak = Arc::downgrade(self);
        let every = (self.idle_after / 4).clamp(Duration::from_millis(5), Duration::from_secs(30));
        let spawned = std::thread::Builder::new()
            .name("gpu-idle".into())
            .spawn(move || close_when_idle(&weak, every));
        if let Err(e) = spawned {
            tracing::warn!("cannot start the thread that closes idle GPU drivers: {e}");
            self.closer.store(false, Ordering::SeqCst);
        }
    }
}

fn close_when_idle(weak: &Weak<Service>, every: Duration) {
    loop {
        std::thread::sleep(every);
        let Some(svc) = weak.upgrade() else {
            return;
        };
        if !svc.close_if_idle() {
            continue;
        }
        svc.closer.store(false, Ordering::SeqCst);
        // A request may have opened the drivers again just now and seen this
        // thread as still running: then keep watching.
        if svc.is_open() && !svc.closer.swap(true, Ordering::SeqCst) {
            continue;
        }
        return;
    }
}

/// A value for the log: "no limit" for [`crate::NO_LIMIT`].
fn shown(v: f64, unit: crate::model::Unit) -> String {
    if crate::model::is_no_limit(v) {
        "no limit".to_string()
    } else {
        tuning::amount(v, unit)
    }
}

fn find(all: Vec<(usize, GpuReading)>, id: &str) -> Result<(usize, GpuReading), Error> {
    all.into_iter()
        .find(|(_, g)| g.id == id)
        .ok_or_else(|| Error::NotFound(format!("no GPU {id}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::WriteError;
    use crate::fake::{FakeBackend, FakeGpu, WriteLog};
    use crate::model::Setting;

    fn admin() -> Context {
        Context {
            elevated: Some(true),
            experimental: false,
            demo: false,
        }
    }

    /// A service over one fake backend, and that backend's log.
    fn service(gpus: Vec<FakeGpu>, idle: Duration) -> (Arc<Service>, WriteLog) {
        let backend = FakeBackend::new(gpus);
        let log = backend.log();
        let slot = Mutex::new(Some(backend));
        let opener: Opener = Box::new(move |_demo| Opened {
            // The first opening gets the logged backend; later ones get new GPUs
            // with the same log, as reopening a real driver reads the card again.
            backends: vec![Box::new(
                slot.lock()
                    .unwrap()
                    .take()
                    .unwrap_or_else(|| FakeBackend::new(Vec::new())),
            )],
            notes: vec!["ADLX: no AMD driver".into()],
        });
        (
            Service::with_timings(opener, idle, Duration::from_millis(500)),
            log,
        )
    }

    fn rtx() -> FakeGpu {
        FakeGpu::nvidia("nvml:GPU-1", "NVIDIA GeForce RTX 5090")
    }

    #[test]
    fn listing_only_reads_and_caches_briefly() {
        let (svc, log) = service(vec![rtx()], Duration::from_secs(60));
        assert!(!svc.is_open(), "nothing opens before a request");
        let l = svc.list(admin());
        assert_eq!(l.gpus.len(), 1);
        assert_eq!(l.notes, ["ADLX: no AMD driver"]);
        svc.list(admin());
        assert_eq!(log.reads(), 1, "the second listing came from the cache");
        assert!(log.writes().is_empty());
        assert_eq!(svc.times_opened(), 1);
    }

    /// Which cards are there, and their driver: no reading, and nothing kept
    /// for the next listing; a fresh listing answers it from memory.
    #[test]
    fn presence_asks_for_no_reading() {
        let (svc, log) = service(vec![rtx()], Duration::from_secs(60));
        assert_eq!(svc.presence(admin()), [("nvml:GPU-1".to_string(), Some("fake 1.0".to_string()))]);
        assert_eq!(log.reads(), 0);
        let l = svc.list(admin());
        assert_eq!(log.reads(), 1, "the listing after it reads");
        assert!(l.read_at.is_some());
        assert_eq!(svc.presence(admin()).len(), 1);
        assert_eq!(svc.list(admin()).read_at, l.read_at, "the same reading, the same moment");
        assert_eq!(log.reads(), 1);
    }

    #[test]
    fn the_last_reading_is_given_without_asking_the_driver() {
        let (svc, log) = service(vec![rtx()], Duration::from_millis(60));
        let long = Duration::from_secs(60);
        assert!(svc.last_read(long).is_none() && !svc.is_open(), "nothing opens for it");
        svc.list(admin());
        assert_eq!(svc.last_read(long).expect("read just now")[0].id, "nvml:GPU-1");
        std::thread::sleep(Duration::from_millis(5));
        assert!(svc.last_read(Duration::from_millis(1)).is_none(), "too old");
        let held = svc.lock();
        assert!(svc.last_read(long).is_none(), "a driver being read isn't waited for");
        drop(held);
        // Asked for all the time, the drivers close all the same. (No reading alone
        // doesn't say so: there is none either while the thread that closes them looks.)
        let end = Instant::now() + Duration::from_secs(30);
        while svc.is_open() && Instant::now() < end {
            svc.last_read(long);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!svc.is_open() && svc.last_read(long).is_none());
        assert_eq!((log.reads(), svc.times_opened()), (1, 1));
    }

    #[test]
    fn changes_are_checked_written_and_read_back() {
        let (svc, log) = service(vec![rtx()], Duration::from_secs(60));
        let v = Values {
            power_limit_w: Some(600.0),
            core_offset_mhz: Some(150.0),
            ..Values::default()
        };
        let done = svc.change("nvml:GPU-1", &v, admin()).unwrap();
        assert!(done.ok());
        assert_eq!(
            done.results.iter().map(|r| r.applied).collect::<Vec<_>>(),
            [Some(600.0), Some(150.0)]
        );
        assert_eq!(log.writes().len(), 2);
        // The listing shows the new values at once (the cache was dropped).
        let l = svc.list(admin());
        assert_eq!(l.gpus[0].power_limit.range().unwrap().current, 600.0);

        let bad = Values {
            power_limit_w: Some(9000.0),
            ..Values::default()
        };
        assert!(matches!(
            svc.change("nvml:GPU-1", &bad, admin()),
            Err(Error::Refused(Refusal::Invalid(_)))
        ));
        assert!(matches!(
            svc.change("nvml:GPU-2", &v, admin()),
            Err(Error::NotFound(_))
        ));
        let user = Context {
            elevated: Some(false),
            ..admin()
        };
        assert!(matches!(
            svc.change("nvml:GPU-1", &v, user),
            Err(Error::Refused(Refusal::NeedsAdmin(_)))
        ));
        assert_eq!(log.writes().len(), 2, "refused changes write nothing");
    }

    #[test]
    fn a_refused_setting_stays_greyed_out() {
        let mut gpu = rtx();
        gpu.refuse = Some((
            Setting::MemOffset,
            WriteError::Unsupported("not supported".into()),
        ));
        let (svc, _log) = service(vec![gpu], Duration::from_secs(60));
        let v = Values {
            mem_offset_mhz: Some(500.0),
            ..Values::default()
        };
        let done = svc.change("nvml:GPU-1", &v, admin()).unwrap();
        assert!(!done.ok());
        let l = svc.list(admin());
        assert_eq!(
            l.blocked
                .get(&("nvml:GPU-1".to_string(), Setting::MemOffset))
                .map(String::as_str),
            Some("not supported")
        );
        assert!(matches!(
            svc.change("nvml:GPU-1", &v, admin()),
            Err(Error::Refused(Refusal::Unavailable(_)))
        ));
    }

    #[test]
    fn reset_and_factory_reset() {
        let mut amd = FakeGpu::amd("adlx:1", "AMD Radeon RX 9070 XT");
        amd.power.current = 10.0;
        amd.core.current = 100.0;
        let (svc, log) = service(vec![rtx(), amd], Duration::from_secs(60));
        let ctx = Context {
            experimental: true,
            ..admin()
        };
        let done = svc.reset("adlx:1", false, ctx).unwrap();
        assert!(done.ok() && done.factory.is_none());
        assert_eq!(
            log.writes(),
            [
                ("adlx:1".to_string(), Setting::PowerLimit, 0.0),
                ("adlx:1".to_string(), Setting::CoreOffset, 0.0)
            ]
        );
        let done = svc.reset("adlx:1", true, ctx).unwrap();
        assert_eq!(done.factory, Some(Ok(())));
        assert_eq!(log.factory_resets(), ["adlx:1"]);
        // Experimental drivers off: refused, nothing written.
        assert!(matches!(
            svc.reset("adlx:1", true, admin()),
            Err(Error::Refused(Refusal::Unavailable(_)))
        ));
        // NVIDIA has no reset of its own.
        assert!(matches!(
            svc.reset("nvml:GPU-1", true, admin()),
            Err(Error::Refused(Refusal::Invalid(_)))
        ));
        assert_eq!(log.factory_resets().len(), 1);
    }

    #[test]
    fn apply_saved_writes_only_what_fits_and_differs() {
        let (svc, log) = service(vec![rtx()], Duration::from_secs(60));
        let mut saved = BTreeMap::new();
        saved.insert(
            "nvml:GPU-1".to_string(),
            Values {
                power_limit_w: Some(590.0),
                core_offset_mhz: Some(0.0),
                mem_offset_mhz: Some(9000.0),
                ..Values::default()
            },
        );
        saved.insert("nvml:GPU-gone".to_string(), Values::default());
        let report = svc.apply_saved(&saved, admin());
        assert_eq!(
            log.writes(),
            [("nvml:GPU-1".to_string(), Setting::PowerLimit, 590.0)]
        );
        assert_eq!(report.missing, ["nvml:GPU-gone"]);
        assert!(
            report
                .lines
                .iter()
                .any(|l| l.ends_with("applied the saved power limit")),
            "{:?}",
            report.lines
        );
        assert!(
            report.lines.iter().any(|l| l.contains("not applied")),
            "{:?}",
            report.lines
        );
        // A second start finds the values in place and writes nothing.
        let report = svc.apply_saved(&saved, admin());
        assert_eq!(log.writes().len(), 1, "{:?}", report.lines);
    }

    /// Apply at start with a kept limit and raised offset: when the driver
    /// refuses either, neither stays on the card, and the report says so.
    #[test]
    fn apply_saved_is_one_unit_per_card() {
        let (svc, log) = service(vec![FakeGpu::nvidia_3090("nvml:GPU-1", "RTX 3090")], Duration::from_secs(60));
        let mut saved = BTreeMap::new();
        saved.insert(
            "nvml:GPU-1".to_string(),
            Values {
                core_clock_max_mhz: Some(1950.0),
                core_offset_mhz: Some(150.0),
                ..Values::default()
            },
        );
        let offset = |svc: &Arc<Service>| svc.list(admin()).gpus[0].core_offset.range().unwrap().current;
        // The limit's write fails: the offset is never sent.
        log.refuse_value(Some((Setting::CoreClockMax, 1950.0)));
        let report = svc.apply_saved(&saved, admin());
        assert!(log.writes().is_empty(), "{:?}", log.writes());
        assert!(!report.tuned);
        assert_eq!(report.failed.get("nvml:GPU-1"), Some(&Values::default()));
        assert!(report.lines[0].contains("weren't applied") && report.lines[0].contains("the card is as it was"), "{:?}", report.lines);
        // The offset's write fails: the limit is taken off again.
        log.refuse_value(Some((Setting::CoreOffset, 150.0)));
        let report = svc.apply_saved(&saved, admin());
        assert_eq!(
            log.writes().iter().map(|w| (w.1, w.2)).collect::<Vec<_>>(),
            [(Setting::CoreClockMax, 1950.0), (Setting::CoreClockMax, crate::NO_LIMIT)]
        );
        assert!(!report.tuned && report.failed.contains_key("nvml:GPU-1"));
        assert_eq!(offset(&svc), 0.0);
        // The limit can't be changed any more (the driver refused it for
        // good): the offset is left out with it.
        log.refuse_value(None);
        svc.lock().blocked.insert(("nvml:GPU-1".to_string(), Setting::CoreClockMax), "not supported".into());
        let n = log.writes().len();
        let report = svc.apply_saved(&saved, admin());
        assert_eq!(log.writes().len(), n);
        assert!(report.lines.iter().any(|l| l.contains("core clock offset: not applied without")), "{:?}", report.lines);
        assert_eq!(offset(&svc), 0.0);
    }

    /// Reset goes toward stock value by value, and keeps the clock limit
    /// while the offset didn't go back.
    #[test]
    fn reset_keeps_the_limit_while_the_offset_stays() {
        let (svc, log) = service(vec![FakeGpu::nvidia_3090("nvml:GPU-1", "RTX 3090")], Duration::from_secs(60));
        let tuned = Values {
            power_limit_w: Some(450.0),
            core_clock_max_mhz: Some(1950.0),
            core_offset_mhz: Some(150.0),
            ..Values::default()
        };
        assert!(svc.change("nvml:GPU-1", &tuned, admin()).unwrap().ok());
        let n = log.writes().len();
        log.refuse_value(Some((Setting::CoreOffset, 0.0)));
        let done = svc.reset("nvml:GPU-1", false, admin()).unwrap();
        assert!(!done.ok());
        // The power limit went back; the limit stays over the offset.
        let sent: Vec<Setting> = log.writes()[n..].iter().map(|w| w.1).collect();
        assert_eq!(sent, [Setting::PowerLimit]);
        let limit = done.results.iter().find(|r| r.setting == Setting::CoreClockMax).unwrap();
        assert_eq!(limit.error.as_deref(), Some("left in place: the core clock offset didn't go back"));
        assert!(done.results.iter().all(|r| r.undone.is_none()));
    }

    #[test]
    fn idle_drivers_are_closed_and_reopened_on_demand() {
        let (svc, _log) = service(vec![rtx()], Duration::from_millis(40));
        svc.list(admin());
        assert!(svc.is_open());
        let deadline = Instant::now() + Duration::from_secs(30);
        while svc.is_open() {
            assert!(Instant::now() < deadline, "the drivers were never closed");
            std::thread::sleep(Duration::from_millis(10));
        }
        // The closing thread has ended or is about to: give it a moment.
        let deadline = Instant::now() + Duration::from_secs(30);
        while svc.closer.load(Ordering::SeqCst) {
            assert!(Instant::now() < deadline, "the closing thread kept running");
            std::thread::sleep(Duration::from_millis(5));
        }
        svc.list(admin());
        assert_eq!(svc.times_opened(), 2);
    }

    #[test]
    fn demo_mode_change_reopens_the_backends() {
        let (svc, _log) = service(vec![rtx()], Duration::from_secs(60));
        svc.list(admin());
        svc.list(Context {
            demo: true,
            ..admin()
        });
        assert_eq!(svc.times_opened(), 2);
    }

    /// The real service opens ADLX only with experimental drivers on: the
    /// opener is told, and a switch of the setting opens the drivers again.
    #[test]
    fn experimental_switch_reopens_the_real_backends() {
        let asked: Arc<Mutex<Vec<OpenFor>>> = Arc::default();
        let seen = Arc::clone(&asked);
        let opener: Opener = Box::new(move |how| {
            seen.lock().unwrap().push(how);
            Opened {
                backends: vec![Box::new(FakeBackend::new(vec![rtx()]))],
                notes: Vec::new(),
            }
        });
        let svc = Service::following_experimental(opener);
        let on = Context {
            experimental: true,
            ..admin()
        };
        svc.list(admin());
        svc.list(admin());
        svc.list(on);
        svc.fans(on);
        svc.list(admin());
        let off = OpenFor::default();
        let exp = OpenFor {
            demo: false,
            experimental: true,
        };
        assert_eq!(*asked.lock().unwrap(), [off, exp, off]);
    }

    /// Test openers don't depend on the setting: no reopening for it.
    #[test]
    fn other_openers_ignore_the_experimental_switch() {
        let (svc, _log) = service(vec![rtx()], Duration::from_secs(60));
        svc.list(admin());
        svc.list(Context {
            experimental: true,
            ..admin()
        });
        assert_eq!(svc.times_opened(), 1);
    }
}

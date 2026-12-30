//! Profiles' GPU presets (see `profile_settings.rs`): while a profile runs that names
//! a preset for a card, the card has the preset's values. Once a profile runs that
//! names none for it, the card gets back the values it had before the first such
//! preset. A thread of its own looks about every second, and acts only once the
//! running profile has stayed for [`SETTLE`]: switching back and forth quickly
//! writes nothing.
//!
//! A preset goes through the same checks as any change
//! ([`candela_gpu::Service::change`]; "Default" as a reset), without a trial, as
//! nobody is there to keep it: so only one that the user applied and kept on the
//! GPU page before, with these values. It is guarded like "Apply at start": the crash marker
//! notes the values on the card ([`super::note_tuned`]), and after the PC went down
//! with tuned values on a card, profiles change no card until the user applies
//! values on the GPU page or Candela starts again. Nor does a profile write while a
//! change on the GPU page waits to be kept or a write-back failed there. A change
//! the user makes on the GPU page while a profile's preset is on the card stays:
//! those values aren't written back when the profile ends. When Candela stops,
//! every card gets back the values from before ([`end`]). The values from
//! before are noted on disk before a preset is written (`super::journal`), so
//! after a crash of Candela in the same boot they go back at its next start,
//! and a profile starting again doesn't take its own leftover preset values
//! for them. A preset and anything else changing the card go one after the
//! other (`super::with_card`): the check for a change waiting on the GPU page
//! and the preset's write can't be split. A write-back counts only when the
//! card reads back what was asked (`super::write_back`).

use super::{context, journal, note_tuned, previous_values, with_card, write_back};
use crate::state::{AppState, lock};
use candela_gpu::Values;
use candela_gpu::presets::{DEFAULT_ID, DEFAULT_NAME};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long the running profile must stay before its presets are written.
pub const SETTLE: Duration = Duration::from_secs(2);
/// How often the thread looks.
const EVERY: Duration = Duration::from_secs(1);
/// A card that isn't there, or a write-back that failed, is tried again after this.
const RETRY: Duration = Duration::from_secs(30);

/// The PC went down with tuned values on a card, and nobody applied values since.
pub(super) fn crashed(st: &AppState) -> bool {
    st.gpu_tuning.profiles.crashed.load(Ordering::SeqCst)
}

/// Why no preset goes on a card in this run (the start switch), if none does.
pub(super) fn switched_off(st: &AppState) -> bool {
    lock(&st.gpu_tuning.profiles.off).is_some()
}

const CRASHED: &str = "the PC didn't shut down cleanly while GPU values were applied (a crash, a freeze or a power cut), so profiles don't change this card until you apply values on the Performance page, or Candela starts again";
const WAITING: &str = "a change on the Performance page waits to be kept or undone";
const STOCK_BACK: &str = "stock clocks were put back on this card after a driver reset or wake: apply the values again or keep stock on the Performance page first";
const NOT_KEPT: &str = "it hasn't been applied and kept on this card yet: apply it on the Performance page once";
const DRIVER: &str = "the values were made with another driver or card: answer on the Performance page first (apply anyway, re-run the confirmation or keep stock)";

/// Profiles' presets on the cards, part of [`super::Tuning`].
#[derive(Default)]
pub struct ProfileTuning {
    inner: Mutex<Inner>,
    /// The PC went down with tuned values on a card (seen at this start).
    crashed: AtomicBool,
    /// "Apply at start" writes the saved values: profiles wait for it.
    starting: AtomicBool,
    /// A profile's values are on a card now.
    on_cards: AtomicBool,
    /// Look again now (settings changed).
    poke: AtomicBool,
    spawned: AtomicBool,
    /// The start switch is on: no preset goes on a card in this run, and why
    /// (`super::start_guard::switch`).
    off: Mutex<Option<String>>,
}

impl ProfileTuning {
    /// A profile's values are on a card now.
    pub fn on_cards(&self) -> bool {
        self.on_cards.load(Ordering::SeqCst)
    }

    /// At start: the PC went down while tuned values were on a card.
    pub fn crashed_at_start(&self) {
        self.crashed.store(true, Ordering::SeqCst);
    }

    /// "Apply at start" writes the saved values (`true`) or is done (`false`).
    pub fn starting(&self, on: bool) {
        self.starting.store(on, Ordering::SeqCst);
    }

    /// The start switch is on (`why`): profiles apply no preset in this run.
    pub fn switched_off(&self, why: &str) {
        *lock(&self.off) = Some(why.to_string());
    }
}

#[derive(Default)]
struct Inner {
    /// What the running profile asked for when last looked, and since when.
    want: Option<(Wanted, Instant)>,
    /// The cards a profile's preset is on, by GPU id.
    cards: BTreeMap<String, OnCard>,
    /// What happened on each card, for the pages.
    status: BTreeMap<String, Status>,
    /// Presets a card refused: not tried again until the profile or preset changes.
    refused: BTreeMap<String, Target>,
    /// When a card is tried again (it wasn't there, or a write-back failed).
    retry_at: BTreeMap<String, Instant>,
}

/// What a profile sets on one card.
#[derive(Clone, Debug, PartialEq)]
struct Target {
    profile: String,
    preset: String,
    name: String,
    /// The preset's values; `None` for "Default" (a reset).
    values: Option<Values>,
    /// The driver and card the preset was made with (`None`: not known yet).
    made: Option<candela_gpu::MadeWith>,
    /// Its values were applied and kept ([`candela_gpu::presets::GpuPreset::kept`]).
    kept: Option<bool>,
}

impl Target {
    /// The same values on the card, whichever profile asks.
    fn same(&self, other: &Target) -> bool {
        self.preset == other.preset && self.values == other.values
    }
}

/// What the running profile sets, by GPU id.
type Wanted = BTreeMap<String, Target>;

struct OnCard {
    target: Target,
    /// What the card had before the first profile's preset, for each value a
    /// profile wrote since: written back when no profile sets the card.
    previous: Values,
}

#[derive(Clone, Debug, Serialize)]
struct Status {
    profile: String,
    preset: String,
    name: String,
    /// `applied`, `changed` (the user changed values on the GPU page since: those
    /// stay), `waiting`, `skipped`, `failed` or `restore_failed`.
    state: &'static str,
    error: Option<String>,
}

impl Status {
    fn of(t: &Target, state: &'static str, error: Option<String>) -> Self {
        Self {
            profile: t.profile.clone(),
            preset: t.preset.clone(),
            name: t.name.clone(),
            state,
            error,
        }
    }
}

/// Starts the thread (once).
pub fn spawn(state: &Arc<AppState>) {
    if state
        .gpu_tuning
        .profiles
        .spawned
        .swap(true, Ordering::SeqCst)
    {
        return;
    }
    let st = Arc::clone(state);
    let spawned = std::thread::Builder::new()
        .name("gpu-profiles".into())
        .spawn(move || {
            let mut guard = crate::supervise::Guard::new("the GPU profile thread");
            while !st.shutdown.load(Ordering::SeqCst) {
                let _ = guard.run(|| step(&st, Instant::now()));
                let until = Instant::now() + EVERY;
                let poke = &st.gpu_tuning.profiles.poke;
                st.shutdown.wait_while(until, || !poke.swap(false, Ordering::SeqCst));
            }
        });
    if let Err(e) = spawned {
        tracing::warn!("GPU: profiles' presets can't run: {e}");
    }
}

/// Profile `from` is now called `to` (`AppState::rename_profile`): what is on the
/// cards, what waits and what a card refused follow, so the same preset isn't
/// written again or tried again under the new name.
pub fn renamed(state: &AppState, from: &str, to: &str) {
    let mut inner = lock(&state.gpu_tuning.profiles.inner);
    let Inner { want, cards, status, refused, .. } = &mut *inner;
    let targets = want.iter_mut().flat_map(|(w, _)| w.values_mut())
        .chain(cards.values_mut().map(|c| &mut c.target))
        .chain(refused.values_mut());
    for t in targets.filter(|t| t.profile == from) {
        t.profile = to.to_string();
    }
    for s in status.values_mut().filter(|s| s.profile == from) {
        s.profile = to.to_string();
    }
}

/// The settings changed (a profile's, or a preset): look again now.
pub fn changed(state: &AppState) {
    state.gpu_tuning.profiles.poke.store(true, Ordering::SeqCst);
    state.shutdown.ring();
}

/// What the running profile sets on the cards. A preset that is gone counts as
/// none.
fn wanted(st: &AppState) -> Wanted {
    let (profile, settings) = crate::profile_settings::active(st);
    if settings.gpu.is_empty() {
        return Wanted::new();
    }
    let presets = lock(&st.config).gpu.presets.clone();
    settings
        .gpu
        .into_iter()
        .filter_map(|(gpu, preset)| {
            let (name, values, made, kept) = if preset == DEFAULT_ID {
                (DEFAULT_NAME.to_string(), None, None, None)
            } else {
                let p = presets.get(&gpu)?.iter().find(|p| p.id == preset)?;
                (p.name.clone(), Some(p.values.clone()), p.made.clone(), p.kept)
            };
            let target = Target {
                profile: profile.clone(),
                preset,
                name,
                values,
                made,
                kept,
            };
            Some((gpu, target))
        })
        .collect()
}

enum Action {
    Apply(String, Target),
    Restore(String, Values),
}

/// One look at `now`: once what the running profile sets has stayed for
/// [`SETTLE`], applies what isn't on the cards yet and writes back what no profile
/// sets any more.
pub fn step(st: &AppState, now: Instant) {
    let t = &st.gpu_tuning.profiles;
    let want = wanted(st);
    let actions = {
        let mut inner = lock(&t.inner);
        if inner.want.as_ref().is_none_or(|(w, _)| *w != want) {
            inner.want = Some((want.clone(), now));
        }
        let since = inner.want.as_ref().map_or(now, |(_, at)| *at);
        if now.saturating_duration_since(since) < SETTLE || t.starting.load(Ordering::SeqCst) {
            return;
        }
        plan(&mut inner, &want, now)
    };
    for action in actions {
        match action {
            Action::Apply(gpu, target) => apply(st, &gpu, target, now),
            Action::Restore(gpu, previous) => restore(st, &gpu, previous, now),
        }
    }
}

/// What to do now on each card.
fn plan(inner: &mut Inner, want: &Wanted, now: Instant) -> Vec<Action> {
    let due = |inner: &Inner, gpu: &str| inner.retry_at.get(gpu).is_none_or(|at| *at <= now);
    inner.refused.retain(|gpu, t| want.get(gpu) == Some(t));
    let mut actions = Vec::new();
    for (gpu, target) in want {
        if let Some(on) = inner.cards.get_mut(gpu)
            && on.target.same(target)
        {
            // Another profile with the same preset: nothing to write.
            on.target = target.clone();
            if let Some(s) = inner.status.get_mut(gpu) {
                s.profile = target.profile.clone();
            }
            continue;
        }
        if inner.refused.contains_key(gpu) || !due(inner, gpu) {
            continue;
        }
        actions.push(Action::Apply(gpu.clone(), target.clone()));
    }
    for (gpu, on) in &inner.cards {
        if !want.contains_key(gpu) && due(inner, gpu) {
            actions.push(Action::Restore(gpu.clone(), on.previous.clone()));
        }
    }
    // What happened on cards no profile sets, and that hold none of its values.
    let (cards, keep) = (&inner.cards, want);
    inner
        .status
        .retain(|gpu, _| cards.contains_key(gpu) || keep.contains_key(gpu));
    actions
}

/// A change on the GPU page waits to be kept, or its write-back failed: profiles
/// leave the card alone meanwhile.
fn busy(st: &AppState, gpu: &str) -> bool {
    lock(&st.gpu_tuning.trials).contains_key(gpu) || lock(&st.gpu_tuning.failed).contains_key(gpu)
}

fn set_status(st: &AppState, gpu: &str, status: Status) {
    lock(&st.gpu_tuning.profiles.inner)
        .status
        .insert(gpu.to_string(), status);
}

fn apply(st: &AppState, gpu: &str, target: Target, now: Instant) {
    with_card(st, gpu, || apply_locked(st, gpu, target, now));
}

/// Notes on disk what card `gpu` had before the profiles' presets, adding what
/// it has now for the values preset `values` writes (`None`: a reset, every
/// value), before the preset goes out.
fn journal_before(st: &AppState, gpu: &str, values: Option<&Values>) -> std::io::Result<()> {
    let mut previous = lock(&st.gpu_tuning.profiles.inner)
        .cards
        .get(gpu)
        .map(|on| on.previous.clone())
        .unwrap_or_default();
    super::add_values_now(st, gpu, values, context(st), &mut previous);
    journal::note_profile(st, gpu, Some(&previous))
}

/// The journal holds what card `gpu` had before the profiles' presets now.
fn journal_now(st: &AppState, gpu: &str) {
    let previous = lock(&st.gpu_tuning.profiles.inner)
        .cards
        .get(gpu)
        .map(|on| on.previous.clone());
    if let Err(e) = journal::note_profile(st, gpu, previous.as_ref()) {
        tracing::warn!("GPU {gpu}: can't update the journal of values to write back: {e}");
    }
}

fn apply_locked(st: &AppState, gpu: &str, mut target: Target, now: Instant) {
    let t = &st.gpu_tuning.profiles;
    if busy(st, gpu) {
        set_status(
            st,
            gpu,
            Status::of(&target, "waiting", Some(WAITING.into())),
        );
        return;
    }
    if t.crashed.load(Ordering::SeqCst) {
        set_status(
            st,
            gpu,
            Status::of(&target, "skipped", Some(CRASHED.into())),
        );
        return;
    }
    // The start switch: no GPU values in this run.
    if let Some(why) = lock(&t.off).clone() {
        let text = format!("the start switch is on ({why}): profiles apply no GPU values until Candela starts without it");
        set_status(st, gpu, Status::of(&target, "skipped", Some(text)));
        return;
    }
    // Stock is back after a driver reset (super::stock_back): nothing tuned
    // goes on the card by itself until the user answers.
    if super::stock_back::pending_on(st, gpu) {
        let why = if super::stock_back::driver_note_on(st, gpu) { DRIVER } else { STOCK_BACK };
        set_status(st, gpu, Status::of(&target, "skipped", Some(why.into())));
        return;
    }
    // Values nobody has kept on this card (only saved, imported, or changed since): there
    // is no trial here, so they'd go on it for good. (One from before Candela noted that
    // goes on: a profile applied it all along.)
    if target.kept == Some(false) {
        set_status(st, gpu, Status::of(&target, "skipped", Some(NOT_KEPT.into())));
        return;
    }
    let ctx = context(st);
    // A preset made with another driver or on another card isn't applied by
    // itself: the card's note asks. One from before Candela kept the driver
    // takes the card as it is now as its own.
    if let Some(values) = &target.values
        && let Some(g) = st.gpu.list(ctx).gpus.into_iter().find(|g| g.id == gpu)
    {
        match target.made.as_ref().map(|m| m.differs(&g)) {
            // Adopted quietly: the profile isn't looked at again for it.
            None => {
                let made = candela_gpu::MadeWith::of(&g);
                if super::presets::stamp(st, gpu, Some(&target.preset), &made) {
                    st.save_config();
                }
                target.made = Some(made);
            }
            Some(Some(diff)) => {
                super::stock_back::ask_driver(st, gpu, &g.name, values, &diff, Some(&target.name));
                set_status(st, gpu, Status::of(&target, "skipped", Some(DRIVER.into())));
                return;
            }
            Some(None) => {}
        }
    }
    // A preset of an older configuration: NVIDIA's no limit as a number
    // (super::presets::migrate), moved before it is written.
    if let Some(values) = &mut target.values
        && !lock(&st.config).gpu.no_limit_explicit
    {
        let listing = st.gpu.list(ctx);
        super::presets::migrate(st, &listing);
        if let Some(g) = listing.gpus.iter().find(|g| g.id == gpu) {
            candela_gpu::presets::migrate_no_limit(g, values);
        }
    }
    if let Err(e) = journal_before(st, gpu, target.values.as_ref()) {
        tracing::warn!("GPU {gpu}: profile {:?}: the values from before can't be noted on disk, so preset {:?} isn't applied: {e}", target.profile, target.name);
        let mut inner = lock(&t.inner);
        inner.retry_at.insert(gpu.to_string(), now + RETRY);
        inner.status.insert(
            gpu.to_string(),
            Status::of(&target, "failed", Some(format!("the values from before can't be noted on disk: {e}"))),
        );
        return;
    }
    let result = match &target.values {
        Some(values) => {
            // The crash watcher runs before tuned values go on the card.
            let _writing = super::watch::writing(st);
            st.gpu.change(gpu, values, ctx)
        }
        None => st.gpu.reset(gpu, false, ctx),
    };

    let done = match result {
        Ok(done) => done,
        Err(e) => {
            journal_now(st, gpu);
            let mut inner = lock(&t.inner);
            if matches!(e, candela_gpu::Error::NotFound(_)) {
                inner.retry_at.insert(gpu.to_string(), now + RETRY);
            } else {
                tracing::warn!(
                    "GPU {gpu}: profile {:?} can't apply preset {:?}: {e}",
                    target.profile,
                    target.name
                );
                inner.refused.insert(gpu.to_string(), target.clone());
            }
            inner.status.insert(
                gpu.to_string(),
                Status::of(&target, "failed", Some(e.to_string())),
            );
            return;
        }
    };
    let took = done.results.iter().any(|r| r.ok);
    let problems: Vec<String> = done
        .results
        .iter()
        .filter(|r| !r.ok && r.undone != Some(true))
        .map(|r| match &r.error {
            Some(e) => format!("{}: {e}", r.setting.label()),
            None => format!("{}: the card didn't take it", r.setting.label()),
        })
        .chain(done.skipped.iter().cloned())
        .collect();
    // A preset's values are one unit: the driver refused one, and the ones
    // written before it were put back. The card has what it had (the values
    // from before, or an earlier preset's), so nothing new is noted for it;
    // a value that couldn't be put back is written back like a trial's undo,
    // and profiles leave the card alone until it took.
    if target.values.is_some() && !done.ok() {
        super::put_back_left(st, gpu, done.not_put_back());
        {
            let mut inner = lock(&t.inner);
            inner.retry_at.remove(gpu);
            inner.refused.insert(gpu.to_string(), target.clone());
            inner.status.insert(
                gpu.to_string(),
                Status::of(&target, "failed", Some(format!("{}: the card keeps the values it had", problems.join("; ")))),
            );
        }
        journal_now(st, gpu);
        tracing::warn!(
            "GPU {gpu}: profile {:?}: preset {:?} didn't take ({}): its values were put back",
            target.profile,
            target.name,
            problems.join("; ")
        );
        return;
    }
    let previous = previous_values(&done);
    {
        let mut inner = lock(&t.inner);
        inner.retry_at.remove(gpu);
        let on = inner
            .cards
            .entry(gpu.to_string())
            .or_insert_with(|| OnCard {
                target: target.clone(),
                previous: Values::default(),
            });
        // The values from before the first preset stay the ones to go back to.
        for field in Values::FIELDS {
            if on.previous.get(field).is_none() {
                on.previous.set(field, previous.get(field));
            }
        }
        on.target = target.clone();
        if !problems.is_empty() {
            inner.refused.insert(gpu.to_string(), target.clone());
        }
        let status = if problems.is_empty() {
            Status::of(&target, "applied", None)
        } else {
            Status::of(&target, "failed", Some(problems.join("; ")))
        };
        inner.status.insert(gpu.to_string(), status);
        t.on_cards.store(!inner.cards.is_empty(), Ordering::SeqCst);
    }
    journal_now(st, gpu);
    tracing::info!(
        "GPU {gpu}: profile {:?} applies preset {:?}{}",
        target.profile,
        target.name,
        if problems.is_empty() {
            String::new()
        } else {
            format!(" (not all of it: {})", problems.join("; "))
        }
    );
    note_tuned(st, took);
    let how = match &target.values {
        Some(_) => format!("profile {}: preset {}", target.profile, target.name),
        None => format!("profile {}: preset {}, the driver's defaults", target.profile, target.name),
    };
    super::record(st, gpu, "preset", &how, Some(&done), target.values.is_some());
}

fn restore(st: &AppState, gpu: &str, previous: Values, now: Instant) {
    with_card(st, gpu, || restore_locked(st, gpu, previous, now));
}

fn restore_locked(st: &AppState, gpu: &str, previous: Values, now: Instant) {
    let t = &st.gpu_tuning.profiles;
    if busy(st, gpu) {
        // The user's change on the GPU page decides what the card has.
        return;
    }
    let result = if previous.is_empty() {
        Ok(())
    } else {
        write_back(st, gpu, &previous).map(|_| ())
    };
    {
        let mut inner = lock(&t.inner);
        match result {
            Ok(()) => {
                inner.cards.remove(gpu);
                inner.status.remove(gpu);
                inner.retry_at.remove(gpu);
                if !previous.is_empty() {
                    tracing::info!(
                        "GPU {gpu}: no profile sets it now: back to the values from before"
                    );
                }
            }
            Err(not_back) => {
                tracing::warn!(
                    "GPU {gpu}: the values from before the profile's preset couldn't be written back: {}",
                    not_back.error
                );
                inner.retry_at.insert(gpu.to_string(), now + RETRY);
                if let Some(on) = inner.cards.get_mut(gpu) {
                    on.previous = not_back.left.clone();
                    let status =
                        Status::of(&on.target, "restore_failed", Some(not_back.error.clone()));
                    inner.status.insert(gpu.to_string(), status);
                }
            }
        }
        t.on_cards.store(!inner.cards.is_empty(), Ordering::SeqCst);
    }
    journal_now(st, gpu);
    note_tuned(st, false);
}

/// The user changed values on the GPU page (`done`; `None`: reset them): those
/// aren't written back when the profile ends, and profiles may change cards again
/// after a crash.
pub fn manual_change(st: &AppState, gpu: &str, done: Option<&candela_gpu::Done>) {
    let t = &st.gpu_tuning.profiles;
    t.crashed.store(false, Ordering::SeqCst);
    {
        let mut inner = lock(&t.inner);
        let Some(on) = inner.cards.get_mut(gpu) else {
            return;
        };
        let written = match done {
            Some(done) => {
                for r in done.results.iter().filter(|r| r.ok) {
                    on.previous.set(r.field, None);
                }
                done.results.iter().any(|r| r.ok && r.written)
            }
            None => {
                on.previous = Values::default();
                true
            }
        };
        // The card no longer has the preset's values alone: the pages say so.
        if written {
            let status = Status::of(&on.target, "changed", None);
            inner.status.insert(gpu.to_string(), status);
        }
    }
    // The values the user set stay: the journal holds what is left to go back.
    journal_now(st, gpu);
}

/// The cards a profile's preset is on, with the preset's values.
pub fn tuned_cards(st: &AppState) -> Vec<(String, Values)> {
    let inner = lock(&st.gpu_tuning.profiles.inner);
    inner
        .cards
        .iter()
        .filter_map(|(gpu, on)| on.target.values.clone().map(|v| (gpu.clone(), v)))
        .collect()
}

/// Stock went back on `gpu` for `fields` (super::stock_back): those aren't
/// written back when the profile ends (the values from before may be tuned
/// values too, which nothing applies again by itself).
pub fn stock_back(st: &AppState, gpu: &str, fields: &[&str]) {
    {
        let mut inner = lock(&st.gpu_tuning.profiles.inner);
        if let Some(on) = inner.cards.get_mut(gpu) {
            for f in fields {
                on.previous.set(f, None);
            }
        }
    }
    journal_now(st, gpu);
}

/// Candela stops: every card gets back the values from before the profiles'
/// presets.
pub fn end(st: &AppState) {
    let cards = std::mem::take(&mut lock(&st.gpu_tuning.profiles.inner).cards);
    for (gpu, on) in cards {
        if on.previous.is_empty() {
            continue;
        }
        tracing::info!(
            "GPU {gpu}: Candela stops: undoing profile {:?}'s preset",
            on.target.profile
        );
        match with_card(st, &gpu, || write_back(st, &gpu, &on.previous)) {
            // Back: nothing for the next start to write back.
            Ok(_) => {
                if let Err(e) = journal::note_profile(st, &gpu, None) {
                    tracing::warn!("GPU {gpu}: can't update the journal of values to write back: {e}");
                }
            }
            Err(e) => tracing::error!(
                "GPU {gpu}: the values from before couldn't be written back: {}",
                e.error
            ),
        }
    }
    st.gpu_tuning
        .profiles
        .on_cards
        .store(false, Ordering::SeqCst);
}

/// What profiles did to each card, by GPU id: `{profile, preset, name, state,
/// error}`, for `GET /api/gpu` (`"profile_presets"`) and a profile's settings.
pub fn status(st: &AppState) -> Value {
    let inner = lock(&st.gpu_tuning.profiles.inner);
    json!(inner.status)
}

#[cfg(test)]
mod tests;

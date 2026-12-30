//! Watching while tuned values are on a card (docs/protocols/gpu-tuning-safety-survey.md,
//! candidates 4 and 5).
//!
//! - **The crash watcher** (`gpu_test/crashes.rs`, which only reads the logs)
//!   runs whenever Candela has tuned values on any card ([`tuned_anywhere`]:
//!   values applied by hand, a preset, a profile's preset, an applied tuning
//!   result, a change on trial, a search running), not only while the GPU
//!   stability test module is installed, so a driver reset puts stock back
//!   ([`super::stock_back`]) whether the module is installed or not. It starts
//!   before the values go on the card ([`writing`]) and stops once every
//!   card is at stock and the module isn't installed.
//! - **A driver installed or a card restarted** while tuned values are on it
//!   (a driver install puts the stock curve back without telling anyone, or
//!   starts the device again without removing it): every second the cards
//!   there and their driver's version (the GPU service's listing when one is
//!   fresh, else only those two questions: `candela_gpu::Service::presence`,
//!   which leaves a card that sleeps on Linux alone) are compared with the
//!   ones before. The driver's version changing, or the card gone from
//!   the readings and back, counts like a driver reset: stock goes back offset
//!   first and the page asks. A card gone for [`REOPEN_AFTER`] readings gets
//!   the drivers opened afresh, as a driver opened before a reinstall may not
//!   find it again.
//!
//! Nothing here writes to a card itself: stock goes back through
//! [`super::stock_back`].

use super::stock_back::{self, Event};
use crate::state::{AppState, lock};
use std::collections::BTreeSet;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Weak};
use std::time::Duration;

/// How often the cards are compared.
#[cfg(not(test))]
pub const TICK: Duration = Duration::from_secs(1);
#[cfg(test)]
pub const TICK: Duration = Duration::from_millis(20);
/// Readings a tuned card may be missing before the drivers are opened afresh
/// (5 s; the tests' fake drivers can't be opened twice, and tick faster).
#[cfg(not(test))]
pub const REOPEN_AFTER: u32 = 5;
#[cfg(test)]
pub const REOPEN_AFTER: u32 = 500;


/// What the last reading said of a tuned card.
#[derive(Clone, Debug, Default)]
pub struct Seen {
    driver: Option<String>,
    /// Readings in a row the card wasn't in.
    gone: u32,
}

/// Remembers the service's state, so code that only has a reference can start
/// the watcher (which keeps a weak one).
pub fn know(st: &Arc<AppState>) {
    let _ = st.gpu_tuning.me.set(Arc::downgrade(st));
}

fn arc(st: &AppState) -> Option<Arc<AppState>> {
    st.gpu_tuning.me.get().and_then(Weak::upgrade)
}

/// Whether Candela has tuned values on any card now, is about to write some,
/// or a search runs.
pub fn tuned_anywhere(st: &AppState) -> bool {
    st.gpu_tuning.writing.load(Ordering::SeqCst) > 0
        || !stock_back::applied_now(st).is_empty()
        || crate::gpu_tune::running_tune(st).is_some()
}

/// Values are being written to a card (a change, a preset, "Apply at start"):
/// while it lives the crash watcher runs (started before the write, so no
/// reset in between is missed) and the cards are followed. Dropped after the
/// write; the values on the card keep the watcher on from then.
pub struct Writing<'a>(&'a AppState);

impl Drop for Writing<'_> {
    fn drop(&mut self) {
        self.0.gpu_tuning.writing.fetch_sub(1, Ordering::SeqCst);
    }
}

/// See [`Writing`].
pub fn writing(st: &AppState) -> Writing<'_> {
    st.gpu_tuning.writing.fetch_add(1, Ordering::SeqCst);
    if let Some(arc) = arc(st) {
        crate::gpu_test::sync(&arc);
    }
    Writing(st)
}

/// Starts the thread that follows the tuned cards (once; it ends when no card
/// has tuned values).
pub fn follow(st: &Arc<AppState>) {
    if st.gpu_tuning.following.swap(true, Ordering::SeqCst) {
        return;
    }
    let weak = Arc::downgrade(st);
    let spawned = std::thread::Builder::new().name("gpu-watch".into()).spawn(move || run(&weak));
    if let Err(e) = spawned {
        st.gpu_tuning.following.store(false, Ordering::SeqCst);
        tracing::warn!("GPU: the tuned cards can't be followed: {e}");
    }
}

fn run(weak: &Weak<AppState>) {
    loop {
        std::thread::sleep(TICK);
        let Some(st) = weak.upgrade() else { return };
        if st.shutdown.load(Ordering::SeqCst) {
            st.gpu_tuning.following.store(false, Ordering::SeqCst);
            return;
        }
        if tuned_anywhere(&st) {
            tick(&st);
            continue;
        }
        // Every card at stock: the watcher stops unless the module keeps it.
        lock(&st.gpu_tuning.seen).clear();
        st.gpu_tuning.following.store(false, Ordering::SeqCst);
        crate::gpu_test::sync(&st);
        // Tuned values may have come meanwhile: then follow again.
        if tuned_anywhere(&st) {
            follow(&st);
        }
        return;
    }
}

/// One comparison of the tuned cards with the last reading.
pub fn tick(st: &Arc<AppState>) {
    let mut cards: BTreeSet<String> = stock_back::applied_now(st).into_keys().collect();
    cards.extend(lock(&st.gpu_tuning.trials).keys().cloned());
    if cards.is_empty() {
        lock(&st.gpu_tuning.seen).clear();
        return;
    }
    let present = st.gpu.presence(super::context(st));
    let mut events: Vec<(String, Event)> = Vec::new();
    let mut reopen = false;
    {
        let mut seen = lock(&st.gpu_tuning.seen);
        seen.retain(|id, _| cards.contains(id));
        for id in &cards {
            let now = present.iter().find(|(g, _)| g == id).map(|(_, driver)| driver);
            match (now, seen.get_mut(id)) {
                (Some(driver), Some(before)) => {
                    if before.gone > 0 {
                        events.push((id.clone(), Event::DeviceRestarted(format!(
                            "{} was gone from the driver's readings for {} s and came back (a device restart or a driver install)",
                            name_of(st, id),
                            u64::from(before.gone) * TICK.as_secs().max(1)
                        ))));
                    } else if let (Some(a), Some(b)) = (&before.driver, driver)
                        && a != b
                    {
                        events.push((id.clone(), Event::DriverInstalled(format!("{}: driver {a} → {b}", name_of(st, id)))));
                    }
                    *before = Seen { driver: driver.clone(), gone: 0 };
                }
                (Some(driver), None) => {
                    seen.insert(id.clone(), Seen { driver: driver.clone(), gone: 0 });
                }
                (None, Some(before)) => {
                    before.gone += 1;
                    reopen |= before.gone == REOPEN_AFTER;
                }
                // Never seen (saved values of a card that isn't in this PC):
                // nothing to compare.
                (None, None) => {}
            }
        }
    }
    if reopen && st.gpu.reopen() {
        tracing::warn!("GPU: a card with tuned values is gone from the readings: the drivers are opened afresh");
    }
    for (id, event) in events {
        tracing::warn!("GPU {id}: {}: treated like a driver reset", event_words(&event));
        stock_back::seen(st, Some(&id), event);
    }
}

/// The card's name as last read (from memory alone), else its id.
fn name_of(st: &AppState, id: &str) -> String {
    st.gpu
        .last_read(Duration::MAX)
        .and_then(|gpus| gpus.into_iter().find(|g| g.id == id))
        .map_or_else(|| id.to_string(), |g| g.name)
}

fn event_words(e: &Event) -> String {
    match e {
        Event::DriverInstalled(w) | Event::DeviceRestarted(w) => w.clone(),
        _ => String::new(),
    }
}

/// The cards Candela's tuned values are on, by GPU id, from memory alone: as the
/// thread that follows them saw them last. `None` while it can't be said (values are
/// being written, or a search tries some).
pub fn tuned_cards(st: &AppState) -> Option<BTreeSet<String>> {
    if st.gpu_tuning.writing.load(Ordering::SeqCst) > 0 {
        return None;
    }
    if !st.gpu_tuning.following.load(Ordering::SeqCst) {
        return Some(BTreeSet::new());
    }
    let seen: BTreeSet<String> = lock(&st.gpu_tuning.seen).keys().cloned().collect();
    (!seen.is_empty()).then_some(seen)
}

/// What was last seen of each tuned card, for the tests.
#[cfg(test)]
pub fn seen(st: &AppState) -> std::collections::BTreeMap<String, Option<String>> {
    lock(&st.gpu_tuning.seen).iter().map(|(k, v)| (k.clone(), v.driver.clone())).collect()
}


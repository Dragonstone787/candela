//! The graphics cards' fans through the [`Service`] ([`crate::fans`]).
//!
//! The service remembers every fan it gave a fixed speed until that fan is handed
//! back to its card, and hands them all back before it lets go of the drivers
//! (idle, or reopened for demo mode), so no fan is left at a fixed speed by a
//! driver Candela closed. The daemon hands them back too whenever it stops
//! managing them (`crates/candela-daemon/src/fans/gpu.rs`).

use super::{Inner, OpenBackends, Service};
use crate::backend::WriteError;
use crate::fans::{FanSpeed, GpuFans};
use crate::model::Context;
use crate::tuning::Refusal;
use std::sync::Arc;

/// Why a fan wasn't set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FanError {
    /// No GPU with that id has fans, or not that fan.
    NotFound(String),
    /// Refused before anything was written: administrator rights, experimental
    /// drivers, a card that can't, or a driver that refused before.
    Refused(Refusal),
    /// The driver didn't take it.
    Driver(WriteError),
}

impl std::fmt::Display for FanError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FanError::NotFound(m) => f.write_str(m),
            FanError::Refused(r) => f.write_str(r.message()),
            FanError::Driver(e) => write!(f, "{e}"),
        }
    }
}

impl Service {
    /// Every GPU's fans, read now (not cached: fan control reads them once a
    /// second while it needs them). Opens the drivers if they are closed.
    pub fn fans(self: &Arc<Self>, ctx: Context) -> Vec<GpuFans> {
        let cards = {
            let mut inner = self.lock();
            self.scan_fans(&mut inner, self.key(ctx))
        };
        self.watch_idle();
        cards
    }

    /// Like [`Service::fans`], but `None` at once while somebody else is in the
    /// drivers (a card being read or changed): a driver that hangs then isn't
    /// waited for.
    pub fn fans_unless_busy(self: &Arc<Self>, ctx: Context) -> Option<Vec<GpuFans>> {
        let cards = {
            let mut inner = self.try_lock()?;
            self.scan_fans(&mut inner, self.key(ctx))
        };
        self.watch_idle();
        Some(cards)
    }

    fn scan_fans(&self, inner: &mut Inner, key: super::OpenFor) -> Vec<GpuFans> {
        let open = self.backends(inner, key);
        let mut all = Vec::new();
        for (i, b) in open.backends.iter_mut().enumerate() {
            all.extend(b.read_fans().into_iter().map(|f| (i, f)));
        }
        let cards = all.iter().map(|(_, f)| f.clone()).collect();
        inner.fan_cards = all;
        cards
    }

    /// Sets fan `index` of GPU `id`, and returns what was set. A fixed speed is
    /// kept within the card's range in whole percent, and checked like any change
    /// (administrator rights, experimental drivers); handing back to the card's
    /// own control never is. Every fan given a fixed speed is remembered until it
    /// is handed back.
    pub fn set_fan(
        self: &Arc<Self>,
        id: &str,
        index: u32,
        speed: FanSpeed,
        ctx: Context,
    ) -> Result<FanSpeed, FanError> {
        let result = {
            let mut inner = self.lock();
            self.set_fan_locked(&mut inner, id, index, speed, ctx)
        };
        self.watch_idle();
        result
    }

    fn set_fan_locked(
        &self,
        inner: &mut Inner,
        id: &str,
        index: u32,
        speed: FanSpeed,
        ctx: Context,
    ) -> Result<FanSpeed, FanError> {
        self.backends(inner, self.key(ctx));
        if !inner.fan_cards.iter().any(|(_, c)| c.id == id) {
            self.scan_fans(inner, self.key(ctx));
        }
        let (owner, card) = inner
            .fan_cards
            .iter()
            .find(|(_, c)| c.id == id)
            .cloned()
            .ok_or_else(|| FanError::NotFound(format!("no GPU {id} with fans")))?;
        if !card.fans.iter().any(|f| f.index == index) {
            return Err(FanError::NotFound(format!(
                "{} has no fan {}",
                card.name,
                index + 1
            )));
        }
        let speed = match speed {
            FanSpeed::Percent(p) => {
                card.access(ctx).map_err(FanError::Refused)?;
                if let Some(why) = inner.fans_blocked.get(id) {
                    return Err(FanError::Refused(Refusal::Unavailable(format!(
                        "The driver refused the last change: {why}"
                    ))));
                }
                FanSpeed::Percent(card.clamp(p).round())
            }
            FanSpeed::Auto => FanSpeed::Auto,
        };
        let Some(open) = inner.open.as_mut() else {
            return Err(FanError::NotFound("the GPU drivers are closed".into()));
        };
        let key = (id.to_string(), index);
        match open.backends[owner].set_fan(id, index, speed) {
            Ok(()) => {
                match speed {
                    FanSpeed::Percent(p) => {
                        if self.held().insert(key) {
                            tracing::info!(
                                "{}, fan {}: set to {p} %; Candela runs it now",
                                card.name,
                                index + 1
                            );
                        }
                    }
                    FanSpeed::Auto => {
                        if self.held().remove(&key) {
                            tracing::info!(
                                "{}, fan {}: back under the card's own control",
                                card.name,
                                index + 1
                            );
                        }
                    }
                }
                Ok(speed)
            }
            Err(e) => {
                if matches!(speed, FanSpeed::Percent(_)) && e.blocks() {
                    inner.fans_blocked.insert(id.to_string(), e.to_string());
                }
                if matches!(e, WriteError::NotFound(_)) {
                    // Gone (unplugged, driver reset): read again next time.
                    inner.fan_cards.clear();
                }
                Err(FanError::Driver(e))
            }
        }
    }

    /// Hands every fan Candela gave a fixed speed back to its card's own
    /// control. Returns the fans that didn't take it, with the driver's answer
    /// (they stay remembered, to be tried again).
    pub fn hand_back_fans(&self) -> Vec<(String, u32, String)> {
        if self.held().is_empty() {
            return Vec::new();
        }
        let mut inner = self.lock();
        if inner.open.is_none() {
            let key = inner.last;
            self.backends(&mut inner, key);
        }
        self.release_held(&mut inner)
    }

    /// The fans Candela gave a fixed speed and hasn't handed back: (GPU id, fan).
    /// Never waits for a driver.
    pub fn held_fans(&self) -> Vec<(String, u32)> {
        self.held().iter().cloned().collect()
    }

    fn held(&self) -> std::sync::MutexGuard<'_, std::collections::BTreeSet<(String, u32)>> {
        self.held_fans.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Hands every remembered fan back through the open drivers (the GPU's own
    /// backend where known, else whichever knows the GPU).
    pub(super) fn release_held(&self, inner: &mut Inner) -> Vec<(String, u32, String)> {
        let held = self.held_fans();
        let mut failed = Vec::new();
        let Some(open) = inner.open.as_mut() else {
            return held
                .into_iter()
                .map(|(id, i)| (id, i, "the GPU drivers are closed".to_string()))
                .collect();
        };
        for (id, index) in held {
            let owner = inner
                .fan_cards
                .iter()
                .find(|(_, c)| c.id == id)
                .map(|(o, _)| *o);
            match auto_on(open, owner, &id, index) {
                Ok(()) => {
                    self.held().remove(&(id.clone(), index));
                    tracing::info!(
                        "Graphics card {id}, fan {}: handed back to the card",
                        index + 1
                    );
                }
                Err(e) => {
                    tracing::warn!(
                        "Graphics card {id}, fan {}: handing it back to the card failed: {e}",
                        index + 1
                    );
                    failed.push((id, index, e.to_string()));
                }
            }
        }
        failed
    }
}

fn auto_on(
    open: &mut OpenBackends,
    owner: Option<usize>,
    id: &str,
    index: u32,
) -> Result<(), WriteError> {
    if let Some(b) = owner.and_then(|o| open.backends.get_mut(o)) {
        return b.set_fan(id, index, FanSpeed::Auto);
    }
    let mut last = WriteError::NotFound(format!("no GPU {id}"));
    for b in open.backends.iter_mut() {
        match b.set_fan(id, index, FanSpeed::Auto) {
            Err(WriteError::NotFound(m)) => last = WriteError::NotFound(m),
            other => return other,
        }
    }
    Err(last)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::Opened;
    use crate::fake::{FakeBackend, FakeFans, FakeGpu, WriteLog};
    use crate::service::Opener;
    use std::sync::Mutex;
    use std::time::Duration;

    fn admin() -> Context {
        Context {
            elevated: Some(true),
            ..Context::default()
        }
    }

    /// A service over one fake backend with a 2-fan card, and that backend's log.
    fn service(idle: Duration) -> (Arc<Service>, WriteLog) {
        let mut gpu = FakeGpu::nvidia("nvml:GPU-1", "NVIDIA GeForce RTX 3090");
        gpu.live.temp_c = Some(45.0);
        let backend = FakeBackend::new(vec![gpu]).with_fans(FakeFans::new("nvml:GPU-1", 2, 30.0));
        let log = backend.log();
        let slot = Mutex::new(Some(backend));
        let opener: Opener = Box::new(move |_demo| Opened {
            backends: vec![Box::new(
                slot.lock()
                    .unwrap()
                    .take()
                    .unwrap_or_else(|| FakeBackend::new(Vec::new())),
            )],
            notes: Vec::new(),
        });
        (
            Service::with_timings(opener, idle, Duration::from_millis(500)),
            log,
        )
    }

    #[test]
    fn fixed_speeds_are_checked_remembered_and_handed_back() {
        let (svc, log) = service(Duration::from_secs(60));
        assert!(!svc.is_open());
        let cards = svc.fans(admin());
        assert_eq!(cards[0].fans.len(), 2);
        assert!(log.fan_sets().is_empty(), "reading sets nothing");

        // Kept in range, whole percent.
        assert_eq!(
            svc.set_fan("nvml:GPU-1", 0, FanSpeed::Percent(12.4), admin()),
            Ok(FanSpeed::Percent(30.0))
        );
        assert_eq!(
            svc.set_fan("nvml:GPU-1", 1, FanSpeed::Percent(66.6), admin()),
            Ok(FanSpeed::Percent(67.0))
        );
        assert_eq!(
            svc.held_fans(),
            [("nvml:GPU-1".to_string(), 0), ("nvml:GPU-1".to_string(), 1)]
        );
        // Without admin rights a fixed speed is refused before the driver hears of it.
        let user = Context {
            elevated: Some(false),
            ..admin()
        };
        assert!(matches!(
            svc.set_fan("nvml:GPU-1", 0, FanSpeed::Percent(50.0), user),
            Err(FanError::Refused(Refusal::NeedsAdmin(_)))
        ));
        assert!(matches!(
            svc.set_fan("nvml:GPU-1", 7, FanSpeed::Percent(50.0), admin()),
            Err(FanError::NotFound(_))
        ));
        assert!(matches!(
            svc.set_fan("nvml:GPU-9", 0, FanSpeed::Percent(50.0), admin()),
            Err(FanError::NotFound(_))
        ));
        assert_eq!(log.fan_sets().len(), 2);

        // Handing back is never refused, and forgets the fan.
        svc.set_fan("nvml:GPU-1", 0, FanSpeed::Auto, user).unwrap();
        assert_eq!(svc.held_fans(), [("nvml:GPU-1".to_string(), 1)]);
        assert!(svc.hand_back_fans().is_empty());
        assert!(svc.held_fans().is_empty());
        let cards = svc.fans(admin());
        assert!(cards[0].fans.iter().all(|f| f.auto == Some(true)));
    }

    /// Fan control asks every second which fans Candela holds: that never waits
    /// for a driver somebody else is in, nor does a look at the fans that may go
    /// without.
    #[test]
    fn the_held_fans_are_told_while_somebody_is_in_the_drivers() {
        let (svc, _log) = service(Duration::from_secs(60));
        svc.set_fan("nvml:GPU-1", 0, FanSpeed::Percent(80.0), admin())
            .unwrap();
        let in_driver = svc.lock();
        let (tx, rx) = std::sync::mpsc::channel();
        let other = Arc::clone(&svc);
        std::thread::spawn(move || {
            let _ = tx.send((other.held_fans(), other.fans_unless_busy(admin()).is_none()));
        });
        let told = rx.recv_timeout(Duration::from_secs(2));
        drop(in_driver);
        assert_eq!(told, Ok((vec![("nvml:GPU-1".to_string(), 0)], true)));
        assert!(svc.fans_unless_busy(admin()).is_some());
    }

    #[test]
    fn a_refusing_driver_blocks_fixed_speeds_and_failed_hand_backs_are_kept() {
        let (svc, log) = service(Duration::from_secs(60));
        svc.set_fan("nvml:GPU-1", 0, FanSpeed::Percent(50.0), admin())
            .unwrap();
        log.refuse_fans(Some(WriteError::NoPermission("root".into())));
        assert!(matches!(
            svc.set_fan("nvml:GPU-1", 1, FanSpeed::Percent(50.0), admin()),
            Err(FanError::Driver(WriteError::NoPermission(_)))
        ));
        // The driver isn't asked again this session.
        log.refuse_fans(None);
        assert!(matches!(
            svc.set_fan("nvml:GPU-1", 1, FanSpeed::Percent(50.0), admin()),
            Err(FanError::Refused(Refusal::Unavailable(_)))
        ));
        // A card that fell off the bus can't be handed back: remembered, tried again.
        log.lose_gpu("nvml:GPU-1", true);
        let failed = svc.hand_back_fans();
        assert_eq!(failed.len(), 1, "{failed:?}");
        assert_eq!(svc.held_fans().len(), 1);
        log.lose_gpu("nvml:GPU-1", false);
        assert!(svc.hand_back_fans().is_empty());
        assert!(svc.held_fans().is_empty());
    }

    #[test]
    fn closing_idle_drivers_hands_the_fans_back_first() {
        let (svc, log) = service(Duration::from_millis(40));
        svc.set_fan("nvml:GPU-1", 1, FanSpeed::Percent(80.0), admin())
            .unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while svc.is_open() {
            assert!(std::time::Instant::now() < deadline, "never closed");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(svc.held_fans().is_empty());
        assert_eq!(
            log.fan_sets().last(),
            Some(&("nvml:GPU-1".to_string(), 1, FanSpeed::Auto))
        );
    }

    #[test]
    fn reopening_for_demo_mode_hands_the_fans_back_first() {
        let (svc, log) = service(Duration::from_secs(60));
        svc.set_fan("nvml:GPU-1", 0, FanSpeed::Percent(80.0), admin())
            .unwrap();
        svc.fans(Context {
            demo: true,
            ..admin()
        });
        assert!(svc.held_fans().is_empty());
        assert_eq!(
            log.fan_sets().last(),
            Some(&("nvml:GPU-1".to_string(), 0, FanSpeed::Auto))
        );
    }
}

//! Corsair memory sticks the firmware's memory table lists that didn't answer at
//! detection (another program had the memory bus, see
//! `candela_smbus::corsair_dram`): looked for again a while later, less often
//! each time, for about half an hour ([`WAITS`]), without touching the sticks
//! that run (a look is reads only, about a second at most). Only when one answers now is the memory
//! bus looked at again as a whole (an automatic scan that opens its sticks again
//! together, as a user's scan does), so the kit comes back with every stick, in
//! the slots and with the options the user set (both are saved by stick).
//!
//! Not while a device on the memory bus is handed back or turned off: its bus is
//! left to the other program then. Not while the memory bus is paused (a game's
//! pause, PawnIO's setup): the look waits for it to end, uncounted.

use super::{DeviceManager, on_memory_bus};
use crate::config::Config;
use candela_smbus::corsair_dram::Missing;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// How long after detection the sticks are looked for again the first time.
pub const AFTER: Duration = Duration::from_secs(30);
/// The waits before each look, the first after detection: about half an hour in
/// all, as programs starting with Windows (iCUE, a board's own software, sensor
/// tools) can keep the memory bus busy for minutes.
pub const WAITS: [Duration; 8] = [
    AFTER,
    Duration::from_secs(30),
    Duration::from_secs(60),
    Duration::from_secs(120),
    Duration::from_secs(300),
    Duration::from_secs(300),
    Duration::from_secs(300),
    Duration::from_secs(600),
];

#[cfg(test)]
thread_local! {
    /// What [`memory_bus_paused`] says in tests, for the test's thread only (the
    /// real setting belongs to the whole process).
    pub(super) static PAUSED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether the memory bus is paused ([`candela_smbus::pause_memory_bus`]).
fn memory_bus_paused() -> bool {
    #[cfg(test)]
    return PAUSED.with(|p| p.get());
    #[cfg(not(test))]
    candela_smbus::bus::memory_bus_paused()
}

/// Sticks to look for again.
pub(super) struct RamRetry {
    missing: Missing,
    due: Instant,
    /// Looks done.
    looks: usize,
}

impl DeviceManager {
    /// What a scan's look at the memory bus found: sticks missing are looked for
    /// again [`AFTER`] a while; none missing forgets an earlier look still due.
    pub(super) fn ram_looked(&self, missing: Option<Missing>, now: Instant) {
        if let Some(m) = &missing {
            tracing::info!(
                "{}: {} of {} Corsair sticks answered; looking again in {} s",
                m.label(),
                m.found.len(),
                m.want,
                AFTER.as_secs()
            );
        }
        *self.ram_retry.lock().unwrap_or_else(|e| e.into_inner()) =
            missing.map(|missing| RamRetry { missing, due: now + WAITS[0], looks: 0 });
    }

    /// Whether missing sticks are due to be looked for again.
    pub fn ram_retry_due(&self, now: Instant) -> bool {
        self.ram_retry
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|r| r.due <= now)
    }

    /// Looks for the missing sticks again, if due (blocking: up to about a
    /// second). True when one answers now: the next scan, which the caller runs
    /// (automatic), opens the memory bus's sticks again with it. Otherwise the
    /// next look is the next of [`WAITS`] later, one look per wait in all.
    pub fn retry_ram(&self, cfg: &Config, now: Instant) -> bool {
        let taken = {
            let mut retry = self.ram_retry.lock().unwrap_or_else(|e| e.into_inner());
            match retry.as_ref() {
                Some(r) if r.due <= now => retry.take(),
                _ => None,
            }
        };
        let Some(mut r) = taken else {
            return false;
        };
        if memory_bus_paused() {
            tracing::info!("{}: the memory bus is paused; looking for the missing Corsair sticks later", r.missing.label());
            r.due = now + AFTER;
            *self.ram_retry.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
            return false;
        }
        let handed = self.handed().ids;
        // Devices turned off aren't listed: their ids say where they are.
        let ram = |id: &str| {
            let mut at = id.split(':');
            let driver = at.next().unwrap_or_default();
            [candela_smbus::corsair_dram::DRIVER, candela_smbus::dram_lighting::DRIVER].contains(&driver)
                && at.next() == Some(candela_smbus::RAM_BUS)
        };
        let left_alone = self.lock().iter().any(|d| on_memory_bus(d) && handed.contains(&d.info.id))
            || cfg.devices.iter().any(|(id, d)| !d.enabled && ram(id));
        if left_alone {
            tracing::info!("{}: not looking for the missing Corsair sticks, the memory bus is left to another program", r.missing.label());
            return false;
        }
        let found = r.missing.look();
        if !found.is_empty() {
            let at: Vec<String> = found.iter().map(|a| format!("0x{a:02X}")).collect();
            tracing::info!("{}: the Corsair sticks at {} answer now; opening the memory again", r.missing.label(), at.join(", "));
            self.ram_again.store(true, Ordering::SeqCst);
            return true;
        }
        r.looks += 1;
        let Some(wait) = WAITS.get(r.looks) else {
            tracing::info!(
                "{}: the missing Corsair sticks still don't answer after {} looks; a rescan looks again",
                r.missing.label(),
                WAITS.len()
            );
            return false;
        };
        tracing::info!(
            "{}: the missing Corsair sticks don't answer yet; looking again in {} s",
            r.missing.label(),
            wait.as_secs()
        );
        r.due = now + *wait;
        *self.ram_retry.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
        false
    }

    /// A scan is to look at the memory bus again (a missing stick answers now):
    /// taken by the scan.
    pub(super) fn take_ram_again(&self) -> bool {
        self.ram_again.swap(false, Ordering::SeqCst)
    }
}

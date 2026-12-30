//! Devices handed back (`crate::handback` decides what goes together and keeps
//! the list): each is let go of exactly as one turned off is ([`DeviceManager::stop_where`]:
//! its worker gives the managed fans their exit settings, then stops the device,
//! and ends, which closes it), and it stays listed and closed until it is taken
//! back. While its worker still lets go it shows as stopping, then as stopped and
//! off, whatever the worker said last. Scans leave it alone: detection skips its
//! interfaces and every interface of its physical device, under any path, and
//! hardware of the same model (and serial number, when it has one of its own) that
//! turns up while it is missing, which is it plugged in elsewhere ([`claim`]); the
//! Lian Li wireless controller and the motherboard's fan headers aren't looked at
//! while one of their devices is handed back, nor the bus of an SMBus device handed
//! back (probing them would talk to the hardware the maker's app drives); and what
//! is found of it anyway (an OpenRGB server lists it again) is dropped.
//!
//! Taken back, a device that isn't open again yet stays listed as reconnecting
//! (stopping while its old worker still lets go, whatever that worker says last):
//! a scan looks for it as soon as its old worker has ended (whatever its kind,
//! even an automatic one), and after that it is opened again as any device that
//! went away is, while its hardware is there (its maker's app may still hold it).

use super::{DeviceManager, DeviceSource, Ending, Health, Origin, WorkerState, lock_status, scan};
use crate::handback::{Handed, Model};
use candela_core::DeviceKind;
use std::collections::{BTreeSet, HashSet};
use std::time::{Duration, Instant};

/// Where a device sits, for telling what goes with it when it is handed back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceSeat {
    pub id: String,
    pub name: String,
    pub source: DeviceSource,
    /// The HID interface it holds (an AIO's lighting: the AIO's).
    pub path: Option<String>,
    /// The physical USB device of that interface, as the last scan saw it.
    pub key: Option<String>,
    /// One of the Lian Li wireless controller's clusters, which share its dongles.
    pub wireless: bool,
    /// A memory stick of an OpenRGB server: all those of one maker on it go
    /// together. Sticks on an SMBus each have an address of their own, and every
    /// transaction holds the bus (on Windows the global SMBus mutex), so each goes
    /// alone.
    pub group: Option<String>,
}

/// One HID interface as the last scan listed it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    pub vid: u16,
    pub pid: u16,
    pub serial: Option<String>,
    /// Its physical USB device, when known (`hid_util::usb_key`).
    pub usb: Option<String>,
}

impl Seen {
    pub(super) fn of(i: &scan::Iface) -> Self {
        Self {
            vid: i.vid,
            pid: i.pid,
            serial: i.serial.clone(),
            usb: i.usb.clone(),
        }
    }
}

/// The interfaces of hardware handed back that turned up under other paths: for
/// each HID model whose places are all gone, the interfaces of one physical device
/// of the same ids (and serial number, when the model has one) that nothing else
/// holds (`owned`); a model with a serial number of its own is found wherever it
/// is. The models move to where they were found. Returns the paths found.
pub(super) fn claim(
    models: &mut [Model],
    ifaces: &[scan::Iface],
    owned: &HashSet<String>,
) -> Vec<String> {
    let mut claimed: Vec<String> = Vec::new();
    for m in models.iter_mut().filter(|m| !m.bulk) {
        let here =
            |i: &scan::Iface| m.places.contains(&i.path) || (m.key.is_some() && i.usb == m.key);
        if m.serial.is_none() && ifaces.iter().any(here) {
            continue;
        }
        let same = |i: &scan::Iface| {
            (i.vid, i.pid) == (m.vid, m.pid)
                && !owned.contains(&i.path)
                && !claimed.contains(&i.path)
                && m.serial
                    .as_ref()
                    .is_none_or(|s| i.serial.as_ref() == Some(s))
        };
        let Some(first) = ifaces.iter().find(|i| same(i) && !here(i)) else {
            continue;
        };
        // Every interface of that physical device.
        let key = first.usb.clone();
        let paths: BTreeSet<String> = ifaces
            .iter()
            .filter(|i| same(i) && (i.path == first.path || (key.is_some() && i.usb == key)))
            .map(|i| i.path.clone())
            .collect();
        tracing::info!(
            "{:04x}:{:04x}, handed back, is plugged in elsewhere: it stays closed",
            m.vid,
            m.pid
        );
        claimed.extend(paths.iter().cloned());
        m.places = paths;
        m.key = key;
    }
    claimed
}

impl DeviceManager {
    /// What is handed back now.
    pub fn handed(&self) -> Handed {
        self.handed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Takes what a scan learnt about the hardware handed back (`crate::handback`
    /// gives it to the units after the scan): it keeps its new places closed.
    pub(super) fn learn(&self, models: &[Model]) {
        let mut handed = self.handed.lock().unwrap_or_else(|e| e.into_inner());
        for m in models {
            handed.paths.extend(m.places.iter().cloned());
            handed.keys.extend(m.key.iter().cloned());
        }
        handed.models = models.to_vec();
    }

    /// Hands back exactly the devices of `handed`, and keeps them closed with the
    /// hardware they held; any other device may be opened again by the next scan,
    /// and those taken back now are listed as reconnecting until they are. The
    /// running ones are stopped as turning them off stops them, waiting a bounded
    /// time ([`super::Timing::stop_wait`]). Returns the names of those still
    /// letting go.
    pub fn set_handed(&self, handed: Handed) -> Vec<String> {
        let ids = handed.ids.clone();
        let before = std::mem::replace(
            &mut *self.handed.lock().unwrap_or_else(|e| e.into_inner()),
            handed,
        );
        let back: BTreeSet<String> = before.ids.difference(&ids).cloned().collect();
        self.stop_where(|d| ids.contains(&d.info.id), Ending::Closed);
        let devices = self.lock();
        let mut returning = self.returning.lock().unwrap_or_else(|e| e.into_inner());
        returning.retain(|id, _| !ids.contains(id));
        for d in devices.iter() {
            if ids.contains(&d.info.id) && !d.running() {
                // Not "reconnecting" or "failed": nothing opens it until it is taken
                // back (and `snapshot` says so whatever its worker writes).
                let mut s = lock_status(&d.status);
                s.state = WorkerState::Stopped;
                s.health = Health::Off;
                s.error = None;
                s.retry_at = None;
                s.fps = 0.0;
            } else if back.contains(&d.info.id) && !d.running() {
                // Nothing runs it: reconnecting until a scan opens it again.
                let mut s = lock_status(&d.status);
                s.state = WorkerState::Stopped;
                s.health = Health::Reconnecting;
                s.error = None;
                s.retry_at = None;
                s.cycles = 0;
                s.fps = 0.0;
                returning.insert(d.info.id.clone(), false);
            }
        }
        drop(returning);
        drop(devices);
        self.stopping()
            .iter()
            .filter(|s| ids.contains(&s.id) && !s.thread.is_finished())
            .map(|s| s.name.clone())
            .collect()
    }

    /// The devices whose old worker hasn't ended yet, by id.
    pub(super) fn letting_go(&self) -> HashSet<String> {
        self.stopping()
            .iter()
            .filter(|s| !s.thread.is_finished())
            .map(|s| s.id.clone())
            .collect()
    }

    /// The devices taken back whose old worker has ended and that no scan has
    /// looked for since.
    pub(super) fn returning_due(&self) -> BTreeSet<String> {
        let letting_go = self.letting_go();
        self.returning
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|(id, looked)| !**looked && !letting_go.contains(*id))
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// After a scan: those of `due` it looked for are opened again as any device
    /// that went away is from now on; those open again (or no longer listed) are
    /// back.
    pub(super) fn looked_for(&self, due: &BTreeSet<String>) {
        let devices = self.lock();
        let mut returning = self.returning.lock().unwrap_or_else(|e| e.into_inner());
        returning.retain(|id, _| devices.iter().any(|d| d.info.id == *id && !d.running()));
        for (id, looked) in returning.iter_mut() {
            *looked |= due.contains(id);
        }
    }

    /// Whether a user's scan keeps device `id`, taken back and not open again,
    /// listed: while its old worker lets go, until a scan looked for it after
    /// that, and while its hardware is there (`present`, its maker's app may hold
    /// it).
    pub(super) fn keeps_returning(
        &self,
        id: &str,
        path: Option<&str>,
        present: Option<&HashSet<String>>,
        letting_go: &HashSet<String>,
    ) -> bool {
        let returning = self.returning.lock().unwrap_or_else(|e| e.into_inner());
        returning.get(id).is_some_and(|looked| {
            !looked
                || letting_go.contains(id)
                || matches!((path, present), (Some(p), Some(present)) if present.contains(p))
        })
    }

    /// Waits until the old workers of these devices have ended, or `deadline`.
    pub fn wait_let_go(&self, ids: &BTreeSet<String>, deadline: Instant) {
        while self.letting_go().iter().any(|id| ids.contains(id)) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        self.reap();
    }

    /// Every device listed, and where it sits.
    pub fn seats(&self) -> Vec<DeviceSeat> {
        let seen = self
            .memory
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .seen
            .clone();
        self.lock()
            .iter()
            .map(|d| {
                let path = d.origin.path().map(str::to_string);
                let group = (d.info.kind == DeviceKind::Memory)
                    .then(|| match &d.origin {
                        Origin::Openrgb { host, port } => Some(format!(
                            "openrgb {host}:{port}:{}",
                            d.info.vendor.to_lowercase()
                        )),
                        _ => None,
                    })
                    .flatten();
                DeviceSeat {
                    id: d.info.id.clone(),
                    name: d.info.name.clone(),
                    source: d.source,
                    key: path
                        .as_ref()
                        .and_then(|p| seen.get(p))
                        .and_then(|s| s.usb.clone()),
                    path,
                    wireless: d.origin == Origin::Wireless,
                    group,
                }
            })
            .collect()
    }

    /// The physical USB device a HID interface belongs to, as the last scan saw it
    /// (only when it was known exactly: `hid_util::usb_key`).
    pub fn physical_key(&self, path: &str) -> Option<String> {
        self.seen(path).and_then(|s| s.usb)
    }

    /// A HID interface as the last scan listed it.
    pub fn seen(&self, path: &str) -> Option<Seen> {
        self.memory
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .seen
            .get(path)
            .cloned()
    }

    /// The HID interfaces the last scan saw of these physical devices, by path.
    pub fn paths_of(&self, keys: &BTreeSet<String>) -> BTreeSet<String> {
        if keys.is_empty() {
            return BTreeSet::new();
        }
        let mem = self.memory.lock().unwrap_or_else(|e| e.into_inner());
        mem.seen
            .iter()
            .filter(|(_, s)| s.usb.as_ref().is_some_and(|k| keys.contains(k)))
            .map(|(p, _)| p.clone())
            .collect()
    }

    /// Records what a scan saw of a HID interface (tests).
    #[cfg(test)]
    pub(crate) fn remember(&self, path: &str, seen: Seen) {
        self.memory
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .seen
            .insert(path.to_string(), seen);
    }
}

#[cfg(test)]
mod tests;

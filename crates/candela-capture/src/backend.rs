//! Where live USB traffic comes from: Windows' own USB tracing (ETW), usbmon on
//! Linux. A [`Backend`] says whether it can capture ([`Status`]), lists the
//! connected devices (enumeration only) and starts a capture, which hands over
//! batches of events until it is stopped. Nothing runs between captures.
//!
//! [`Scripted`] replays given events, for tests and demonstrations.

use crate::devices::UsbDevice;
use crate::event::UsbEvent;
use crate::format::EtwSummary;
use crate::session::{Bystander, Target};
use serde::Serialize;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};

/// Event batches waiting for the session, at most; readers wait beyond (and the
/// capture driver's own buffer takes the rest).
pub const QUEUE: usize = 256;

/// A link to what is missing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Link {
    pub label: String,
    pub url: String,
}

/// Whether captures can be made, and if not what is missing.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Status {
    /// `"windows"`, `"linux"`, …
    pub platform: String,
    /// `"etw"` (Windows' USB tracing), `"usbmon"`, or none where Candela can't
    /// capture.
    pub method: Option<String>,
    /// A capture can be started now.
    pub ready: bool,
    /// What capturing needs is there: always on Windows (part of Windows),
    /// usbmon loaded on Linux.
    pub installed: Option<bool>,
    /// Windows must restart before captures work. Never since Windows' own
    /// tracing replaced USBPcap; kept for older pages.
    pub restart_needed: bool,
    /// Whether Candela has the rights a capture needs (administrator on Windows,
    /// root on Linux).
    pub rights: Option<bool>,
    /// The one command that gives Candela the rights it lacks, for a copy button
    /// (Linux: read access to the usbmon devices until the next start).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// The capture devices found (`/dev/usbmon2`); none on Windows.
    pub interfaces: Vec<String>,
    /// What is missing, in words.
    pub problem: Option<String>,
    pub links: Vec<Link>,
}

/// What a capture source has to say when it stops.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stopped {
    /// For the capture's notes: errors, what was left out.
    pub notes: Vec<String>,
    /// Windows' USB tracing: what was asked for and what came (the capture's
    /// `etw`).
    pub etw: Option<EtwSummary>,
}

impl From<Vec<String>> for Stopped {
    fn from(notes: Vec<String>) -> Self {
        Self { notes, etw: None }
    }
}

/// A running capture.
pub struct LiveCapture {
    /// The capture document's `source`.
    pub source: &'static str,
    /// Batches of events, in order per bus.
    pub events: Receiver<Vec<UsbEvent>>,
    /// The selected devices: where they are, and what their descriptors say.
    pub targets: Vec<Target>,
    /// The other devices on the captured buses.
    pub bystanders: Vec<Bystander>,
    pub notes: Vec<String>,
    /// Transfers of other devices the source dropped itself, before they became
    /// events (Windows' USB tracing sees every device): only counted, and added to
    /// the capture's `dropped.other_devices`.
    pub others: Arc<AtomicU64>,
    stop: Option<Box<dyn FnOnce() -> Stopped + Send>>,
}

impl LiveCapture {
    pub fn new(
        source: &'static str,
        events: Receiver<Vec<UsbEvent>>,
        targets: Vec<Target>,
        bystanders: Vec<Bystander>,
        stop: Box<dyn FnOnce() -> Stopped + Send>,
    ) -> Self {
        Self {
            source,
            events,
            targets,
            bystanders,
            notes: Vec::new(),
            others: Arc::default(),
            stop: Some(stop),
        }
    }

    /// How many other devices' transfers the source dropped since the last call.
    pub fn take_others(&self) -> u64 {
        self.others.swap(0, Ordering::Relaxed)
    }

    /// Stops the readers and closes the capture devices; returns what they had
    /// to say (errors, and how Windows' USB tracing went). Events already handed
    /// over stay in `events`. Stopping twice does nothing.
    pub fn stop(&mut self) -> Stopped {
        self.stop.take().map(|f| f()).unwrap_or_default()
    }
}

impl Drop for LiveCapture {
    fn drop(&mut self) {
        if let Some(f) = self.stop.take() {
            let _ = f();
        }
    }
}

/// A source of live USB traffic.
pub trait Backend: Send + Sync {
    /// Whether captures can be made (opens nothing).
    fn status(&self) -> Status;
    /// The connected devices (opens nothing).
    fn devices(&self) -> Result<Vec<UsbDevice>, String>;
    /// Starts capturing the buses `targets` are on; only their traffic is kept
    /// later (the session filters).
    fn start(&self, targets: &[UsbDevice]) -> Result<LiveCapture, String>;
}

/// No live capture: on platforms without one, or when this run mustn't look at
/// USB devices (`--no-hid`).
pub struct Unavailable {
    pub reason: String,
}

impl Backend for Unavailable {
    fn status(&self) -> Status {
        Status {
            platform: std::env::consts::OS.into(),
            problem: Some(self.reason.clone()),
            ..Default::default()
        }
    }

    fn devices(&self) -> Result<Vec<UsbDevice>, String> {
        Err(self.reason.clone())
    }

    fn start(&self, _targets: &[UsbDevice]) -> Result<LiveCapture, String> {
        Err(self.reason.clone())
    }
}

/// This platform's backend.
pub fn system() -> Arc<dyn Backend> {
    #[cfg(windows)]
    {
        Arc::new(crate::windows::Etw)
    }
    #[cfg(target_os = "linux")]
    {
        Arc::new(crate::linux::Usbmon)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        Arc::new(Unavailable {
            reason: "device capture works on Windows (its own USB tracing) and Linux (usbmon)"
                .into(),
        })
    }
}

/// A backend that lists given devices and, once started, hands over given event
/// batches (then nothing until stopped), or what the caller sends meanwhile
/// ([`Scripted::fed`]).
pub struct Scripted {
    pub status: Status,
    pub devices: Vec<UsbDevice>,
    /// Which bus each device's events come on, and its address there, by device id.
    pub places: Vec<(String, u16, u16)>,
    pub batches: Vec<Vec<UsbEvent>>,
    /// What a capture says when it stops.
    pub stopped: Stopped,
    /// Events the caller sends while the first capture runs.
    feed: std::sync::Mutex<Option<Receiver<Vec<UsbEvent>>>>,
}

impl Scripted {
    /// Ready, with these devices and batches; device `i` sits on bus 1 at address
    /// `i + 1`.
    pub fn new(devices: Vec<UsbDevice>, batches: Vec<Vec<UsbEvent>>) -> Self {
        let places = devices
            .iter()
            .enumerate()
            .map(|(i, d)| (d.id.clone(), 1, (i + 1) as u16))
            .collect();
        Self {
            status: Status {
                platform: std::env::consts::OS.into(),
                method: Some("scripted".into()),
                ready: true,
                installed: Some(true),
                rights: Some(true),
                ..Default::default()
            },
            devices,
            places,
            batches,
            stopped: Stopped::default(),
            feed: std::sync::Mutex::new(None),
        }
    }

    /// Like [`Scripted::new`], but the first capture hands over what is sent to
    /// the returned sender while it runs.
    pub fn fed(devices: Vec<UsbDevice>) -> (Self, SyncSender<Vec<UsbEvent>>) {
        let (tx, rx) = sync_channel(QUEUE);
        let s = Self::new(devices, Vec::new());
        *s.feed.lock().unwrap_or_else(|e| e.into_inner()) = Some(rx);
        (s, tx)
    }
}

impl Backend for Scripted {
    fn status(&self) -> Status {
        self.status.clone()
    }

    fn devices(&self) -> Result<Vec<UsbDevice>, String> {
        Ok(self.devices.clone())
    }

    fn start(&self, targets: &[UsbDevice]) -> Result<LiveCapture, String> {
        let place = |id: &str| {
            self.places
                .iter()
                .find(|(d, ..)| d == id)
                .map(|(_, b, a)| (*b, *a))
        };
        let mut chosen = Vec::new();
        for t in targets {
            let (bus, address) = place(&t.id).ok_or_else(|| format!("no device {}", t.id))?;
            chosen.push(Target {
                device: t.capture_device(),
                bus,
                address,
            });
        }
        let bystanders = self
            .devices
            .iter()
            .filter(|d| !targets.iter().any(|t| t.id == d.id))
            .filter_map(|d| {
                place(&d.id).map(|(bus, address)| Bystander {
                    bus,
                    address,
                    vid: d.vid,
                    pid: d.pid,
                })
            })
            .collect();
        let stopped = self.stopped.clone();
        if let Some(rx) = self.feed.lock().unwrap_or_else(|e| e.into_inner()).take() {
            return Ok(LiveCapture::new(
                "scripted",
                rx,
                chosen,
                bystanders,
                Box::new(move || stopped),
            ));
        }
        let (tx, rx): (SyncSender<Vec<UsbEvent>>, Receiver<Vec<UsbEvent>>) =
            sync_channel(QUEUE.max(self.batches.len()));
        for b in &self.batches {
            let _ = tx.send(b.clone());
        }
        // The sender lives until stop, like a reader thread would.
        Ok(LiveCapture::new(
            "scripted",
            rx,
            chosen,
            bystanders,
            Box::new(move || {
                drop(tx);
                stopped
            }),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripted_captures_hand_over_their_events() {
        let dev = UsbDevice {
            id: "0cf2:a102@001-4".into(),
            vid: 0x0cf2,
            pid: 0xa102,
            ..Default::default()
        };
        let other = UsbDevice {
            id: "046d:c31c@001-5".into(),
            vid: 0x046d,
            pid: 0xc31c,
            ..Default::default()
        };
        let b = Scripted::new(vec![dev.clone(), other], vec![vec![], vec![]]);
        assert!(b.status().ready);
        assert_eq!(b.devices().unwrap().len(), 2);
        let mut live = b.start(&[dev]).unwrap();
        assert_eq!((live.targets[0].bus, live.targets[0].address), (1, 1));
        assert_eq!(
            live.bystanders,
            [Bystander {
                bus: 1,
                address: 2,
                vid: 0x046d,
                pid: 0xc31c
            }]
        );
        live.others.fetch_add(3, Ordering::Relaxed);
        assert_eq!((live.take_others(), live.take_others()), (3, 0));
        assert_eq!(live.stop(), Stopped::default());
        assert_eq!(
            live.events.try_iter().count(),
            2,
            "what was handed over stays"
        );
        assert_eq!(live.stop(), Stopped::default());
        assert_eq!(Stopped::from(vec!["n".to_string()]).notes, ["n"]);
        let none = Unavailable {
            reason: "no".into(),
        };
        assert!(none.devices().is_err() && none.start(&[]).is_err());
        assert_eq!(none.status().problem.as_deref(), Some("no"));
    }
}

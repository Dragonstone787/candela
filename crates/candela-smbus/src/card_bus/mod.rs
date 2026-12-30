//! NVIDIA's I²C calls in a process of their own (Windows; "card bus" in the code).
//!
//! Every `NvAPI_I2CReadEx` and `NvAPI_I2CWriteEx` opens a graphics handle
//! (`D3DKMT_HANDLE`) for each graphics adapter of the PC and closes only the card's.
//! Nothing but the process's end gives the others back: not `NvAPI_Unload`, nor
//! unloading the library. A process can have 2^24 of them. After that every opening
//! of NVAPI, DXGI and Direct3D in it fails: the card's lighting, the list of monitors
//! and the capture of the screen. The lighting of an ASUS card makes two calls per LED,
//! up to ten times a second, so that took some hours. (Measured on an RTX 3090 with two
//! other adapters: exactly 2 handles per call. The documented `NvAPI_I2CRead`
//! leaves none, but doesn't reach the port the lighting is on.)
//!
//! So the service never makes these calls. It starts the same program once more
//! (`candela --card-bus`) when a card's port is first opened, and that process loads
//! NVAPI, takes sequences of transactions on its stdin and answers on its stdout
//! ([`protocol`], [`helper`]). After [`CALLS_PER_PROCESS`] calls a fresh one takes over
//! ([`client`]), and Windows takes back everything the old one had open.
//!
//! - **Not part of it**: the port's lock and the mutex other programs share
//!   ([`crate::ports`]) stay with the service, held around the whole request; so do the
//!   checks of what may go to which address ([`crate::bus::SharedBus`]).
//! - **When it hangs or dies**: the caller gets an error in time, the process is ended
//!   and another started. No sequence is sent twice, and none is sent before the process
//!   that had the one before is gone. See [`client`].
//! - **Its end**: with its last user (no card's port is open any more), at the service's
//!   end ([`end`]), and otherwise when its stdin closes, which happens however the
//!   service ends. It is in a job of the service's as well, which Windows ends with it.
//! - **Not started** while the session ends or Setup works on the files (`may_start` of
//!   [`use_a_process`]), and never outside the service: a short command such as
//!   `candela probe astral` calls NVAPI itself.
//! - NVIDIA's lighting zones ([`crate::nvidia_illumination`]) and the monitor
//!   ([`crate::nvapi_monitor`]) stay in the service: their reads leave nothing.

pub mod client;
pub mod helper;
pub mod protocol;
#[cfg(any(windows, test))]
mod start;
#[cfg(all(test, windows))]
mod measuring;
#[cfg(test)]
mod tests;

use crate::bus::{Bus, Op, Reply};
use candela_core::DeviceResult;
use client::{Client, Launch, Limits, Status};
use protocol::{Card, Failure};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;

/// The option the service starts the process with (not for people).
pub const ARG: &str = "--card-bus";

/// Calls after which a fresh process takes over. With three adapters it has left 100,000
/// handles behind then, 0.6 % of what it can have, and with nine adapters still only
/// 2.4 %. A table that full costs the kernel about 5 MB and didn't make the calls slower
/// (measured up to 810,000 handles); starting the next process takes about 20 ms. At the
/// busiest lighting that is once every few minutes, with nothing but the pins of a Power
/// Detector+ read once or twice a day.
pub const CALLS_PER_PROCESS: u64 = 50_000;

/// See [`Limits`].
pub const LIMITS: Limits =
    Limits { answer: Duration::from_secs(4), start: Duration::from_secs(15), calls: CALLS_PER_PROCESS };
const _: () = assert!(LIMITS.answer.as_millis() < crate::bus::DEFAULT_TIMEOUT.as_millis());

/// How the service starts its process; unset, NVAPI is called in this one.
#[cfg_attr(not(windows), allow(dead_code))]
static LAUNCH: OnceLock<Launch> = OnceLock::new();
/// The process's client, while any card's port is open.
static CLIENT: Mutex<Weak<Client>> = Mutex::new(Weak::new());

fn client() -> Option<Arc<Client>> {
    CLIENT.lock().unwrap_or_else(|e| e.into_inner()).upgrade()
}

/// The client the ports share, made for the first one; `None` without
/// [`use_a_process`].
#[cfg_attr(not(windows), allow(dead_code))]
fn shared() -> Option<Arc<Client>> {
    let launch = LAUNCH.get()?;
    let mut held = CLIENT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(client) = held.upgrade() {
        return Some(client);
    }
    let client = Arc::new(Client::new(Arc::clone(launch), LIMITS));
    *held = Arc::downgrade(&client);
    Some(client)
}

/// For the service, before it opens any device: from now on NVIDIA's I²C calls run in a
/// process of their own. `may_start` says why none may be started now.
#[cfg(windows)]
pub fn use_a_process(may_start: fn() -> Result<(), String>) {
    let launch: Launch = Arc::new(move || {
        may_start()?;
        let program = std::env::current_exe().map_err(|e| format!("this program's file isn't known: {e}"))?;
        start::start(&program, &[ARG])
    });
    let _ = LAUNCH.set(launch);
}

/// The process the service started for these calls, if there is one: for the problem
/// report.
pub fn status() -> Option<Status> {
    client().map(|c| c.status())
}

/// For the service's end: ends the process, and waits a moment for it to be gone, so
/// the program file is free. None is started after.
pub fn end() {
    if let Some(client) = client() {
        client.end(Duration::from_secs(2));
    }
}

/// `card`'s I²C port through the process.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
struct Remote {
    client: Arc<Client>,
    card: Card,
    label: String,
    speed: u32,
    lost: Option<String>,
}

impl Bus for Remote {
    fn describe(&self) -> String {
        self.label.clone()
    }

    fn execute(&mut self, op: &Op) -> DeviceResult<Reply> {
        let mut replies = self.execute_all(std::slice::from_ref(op))?;
        replies.pop().ok_or_else(|| candela_core::DeviceError::Protocol("the bus returned no reply".into()))
    }

    fn execute_all(&mut self, ops: &[Op]) -> DeviceResult<Vec<Reply>> {
        self.client.run(self.card, self.speed, ops).map_err(|failure| {
            if let Failure::Disconnected(why) = &failure {
                self.lost.clone_from(why);
            }
            failure.error()
        })
    }

    fn lost_because(&self) -> Option<String> {
        self.lost.clone()
    }
}

/// `gpu`'s I²C port, at `speed` (an `NV_I2C_SPEED`): through the process in the
/// service, which is started here if it doesn't run, else through `api` itself.
#[cfg(windows)]
pub(crate) fn port(
    api: &Arc<crate::nvapi::win::Api>,
    gpu: &crate::nvapi::library::Gpu,
    label: String,
    speed: u32,
) -> Box<dyn Bus> {
    match shared() {
        Some(client) => {
            client.warm_up();
            let card = Card { index: gpu.index, ids: gpu.ids, address: gpu.address };
            Box::new(Remote { client, card, label, speed, lost: None })
        }
        None => {
            let port = crate::nvapi::win::Port::new(Arc::clone(api), gpu.handle);
            Box::new(crate::nvapi::NvapiBus::new(port, label).with_speed(speed))
        }
    }
}

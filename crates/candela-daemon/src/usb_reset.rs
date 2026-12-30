//! Resetting the USB connection of a Corsair Lighting Node Pro that stopped taking
//! commands (Windows only).
//!
//! The hub hangs now and then (three logs so far; why isn't known, see
//! `corsair_lighting_node.rs` in candela-drivers): it takes no more output reports,
//! and opening it again doesn't help. Only its USB connection starting again does, or
//! a power cut. So Candela starts it again itself:
//!
//! 1. **The port**: `IOCTL_USB_HUB_CYCLE_PORT` to the hub it is plugged into, which
//!    "power-cycles the port", for callers with administrator rights on Windows 8 and
//!    later (<https://learn.microsoft.com/windows-hardware/drivers/ddi/usbioctl/ni-usbioctl-ioctl_usb_hub_cycle_port>).
//!    Windows sees the device go and come back, as with a replug.
//! 2. **The device**, when Windows doesn't take that, or it didn't help the time
//!    before: this one device removed and set up again (`CM_Query_And_Remove_SubTree`,
//!    `CM_Setup_DevNode`), Microsoft's own "Restart device"
//!    (<https://learn.microsoft.com/windows-hardware/drivers/install/porting-from-setupapi-to-cfgmgr32>).
//!    `pnputil /restart-device`, which offers the same, is what brought a hung Lighting
//!    Node Core back for others (docs/protocols/corsair-lighting-node.md, 8.5).
//!
//! Whether either brings this hub back is only known once it hangs again on a real PC.
//!
//! # Only this one device
//!
//! - Only the ids of [`UNITS`]: the Lighting Node Pro, on its own or in a case. Not the
//!   Commander Pros: fans hang on them, and one that hung can't be asked whether.
//! - Only the very unit that hung, by the instance id of the USB device behind the HID
//!   interface Candela drove. The port is taken from Windows' device tree and must
//!   prove to be the unit's ([`check_port`]): the hub must report the unit's ids and the
//!   unit's driver key there, and no hub. Any doubt, and nothing is done at all.
//!
//! # When
//!
//! With administrator rights Candela does it by itself, a moment after the hang, at most
//! [`MAX_AUTO`] times in [`AUTO_WINDOW`]; then it leaves the hub as before (the message
//! says what the user can do, and it is opened again now and then). Without them
//! nothing happens by itself: the device's page has a Reset (`POST
//! /api/devices/{id}/usb-reset`), which runs `candela.exe --usb-reset <instance id>`
//! through the usual Windows prompt ([`HELPER_ARG`]), as `usb_power.rs` does.
//!
//! The rules are plain code over the [`Usb`] trait, tested everywhere with a fake;
//! Windows' calls are in `usb_reset/win.rs`. Elsewhere nothing applies (`usb_reset:
//! null`).

use crate::devices::{DeviceSnapshot, Health, Hung, WorkerState};
use crate::state::{AppState, lock};
use candela_core::DeviceInfo;
use serde_json::{Value as Json, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

#[cfg(windows)]
pub mod win;

/// The devices whose USB connection Candela resets (see the module docs).
pub const UNITS: [(u16, u16); 2] = [(0x1b1c, 0x0c0b), (0x1b1c, 0x1d04)];

/// `candela.exe --usb-reset INSTANCE [device]`: the one-shot helper the service runs
/// with administrator rights (Windows asks first) when it hasn't them.
#[cfg_attr(not(windows), allow(dead_code))]
pub const HELPER_ARG: &str = "--usb-reset";

/// How long after a hang the first reset waits.
const MOMENT: Duration = Duration::from_secs(2);
/// Resets Candela does by itself for one device within [`AUTO_WINDOW`].
pub const MAX_AUTO: usize = 3;
pub const AUTO_WINDOW: Duration = Duration::from_secs(3600);
/// How long the device may take to be back after a reset, and to be opened after
/// that, before the reset counts as no help.
const BACK_WITHIN: Duration = Duration::from_secs(10);
const OPEN_WITHIN: Duration = Duration::from_secs(30);

/// A way of resetting (see the module docs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Port,
    Device,
}

impl Way {
    fn text(self) -> &'static str {
        match self {
            Way::Port => "USB port reset",
            Way::Device => "USB device restarted",
        }
    }
}

/// Why nothing was reset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResetError {
    /// The Windows prompt for administrator rights was declined.
    Declined,
    /// Not surely the right device or port: nothing was done.
    Doubt(String),
    /// Windows refused.
    Failed(String),
}

impl std::fmt::Display for ResetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Declined => f.write_str("the administrator rights were declined"),
            Self::Doubt(e) | Self::Failed(e) => f.write_str(e),
        }
    }
}

/// Where Windows' device tree says a device is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub hub: String,
    pub port: u32,
    /// Its driver key, one for each device instance.
    pub driver_key: String,
}

/// What a hub says is on one of its ports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OnPort {
    pub ids: (u16, u16),
    pub is_hub: bool,
    pub connected: bool,
    pub driver_key: String,
}

/// Windows' side.
pub trait Usb: Send + Sync {
    /// The instance id of the USB device behind the HID interface at `path`.
    fn instance_of(&self, path: &str) -> Option<String>;
    /// Whether the device is there now.
    fn present(&self, instance: &str) -> bool;
    /// Where it is, from the device tree.
    fn place(&self, instance: &str) -> Result<Place, String>;
    /// What is on port `port` of `hub`, asked from the hub.
    fn on_port(&self, hub: &str, port: u32) -> Result<OnPort, String>;
    /// Power-cycles the port.
    fn cycle(&self, hub: &str, port: u32) -> Result<(), String>;
    /// Removes the device from the tree and sets it up again.
    fn restart(&self, instance: &str) -> Result<(), String>;
}

/// The ids of `instance` (`USB\VID_1B1C&PID_0C0B\<unit>`) when it is a USB device of
/// [`UNITS`] itself: no interface of one, no hub, and nothing that could mean anything
/// else on a command line.
pub fn unit_ids(instance: &str) -> Option<(u16, u16)> {
    let plain = |c: char| c.is_ascii_alphanumeric() || "\\&_-.{}#".contains(c);
    if instance.len() > 200 || !instance.chars().all(plain) {
        return None;
    }
    let mut parts = instance.split('\\');
    let (bus, device, unit) = (parts.next()?, parts.next()?, parts.next()?);
    if !bus.eq_ignore_ascii_case("USB") || unit.is_empty() || parts.next().is_some() {
        return None;
    }
    UNITS.into_iter().find(|&id| device.eq_ignore_ascii_case(&crate::usb_power::device_key(id)))
}

/// Whether what the hub reports on the port is the unit itself.
fn check_port(ids: (u16, u16), place: &Place, seen: &OnPort) -> Result<(), String> {
    if !seen.connected || seen.is_hub || seen.ids != ids {
        return Err("another device is on the port Windows names for it".into());
    }
    if place.driver_key.is_empty() || !place.driver_key.eq_ignore_ascii_case(&seen.driver_key) {
        return Err("the hub names another unit on the port Windows names for it".into());
    }
    Ok(())
}

/// Resets the USB connection of the unit `instance`, starting with `way`; returns the
/// way it was done.
pub fn reset(usb: &dyn Usb, instance: &str, way: Way) -> Result<Way, ResetError> {
    let ids = unit_ids(instance)
        .ok_or_else(|| ResetError::Doubt("it isn't a device whose USB connection Candela resets".into()))?;
    if !usb.present(instance) {
        return Err(ResetError::Doubt("it isn't on USB now".into()));
    }
    if way == Way::Port {
        let place = usb.place(instance).map_err(ResetError::Doubt)?;
        // A hub that can't be asked can't be told to cycle a port either.
        match usb.on_port(&place.hub, place.port) {
            Ok(seen) => {
                check_port(ids, &place, &seen).map_err(ResetError::Doubt)?;
                match usb.cycle(&place.hub, place.port) {
                    Ok(()) => return Ok(Way::Port),
                    Err(e) => tracing::info!("USB port reset: {e}; the device is restarted instead"),
                }
            }
            Err(e) => tracing::info!("USB port reset: its hub can't be asked ({e}); the device is restarted instead"),
        }
    }
    usb.restart(instance).map(|()| Way::Device).map_err(ResetError::Failed)
}

/// How long a USB_NODE_CONNECTION_INFORMATION_EX is without its pipes.
const INFO_LEN: usize = 35;

/// What the hub's two answers say of `port`: a USB_NODE_CONNECTION_INFORMATION_EX (`info`)
/// and a USB_NODE_CONNECTION_DRIVERKEY_NAME (`key`), both without padding: the port,
/// the device descriptor (its ids at 8 and 10), at 24 whether it is a hub, at 31 the
/// connection's state (1: connected); the port, a length and the name.
/// <https://learn.microsoft.com/windows-hardware/drivers/ddi/usbioctl/ns-usbioctl-_usb_node_connection_information_ex>
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn parse_port(port: u32, info: &[u8], key: &[u8]) -> Option<OnPort> {
    let u16_at = |at: usize| u16::from_le_bytes([info[at], info[at + 1]]);
    let u32_of = |b: &[u8], at: usize| u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
    if info.len() < INFO_LEN || key.len() <= 8 || u32_of(info, 0) != port || u32_of(key, 0) != port {
        return None;
    }
    let name: Vec<u16> =
        key[8..].chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).take_while(|&c| c != 0).collect();
    Some(OnPort {
        ids: (u16_at(12), u16_at(14)),
        is_hub: info[24] != 0,
        connected: u32_of(info, 31) == 1,
        driver_key: String::from_utf16_lossy(&name),
    })
}

/// The helper's exit codes (none is 0, which Windows also gives when it says nothing).
const EXIT_PORT: i32 = 9;
const EXIT_DEVICE: i32 = 10;
const EXIT_DOUBT: i32 = 11;
const EXIT_FAILED: i32 = 12;

/// What the helper does with its arguments. It checks everything itself.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn helper(usb: &dyn Usb, args: &[String]) -> i32 {
    let way = match args.get(1).map(String::as_str) {
        None => Way::Port,
        Some("device") => Way::Device,
        Some(_) => return EXIT_DOUBT,
    };
    match reset(usb, args.first().map_or("", String::as_str), way) {
        Ok(Way::Port) => EXIT_PORT,
        Ok(Way::Device) => EXIT_DEVICE,
        Err(ResetError::Doubt(e)) => {
            eprintln!("error: {e}");
            EXIT_DOUBT
        }
        Err(e) => {
            eprintln!("error: {e}");
            EXIT_FAILED
        }
    }
}

/// What the helper's exit code says.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn helper_result(code: i32) -> Result<Way, ResetError> {
    match code {
        EXIT_PORT => Ok(Way::Port),
        EXIT_DEVICE => Ok(Way::Device),
        EXIT_DOUBT => Err(ResetError::Doubt("Candela couldn't be sure of its USB port".into())),
        c => Err(ResetError::Failed(format!("Windows didn't reset it (exit code {c})"))),
    }
}

/// `candela.exe --usb-reset INSTANCE [device]`, run with administrator rights.
#[cfg(windows)]
pub fn helper_command(args: &[String]) -> i32 {
    helper(&win::Windows, args)
}

/// Runs the helper with administrator rights (Windows asks first).
pub type Elevate = Box<dyn Fn(&str, Way) -> Result<Way, ResetError> + Send + Sync>;

/// A reset that was done, until the device is opened again and shows whether it helped.
#[derive(Clone, Copy, Debug)]
struct Done {
    at: Instant,
    way: Way,
    /// The device's count of reconnects then: a higher one means it was opened since.
    reconnects: u32,
}

/// What Candela knows of one device.
#[derive(Debug, Default)]
struct Unit {
    /// When it was seen hung, until it runs again, and that time for the user.
    hung: Option<(Instant, String)>,
    /// The driver's message of the hang.
    note: String,
    /// The resets Candela did by itself lately.
    auto: Vec<Instant>,
    done: Option<Done>,
    /// A reset runs now.
    busy: bool,
    /// Not again by itself until it runs: a reset failed.
    failed: Option<String>,
}

/// What to do for a device that hung.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Wait,
    Reset(Way),
    /// Candela hasn't the rights: the user can.
    Ask,
    /// Reset often enough lately, or resetting failed.
    Leave,
}

impl Unit {
    /// The way of the next reset: the other one when the last didn't help.
    fn way(&self) -> Way {
        match self.done {
            Some(Done { way: Way::Port, .. }) => Way::Device,
            _ => Way::Port,
        }
    }

    /// What to do at `now` for the hung device, opened again `reconnects` times so far.
    fn step(&mut self, now: Instant, reconnects: u32, elevated: bool) -> Step {
        let Some((since, _)) = &self.hung else { return Step::Wait };
        if self.busy || now.saturating_duration_since(*since) < MOMENT {
            return Step::Wait;
        }
        // Still to be opened after the last reset.
        if self.done.is_some_and(|d| d.reconnects == reconnects && now.saturating_duration_since(d.at) < OPEN_WITHIN) {
            return Step::Wait;
        }
        if self.failed.is_some() {
            return Step::Leave;
        }
        if !elevated {
            return Step::Ask;
        }
        self.auto.retain(|&t| now.saturating_duration_since(t) < AUTO_WINDOW);
        if self.auto.len() >= MAX_AUTO {
            return Step::Leave;
        }
        Step::Reset(self.way())
    }

    /// The message while it hangs.
    fn text(&self, step: Step) -> String {
        let at = self.hung.as_ref().map_or("", |(_, at)| at);
        let note = &self.note;
        if self.busy {
            return format!("It stopped answering at {at}; Candela resets its USB connection.");
        }
        match step {
            Step::Wait if self.done.is_some() => {
                format!("It stopped answering at {at}; its USB connection was reset, and Candela opens it again.")
            }
            Step::Wait | Step::Reset(_) => note.clone(),
            Step::Ask => format!("{note} It stopped at {at}: Reset starts its USB connection again."),
            Step::Leave => match &self.failed {
                Some(why) => format!("{note} It stopped at {at}, and Candela couldn't reset its USB connection: {why}."),
                None => format!("{note} It stopped at {at}. Candela reset it {MAX_AUTO} times in the last hour and leaves it now."),
            },
        }
    }
}

/// The service's side.
pub struct UsbReset {
    /// `None` where the feature doesn't apply (elsewhere than Windows).
    usb: Option<Box<dyn Usb>>,
    /// This process has administrator rights.
    elevated: bool,
    elevate: Elevate,
    units: Mutex<HashMap<String, Unit>>,
    /// Resets since Candela started.
    count: AtomicU32,
}

impl Default for UsbReset {
    /// Windows' calls on Windows; elsewhere nothing applies.
    fn default() -> Self {
        #[cfg(windows)]
        {
            Self::with(Some(Box::new(win::Windows)), crate::winctl::is_admin() == Some(true), Box::new(win::elevate))
        }
        #[cfg(not(windows))]
        {
            Self::with(None, false, Box::new(|_, _| Err(ResetError::Failed("Windows only".into()))))
        }
    }
}

/// Why the user's Reset wasn't done.
#[derive(Debug, PartialEq)]
pub enum ByHand {
    /// Not a device it applies to here, or not hung now.
    NotNow(&'static str),
    Error(ResetError),
}

impl UsbReset {
    pub fn with(usb: Option<Box<dyn Usb>>, elevated: bool, elevate: Elevate) -> Self {
        Self { usb, elevated, elevate, units: Mutex::default(), count: AtomicU32::new(0) }
    }

    /// Whether a device's USB connection can be reset here.
    fn applies(&self, info: &DeviceInfo) -> bool {
        self.usb.is_some() && crate::usb_power::hub_of(info).is_some_and(|id| UNITS.contains(&id))
    }

    /// A device's `usb_reset`: `{"automatic": bool, "running": bool}` for one of
    /// [`UNITS`] on Windows, else `null`.
    pub fn view(&self, d: &DeviceSnapshot) -> Json {
        if !self.applies(&d.info) {
            return Json::Null;
        }
        let running = lock(&self.units).get(&d.info.id).is_some_and(|u| u.busy);
        json!({ "automatic": self.elevated, "running": running })
    }

    /// Looks at one device: what to do for it now. Notes a hang and the end of one.
    fn look_at(&self, state: &AppState, d: &DeviceSnapshot, now: Instant) -> Step {
        let mut units = lock(&self.units);
        let hung = d.status.health == Health::NotAnswering;
        if !hung {
            if d.status.health == Health::Connected
                && d.status.state == WorkerState::Running
                && let Some(u) = units.get_mut(&d.info.id).filter(|u| !u.busy)
            {
                let was = u.hung.take();
                u.failed = None;
                if let (Some((_, at)), Some(done)) = (was, u.done.take()) {
                    let text = format!("stopped answering at {at}, {}, works again", done.way.text());
                    tracing::info!("{}: {text}", d.said());
                    state.devices.note_recovered(&d.info.id, &text);
                }
            }
            return Step::Wait;
        }
        let u = units.entry(d.info.id.clone()).or_default();
        if u.hung.is_none() {
            let at = crate::gamelog::timestamp(SystemTime::now());
            // `2026-12-08 21:04:02.315`: the time to the minute.
            u.hung = Some((now, at.get(11..16).unwrap_or(&at).to_string()));
            u.note = d.status.error.clone().unwrap_or_default();
        }
        let step = u.step(now, d.status.reconnects, self.elevated);
        state.devices.note_hung(&d.info.id, &u.text(step));
        step
    }

    /// Resets one hung device, waits for it to be back and has it opened again.
    /// Blocks for up to [`BACK_WITHIN`], or as long as the Windows prompt is open.
    fn run(&self, state: &AppState, id: &str, way: Option<Way>, auto: bool) -> Result<Way, ByHand> {
        let usb = self.usb.as_deref().ok_or(ByHand::NotNow("it can't be reset here"))?;
        let mut units = lock(&self.units);
        let u = units.entry(id.to_string()).or_default();
        if u.busy {
            return Err(ByHand::NotNow("it is being reset already"));
        }
        // From here on nothing opens it until `reset_over`.
        let Some(Hung { path, name, reconnects }) = state.devices.begin_reset(id) else {
            return Err(ByHand::NotNow("it isn't hung now"));
        };
        u.busy = true;
        u.failed = None;
        let way = way.unwrap_or_else(|| u.way());
        if auto {
            u.auto.push(Instant::now());
        }
        let lately = u.auto.len();
        state.devices.note_hung(id, &u.text(Step::Wait));
        drop(units);

        // Whatever happens here, the device is opened again and the unit free.
        let over = Over { reset: self, state, id };
        let by = if auto { "automatic" } else { "asked for" };
        tracing::info!("{name}: resetting its USB connection ({by})");
        let result = match usb.instance_of(&path).filter(|i| unit_ids(i).is_some()) {
            None => Err(ResetError::Doubt("Windows doesn't say which USB device it is".into())),
            Some(instance) => {
                let done = if self.elevated { reset(usb, &instance, way) } else { (self.elevate)(&instance, way) };
                if done.is_ok() {
                    wait_back(usb, &instance);
                }
                done
            }
        };
        let count = self.count.fetch_add(u32::from(result.is_ok()), Ordering::SeqCst) + u32::from(result.is_ok());
        let mut units = lock(&self.units);
        let u = units.entry(id.to_string()).or_default();
        match &result {
            Ok(way) => {
                u.done = Some(Done { at: Instant::now(), way: *way, reconnects });
                tracing::info!("{name}: {}; it is opened again", way.text());
                tracing::debug!(
                    "USB resets since Candela started: {count}; {name}: {lately} by itself in the last hour"
                );
            }
            Err(e) => {
                tracing::warn!("{name}: its USB connection wasn't reset: {e}");
                // Declined: the user can still press it.
                if *e != ResetError::Declined {
                    u.failed = Some(e.to_string());
                }
            }
        }
        drop(units);
        drop(over);
        result.map_err(ByHand::Error)
    }

    /// The user's Reset.
    pub fn by_hand(&self, state: &AppState, info: &DeviceInfo) -> Result<Way, ByHand> {
        if !self.applies(info) {
            return Err(ByHand::NotNow("its USB connection can't be reset here"));
        }
        self.run(state, &info.id, None, false)
    }
}

/// Ends a reset however it ended: the unit is free, and its device may be opened.
struct Over<'a> {
    reset: &'a UsbReset,
    state: &'a AppState,
    id: &'a str,
}

impl Drop for Over<'_> {
    fn drop(&mut self) {
        if let Some(u) = lock(&self.reset.units).get_mut(self.id) {
            u.busy = false;
        }
        let worked = lock(&self.reset.units).get(self.id).is_some_and(|u| u.done.is_some() && u.failed.is_none());
        self.state.devices.reset_over(self.id, worked);
        crate::hotplug::devices_changed();
    }
}

/// Waits until the device is back, at most [`BACK_WITHIN`]: first a moment for it to
/// go, and one more for its HID interface once it is there.
fn wait_back(usb: &dyn Usb, instance: &str) {
    let pause = if cfg!(test) { Duration::from_millis(1) } else { Duration::from_millis(1000) };
    let until = Instant::now() + BACK_WITHIN;
    std::thread::sleep(pause);
    while !usb.present(instance) && Instant::now() < until {
        std::thread::sleep(pause / 4);
    }
    std::thread::sleep(pause);
}

/// One look at the devices, every few seconds (the presence check, `hotplug.rs`):
/// notes hangs, resets what is due on a thread of its own.
pub fn look(state: &Arc<AppState>) {
    let me = &state.usb_reset;
    if me.usb.is_none() {
        return;
    }
    let now = Instant::now();
    for d in state.devices.snapshot() {
        if !me.applies(&d.info) || d.handed_back || d.paused || d.held || !lock(&state.config).device(&d.info.id).enabled {
            continue;
        }
        let Step::Reset(way) = me.look_at(state, &d, now) else { continue };
        let (st, id) = (Arc::clone(state), d.info.id.clone());
        let started = std::thread::Builder::new().name("usb-reset".into()).spawn(move || {
            if let Err(ByHand::NotNow(why)) = st.usb_reset.run(&st, &id, Some(way), true) {
                tracing::debug!("USB reset: {why}");
            }
        });
        if let Err(e) = started {
            tracing::warn!("cannot start the USB reset: {e}");
        }
    }
}

#[cfg(test)]
pub mod tests;

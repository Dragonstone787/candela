//! HyperX headsets that the HyperHeadset port ([`crate::hyperx_headset`]) doesn't
//! open: the Cloud Alpha 2 Wireless (through its base station), the wired Cloud
//! Alpha S control box, the wired Cloud III, and the Cloud Core Wireless and Cloud
//! Stinger Core Wireless dongles.
//!
//! **Experimental**, untested on real hardware. Built from the clean-room
//! description `docs/protocols/hyperx-headsets.md` alone (section numbers below
//! are that file's). It shares no code and no USB id with the port: the protocols
//! are unrelated (four of them, one per kind of device below), and section 2.3
//! lists the port's ids, which a test keeps out of [`SUPPORTED`].
//!
//! # What each model does
//!
//! - **Cloud Alpha 2 Wireless** ([`alpha2`]): 64-byte output reports to the base
//!   station's controller, answered on its interrupt pipe among other programs'
//!   replies. Candela reads whether the headset is linked, the battery (with its
//!   temperature and voltage), the audio block (sidetone, its level, the game/chat
//!   dial and the active EQ preset) and streams the dial ring's 21 LEDs. Sidetone
//!   and its level are written back in the audio block, read just before, with
//!   nothing but those two bytes changed.
//! - **Cloud Alpha S** ([`alpha_s`]): output report 06 with replies fetched as
//!   input report 06. The status (sidetone, microphone mute, the game/chat
//!   balance) and the sidetone toggle, sent only after a status read shows it is
//!   needed.
//! - **Cloud III (wired)** ([`cloud3`]): feature report 20. Sidetone on/off and its
//!   level, read back with a read command, half a second's wait and the feature
//!   report.
//! - **Cloud Core Wireless and Cloud Stinger Core Wireless** ([`dongle`]): two
//!   fixed feature-report requests (the battery, and on the Stinger whether the
//!   headset is on), polled until the dongle has a fresh answer. The Stinger's
//!   power and microphone-mute reports. Nothing is ever written.
//!
//! # Rules every model keeps
//!
//! - A setting is written only when the user changes it, never at open or when
//!   the headset comes back: every setting is an `on_device` option, read from the
//!   headset. Section 1 makes the Cloud III's two settings plain options that are
//!   sent again at every open, but the project lead's rule is that these headsets
//!   are written only on the user's change (question 16), so they are read back
//!   instead, as the description allows.
//! - A slider sends at most one write every half second, and its last value.
//! - Every packet passes the model's allow-list ([`protocol`]) right before the
//!   only write of its port; everything section 11 forbids is refused there (and
//!   the tests prove it).
//! - While Candela is paused, nothing goes out; a change the user makes then, or
//!   while a wireless headset is away, is refused, not queued.

use crate::SupportedDevice;
use crate::descriptors::Opened;
use crate::hid_util;
use candela_core::sensor::{SensorKind, SensorReading};
use candela_core::{DeviceError, DeviceInfo, DeviceKind, DeviceOption, OPTION_GROUP_AUDIO};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub mod alpha2;
pub mod alpha_s;
pub mod cloud3;
pub mod dongle;
pub mod protocol;
#[cfg(test)]
mod tests;

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "hyperx_cloud";

/// Which of the description's protocols a model speaks (its variants A, S, W and
/// D, the dongles split in two).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    Alpha2,
    AlphaS,
    Cloud3,
    Core,
    Stinger,
}

const fn entry(
    name: &'static str,
    (vid, pid): (u16, u16),
    interface: i32,
    usage: Option<(u16, u16)>,
    collection: Option<u8>,
) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: "HyperX",
        name,
        vid,
        pid: Some(pid),
        interface: Some(interface),
        usage_page: match usage {
            Some((page, _)) => Some(page),
            None => None,
        },
        usage: match usage {
            Some((_, u)) => Some(u),
            None => None,
        },
        collection,
        experimental: true,
    }
}

/// The headsets, by exact vendor and product id (section 2.1; vendors 0951 and
/// 03F0 are shared with many other products, so never a vendor alone), each with
/// the interface and collection the description names. The Cloud III's second
/// and third ids are opened only where interface 3 has the `01C0:0001`
/// collection, which the usage match makes sure of.
pub const SUPPORTED: &[SupportedDevice] = &[
    entry("Cloud Alpha 2 Wireless", (0x03F0, 0x08BE), 2, Some((0xFF13, 0xFF00)), None),
    entry("Cloud Alpha S", (0x0951, 0x16ED), 5, Some((0xFF13, 0x0001)), None),
    entry("Cloud III", (0x03F0, 0x089D), 3, Some((0x01C0, 0x0001)), None),
    entry("Cloud III", (0x03F0, 0x03CC), 3, Some((0x01C0, 0x0001)), None),
    entry("Cloud III", (0x03F0, 0x0ACE), 3, Some((0x01C0, 0x0001)), None),
    entry("Cloud Core Wireless", (0x0951, 0x173F), 3, Some((0xFF00, 0x0001)), None),
    // The sources don't name the collection's usage, only that it is the third.
    entry("Cloud Stinger Core Wireless", (0x0951, 0x170B), 3, None, Some(3)),
];

/// The model a USB id pair is.
pub fn model_of(vid: u16, pid: u16) -> Option<Model> {
    Some(match (vid, pid) {
        (0x03F0, 0x08BE) => Model::Alpha2,
        (0x0951, 0x16ED) => Model::AlphaS,
        (0x03F0, 0x089D | 0x03CC | 0x0ACE) => Model::Cloud3,
        (0x0951, 0x173F) => Model::Core,
        (0x0951, 0x170B) => Model::Stinger,
        _ => return None,
    })
}

/// Pauses and waits of the description's section 8; tests use none.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Timing {
    /// Alpha 2: the longest wait for a reply.
    reply: Duration,
    /// Alpha 2: the least gap between two writes, except within a ring frame.
    gap: Duration,
    /// Alpha S: before the first fetch of a reply.
    first_fetch: Duration,
    /// Alpha S: between two fetches.
    fetch_every: Duration,
    /// Alpha S: between the retries of a refused write.
    retry: Duration,
    /// Cloud III: between a read command and its answer.
    read_wait: Duration,
    /// Dongles: between two polls for an answer.
    poll_every: Duration,
}

impl Timing {
    pub(crate) const REAL: Timing = Timing {
        reply: Duration::from_secs(1),
        gap: Duration::from_millis(5),
        first_fetch: Duration::from_millis(20),
        fetch_every: Duration::from_millis(10),
        retry: Duration::from_millis(50),
        read_wait: Duration::from_millis(500),
        poll_every: Duration::from_millis(5),
    };
}

fn pause(d: Duration) {
    if !d.is_zero() {
        std::thread::sleep(d);
    }
}

fn millis(d: Duration) -> i32 {
    d.as_millis().min(i32::MAX as u128) as i32
}

/// Time source for the debounce and the periodic reads; tests swap in a manual
/// clock.
#[derive(Clone, Default)]
pub(crate) struct Clock(Option<Arc<Mutex<Instant>>>);

impl Clock {
    fn now(&self) -> Instant {
        match &self.0 {
            Some(t) => *t.lock().unwrap_or_else(|e| e.into_inner()),
            None => Instant::now(),
        }
    }
}

/// A change goes out at most this often per setting while the user moves a
/// slider (section 1).
const SETTLE: Duration = Duration::from_millis(500);
/// Battery reads, while the headset is there (sections 7.1 and 7.4).
const BATTERY_EVERY: Duration = Duration::from_secs(60);

/// What `set_option` answers while the headset is away; nothing is kept.
const AWAY: &str = "The headset is off or out of range: switch it on and change this again";
/// What `set_option` answers while Candela doesn't drive the headset.
const PAUSED: &str = "Candela doesn't drive this headset now (paused): resume it to change this";
const NOTE_NGENUITY: &str = "HyperX NGENUITY must not run at the same time: it talks to the \
    headset too, and overwrites what Candela sets.";
const NOTE_EXPERIMENTAL: &str = "Not yet tried on this headset: settings are changed only when you \
    change them, and only those Candela can read back.";
/// The note of a device a rule opened ([`Meta::settings`] off).
const NOTE_RULE: &str = "Opened by a device rule: Candela offers and changes none of its settings.";
/// What `set_option` answers on a device a rule opened.
const RULE_NO_SETTINGS: &str = "A device rule opened this device: Candela changes none of its settings";

/// The option keys, as other headsets' drivers name them.
const KEY_SIDETONE: &str = "sidetone";
const KEY_LEVEL: &str = "sidetone_level";

fn sidetone_option(value: Option<bool>) -> DeviceOption {
    DeviceOption::boolean(
        KEY_SIDETONE,
        "Sidetone",
        "Plays your microphone in the headset, so you hear your own voice.",
        false,
        false,
    )
    .in_group(OPTION_GROUP_AUDIO)
    .on_device(value.map(Value::from))
}

fn level_option(max: u8, help: &str, value: Option<u8>) -> DeviceOption {
    let mid = f64::from(max / 2);
    let range = (0.0, f64::from(max), 1.0);
    DeviceOption::number(KEY_LEVEL, "Sidetone level", help, range, "", mid, mid)
        .in_group(OPTION_GROUP_AUDIO)
        .on_device(value.map(Value::from))
}

/// Checks a user's value for the sidetone options: a bool, or a level from 0 to
/// `max`.
fn checked(key: &str, value: &Value, max: Option<u8>) -> Result<Value, DeviceError> {
    match (key, max) {
        (KEY_SIDETONE, _) => sidetone_option(None).check(value),
        (KEY_LEVEL, Some(max)) => {
            let v = level_option(max, "", None).check(value)?;
            Ok(Value::from(v.as_f64().unwrap_or(0.0).round() as u64))
        }
        _ => Err(DeviceError::Unsupported(format!("no option {key}"))),
    }
}

/// The user's changes that wait to go out: one write per setting at most every
/// [`SETTLE`], always with the last value.
#[derive(Default)]
struct Changes {
    pending: BTreeMap<&'static str, Value>,
    last_sent: BTreeMap<&'static str, Instant>,
}

impl Changes {
    fn put(&mut self, key: &'static str, value: Value) {
        self.pending.insert(key, value);
    }

    /// The changes that may go out now; they count as sent.
    fn due(&mut self, now: Instant) -> Vec<(&'static str, Value)> {
        let due: Vec<&'static str> = self
            .pending
            .keys()
            .copied()
            .filter(|k| self.last_sent.get(k).is_none_or(|&at| now >= at + SETTLE))
            .collect();
        due.into_iter()
            .filter_map(|k| {
                self.last_sent.insert(k, now);
                self.pending.remove(k).map(|v| (k, v))
            })
            .collect()
    }

    fn clear(&mut self) {
        self.pending.clear();
    }
}

/// The option key as the driver's own `'static` name.
fn key_of(key: &str) -> Option<&'static str> {
    [KEY_SIDETONE, KEY_LEVEL].into_iter().find(|&k| k == key)
}

/// Where the headset was found.
pub(crate) struct Meta {
    pub(crate) id: String,
    pub(crate) location: String,
    pub(crate) serial: Option<String>,
    /// Whether its settings are offered and written: not on a device a rule
    /// opened ([`own_ids`]), a variant nobody checked.
    pub(crate) settings: bool,
}

fn device_info(meta: Meta, name: &str) -> DeviceInfo {
    DeviceInfo {
        id: meta.id,
        name: format!("HyperX {name}"),
        vendor: "HyperX".into(),
        kind: DeviceKind::Headset,
        driver: DRIVER.into(),
        location: meta.location,
        serial: meta.serial,
        firmware: None,
        product: None,
    }
}

fn reading(
    info: &DeviceInfo,
    suffix: &str,
    kind: SensorKind,
    label: &str,
    value: f64,
) -> SensorReading {
    SensorReading::new(format!("{}/{suffix}", info.id), info.name.clone(), kind, label, value)
}

fn flag(info: &DeviceInfo, suffix: &str, label: &str, on: bool) -> SensorReading {
    reading(info, suffix, SensorKind::Other, label, f64::from(u8::from(on)))
}

/// Where a headset was found. The wired Cloud III's serial number is twelve
/// zeros for every unit (section 2.1), so it is told apart by its USB port.
fn meta_of(info: &hidapi::DeviceInfo) -> Meta {
    let serial = info
        .serial_number()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.chars().all(|c| c == '0'))
        .map(String::from);
    Meta {
        id: if serial.is_some() {
            hid_util::device_id(DRIVER, info)
        } else {
            hid_util::port_id(DRIVER, info)
        },
        location: info.path().to_string_lossy().into_owned(),
        serial,
        settings: true,
    }
}

/// Whether a device with ids `vid`:`pid` is the one `entry` names: else a device
/// rule opened it as that headset, and it gets no settings.
fn own_ids(vid: u16, pid: u16, entry: &SupportedDevice) -> bool {
    (vid, pid) == (entry.vid, entry.pid.unwrap_or(pid))
}

/// What [`open`] makes of a device with the real ids `vid`:`pid` that `entry`
/// matched, by its own checks before anything is opened: `None`, refused; else
/// whether settings are offered and written (`crate::rules`' table of drivers
/// with settings).
#[cfg(test)]
pub(crate) fn settings_for(vid: u16, pid: u16, entry: &SupportedDevice) -> Option<bool> {
    model_of(entry.vid, entry.pid.unwrap_or(pid))?;
    Some(own_ids(vid, pid, entry))
}

/// Opens one matched HID interface.
pub fn open(
    api: &hidapi::HidApi,
    info: &hidapi::DeviceInfo,
    entry: &'static SupportedDevice,
) -> Opened {
    // The entry's ids decide the model: a device rule opens a new id as the
    // headset it names.
    let pid = entry.pid.unwrap_or(info.product_id());
    let Some(model) = model_of(entry.vid, pid) else {
        let why = format!("no HyperX headset of this driver with id {:04x}:{pid:04x}", entry.vid);
        return (Err(why), Vec::new());
    };
    let mut meta = meta_of(info);
    meta.settings = own_ids(info.vendor_id(), info.product_id(), entry);
    if model == Model::Stinger
        && let Some(battery) = dongle::kernel_battery(info)
    {
        // Linux's hid-hyperx-stinger has the dongle: nothing is sent (section 12).
        let d = dongle::Dongle::<hid_util::HidHandle>::with_kernel(battery, meta, Clock::default());
        return (Ok(Box::new(d)), Vec::new());
    }
    let dev = match hid_util::open_device(api, info) {
        Ok(d) => d,
        Err(e) => return (Err(e), Vec::new()),
    };
    type Boxed = Box<dyn candela_core::Device>;
    let (timing, clock) = (Timing::REAL, Clock::default());
    let opened: Result<Boxed, DeviceError> = match model {
        Model::Alpha2 => {
            alpha2::Alpha2::connect(dev, meta, timing, clock).map(|d| Box::new(d) as Boxed)
        }
        Model::AlphaS => {
            let io = hid_util::with_input_reports(dev, info);
            alpha_s::AlphaS::connect(io, meta, timing, clock).map(|d| Box::new(d) as Boxed)
        }
        Model::Cloud3 => {
            cloud3::Cloud3::connect(dev, meta, timing, clock).map(|d| Box::new(d) as Boxed)
        }
        Model::Core | Model::Stinger => {
            let stinger = model == Model::Stinger;
            dongle::Dongle::connect(dev, stinger, meta, timing, clock).map(|d| Box::new(d) as Boxed)
        }
    };
    (opened.map_err(|e| e.to_string()), Vec::new())
}

//! The ASTRO A50 wireless headset (generation 4) through its base station: the
//! audio settings the base station applies at once, the battery and the
//! headset's status.
//!
//! **Experimental**, untested on real hardware. The protocol is ported from
//! eh-fifty (<https://github.com/tdryer/eh-fifty>, commit
//! 57066cc9f6ae2d2d7277a65d5f946d8044c4bf58), a Python library for the A50 Gen 4
//! written by reverse engineering and tested on Linux: `eh_fifty.py` (the device,
//! its requests and replies; see [`protocol`]) and the protocol section of its
//! `README.md`. eh-fifty's licence:
//!
//! ```text
//! MIT License
//!
//! Copyright (c) 2022 Tom Dryer
//!
//! Permission is hereby granted, free of charge, to any person obtaining a copy
//! of this software and associated documentation files (the "Software"), to deal
//! in the Software without restriction, including without limitation the rights
//! to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
//! copies of the Software, and to permit persons to whom the Software is
//! furnished to do so, subject to the following conditions:
//!
//! The above copyright notice and this permission notice shall be included in all
//! copies or substantial portions of the Software.
//!
//! THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
//! IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
//! FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
//! AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
//! LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
//! OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
//! SOFTWARE.
//! ```
//!
//! # The hardware
//!
//! The base station (`9886:002c` in PC mode) takes requests on its USB interface
//! 6 and answers each with one report (see [`protocol`]). eh-fifty reaches that
//! interface through libusb, taking it from the kernel's driver; Candela opens it
//! as the HID interface that kernel driver serves (an assumption: eh-fifty doesn't
//! say which driver it takes the interface from). How a request goes out follows
//! the interface's report descriptor ([`Framing`]); on Windows the collection that
//! declares report 2 is opened. In console mode (`9886:002b`) the base station is
//! recognised and left alone.
//!
//! # What Candela does
//!
//! - **Settings, live**: the microphone level, the sidetone, the noise gate, the
//!   alert volume and the active equaliser preset are plain options
//!   ([`OPTION_GROUP_AUDIO`]): the base station applies them at once, as eh-fifty
//!   sets them, and forgets them when it is unplugged. The service sends the
//!   user's values at every open; Candela keeps the last value it was given for
//!   each and sends them again whenever the headset comes back (on, or in its
//!   dock, after being neither). It sends only values the user chose, never one it
//!   read. While the headset is off or out of range, a setting the base station
//!   can't pass on fails with a message saying so, and goes out when the headset
//!   is back.
//! - **Status**: the battery and its charging ([`Device::battery`]), and the
//!   game/voice balance, whether the headset is on and whether it is docked
//!   ([`Device::sensor_readings`]), read every 5 seconds while Candela runs (the
//!   battery every minute).
//! - **Read only**: the equaliser presets' names, gains and bands, and the
//!   firmware of the base station and the headset, shown in the notes.
//!
//! # Nothing is saved
//!
//! Every report passes [`protocol::allowed`] right before it is written: the
//! requests above, in range, and nothing else. eh-fifty's save, which writes the
//! active values over the ones the base station keeps, is never sent, nor are its
//! preset edits, the microphone EQ, the default balance, the auto shut-off and
//! brightness, or the stream port's mix (see [`protocol`]). Nothing goes out when
//! Candela stops: like eh-fifty, it leaves the base station with the last values
//! it was given, until it is unplugged and comes back with the ones it keeps.
//!
//! # Guesses
//!
//! - A reply may take up to a second: eh-fifty waits three, for its save, which
//!   takes over two and Candela never sends.
//! - eh-fifty resets the USB device after a request that got no reply, against
//!   "garbage" in the replies after it. Candela never resets the base station; it
//!   reads away the reports waiting before each request instead, and takes a
//!   reply only when it answers the request (those that repeat their request must
//!   repeat this one).

use crate::SupportedDevice;
use crate::descriptors::Opened;
use crate::hid_lamparray::descriptor::{self, Field, Kind};
use crate::hid_util::{self, HidIo, classify};
use candela_core::device::Battery;
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceOption, DeviceResult,
    OPTION_GROUP_AUDIO, OutputMode, Resend, Rgb, SensorKind, SensorReading, SleepLighting,
    ZoneInfo,
};
use hidapi::HidApi;
use protocol::{Answer, Band, HeadsetStatus, ImageHeader, Request, Slider};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

mod protocol;
#[cfg(test)]
mod tests;

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "astro";

const VENDOR: &str = "ASTRO Gaming";
const VID: u16 = 0x9886;
/// The base station in PC mode, the one eh-fifty drives.
const PID_PC: u16 = 0x002C;
/// The base station in console mode: recognised, never opened.
const PID_CONSOLE: u16 = 0x002B;
/// The interface eh-fifty talks to.
const INTERFACE: i32 = 6;

const fn base(pid: u16, name: &'static str, interface: Option<i32>) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: VENDOR,
        name,
        vid: VID,
        pid: Some(pid),
        interface,
        usage_page: None,
        usage: None,
        collection: None,
        experimental: true,
    }
}

/// Devices handled by this driver.
pub const SUPPORTED: &[SupportedDevice] = &[
    base(PID_PC, "A50 base station (Gen 4)", Some(INTERFACE)),
    base(PID_CONSOLE, "A50 base station (Gen 4), console mode", None),
];

/// What Candela does with an entry, for the lists of supported devices
/// ([`crate::listed`]): nothing with the base station in console mode.
pub(crate) fn driven(pid: u16) -> crate::listing::Driven {
    if pid == PID_CONSOLE { crate::listing::Driven::Not } else { crate::listing::Driven::All }
}

/// How long a reply may take (see the module docs).
const REPLY_WAIT: Duration = Duration::from_millis(1000);
/// Reports read for one reply, skipping those that aren't its.
const READS: usize = 8;
/// Reports waiting from before a request read away first, at most.
const DRAIN: usize = 32;
/// The longest report read: they are 64 bytes.
const READ_LEN: usize = 128;
/// Requests without a reply in a row after which the rest of a batch of reads
/// isn't sent.
const QUIET: u8 = 2;
/// The keepalive interval: the service calls [`Device::keepalive`] at half of it,
/// which reads the headset's status and balance.
const TICK: Duration = Duration::from_secs(10);
/// The battery is read this often, and when the headset's status changes.
const BATTERY_EVERY: Duration = Duration::from_secs(60);
/// How often a setting the base station didn't take goes out while the headset
/// is there; then it waits until the headset comes back.
const TRIES: u8 = 3;

/// The choices of the equaliser preset option, by preset number.
const PRESET_CHOICES: [&str; 3] = ["Preset 1", "Preset 2", "Preset 3"];

const NOTE_LIVE: &str = "Candela saves nothing on the base station. The settings you choose \
    here apply at once and stay until the base station is unplugged, also after Candela stops; \
    it then comes back with the settings it keeps, which Candela never changes, nor the \
    equaliser presets. Candela sends your settings again whenever it starts and when the \
    headset comes back.";
const NOTE_APP: &str = "ASTRO Command Center talks to the base station the same way: close it \
    while Candela changes these settings.";
const NOTE_AWAY: &str = "The headset is off or out of range: Candela sends the settings you \
    choose when it is back.";
const NOTE_NO_STATUS: &str = "The base station didn't say whether the headset is on.";
const CONSOLE: &str = "the base station is in console mode, where Candela leaves it alone: \
    switch it to PC mode to change its settings with Candela";

fn millis(d: Duration) -> i32 {
    d.as_millis().min(i32::MAX as u128) as i32
}

/// Time source for the status and battery timers; tests swap in a manual clock.
#[derive(Clone, Default)]
struct Clock(Option<Arc<Mutex<Instant>>>);

impl Clock {
    fn now(&self) -> Instant {
        match &self.0 {
            Some(t) => *t.lock().unwrap_or_else(|e| e.into_inner()),
            None => Instant::now(),
        }
    }
}

/// How a request goes out on the interface, from its report descriptor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Framing {
    /// The interface numbers its reports: a request goes out as it is, its first
    /// byte (`02`) the report id.
    Numbered,
    /// The interface doesn't number its reports: hidapi takes a `00` before the
    /// request, which goes out without it.
    Unnumbered,
}

/// The framing a report descriptor's fields call for: [`Framing::Unnumbered`]
/// when it declares reports and none has an id, else (also when it couldn't be
/// read) [`Framing::Numbered`]. On Linux both put eh-fifty's bytes on the wire;
/// on Windows the report id must be the one the descriptor declares.
fn framing(fields: Option<&[Field]>) -> Framing {
    match fields {
        Some(f) if !f.is_empty() && f.iter().all(|f| f.report == 0) => Framing::Unnumbered,
        _ => Framing::Numbered,
    }
}

/// Whether a collection declares the output report the requests go out in.
fn declares_requests(fields: &[Field]) -> bool {
    fields
        .iter()
        .any(|f| f.kind == Kind::Output && f.report == protocol::REPORT)
}

/// The report descriptor's fields, read from an open handle; `None` when it can't
/// be read.
fn fields_of(dev: &hid_util::HidHandle) -> Option<Vec<Field>> {
    let mut desc = vec![0u8; 4096];
    let n = dev.get_report_descriptor(&mut desc).ok()?;
    descriptor::parse(&desc[..n.min(desc.len())]).ok()
}

/// The collection to open. On Linux the interface is one hidraw node; on Windows
/// each top-level collection is a device of its own, and the one that declares
/// report 2 takes the requests (opening a collection to read its descriptor
/// sends the device nothing). Without one, the matched collection.
fn collection(api: &HidApi, info: &hidapi::DeviceInfo) -> hidapi::DeviceInfo {
    if !cfg!(windows) {
        return info.clone();
    }
    let key = hid_util::physical_key(info);
    api.device_list()
        .filter(|i| {
            i.vendor_id() == info.vendor_id()
                && i.product_id() == info.product_id()
                && i.interface_number() == info.interface_number()
                && hid_util::physical_key(i) == key
        })
        .find(|i| {
            hid_util::open_device(api, i)
                .ok()
                .and_then(|dev| fields_of(&dev))
                .is_some_and(|f| declares_requests(&f))
        })
        .cloned()
        .unwrap_or_else(|| info.clone())
}

/// Why Candela leaves a matched interface alone, if it does: the base station in
/// console mode (by its real id, or the entry a device rule opened it as).
fn left_alone(entry: &SupportedDevice, pid: u16) -> Option<&'static str> {
    (pid == PID_CONSOLE || entry.pid == Some(PID_CONSOLE)).then_some(CONSOLE)
}

/// What came of a request.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Reply {
    /// Done, with the reply's data.
    Done(Vec<u8>),
    /// The headset is off or out of range, and not docked.
    Away,
    /// Refused, with the base station's message.
    Refused(String),
    /// No reply came in time.
    Silent,
}

/// The base station's interface: the only write, and the replies.
struct Port<I: HidIo> {
    io: I,
    framing: Framing,
    wait: Duration,
}

impl<I: HidIo> Port<I> {
    fn new(io: I, framing: Framing) -> Self {
        Self {
            io,
            framing,
            wait: REPLY_WAIT,
        }
    }

    /// The only write: `request`'s bytes, which must pass the allow-list right
    /// before they go out.
    fn send(&mut self, request: Request) -> DeviceResult<()> {
        let bytes = request.bytes();
        if !protocol::allowed(&bytes) {
            return Err(DeviceError::Protocol(format!(
                "Candela refused to send {bytes:02X?}: it isn't on the allow-list"
            )));
        }
        let report = match self.framing {
            Framing::Numbered => bytes,
            Framing::Unnumbered => [&[0u8][..], &bytes].concat(),
        };
        self.io.write(&report).map(drop).map_err(classify)
    }

    /// Reads away the reports waiting from before (a reply that came too late),
    /// so none is taken for the next request's.
    fn drain(&mut self) -> DeviceResult<()> {
        let mut buf = [0u8; READ_LEN];
        for _ in 0..DRAIN {
            match self.io.read_timeout(&mut buf, 0).map_err(classify) {
                Ok(_) => {}
                Err(DeviceError::Timeout) => return Ok(()),
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// Sends `request` and reads its reply, skipping other reports and replies
    /// that answer another request.
    fn ask(&mut self, request: Request) -> DeviceResult<Reply> {
        self.drain()?;
        self.send(request)?;
        let until = Instant::now() + self.wait;
        let mut buf = [0u8; READ_LEN];
        for _ in 0..READS {
            let left = until.saturating_duration_since(Instant::now());
            let n = match self
                .io
                .read_timeout(&mut buf, millis(left))
                .map_err(classify)
            {
                Ok(n) => n.min(buf.len()),
                Err(DeviceError::Timeout) => return Ok(Reply::Silent),
                Err(e) => return Err(e),
            };
            match protocol::answer(&buf[..n]) {
                Some(Answer::Done(data)) if request.answered_by(&data) => {
                    return Ok(Reply::Done(data));
                }
                Some(Answer::Refused(m)) if m == protocol::HEADSET_AWAY => return Ok(Reply::Away),
                Some(Answer::Refused(m)) => return Ok(Reply::Refused(m)),
                Some(Answer::Nothing) => return Ok(Reply::Refused("an empty answer".into())),
                Some(Answer::Done(_)) | None => {}
            }
        }
        Ok(Reply::Silent)
    }
}

/// A setting Candela offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Setting {
    Microphone,
    Sidetone,
    NoiseGate,
    AlertVolume,
    EqPreset,
}

const SETTINGS: [Setting; 5] = [
    Setting::Microphone,
    Setting::Sidetone,
    Setting::NoiseGate,
    Setting::AlertVolume,
    Setting::EqPreset,
];

impl Setting {
    fn at(self) -> usize {
        self as usize
    }

    fn key(self) -> &'static str {
        match self {
            Setting::Microphone => "microphone_level",
            Setting::Sidetone => "sidetone",
            Setting::NoiseGate => "noise_gate",
            Setting::AlertVolume => "alert_volume",
            Setting::EqPreset => "eq_preset",
        }
    }

    fn of(key: &str) -> Option<Setting> {
        SETTINGS.into_iter().find(|s| s.key() == key)
    }

    /// The request that sets it to `raw`: a percentage, a noise gate mode or a
    /// preset number.
    fn request(self, raw: u8) -> Request {
        match self {
            Setting::Microphone => Request::SetSlider(Slider::Microphone, raw),
            Setting::Sidetone => Request::SetSlider(Slider::Sidetone, raw),
            Setting::NoiseGate => Request::SetNoiseGate(raw),
            Setting::AlertVolume => Request::SetAlertVolume(raw),
            Setting::EqPreset => Request::SetEqPreset(raw),
        }
    }

    /// Candela's own default, when the base station didn't say what it keeps
    /// (eh-fifty knows no factory values): half way, the Home noise gate, the
    /// first preset.
    fn fallback(self) -> u8 {
        match self {
            Setting::Microphone | Setting::Sidetone | Setting::AlertVolume => 50,
            Setting::NoiseGate => 2,
            Setting::EqPreset => 1,
        }
    }

    /// The byte a value its option checked stands for.
    fn raw(self, value: &serde_json::Value) -> Option<u8> {
        let position = |list: &[&str]| list.iter().position(|o| Some(*o) == value.as_str());
        match self {
            Setting::Microphone | Setting::Sidetone | Setting::AlertVolume => {
                let v = value.as_f64()?.round();
                (0.0..=100.0).contains(&v).then_some(v as u8)
            }
            Setting::NoiseGate => position(&protocol::NOISE_GATES).map(|i| i as u8),
            Setting::EqPreset => position(&PRESET_CHOICES).map(|i| i as u8 + 1),
        }
    }
}

/// What the base station said a setting is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Known {
    active: Option<u8>,
    /// What it comes back to when it is plugged in (eh-fifty's saved value).
    saved: Option<u8>,
}

/// A value the user chose ([`Device::set_option`]): the only values Candela sends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Wanted {
    raw: u8,
    /// The base station took it since the headset last came back.
    taken: bool,
    /// Sent without being taken since then.
    tries: u8,
}

/// An equaliser preset, as read: shown, never changed.
#[derive(Clone, Debug, Default, PartialEq)]
struct Preset {
    name: Option<String>,
    gains: Option<[i8; 5]>,
    bands: [Option<Band>; 5],
}

/// A firmware version, `major.minor` as ASTRO Command Center shows it (eh-fifty's
/// `FirmwareVersion`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Version {
    major: Option<u32>,
    minor: Option<u8>,
}

impl Version {
    fn text(self) -> Option<String> {
        Some(format!("{}.{}", self.major?, self.minor?))
    }
}

/// The base station's and the headset's firmware.
#[derive(Clone, Copy, Debug, Default)]
struct About {
    base: Option<ImageHeader>,
    base_version: Version,
    headset: Option<ImageHeader>,
    headset_version: Version,
}

/// When a firmware image was built, as its header says.
fn built(header: Option<ImageHeader>) -> Option<String> {
    let (y, mo, d, h, mi, _) = header?.built?;
    Some(format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}"))
}

/// Entry `i` of a choice list, else its first.
fn pick<'a>(list: &[&'a str], i: u8) -> &'a str {
    list.get(usize::from(i)).copied().unwrap_or(list[0])
}

/// Whether requests can reach the headset: it is on, or docked.
fn reachable(status: HeadsetStatus) -> bool {
    status.on || status.docked
}

/// What a setting failed with while the headset is away.
fn away() -> DeviceError {
    DeviceError::Protocol(
        "the headset is off or out of range: Candela sends this when it is back".into(),
    )
}

/// Where the device was found.
struct Meta {
    id: String,
    location: String,
    serial: Option<String>,
}

/// An opened A50 base station.
pub struct Astro<I: HidIo> {
    port: Port<I>,
    info: DeviceInfo,
    about: About,
    status: Option<HeadsetStatus>,
    battery: Option<Battery>,
    /// The game/voice balance: 0 all voice, 255 all game.
    balance: Option<u8>,
    /// What the base station said each setting is, by [`Setting::at`].
    known: [Known; 5],
    /// The user's values, by [`Setting::at`].
    wanted: [Option<Wanted>; 5],
    presets: [Preset; 3],
    /// Requests without a reply in a row, in this batch.
    quiet: u8,
    next_battery: Option<Instant>,
    clock: Clock,
}

impl<I: HidIo> Astro<I> {
    /// Reads what eh-fifty can tell: the base station's information (it must
    /// answer), its firmware, the headset's status and battery, the settings, the
    /// presets, the balance and the headset's firmware.
    fn connect(port: Port<I>, meta: Meta, clock: Clock) -> DeviceResult<Self> {
        let info = DeviceInfo {
            id: meta.id,
            name: "ASTRO A50 (Gen 4)".into(),
            vendor: VENDOR.into(),
            kind: DeviceKind::Headset,
            driver: DRIVER.into(),
            location: meta.location,
            serial: meta.serial,
            firmware: None,
            product: None,
        };
        let mut d = Self {
            port,
            info,
            about: About::default(),
            status: None,
            battery: None,
            balance: None,
            known: [Known::default(); 5],
            wanted: [None; 5],
            presets: Default::default(),
            quiet: 0,
            next_battery: None,
            clock,
        };
        match d.ask(Request::BaseInfo)? {
            Reply::Done(data) => {
                d.about.base = protocol::image_header(&data);
                d.about.base_version.major = protocol::base_firmware_major(&data);
            }
            Reply::Silent => {
                return Err(DeviceError::Protocol(
                    "the base station doesn't answer its information request".into(),
                ));
            }
            Reply::Away => {
                return Err(DeviceError::Protocol(format!(
                    "the base station refused to say what it is: {}",
                    protocol::HEADSET_AWAY
                )));
            }
            Reply::Refused(m) => {
                return Err(DeviceError::Protocol(format!(
                    "the base station refused to say what it is: {m}"
                )));
            }
        }
        d.about.base_version.minor = d.read(Request::BaseFirmwareMinor, protocol::minor)?;
        d.info.firmware = d.about.base_version.text();
        d.poll_status()?;
        d.read_battery()?;
        d.read_settings()?;
        d.read_presets()?;
        d.read_balance()?;
        d.read_headset()?;
        Ok(d)
    }

    /// Sends `request` and reads its reply. In a batch that heard nothing twice in
    /// a row, nothing more is sent.
    fn ask(&mut self, request: Request) -> DeviceResult<Reply> {
        if self.quiet >= QUIET {
            return Ok(Reply::Silent);
        }
        let reply = self.port.ask(request)?;
        if reply == Reply::Silent {
            self.quiet += 1;
        } else {
            self.quiet = 0;
        }
        Ok(reply)
    }

    /// A read: the reply's data as `parse` reads it, `None` when it didn't come,
    /// was refused or can't be read.
    fn read<T>(
        &mut self,
        request: Request,
        parse: impl FnOnce(&[u8]) -> Option<T>,
    ) -> DeviceResult<Option<T>> {
        match self.ask(request)? {
            Reply::Done(data) => {
                let value = parse(&data);
                if value.is_none() {
                    tracing::debug!(
                        "{}: {request:?}: unreadable reply {data:02X?}",
                        self.info.name
                    );
                }
                Ok(value)
            }
            other => {
                tracing::debug!("{}: {request:?}: {other:?}", self.info.name);
                Ok(None)
            }
        }
    }

    /// Whether requests can reach the headset; `None` before its status was read.
    fn reachable(&self) -> Option<bool> {
        self.status.map(reachable)
    }

    /// Reads the headset's status. When the headset has come back (on or docked
    /// after being neither), every value the user chose goes out again at the
    /// next [`Astro::send_pending`]. `false` when the base station didn't tell.
    fn poll_status(&mut self) -> DeviceResult<bool> {
        let Some(now) = self.read(Request::HeadsetStatus, protocol::headset_status)? else {
            return Ok(false);
        };
        let before = self.status.replace(now);
        if before != Some(now) {
            self.next_battery = None;
        }
        if before.is_some_and(|b| !reachable(b)) && reachable(now) {
            for w in self.wanted.iter_mut().flatten() {
                w.taken = false;
                w.tries = 0;
            }
        }
        Ok(true)
    }

    fn read_battery(&mut self) -> DeviceResult<()> {
        self.next_battery = Some(self.clock.now() + BATTERY_EVERY);
        match self.ask(Request::Battery)? {
            Reply::Done(data) => self.battery = protocol::battery(&data).or(self.battery),
            Reply::Away => self.battery = None,
            Reply::Refused(_) | Reply::Silent => {}
        }
        Ok(())
    }

    fn read_balance(&mut self) -> DeviceResult<()> {
        self.balance = self.read(Request::Balance, protocol::balance)?;
        Ok(())
    }

    /// The settings' active values, and the values the base station keeps.
    fn read_settings(&mut self) -> DeviceResult<()> {
        for (s, slider) in [
            (Setting::Microphone, Slider::Microphone),
            (Setting::Sidetone, Slider::Sidetone),
        ] {
            if let Some((active, saved)) =
                self.read(Request::Slider(slider), |d| protocol::slider(d, slider))?
            {
                self.known[s.at()] = Known {
                    active: Some(active),
                    saved: Some(saved),
                };
            }
        }
        if let Some((active, saved)) = self.read(Request::NoiseGate, protocol::noise_gate)? {
            self.known[Setting::NoiseGate.at()] = Known {
                active: Some(active),
                saved: Some(saved),
            };
        }
        let alert = Setting::AlertVolume.at();
        if let Some(v) = self.read(Request::AlertVolume { saved: false }, protocol::percent)? {
            self.known[alert].active = Some(v);
        }
        if let Some(v) = self.read(Request::AlertVolume { saved: true }, protocol::percent)? {
            self.known[alert].saved = Some(v);
        }
        // eh-fifty reads no saved preset choice.
        if let Some(p) = self.read(Request::EqPreset, protocol::eq_preset)? {
            self.known[Setting::EqPreset.at()].active = Some(p);
        }
        Ok(())
    }

    /// The presets' names, gains and bands (what is read keeps what was).
    fn read_presets(&mut self) -> DeviceResult<()> {
        for p in protocol::PRESETS {
            let at = usize::from(p - 1);
            if let Some(name) =
                self.read(Request::PresetName(p), |d| protocol::preset_name(d, p))?
            {
                self.presets[at].name = Some(name);
            }
            if let Some(gains) =
                self.read(Request::PresetGains(p), |d| protocol::preset_gains(d, p))?
            {
                self.presets[at].gains = Some(gains);
            }
            for b in protocol::BANDS {
                if let Some(band) = self.read(Request::PresetBand(p, b), |d| {
                    protocol::preset_band(d, p, b)
                })? {
                    self.presets[at].bands[usize::from(b - 1)] = Some(band);
                }
            }
        }
        Ok(())
    }

    /// The headset's firmware while it can be reached, and its information while
    /// it is docked (eh-fifty: it answers that only then).
    fn read_headset(&mut self) -> DeviceResult<()> {
        let Some(status) = self.status else {
            return Ok(());
        };
        if reachable(status) {
            let major = self.read(
                Request::HeadsetFirmwareMajor,
                protocol::headset_firmware_major,
            )?;
            let minor = self.read(Request::HeadsetFirmwareMinor, protocol::minor)?;
            if major.is_some() && minor.is_some() {
                self.about.headset_version = Version { major, minor };
            }
        }
        if status.docked
            && let Some(h) = self.read(Request::HeadsetInfo, protocol::image_header)?
        {
            self.about.headset = Some(h);
        }
        Ok(())
    }

    /// Sends the user's value of `s`. `Err` with what the user should read when
    /// the base station didn't take it; the value stays, to go out again.
    fn apply(&mut self, s: Setting) -> DeviceResult<()> {
        let Some(mut w) = self.wanted[s.at()] else {
            return Ok(());
        };
        let reply = self.ask(s.request(w.raw))?;
        let result = match reply {
            Reply::Done(_) => {
                w.taken = true;
                self.known[s.at()].active = Some(w.raw);
                Ok(())
            }
            Reply::Away => Err(away()),
            Reply::Refused(m) => Err(DeviceError::Protocol(format!(
                "the base station refused it ({m}); Candela tries again when the headset comes back"
            ))),
            Reply::Silent => Err(DeviceError::Protocol(
                "the base station didn't answer; Candela sends it again".into(),
            )),
        };
        if !w.taken {
            w.tries = w.tries.saturating_add(1);
        }
        self.wanted[s.at()] = Some(w);
        result
    }

    /// Sends the user's values the base station hasn't taken since the headset
    /// came back, while the headset can be reached, each at most [`TRIES`] times.
    fn send_pending(&mut self) -> DeviceResult<()> {
        if self.reachable() != Some(true) {
            return Ok(());
        }
        for s in SETTINGS {
            let Some(w) = self.wanted[s.at()] else {
                continue;
            };
            if w.taken || w.tries >= TRIES {
                continue;
            }
            match self.apply(s) {
                Ok(()) => {}
                Err(e @ (DeviceError::Io(_) | DeviceError::Disconnected)) => return Err(e),
                Err(e) => tracing::debug!("{}: {}: {e}", self.info.name, s.key()),
            }
        }
        Ok(())
    }

    /// What the keepalive runs: the headset's status and balance, the battery
    /// when it is due, and the user's values waiting to go out.
    fn tick(&mut self) -> DeviceResult<()> {
        self.quiet = 0;
        if !self.poll_status()? {
            return Err(DeviceError::Timeout);
        }
        if self.next_battery.is_none_or(|due| self.clock.now() >= due) {
            self.read_battery()?;
        }
        self.read_balance()?;
        self.send_pending()
    }

    /// The user's value, else what the base station said is active, else the
    /// default.
    fn value(&self, s: Setting) -> u8 {
        self.wanted[s.at()]
            .map(|w| w.raw)
            .or(self.known[s.at()].active)
            .unwrap_or_else(|| self.default_value(s))
    }

    /// What the base station keeps, else Candela's own.
    fn default_value(&self, s: Setting) -> u8 {
        self.known[s.at()].saved.unwrap_or(s.fallback())
    }

    fn option(&self, s: Setting) -> DeviceOption {
        let (value, default) = (self.value(s), self.default_value(s));
        let percent = |label: &str, help: &str| {
            DeviceOption::number(
                s.key(),
                label,
                help,
                (0.0, 100.0, 1.0),
                "%",
                f64::from(value),
                f64::from(default),
            )
        };
        let option = match s {
            Setting::Microphone => percent(
                "Microphone level",
                "How loud your voice goes out. The default is what the base station keeps.",
            ),
            Setting::Sidetone => percent(
                "Sidetone",
                "How loud you hear your own voice in the headset. The default is what the \
                 base station keeps.",
            ),
            Setting::AlertVolume => percent(
                "Alert volume",
                "How loud the headset's alerts are. The default is what the base station keeps.",
            ),
            Setting::NoiseGate => DeviceOption::choice(
                s.key(),
                "Noise gate",
                "The microphone's noise gate, by ASTRO's names for its modes. The default is \
                 what the base station keeps.",
                &protocol::NOISE_GATES,
                pick(&protocol::NOISE_GATES, value),
                pick(&protocol::NOISE_GATES, default),
            ),
            Setting::EqPreset => DeviceOption::choice(
                s.key(),
                "Equaliser preset",
                self.preset_help(),
                &PRESET_CHOICES,
                pick(&PRESET_CHOICES, value.saturating_sub(1)),
                pick(&PRESET_CHOICES, default.saturating_sub(1)),
            ),
        };
        option.in_group(OPTION_GROUP_AUDIO)
    }

    fn preset_help(&self) -> String {
        let names: Vec<String> = (1..=3u8)
            .zip(&self.presets)
            .filter_map(|(p, preset)| Some(format!("{p} \"{}\"", preset.name.as_deref()?)))
            .collect();
        let named = if names.is_empty() {
            String::new()
        } else {
            format!(" They are {}.", names.join(", "))
        };
        format!(
            "Which of the base station's three equaliser presets the headset plays.{named} \
             The presets themselves are changed in ASTRO Command Center; Candela only shows \
             them, in the notes."
        )
    }

    /// One preset, read only: its name, and each band's centre, gain and width.
    fn preset_note(&self, p: u8) -> Option<String> {
        let preset = self.presets.get(usize::from(p).checked_sub(1)?)?;
        if preset.name.is_none()
            && preset.gains.is_none()
            && preset.bands.iter().all(Option::is_none)
        {
            return None;
        }
        let mut head = format!("Equaliser preset {p}");
        if let Some(name) = &preset.name {
            head += &format!(" \"{name}\"");
        }
        if self.known[Setting::EqPreset.at()].active == Some(p) {
            head += " (active)";
        }
        let bands: Vec<String> = (0..5)
            .map(|i| {
                let gain = preset.gains.map(|g| format!("{:+} dB", g[i]));
                let mut text = match preset.bands[i] {
                    Some(b) => format!("{} Hz", b.centre_hz),
                    None => format!("band {}", i + 1),
                };
                text += &format!(" {}", gain.as_deref().unwrap_or("?"));
                if let Some(b) = preset.bands[i]
                    && b.width > 0
                {
                    text += &format!(", width {:.2}", f64::from(b.width) / 4096.0);
                }
                text
            })
            .collect();
        Some(format!("{head}, read only: {}.", bands.join("; ")))
    }

    fn firmware_note(&self) -> Option<String> {
        let part = |what: &str, version: Version, header: Option<ImageHeader>| {
            let version = version.text();
            let built = built(header);
            if version.is_none() && built.is_none() {
                return None;
            }
            let mut text = what.to_string();
            if let Some(v) = version {
                text += &format!(" firmware {v}");
            }
            if let Some(b) = built {
                text += &format!(", built {b}");
            }
            Some(text)
        };
        let parts: Vec<String> = [
            part("Base station", self.about.base_version, self.about.base),
            part("headset", self.about.headset_version, self.about.headset),
        ]
        .into_iter()
        .flatten()
        .collect();
        (!parts.is_empty()).then(|| format!("{}.", parts.join("; ")))
    }
}

impl<I: HidIo> Device for Astro<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &[]
    }

    fn capabilities(&self) -> Capabilities {
        let mut caps = Capabilities {
            output: OutputMode::EffectsOnly,
            keepalive_ms: None,
            notes: Vec::new(),
        }
        .with_keepalive(TICK)
        .with_note(NOTE_LIVE)
        .with_note(NOTE_APP);
        match self.reachable() {
            Some(false) => caps = caps.with_note(NOTE_AWAY),
            None => caps = caps.with_note(NOTE_NO_STATUS),
            Some(true) => {}
        }
        if let Some(note) = self.firmware_note() {
            caps = caps.with_note(note);
        }
        for p in protocol::PRESETS {
            if let Some(note) = self.preset_note(p) {
                caps = caps.with_note(note);
            }
        }
        caps
    }

    fn start(&mut self) -> DeviceResult<()> {
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if !colors.is_empty() {
            return Err(DeviceError::Protocol(format!(
                "frame has {} colours; this device has no lighting",
                colors.len()
            )));
        }
        self.tick()
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        self.tick()
    }

    fn resend(&self) -> Resend {
        Resend::NEVER
    }

    fn options(&self) -> Vec<DeviceOption> {
        SETTINGS.into_iter().map(|s| self.option(s)).collect()
    }

    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        let s =
            Setting::of(key).ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
        let value = self.option(s).check(value)?;
        let raw = s
            .raw(&value)
            .ok_or_else(|| DeviceError::Unsupported(format!("invalid value {value} for {key}")))?;
        self.wanted[s.at()] = Some(Wanted {
            raw,
            taken: false,
            tries: 0,
        });
        self.quiet = 0;
        self.apply(s)
    }

    fn refresh(&mut self) -> DeviceResult<()> {
        self.quiet = 0;
        if !self.poll_status()? {
            return Err(DeviceError::Timeout);
        }
        self.read_battery()?;
        self.read_balance()?;
        self.read_settings()?;
        self.read_presets()?;
        self.read_headset()?;
        self.send_pending()
    }

    fn battery(&self) -> Option<Battery> {
        self.battery
    }

    /// From what the keepalive last read: no I/O here.
    fn sensor_readings(&mut self) -> Vec<SensorReading> {
        let (id, hardware) = (&self.info.id, &self.info.name);
        let mut out = Vec::new();
        if let Some(b) = self.balance {
            out.push(
                SensorReading::new(
                    format!("{id}/balance"),
                    hardware.clone(),
                    SensorKind::Other,
                    "Game/voice balance",
                    (f64::from(b) * 100.0 / 255.0).round(),
                )
                .with_unit("% game"),
            );
        }
        if let Some(status) = self.status {
            for (key, label, on) in [
                ("headset_on", "Headset on", status.on),
                ("docked", "Headset docked", status.docked),
            ] {
                out.push(SensorReading::new(
                    format!("{id}/{key}"),
                    hardware.clone(),
                    SensorKind::Other,
                    label,
                    f64::from(u8::from(on)),
                ));
            }
        }
        out
    }

    fn sleep_lighting(&self) -> SleepLighting {
        SleepLighting::none("Candela drives no lighting on this device.")
    }

    /// Nothing goes out: like eh-fifty, Candela leaves the base station with the
    /// last values it was given, until it is unplugged.
    fn stop(&mut self) -> DeviceResult<()> {
        Ok(())
    }
}

/// Opens one matched HID interface.
pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, entry: &'static SupportedDevice) -> Opened {
    if let Some(why) = left_alone(entry, info.product_id()) {
        return (Err(why.into()), Vec::new());
    }
    let info = collection(api, info);
    let io = match hid_util::open_device(api, &info) {
        Ok(io) => io,
        Err(e) => return (Err(e), Vec::new()),
    };
    let framing = framing(fields_of(&io).as_deref());
    let meta = Meta {
        id: hid_util::device_id(DRIVER, &info),
        location: info.path().to_string_lossy().into_owned(),
        serial: info
            .serial_number()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from),
    };
    match Astro::connect(Port::new(io, framing), meta, Clock::default()) {
        Ok(device) => (Ok(Box::new(device)), Vec::new()),
        Err(e) => (Err(e.to_string()), Vec::new()),
    }
}
